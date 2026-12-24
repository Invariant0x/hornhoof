//! `send` against doors on this computer: the port's own, and servers that are not what a door is.
use super::super::{Granted, crypto, signing_key};
use super::*;
use crate::ports::door::{
    Config, DoorPort, Handler, MAX_ANSWER, MAX_BODY, MAX_WITHIN, Net, OpenDoor,
};
use rustls::{
    ServerConfig, SupportedProtocolVersion,
    pki_types::CertificateDer,
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use std::{
    future::Future,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::sleep,
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// An Ed25519 key in PKCS#8: the fixed header and a seed of one byte repeated.
fn key(seed: u8) -> Vec<u8> {
    let mut der = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    der.extend_from_slice(&[seed; 32]);
    der
}
fn print_of(seed: u8) -> String {
    Granted.fingerprint(&key(seed)).unwrap()
}

fn ask(origin: &str, print: &str, body: &[u8]) -> Ask {
    Ask {
        origin: origin.to_owned(),
        print: print.to_owned(),
        body: Bytes::copy_from_slice(body),
        within: Duration::from_secs(5),
    }
}

struct Door {
    open: Box<dyn OpenDoor>,
    origin: String,
    /// How often the handler was called.
    calls: Arc<AtomicUsize>,
    /// The lines of the door's journal.
    journal: mpsc::UnboundedReceiver<String>,
}
impl Door {
    /// Returns when the door has written that a handshake with it failed: it is through with that connection.
    async fn refused(&mut self) {
        let line = async {
            while let Some(line) = self.journal.recv().await {
                if line.contains("no TLS 1.3") {
                    return;
                }
            }
            panic!("the journal is closed");
        };
        timeout(Duration::from_secs(20), line)
            .await
            .expect("the door refuses");
    }
}

/// A door with the key of seed 1 whose handler waits `wait`, counts, and answers: `deny` with 403, `long` with one
/// byte more than may come back, anything else with itself.
async fn door(wait: Duration) -> Door {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let handler: Handler = Arc::new(
        move |body: Bytes| -> Pin<Box<dyn Future<Output = (StatusCode, Bytes)> + Send>> {
            let seen = seen.clone();
            Box::pin(async move {
                sleep(wait).await;
                seen.fetch_add(1, Ordering::SeqCst);
                match &body[..] {
                    b"deny" => (StatusCode::FORBIDDEN, Bytes::from_static(b"denied")),
                    b"long" => (StatusCode::OK, Bytes::from(vec![b'a'; MAX_ANSWER + 1])),
                    _ => (StatusCode::OK, body),
                }
            })
        },
    );
    let (lines, journal) = mpsc::unbounded_channel();
    let config = Config {
        bind: LOOPBACK,
        allowed: Net::parse("127.0.0.0/8").unwrap(),
        port: 0,
        max_conns: 4,
        key: key(1),
        journal: Arc::new(move |line: String| {
            let _ = lines.send(line);
        }),
    };
    let open = Granted.start(config, handler).await.unwrap();
    let origin = format!("https://127.0.0.1:{}", open.port());
    Door {
        open,
        origin,
        calls,
        journal,
    }
}

/// What a server that is no door shows: a certificate, its key and whether it calls it a raw one.
#[derive(Debug)]
struct Shown {
    certified: Arc<CertifiedKey>,
    raw: bool,
}
impl ResolvesServerCert for Shown {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.certified.clone())
    }
    fn only_raw_public_keys(&self) -> bool {
        self.raw
    }
}
/// The public key of seed `public`, signed for with the key of seed `signs`.
fn presents(public: u8, signs: u8, raw: bool) -> Shown {
    let holder = signing_key(&key(public)).unwrap();
    let public = holder.public_key().unwrap();
    let certificate = CertificateDer::from(public.as_ref().to_vec());
    let certified = CertifiedKey::new(vec![certificate], signing_key(&key(signs)).unwrap());
    Shown {
        certified: Arc::new(certified),
        raw,
    }
}

/// What a server does once it has read the request and written its reply.
#[derive(Clone, Copy)]
enum Then {
    /// Ends TLS as it should and closes.
    Close,
    /// Drops the connection without close_notify.
    Cut,
    /// Says nothing more and waits for the client to leave.
    Hold,
}

struct Server {
    address: SocketAddr,
    origin: String,
    accepted: Arc<AtomicUsize>,
    /// What came through TLS.
    got: Arc<Mutex<Vec<u8>>>,
    /// The peer of every connection the server is through with, in the order they came.
    done: mpsc::UnboundedReceiver<SocketAddr>,
}
impl Server {
    /// How many connections came, once the server is through with all of them; only then does `got` tell. It takes
    /// them in order, so a connection made here and left at once is the last.
    async fn counted(&mut self) -> usize {
        let own = TcpStream::connect(self.address).await.unwrap();
        let mine = own.local_addr().unwrap();
        drop(own);
        let last = async { while self.done.recv().await.expect("the server lives") != mine {} };
        timeout(Duration::from_secs(20), last)
            .await
            .expect("the server finishes");
        self.accepted.load(Ordering::SeqCst) - 1
    }
    fn got(&self) -> String {
        String::from_utf8_lossy(&self.got.lock().unwrap()).into_owned()
    }
}

