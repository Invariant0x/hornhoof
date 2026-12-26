//! TLS of the ship's public address: it ends here, so whoever carries the bytes cannot read them.
//!
//! [`listen`] wraps the public listener and picks the certificate by the server name of the connection. A certificate
//! authority that asks for the proof inside TLS (`acme-tls/1`, RFC 8737) is answered on the same port. [`register`]
//! and [`order`] speak ACME with it; keeping what they return is the caller's.
use crate::machine_door::{Incoming, crypto};
use axum::{
    body::Bytes,
    http::{Request, Response, header::RETRY_AFTER},
    serve::Listener,
};
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, BodyWrapper, BytesResponse, ChallengeType,
    Error, HttpClient, Identifier, NewAccount, NewOrder, Order, OrderStatus, RetryPolicy,
};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, pem::PemObject},
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fmt::Display,
    future::Future,
    io,
    net::SocketAddr,
    pin::Pin,
    sync::{Arc, LazyLock, Mutex, PoisonError, RwLock},
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::{sleep, timeout},
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};

/// The protocol a certificate authority speaks when it comes for the proof.
const PROOF: &[u8] = b"acme-tls/1";
/// How long a peer has to finish the TLS handshake.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long to wait after a refusal that named no time of its own (the authority counts five failed proofs of a name
/// in an hour), and after no answer at all.
const REFUSED: Duration = Duration::from_secs(900);
const UNANSWERED: Duration = Duration::from_secs(300);

type Table = RwLock<HashMap<String, Arc<CertifiedKey>>>;

/// What the public listener shows, by server name: the certificates, and the proofs while an order waits for them.
#[derive(Debug, Default)]
struct Shown {
    issued: Table,
    proofs: Table,
}

static SHOWN: LazyLock<Arc<Shown>> = LazyLock::new(Arc::default);

impl ResolvesServerCert for Shown {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let proof = hello
            .alpn()
            .is_some_and(|mut offered| offered.any(|protocol| protocol == PROOF));
        let table = if proof { &self.proofs } else { &self.issued };
        let table = table.read().unwrap_or_else(PoisonError::into_inner);
        table.get(hello.server_name()?).cloned()
    }
}

fn show(table: &Table, host: &str, certificate: CertifiedKey) {
    let mut table = table.write().unwrap_or_else(PoisonError::into_inner);
    table.insert(host.to_owned(), Arc::new(certificate));
}

/// Shows this certificate to whoever asks for `host`. Returns the SHA-256 of the certificate, in hex.
pub fn install(host: &str, chain: &str, key: &str) -> Result<String, String> {
    let chain: Vec<_> = CertificateDer::pem_slice_iter(chain.as_bytes())
        .collect::<Result<_, _>>()
        .map_err(|error| format!("its chain: {error}"))?;
    let first = chain.first().ok_or("its chain is empty")?;
    let fingerprint = format!("{:x}", Sha256::digest(first));
    let key = PrivateKeyDer::from_pem_slice(key.as_bytes())
        .map_err(|error| format!("its key: {error}"))?;
    let certificate =
        CertifiedKey::from_der(chain, key, &crypto()).map_err(|error| error.to_string())?;
    show(&SHOWN.issued, host, certificate);
    Ok(fingerprint)
}

/// Whether there is a certificate for `host`.
pub fn serves(host: &str) -> bool {
    let table = SHOWN.issued.read().unwrap_or_else(PoisonError::into_inner);
    table.contains_key(host)
}

/// The listener with TLS in front of it: what the server of the router takes. A connection with no certificate for
/// its name is closed; there is no way around TLS.
pub fn listen(
    listener: TcpListener,
) -> io::Result<impl Listener<Io = TlsStream<TcpStream>, Addr = SocketAddr>> {
    let mut config = ServerConfig::builder_with_provider(crypto())
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_no_client_auth()
        .with_cert_resolver(SHOWN.clone());
    config.alpn_protocols = vec![b"http/1.1".to_vec(), PROOF.to_vec()];
    let tls = TlsAcceptor::from(Arc::new(config));
    let local = listener.local_addr()?;
    let (send, receive) = mpsc::channel(16);
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                _ = send.closed() => break,
                accepted = listener.accept() => accepted,
            };
            let Ok((tcp, peer)) = accepted else {
                sleep(Duration::from_millis(50)).await;
                continue;
            };
            let (tls, send) = (tls.clone(), send.clone());
            tokio::spawn(async move {
                if let Ok(Ok(stream)) = timeout(HANDSHAKE, tls.accept(tcp)).await
                    // The authority wants the handshake and nothing after it.
                    && stream.get_ref().1.alpn_protocol() != Some(PROOF)
                {
                    let _ = send.send((stream, peer)).await;
                }
            });
        }
    });
    Ok(Incoming { receive, local })
}

/// Why no certificate or account came, and how long to leave the authority alone.
#[derive(Debug)]
pub struct Refused {
    pub wait: Duration,
    pub why: String,
}

/// The seconds the authority last asked to be left alone for.
type Told = Arc<Mutex<Option<u64>>>;

/// The requests of ACME over the client the server already has. It keeps the last `Retry-After` of a refusal.
struct Carrier {
    client: reqwest::Client,
    told: Told,
}

type Reply = Pin<Box<dyn Future<Output = Result<BytesResponse, Error>> + Send>>;

