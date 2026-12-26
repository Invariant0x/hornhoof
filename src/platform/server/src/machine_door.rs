//! The door of the machines: a listener of its own, for the computers of the fleet and nobody else.
//!
//! It is off until someone starts it, and it listens on the address of one interface, never on every one. A peer outside the
//! allowed network is closed before any TLS is spoken. The channel is TLS 1.3 with the raw public key of the installation
//! (RFC 7250, no X.509): the machine knows the SHA-256 of the key's SubjectPublicKeyInfo and takes that key and none other.
//! The only route is `POST /machine` with the header `x-hornhoof: machine/1`; the body is handed to the handler the caller
//! gives, which is all the platform knows of what the door is for. Everything else is 404.
use axum::{
    Router,
    body::{Bytes, to_bytes},
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    serve::Listener,
};
use rustls::{
    ServerConfig,
    crypto::{CryptoProvider, ring as provider},
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    server::AlwaysResolvesServerRawPublicKeys,
    sign::{CertifiedKey, SigningKey},
};
use sha2::{Digest, Sha256};
use std::{
    future::{Future, IntoFuture},
    io,
    net::SocketAddr,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::{mpsc, watch},
    task::JoinHandle,
    time::{Instant, Sleep, sleep, timeout},
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};

use crate::ports::door::{
    Ask, Config, DoorPort, Handler, Journal, Later, MAX_BODY, MAX_WITHIN, OpenDoor, Refusal, Unsent,
};

mod send;

/// How long a peer has to finish the TLS handshake.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long a connection may do nothing at all. It must stay above the longest a machine waits for an answer
/// ([`MAX_WITHIN`]), during which neither side says anything; the build stops when it does not.
const IDLE: Duration = Duration::from_secs(330);
const _: () = assert!(IDLE.as_secs() > MAX_WITHIN.as_secs());

/// A door that is listening.
struct Handle {
    port: u16,
    stop: watch::Sender<bool>,
    accepting: JoinHandle<()>,
    serving: JoinHandle<()>,
}
impl Handle {
    fn close(&self) {
        let _ = self.stop.send(true);
        self.accepting.abort();
        self.serving.abort();
    }
}
/// A handle that is lost or replaced without `stop` closes the door all the same: a door that is off listens on nothing.
impl Drop for Handle {
    fn drop(&mut self) {
        self.close();
    }
}
impl OpenDoor for Handle {
    fn port(&self) -> u16 {
        self.port
    }
    /// Stops listening and drops every connection; when it returns the port is closed.
    fn stop(mut self: Box<Self>) -> Later<'static, ()> {
        Box::pin(async move {
            self.close();
            let _ = (&mut self.accepting).await;
            let _ = (&mut self.serving).await;
        })
    }
}

/// Opens a door; `quiet` is the silence a connection is closed on, which only the door's tests shorten.
async fn listen(config: Config, handler: Handler, quiet: Duration) -> Result<Handle, Refusal> {
    if config.bind.is_unspecified() || config.max_conns == 0 {
        return Err(Refusal::Invalid(
            "the door listens on the address of one interface",
        ));
    }
    let tls = TlsAcceptor::from(Arc::new(server_config(&config.key)?));
    let listener = TcpListener::bind((config.bind, config.port))
        .await
        .map_err(|error| match error.kind() {
            io::ErrorKind::AddrInUse => Refusal::PortInUse,
            _ => Refusal::Invalid("the address is not one this computer can listen on"),
        })?;
    let local = listener
        .local_addr()
        .map_err(|_| Refusal::Invalid("the door has no address"))?;
    let (stop, stopped) = watch::channel(false);
    let (send, receive) = mpsc::channel(16);
    let entry = Arc::new(Entry {
        handler,
        journal: config.journal.clone(),
    });
    let router = Router::new().fallback(enter).with_state(entry);
    let incoming = Incoming { receive, local };
    let serving = tokio::spawn(async move {
        let _ = axum::serve(incoming, router).into_future().await;
    });
    let accepting = tokio::spawn(accept_loop(listener, tls, config, send, stopped, quiet));
    Ok(Handle {
        port: local.port(),
        stop,
        accepting,
        serving,
    })
}

/// The port as a slice holds it. Made only by `Resources::door()`, for the slice the host granted it to.
pub(crate) struct Granted;
impl DoorPort for Granted {
    fn start(
        &self,
        config: Config,
        handler: Handler,
    ) -> Later<'_, Result<Box<dyn OpenDoor>, Refusal>> {
        Box::pin(async move {
            let started = listen(config, handler, IDLE).await;
            started.map(|handle| -> Box<dyn OpenDoor> { Box::new(handle) })
        })
    }
    fn fingerprint(&self, key: &[u8]) -> Result<String, Refusal> {
        fingerprint(key)
    }
    fn send(&self, ask: Ask) -> Later<'_, Result<(StatusCode, Bytes), Unsent>> {
        Box::pin(send::send(ask))
    }
}

/// The SHA-256 of the SubjectPublicKeyInfo of the key, in lower case hex: what a machine pins.
fn fingerprint(key: &[u8]) -> Result<String, Refusal> {
    let signing = signing_key(key)?;
    let spki = signing
        .public_key()
        .ok_or(Refusal::Invalid("the key has no public part"))?;
    Ok(format!("{:x}", Sha256::digest(spki.as_ref())))
}

// rustls 0.23.49 has no non-deprecated ring provider (builder() and builder_with_protocol_versions are deprecated too); reqwest does
// the same (client.rs:770); goes when the project moves to aws-lc-rs.
#[allow(deprecated)]
pub(crate) fn crypto() -> Arc<CryptoProvider> {
    Arc::new(provider::default_provider())
}