/// Whether the head and the body of the declared length are all here.
fn whole(request: &[u8]) -> bool {
    let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&request[..end]).to_lowercase();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    request.len() >= end + 4 + length
}
/// One request, to its end or to the end of the stream.
async fn read_request(stream: &mut TlsStream<TcpStream>, got: &Mutex<Vec<u8>>) {
    let mut request = Vec::new();
    let mut part = [0u8; 4096];
    while !whole(&request) {
        match stream.read(&mut part).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                request.extend_from_slice(&part[..n]);
                got.lock().unwrap().extend_from_slice(&part[..n]);
            }
        }
    }
}

/// A server of the test's own: it reads a request, writes `reply` and closes.
async fn server(shown: Shown, reply: Vec<u8>) -> Server {
    server_speaking(&rustls::version::TLS13, shown, reply, Then::Close).await
}
async fn server_speaking(
    version: &'static SupportedProtocolVersion,
    shown: Shown,
    reply: Vec<u8>,
    then: Then,
) -> Server {
    let config = ServerConfig::builder_with_provider(crypto())
        .with_protocol_versions(&[version])
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(shown));
    let tls = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind((LOOPBACK, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let got = Arc::new(Mutex::new(Vec::new()));
    let (finished, done) = mpsc::unbounded_channel();
    let (count, sink) = (accepted.clone(), got.clone());
    tokio::spawn(async move {
        while let Ok((tcp, from)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut stream) = tls.accept(tcp).await {
                read_request(&mut stream, &sink).await;
                let _ = stream.write_all(&reply).await;
                let _ = stream.flush().await;
                if matches!(then, Then::Close) {
                    let _ = stream.shutdown().await;
                }
                if !matches!(then, Then::Cut) {
                    // Closing with bytes unread would reset the connection and could take the reply with it.
                    let mut rest = Vec::new();
                    let left = stream.read_to_end(&mut rest);
                    let _ = timeout(Duration::from_secs(10), left).await;
                    sink.lock().unwrap().extend_from_slice(&rest);
                }
            }
            let _ = finished.send(from);
        }
    });
    Server {
        address,
        origin: format!("https://{address}"),
        accepted,
        got,
        done,
    }
}

#[tokio::test]
async fn an_answer_of_any_status_comes_through_the_door() {
    let door = door(Duration::ZERO).await;
    let print = print_of(1);
    let answer = Granted.send(ask(&door.origin, &print, b"hello")).await;
    assert_eq!(answer, Ok((StatusCode::OK, Bytes::from_static(b"hello"))));
    let answer = Granted.send(ask(&door.origin, &print, b"deny")).await;
    let denied = Bytes::from_static(b"denied");
    assert_eq!(answer, Ok((StatusCode::FORBIDDEN, denied)));
    door.open.stop().await;
}

#[tokio::test]
async fn a_door_with_another_key_than_the_one_named_is_not_asked_even_after_it_was() {
    let mut door = door(Duration::ZERO).await;
    let answer = Granted.send(ask(&door.origin, &print_of(1), b"x")).await;
    assert_eq!(answer, Ok((StatusCode::OK, Bytes::from_static(b"x"))));
    // No session is resumed, so the key is checked again.
    let answer = Granted.send(ask(&door.origin, &print_of(2), b"code")).await;
    assert_eq!(answer, Err(Unsent::WrongKey));
    door.refused().await;
    assert_eq!(door.calls.load(Ordering::SeqCst), 1);
    door.open.stop().await;
}

#[tokio::test]
async fn a_server_that_shows_the_key_and_signs_with_another_gets_nothing() {
    let mut server = server(presents(1, 2, true), Vec::new()).await;
    let answer = Granted
        .send(ask(&server.origin, &print_of(1), b"code"))
        .await;
    assert_eq!(answer, Err(Unsent::WrongKey));
    assert_eq!(server.counted().await, 1);
    assert_eq!(server.got(), "");
}

#[tokio::test]
async fn a_server_that_calls_the_key_a_certificate_of_x509_gets_nothing() {
    let mut server = server(presents(1, 1, false), Vec::new()).await;
    let answer = Granted
        .send(ask(&server.origin, &print_of(1), b"code"))
        .await;
    assert_eq!(answer, Err(Unsent::Unreachable));
    assert_eq!(server.counted().await, 1);
    assert_eq!(server.got(), "");
}