impl HttpClient for Carrier {
    fn request(&self, request: Request<BodyWrapper<Bytes>>) -> Reply {
        let (client, told) = (self.client.clone(), self.told.clone());
        Box::pin(async move {
            let (parts, body) = request.into_parts();
            let answer = client
                .request(parts.method, parts.uri.to_string())
                .headers(parts.headers)
                .body(reqwest::Body::wrap(body))
                .send()
                .await
                .map_err(|error| Error::Other(Box::new(error)))?;
            if answer.status().is_client_error() || answer.status().is_server_error() {
                let seconds = answer.headers().get(RETRY_AFTER);
                *told.lock().unwrap_or_else(PoisonError::into_inner) =
                    seconds.and_then(|value| value.to_str().ok()?.parse().ok());
            }
            Ok(BytesResponse::from(Response::<reqwest::Body>::from(answer)))
        })
    }
}

fn carrier() -> Result<(Box<Carrier>, Told), Refused> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .https_only(true)
        .build()
        .map_err(|error| refused(&Error::Other(Box::new(error)), None))?;
    let told = Told::default();
    let carrier = Carrier {
        client,
        told: Arc::clone(&told),
    };
    Ok((Box::new(carrier), told))
}

/// An `Error` of our own that says what failed and why.
fn said(what: &str, why: impl Display) -> Error {
    Error::Other(Box::new(io::Error::other(format!("{what}: {why}"))))
}

/// A request that got no answer is tried sooner than a refusal or a failure of our own.
fn refused(error: &Error, told: Option<u64>) -> Refused {
    let wait = match (error, told) {
        (_, Some(seconds)) => Duration::from_secs(seconds).max(UNANSWERED),
        (Error::Other(cause), None) if cause.is::<reqwest::Error>() => UNANSWERED,
        _ => REFUSED,
    };
    Refused {
        wait,
        why: error.to_string(),
    }
}

/// Makes an account at the authority of `directory`, with no contact address. Returns what [`order`] takes; it holds
/// the key of the account.
pub async fn register(directory: &str) -> Result<String, Refused> {
    let (carrier, told) = carrier()?;
    let account = NewAccount {
        contact: &[],
        terms_of_service_agreed: true,
        only_return_existing: false,
    };
    let made = Account::builder_with_http(carrier)
        .create(&account, directory.to_owned(), None)
        .await;
    let made = made.and_then(|(_, credentials)| Ok(serde_json::to_string(&credentials)?));
    let told = *told.lock().unwrap_or_else(PoisonError::into_inner);
    made.map_err(|error| refused(&error, told))
}

/// Gets a certificate for `host`, which must reach the listener of [`listen`]. Returns the chain and its key in PEM.
pub async fn order(account: &str, host: &str) -> Result<(String, String), Refused> {
    let (carrier, told) = carrier()?;
    let ordered = ordered(carrier, account, host).await;
    let mut proofs = SHOWN.proofs.write().unwrap_or_else(PoisonError::into_inner);
    proofs.remove(host);
    let told = *told.lock().unwrap_or_else(PoisonError::into_inner);
    ordered.map_err(|error| refused(&error, told))
}

async fn ordered(
    carrier: Box<Carrier>,
    account: &str,
    host: &str,
) -> Result<(String, String), Error> {
    let credentials: AccountCredentials = serde_json::from_str(account)?;
    let account = Account::builder_with_http(carrier)
        .from_credentials(credentials)
        .await?;
    let names = [Identifier::Dns(host.to_owned())];
    let mut order = account.new_order(&NewOrder::new(&names)).await?;
    let mut authorizations = order.authorizations();
    while let Some(authorization) = authorizations.next().await {
        let mut authorization = authorization?;
        if authorization.status == AuthorizationStatus::Valid {
            continue;
        }
        let mut challenge = authorization
            .challenge(ChallengeType::TlsAlpn01)
            .ok_or(Error::Str("the authority offers no tls-alpn-01"))?;
        let digest = challenge.key_authorization().digest();
        show(&SHOWN.proofs, host, proof(host, digest.as_ref())?);
        challenge.set_ready().await?;
    }
    let patience = RetryPolicy::new().timeout(Duration::from_secs(90));
    if order.poll_ready(&patience).await? != OrderStatus::Ready {
        return Err(unaccepted(&mut order).await);
    }
    let key = order.finalize().await?;
    Ok((order.poll_certificate(&patience).await?, key))
}

/// Why the authority did not take the proof, in its words where it gave any.
async fn unaccepted(order: &mut Order) -> Error {
    const WHAT: &str = "the authority did not accept the proof";
    let mut authorizations = order.authorizations();
    while let Some(Ok(mut authorization)) = authorizations.next().await {
        if let Ok(state) = authorization.refresh().await
            && let Some(problem) = state.challenges.iter().find_map(|c| c.error.as_ref())
        {
            return said(WHAT, problem);
        }
    }
    Error::Str(WHAT)
}

/// The self-signed certificate that proves the name is ours (RFC 8737).
fn proof(host: &str, digest: &[u8]) -> Result<CertifiedKey, Error> {
    const WHAT: &str = "the proof certificate";
    let failed = |error: rcgen::Error| said(WHAT, error);
    let mut params = rcgen::CertificateParams::new(vec![host.to_owned()]).map_err(failed)?;
    params.custom_extensions = vec![rcgen::CustomExtension::new_acme_identifier(digest)];
    let key = rcgen::KeyPair::generate().map_err(failed)?;
    let certificate = params.self_signed(&key).map_err(failed)?;
    let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let key = crypto()
        .key_provider
        .load_private_key(key)
        .map_err(|error| said(WHAT, error))?;
    // Not `from_der`: it reads the certificate, and rustls refuses the critical extension that RFC 8737 demands.
    Ok(CertifiedKey::new(vec![certificate.der().clone()], key))
}

#[cfg(test)]
mod tests;