fn signing_key(key: &[u8]) -> Result<Arc<dyn SigningKey>, Refusal> {
    provider::sign::any_eddsa_type(&PrivatePkcs8KeyDer::from(key.to_vec()))
        .map_err(|_| Refusal::Invalid("the key is not an Ed25519 key in PKCS#8"))
}

/// TLS 1.3 only, the raw public key of the door as its certificate (RFC 7250), no X.509 and no client certificate.
fn server_config(key: &[u8]) -> Result<ServerConfig, Refusal> {
    let signing = signing_key(key)?;
    let spki = signing
        .public_key()
        .ok_or(Refusal::Invalid("the key has no public part"))?;
    let certified = CertifiedKey::new(vec![CertificateDer::from(spki.as_ref().to_vec())], signing);
    Ok(ServerConfig::builder_with_provider(crypto())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| Refusal::Invalid("TLS 1.3 is not available"))?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(Arc::new(
            certified,
        )))))
}

fn say(journal: &Journal, line: &str) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    journal(format!("{now} {line}"));
}

/// One connection, counted while it lives: the count falls when it is dropped wherever that is. It ends when the door is stopped and
/// when it has done nothing for too long.
struct Counted {
    io: TcpStream,
    live: Arc<AtomicUsize>,
    stop: Pin<Box<dyn Future<Output = ()> + Send>>,
    stopped: bool,
    idle: Pin<Box<Sleep>>,
    quiet: Duration,
}
impl Drop for Counted {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::SeqCst);
    }
}
impl Counted {
    fn over(&mut self, cx: &mut Context<'_>) -> Option<io::Error> {
        if self.stopped || self.stop.as_mut().poll(cx).is_ready() {
            self.stopped = true;
            return Some(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "the door is closed",
            ));
        }
        self.idle
            .as_mut()
            .poll(cx)
            .is_ready()
            .then(|| io::Error::new(io::ErrorKind::TimedOut, "nothing was done for too long"))
    }
    fn alive(&mut self) {
        self.idle.as_mut().reset(Instant::now() + self.quiet);
    }
}
impl AsyncRead for Counted {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        if let Some(error) = this.over(cx) {
            return Poll::Ready(Err(error));
        }
        let polled = Pin::new(&mut this.io).poll_read(cx, buf);
        if polled.is_ready() {
            this.alive();
        }
        polled
    }
}
impl AsyncWrite for Counted {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        if let Some(error) = this.over(cx) {
            return Poll::Ready(Err(error));
        }
        let polled = Pin::new(&mut this.io).poll_write(cx, data);
        if polled.is_ready() {
            this.alive();
        }
        polled
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

/// The connections that have been through TLS, as the server of the router takes them.
pub(crate) struct Incoming<T> {
    pub(crate) receive: mpsc::Receiver<(T, SocketAddr)>,
    pub(crate) local: SocketAddr,
}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + 'static> Listener for Incoming<T> {
    type Io = T;
    type Addr = SocketAddr;
    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.receive.recv().await {
            Some(connection) => connection,
            None => std::future::pending().await,
        }
    }
    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(self.local)
    }
}

/// Takes a connection, and closes it at once, before any TLS, when the peer is outside the network or the door is full; the
/// handshake of the others is on tasks of their own, so a peer that is slow holds nothing but its own place.
async fn accept_loop(
    listener: TcpListener,
    tls: TlsAcceptor,
    config: Config,
    send: mpsc::Sender<(TlsStream<Counted>, SocketAddr)>,
    stopped: watch::Receiver<bool>,
    quiet: Duration,
) {
    let live = Arc::new(AtomicUsize::new(0));
    loop {
        let Ok((tcp, peer)) = listener.accept().await else {
            sleep(Duration::from_millis(50)).await;
            continue;
        };
        if !config.allowed.contains(peer.ip()) {
            say(&config.journal, "closed: a peer outside the network");
            continue;
        }
        if live.fetch_add(1, Ordering::SeqCst) >= config.max_conns {
            live.fetch_sub(1, Ordering::SeqCst);
            say(&config.journal, "closed: too many connections");
            continue;
        }
        let mut gone = stopped.clone();
        let counted = Counted {
            io: tcp,
            live: live.clone(),
            stop: Box::pin(async move {
                let _ = gone.changed().await;
            }),
            stopped: false,
            idle: Box::pin(sleep(quiet)),
            quiet,
        };
        let (tls, send, journal) = (tls.clone(), send.clone(), config.journal.clone());
        tokio::spawn(async move {
            match timeout(HANDSHAKE, tls.accept(counted)).await {
                Ok(Ok(stream)) => {
                    let _ = send.send((stream, peer)).await;
                }
                _ => say(&journal, "closed: no TLS 1.3 with the key of the door"),
            }
        });
    }
}

/// What every request is answered with.
struct Entry {
    handler: Handler,
    journal: Journal,
}
/// The one route is `POST /machine` with the header of a machine; the body is the handler's. Anything else is 404, and nothing of
/// the request is written down.
async fn enter(State(entry): State<Arc<Entry>>, request: Request) -> Response {
    let ours = request.method() == axum::http::Method::POST
        && request.uri().path() == "/machine"
        && request
            .headers()
            .get("x-hornhoof")
            .is_some_and(|value| value == "machine/1");
    let (status, body) = if !ours {
        (StatusCode::NOT_FOUND, Bytes::new())
    } else {
        let declared = request
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<usize>().ok());
        match to_bytes(request.into_body(), MAX_BODY).await {
            Ok(body) if declared.is_none_or(|length| length <= MAX_BODY) => {
                (entry.handler)(body).await
            }
            _ => (StatusCode::PAYLOAD_TOO_LARGE, Bytes::new()),
        }
    };
    say(&entry.journal, &status.as_u16().to_string());
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests;