#[tokio::test]
async fn a_door_that_read_the_request_and_closed_without_an_answer_is_not_asked_again() {
    let mut server = server(presents(1, 1, true), Vec::new()).await;
    let answer = Granted
        .send(ask(&server.origin, &print_of(1), b"code"))
        .await;
    assert_eq!(answer, Err(Unsent::Unreachable));
    assert_eq!(server.counted().await, 1);
    let got = server.got();
    assert_eq!(got.matches("POST /machine ").count(), 1, "{got}");
    assert!(got.ends_with("\r\n\r\ncode"), "{got}");
}

#[tokio::test]
async fn every_request_has_a_connection_of_its_own() {
    let reply = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok".to_vec();
    let tls = &rustls::version::TLS13;
    let mut server = server_speaking(tls, presents(1, 1, true), reply, Then::Hold).await;
    for _ in 0..2 {
        let answer = Granted.send(ask(&server.origin, &print_of(1), b"x")).await;
        assert_eq!(answer, Ok((StatusCode::OK, Bytes::from_static(b"ok"))));
    }
    assert_eq!(server.counted().await, 2);
}

#[tokio::test]
async fn an_answer_cut_short_is_no_answer_not_a_part_of_one() {
    let tls = &rustls::version::TLS13;
    for (reply, then) in [
        (
            "HTTP/1.1 200 OK\r\ncontent-length: 10\r\nconnection: close\r\n\r\nhello",
            Then::Close,
        ),
        // No length: only close_notify would say that this is all.
        (
            "HTTP/1.1 200 OK\r\nconnection: close\r\n\r\nhello",
            Then::Cut,
        ),
    ] {
        let reply = reply.as_bytes().to_vec();
        let server = server_speaking(tls, presents(1, 1, true), reply, then).await;
        let answer = Granted.send(ask(&server.origin, &print_of(1), b"x")).await;
        assert_eq!(answer, Err(Unsent::Unreachable));
    }
}

#[tokio::test]
async fn a_body_that_stops_coming_is_a_timeout() {
    let reply = b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\nhel".to_vec();
    let tls = &rustls::version::TLS13;
    let mut server = server_speaking(tls, presents(1, 1, true), reply, Then::Hold).await;
    let mut stalled = ask(&server.origin, &print_of(1), b"x");
    stalled.within = Duration::from_millis(700);
    assert_eq!(Granted.send(stalled).await, Err(Unsent::Timeout));
    assert_eq!(server.counted().await, 1);
}

#[tokio::test]
async fn a_server_of_tls_1_2_alone_gets_nothing() {
    let older = &rustls::version::TLS12;
    let shown = presents(1, 1, false);
    let mut server = server_speaking(older, shown, Vec::new(), Then::Close).await;
    let answer = Granted
        .send(ask(&server.origin, &print_of(1), b"code"))
        .await;
    assert_eq!(answer, Err(Unsent::Unreachable));
    assert_eq!(server.counted().await, 1);
    assert_eq!(server.got(), "");
}

#[tokio::test]
async fn a_body_of_the_limit_goes_and_a_longer_one_makes_no_connection() {
    let door = door(Duration::ZERO).await;
    let most = vec![b'b'; MAX_BODY];
    let answer = Granted.send(ask(&door.origin, &print_of(1), &most)).await;
    assert_eq!(
        answer.map(|(status, body)| (status, body.len())),
        Ok((StatusCode::OK, MAX_BODY))
    );
    door.open.stop().await;
    let mut server = server(presents(1, 1, true), Vec::new()).await;
    let over = vec![b'b'; MAX_BODY + 1];
    let answer = Granted.send(ask(&server.origin, &print_of(1), &over)).await;
    assert!(matches!(answer, Err(Unsent::Invalid(_))), "{answer:?}");
    assert_eq!(server.counted().await, 0);
}

#[tokio::test]
async fn an_answer_over_the_limit_is_too_large_with_or_without_its_length() {
    let door = door(Duration::ZERO).await;
    let answer = Granted.send(ask(&door.origin, &print_of(1), b"long")).await;
    assert_eq!(answer, Err(Unsent::TooLarge));
    door.open.stop().await;
    for (length, fits) in [(MAX_ANSWER, true), (MAX_ANSWER + 1, false)] {
        let mut reply = b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n".to_vec();
        reply.resize(reply.len() + length, b'a');
        let server = server(presents(1, 1, true), reply).await;
        let answer = Granted.send(ask(&server.origin, &print_of(1), b"x")).await;
        match answer {
            Ok((_, body)) => assert!(fits && body.len() == length, "{length}"),
            Err(why) => assert!(!fits && why == Unsent::TooLarge, "{length}: {why:?}"),
        }
    }
}

#[tokio::test]
async fn a_redirect_is_an_answer_and_is_not_followed() {
    let mut other = server(presents(1, 1, true), Vec::new()).await;
    let reply = format!(
        "HTTP/1.1 302 Found\r\nlocation: {}/machine\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        other.origin
    );
    let mut first = server(presents(1, 1, true), reply.into_bytes()).await;
    let answer = Granted.send(ask(&first.origin, &print_of(1), b"x")).await;
    assert_eq!(answer, Ok((StatusCode::FOUND, Bytes::new())));
    assert_eq!(other.counted().await, 0);
    assert_eq!(first.counted().await, 1);
    let head = first.got().to_lowercase();
    assert!(head.starts_with("post /machine http/1.1\r\n"), "{head}");
    assert!(head.contains("\r\nx-hornhoof: machine/1\r\n"), "{head}");
    assert!(
        head.contains("\r\ncontent-type: application/json\r\n"),
        "{head}"
    );
}

#[tokio::test]
async fn a_silent_handler_is_a_timeout_and_a_closed_port_is_unreachable() {
    let door = door(Duration::from_secs(30)).await;
    let mut slow = ask(&door.origin, &print_of(1), b"x");
    slow.within = Duration::from_millis(700);
    assert_eq!(Granted.send(slow).await, Err(Unsent::Timeout));
    door.open.stop().await;
    let free = std::net::TcpListener::bind((LOOPBACK, 0))
        .unwrap()
        .local_addr()
        .unwrap();
    // The address of this computer in IPv6 is an origin like the other.
    for origin in [
        format!("https://{free}"),
        format!("https://[::1]:{}", free.port()),
    ] {
        let answer = Granted.send(ask(&origin, &print_of(1), b"x")).await;
        assert_eq!(answer, Err(Unsent::Unreachable), "{origin}");
    }
}

#[tokio::test]
async fn a_server_that_takes_the_connection_and_says_nothing_is_unreachable_until_the_term_ends() {
    let listener = TcpListener::bind((LOOPBACK, 0)).await.unwrap();
    let origin = format!("https://{}", listener.local_addr().unwrap());
    let holding = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok(taken) = listener.accept().await {
            held.push(taken);
        }
    });
    let asked =
        send_connecting_within(ask(&origin, &print_of(1), b"x"), Duration::from_millis(300));
    let started = tokio::time::Instant::now();
    assert_eq!(asked.await, Err(Unsent::Unreachable));
    assert!(started.elapsed() >= Duration::from_millis(300), "it waited");
    // The whole term ends before the term of the connection does.
    let mut short = ask(&origin, &print_of(1), b"x");
    short.within = Duration::from_millis(300);
    assert_eq!(Granted.send(short).await, Err(Unsent::Timeout));
    holding.abort();
}

#[tokio::test]
async fn what_is_not_an_address_of_a_door_is_invalid_and_nothing_is_connected() {
    let mut server = server(presents(1, 1, true), Vec::new()).await;
    let port = server.address.port();
    let print = print_of(1);
    for origin in [
        format!("https://localhost:{port}"),
        format!("http://127.0.0.1:{port}"),
        format!("https://127.0.0.1:{port}/"),
        format!("https://127.0.0.1:{port}/machine"),
        format!("https://127.0.0.1:{port}?x=1"),
        format!("https://a@127.0.0.1:{port}"),
        format!("https://127.0.0.1:0{port}"),
        format!(" https://127.0.0.1:{port}"),
        format!("https://0x7f.1:{port}"),
        format!("https://[0:0:0:0:0:0:0:1]:{port}"),
        format!("https://[fd00::1%1]:{port}"),
        format!("https://[::ffff:8.8.8.8]:{port}"),
        "https://127.0.0.1".to_owned(),
        "https://127.0.0.1:0".to_owned(),
        "https://127.0.0.1:1023".to_owned(),
        "https://8.8.8.8:2000".to_owned(),
        "https://169.254.169.254:2000".to_owned(),
        "https://0.0.0.0:2000".to_owned(),
    ] {
        let answer = Granted.send(ask(&origin, &print, b"x")).await;
        assert!(
            matches!(answer, Err(Unsent::Invalid(_))),
            "{origin}: {answer:?}"
        );
    }
    for print in [&print[1..], &print.to_uppercase(), &"g".repeat(64), ""] {
        let answer = Granted.send(ask(&server.origin, print, b"x")).await;
        assert!(
            matches!(answer, Err(Unsent::Invalid(_))),
            "{print}: {answer:?}"
        );
    }
    for within in [Duration::ZERO, MAX_WITHIN + Duration::from_millis(1)] {
        let mut asked = ask(&server.origin, &print, b"x");
        asked.within = within;
        let answer = Granted.send(asked).await;
        assert!(
            matches!(answer, Err(Unsent::Invalid(_))),
            "{within:?}: {answer:?}"
        );
    }
    assert_eq!(server.counted().await, 0);
}
