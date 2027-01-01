//! The door of the machines against a real client: TLS 1.3 with a pinned raw key, as a machine does it.
use super::*;
use crate::ports::door::Net;
use rand_core::{OsRng, RngCore};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, verify_tls13_signature_with_raw_key},
    pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime},
};
use sha2::{Digest, Sha256};
use std::{
    net::{IpAddr, Ipv4Addr},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_rustls::{TlsConnector, client::TlsStream};

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const SECRET: &str = "a-code-nobody-may-log-7f3c1e";

/// A new Ed25519 key as PKCS#8 (version 1: the seed and the fixed header).
fn new_key() -> Vec<u8> {
    let mut seed = [0u8; 32];
    OsRng.fill_bytes(&mut seed);
    let mut der = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    der.extend_from_slice(&seed);
    der
}
fn net(text: &str) -> Net {
    Net::parse(text).unwrap_or_else(|| panic!("{text} is a network"))
}
fn this_computer() -> Net {
    net("127.0.0.0/8")
}

/// What the handler of a door was asked.
#[derive(Default)]
struct Seen {
    calls: AtomicUsize,
    bodies: Mutex<Vec<Bytes>>,
}
impl Seen {
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}
/// Answers 403 to the body `deny` and 200 with the very body to anything else.
fn handler(seen: &Arc<Seen>) -> Handler {
    let seen = seen.clone();
    Arc::new(
        move |body: Bytes| -> Pin<Box<dyn Future<Output = (StatusCode, Bytes)> + Send>> {
            let seen = seen.clone();
            Box::pin(async move {
                seen.calls.fetch_add(1, Ordering::SeqCst);
                seen.bodies.lock().unwrap().push(body.clone());
                if &body[..] == b"deny" {
                    (
                        StatusCode::FORBIDDEN,
                        Bytes::from_static(br#"{"error":"denied"}"#),
                    )
                } else {
                    (StatusCode::OK, body)
                }
            })
        },
    )
}

struct Door {
    handle: Box<dyn OpenDoor>,
    key: Vec<u8>,
    print: String,
    seen: Arc<Seen>,
    journal: Arc<Mutex<Vec<String>>>,
}
fn config(
    key: &[u8],
    bind: IpAddr,
    allowed: Net,
    max_conns: usize,
) -> (Config, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = lines.clone();
    let config = Config {
        bind,
        allowed,
        port: 0,
        max_conns,
        key: key.to_vec(),
        journal: Arc::new(move |line| sink.lock().unwrap().push(line)),
    };
    (config, lines)
}
async fn open(allowed: Net, max_conns: usize) -> Door {
    let key = new_key();
    let seen = Arc::new(Seen::default());
    let (config, journal) = config(&key, LOOPBACK, allowed, max_conns);
    let handle = Granted
        .start(config, handler(&seen))
        .await
        .expect("the door starts");
    Door {
        handle,
        print: fingerprint(&key).unwrap(),
        key,
        seen,
        journal,
    }
}

// rustls 0.23.49 has no non-deprecated ring provider (builder() and builder_with_protocol_versions are deprecated too); reqwest does
// the same (client.rs:770); goes when the project moves to aws-lc-rs.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}
/// The way a machine checks the door: the raw key it is given must hash to the print it was told, and the handshake must be signed by it.
#[derive(Debug)]
struct Pinned {
    print: String,
    provider: Arc<CryptoProvider>,
}
impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        if format!("{:x}", Sha256::digest(end_entity.as_ref())) == self.print {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(TlsError::General("not the key that was pinned".into()))
        }
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(TlsError::General("a raw key is for TLS 1.3 only".into()))
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature_with_raw_key(
            message,
            &SubjectPublicKeyInfoDer::from(cert.as_ref()),
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}
fn pinned(print: &str) -> Arc<ClientConfig> {
    let provider = provider();
    Arc::new(
        ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned {
                print: print.to_owned(),
                provider,
            }))
            .with_no_client_auth(),
    )
}
/// A client that speaks TLS 1.2 only, whatever it pins.
fn only_tls_12(print: &str) -> Arc<ClientConfig> {
    let provider = provider();
    Arc::new(
        ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS12])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned {
                print: print.to_owned(),
                provider,
            }))
            .with_no_client_auth(),
    )
}
/// A client that waits for an X.509 certificate, as a browser does.
fn wants_x509() -> Arc<ClientConfig> {
    Arc::new(
        ClientConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_root_certificates(RootCertStore::empty())
            .with_no_client_auth(),
    )
}

async fn connect(port: u16, config: Arc<ClientConfig>) -> std::io::Result<TlsStream<TcpStream>> {
    let tcp = TcpStream::connect((LOOPBACK, port)).await?;
    TlsConnector::from(config)
        .connect(ServerName::from(LOOPBACK), tcp)
        .await
}
/// One request on a connection of its own; the status and the body of the answer, or None when the door closed it without one.
async fn ask(
    port: u16,
    print: &str,
    method: &str,
    path: &str,
    machine_header: Option<&str>,
    body: &[u8],
) -> Option<(u16, Vec<u8>)> {
    let mut stream = connect(port, pinned(print))
        .await
        .expect("the pinned key is the door's");
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(value) = machine_header {
        head.push_str(&format!("x-hornhoof: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.flush().await;
    let mut raw = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut raw)).await;
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let status = std::str::from_utf8(&raw[..end])
        .ok()?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some((status, raw[end + 4..].to_vec()))
}
async fn machine(door: &Door, body: &[u8]) -> (u16, Vec<u8>) {
    ask(
        door.handle.port(),
        &door.print,
        "POST",
        "/machine",
        Some("machine/1"),
        body,
    )
    .await
    .expect("an answer")
}
/// True when the door closes a plain connection at once, having said nothing and been told nothing: no TLS was begun.
async fn closed_at_once(port: u16) -> bool {
    let Ok(mut tcp) = TcpStream::connect((LOOPBACK, port)).await else {
        return true;
    };
    let mut one = [0u8; 1];
    matches!(
        tokio::time::timeout(Duration::from_secs(2), tcp.read(&mut one)).await,
        Ok(Ok(0)) | Ok(Err(_))
    )
}

#[test]
fn the_silence_a_door_closes_on_is_longer_than_any_wait_of_a_machine() {
    assert!(IDLE > MAX_WITHIN, "{IDLE:?} against {MAX_WITHIN:?}");
}

#[tokio::test]
async fn a_handler_silent_for_longer_than_the_term_of_the_door_loses_its_connection() {
    let key = new_key();
    let print = fingerprint(&key).unwrap();
    for (wait, heard) in [(50, true), (3_000, false)] {
        let (config, _) = config(&key, LOOPBACK, this_computer(), 4);
        let handler: Handler = Arc::new(
            move |body: Bytes| -> Pin<Box<dyn Future<Output = (StatusCode, Bytes)> + Send>> {
                Box::pin(async move {
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    (StatusCode::OK, body)
                })
            },
        );
        let door = listen(config, handler, Duration::from_secs(1))
            .await
            .expect("the door starts");
        let at = door.port();
        let answer = ask(at, &print, "POST", "/machine", Some("machine/1"), b"x").await;
        assert_eq!(answer.is_some(), heard, "after {wait} ms");
        Box::new(door).stop().await;
    }
}

#[tokio::test]
async fn nothing_listens_unless_the_door_is_started_and_it_listens_where_it_was_told() {
    let free = std::net::TcpListener::bind((LOOPBACK, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    assert!(
        TcpStream::connect((LOOPBACK, free)).await.is_err(),
        "no door, no listener"
    );
    let door = open(this_computer(), 4).await;
    assert_ne!(door.handle.port(), 0, "the port that was chosen is told");
    assert!(
        TcpStream::connect((LOOPBACK, door.handle.port()))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_door_is_never_started_on_every_interface_or_with_a_key_that_is_not_one() {
    for any in [
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED),
    ] {
        let seen = Arc::new(Seen::default());
        let (config, _) = config(&new_key(), any, this_computer(), 4);
        assert!(
            Granted.start(config, handler(&seen)).await.is_err(),
            "{any}"
        );
    }
    for key in [Vec::new(), vec![1, 2, 3], new_key()[..30].to_vec()] {
        let seen = Arc::new(Seen::default());
        let (config, _) = config(&key, LOOPBACK, this_computer(), 4);
        assert!(Granted.start(config, handler(&seen)).await.is_err());
        assert!(fingerprint(&key).is_err());
    }
}

#[test]
fn the_print_is_the_sha256_of_the_key_in_lower_case_hex_and_is_that_key_s_alone() {
    let (one, other) = (new_key(), new_key());
    let print = fingerprint(&one).unwrap();
    assert_eq!(print.len(), 64);
    assert!(
        print
            .bytes()
            .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
    );
    assert_eq!(print, fingerprint(&one).unwrap());
    assert_ne!(print, fingerprint(&other).unwrap());
}

#[tokio::test]
async fn a_peer_outside_the_allowed_network_is_closed_before_any_tls_and_the_handler_is_not_asked()
{
    let door = open(net("10.0.0.0/8"), 4).await;
    let port = door.handle.port();
    assert!(closed_at_once(port).await, "no handshake, no answer");
    assert!(connect(port, pinned(&door.print)).await.is_err());
    assert!(connect(port, wants_x509()).await.is_err());
    assert_eq!(door.seen.calls(), 0);
}

#[tokio::test]
async fn a_machine_takes_the_key_it_was_told_and_no_other_and_the_handler_answers_through_the_door()
{
    let door = open(this_computer(), 4).await;
    let port = door.handle.port();
    // Another door's print: the client refuses it, and nothing of the request reaches the handler.
    let stranger = fingerprint(&new_key()).unwrap();
    assert!(connect(port, pinned(&stranger)).await.is_err());
    assert_eq!(door.seen.calls(), 0);
    // The right print: what the handler says is what comes back, the status as well.
    let (status, body) = machine(&door, br#"{"hello":"door"}"#).await;
    assert_eq!(
        (status, body.as_slice()),
        (200, br#"{"hello":"door"}"#.as_slice())
    );
    let (status, body) = machine(&door, b"deny").await;
    assert_eq!(
        (status, body.as_slice()),
        (403, br#"{"error":"denied"}"#.as_slice())
    );
    assert_eq!(door.seen.calls(), 2);
    assert_eq!(
        &door.seen.bodies.lock().unwrap()[0][..],
        br#"{"hello":"door"}"#
    );
}

#[tokio::test]
async fn only_tls_1_3_with_a_raw_key_is_spoken_and_the_door_stands_after_a_client_that_asks_for_less()
 {
    let door = open(this_computer(), 4).await;
    let port = door.handle.port();
    assert!(
        connect(port, only_tls_12(&door.print)).await.is_err(),
        "TLS 1.2"
    );
    assert!(connect(port, wants_x509()).await.is_err(), "X.509");
    assert_eq!(door.seen.calls(), 0);
    assert_eq!(machine(&door, b"{}").await.0, 200);
}

#[tokio::test]
async fn a_connection_over_the_limit_is_closed_at_once_and_its_place_comes_back_when_one_is_let_go()
{
    let door = open(this_computer(), 2).await;
    let port = door.handle.port();
    let first = connect(port, pinned(&door.print)).await.unwrap();
    let second = connect(port, pinned(&door.print)).await.unwrap();
    assert!(closed_at_once(port).await, "the third");
    drop(first);
    let mut taken = false;
    for _ in 0..100 {
        if connect(port, pinned(&door.print)).await.is_ok() {
            taken = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(taken, "a place came back");
    drop(second);
}

#[tokio::test]
async fn everything_but_a_post_to_machine_with_the_header_is_not_found_and_never_asks_the_handler()
{
    let door = open(this_computer(), 8).await;
    let port = door.handle.port();
    let body = format!(r#"{{"code":"{SECRET}"}}"#);
    for (method, path, header) in [
        ("GET", "/", Some("machine/1")),
        ("GET", "/index.html", None),
        ("GET", "/api/shared/machines/fleet", Some("machine/1")),
        ("POST", "/api/shared/machines/inbound", Some("machine/1")),
        ("POST", "/api/session", Some("machine/1")),
        ("GET", "/ws", None),
        ("GET", "/machine", Some("machine/1")),
        ("PUT", "/machine", Some("machine/1")),
        ("POST", "/machine", None),
        ("POST", "/machine", Some("machine/2")),
        ("POST", "/machine/extra", Some("machine/1")),
        ("POST", "/", Some("machine/1")),
    ] {
        let told = ask(port, &door.print, method, path, header, body.as_bytes()).await;
        assert_eq!(
            told.map(|(status, _)| status),
            Some(404),
            "{method} {path} {header:?}"
        );
    }
    assert_eq!(door.seen.calls(), 0);
    assert_eq!(machine(&door, body.as_bytes()).await.0, 200);
    assert_eq!(door.seen.calls(), 1);
}

#[tokio::test]
async fn a_body_over_the_limit_is_refused_before_the_handler() {
    let door = open(this_computer(), 4).await;
    let big = vec![b'a'; MAX_BODY + 1];
    let told = ask(
        door.handle.port(),
        &door.print,
        "POST",
        "/machine",
        Some("machine/1"),
        &big,
    )
    .await;
    // Either the refusal is told or the door closed on the sender; the body is never taken.
    if let Some((status, _)) = told {
        assert_eq!(status, 413);
    }
    assert_eq!(door.seen.calls(), 0);
    let edge = vec![b'a'; MAX_BODY];
    assert_eq!(machine(&door, &edge).await.0, 200);
}

#[tokio::test]
async fn stopping_closes_the_port_and_the_connections() {
    let door = open(this_computer(), 4).await;
    let port = door.handle.port();
    let mut held = connect(port, pinned(&door.print)).await.unwrap();
    door.handle.stop().await;
    assert!(
        TcpStream::connect((LOOPBACK, port)).await.is_err(),
        "the port is closed"
    );
    let mut one = [0u8; 1];
    let ended = tokio::time::timeout(Duration::from_secs(2), held.read(&mut one)).await;
    assert!(
        matches!(ended, Ok(Ok(0)) | Ok(Err(_))),
        "the connection is dropped"
    );
}

#[tokio::test]
async fn a_port_that_is_in_use_is_told_so_and_is_not_changed_for_another() {
    let taken = std::net::TcpListener::bind((LOOPBACK, 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let seen = Arc::new(Seen::default());
    let (mut first, _) = config(&new_key(), LOOPBACK, this_computer(), 4);
    first.port = port;
    assert_eq!(
        Granted.start(first, handler(&seen)).await.err(),
        Some(Refusal::PortInUse)
    );
    // Another kind of failure is not told as that one.
    let (mut second, _) = config(
        &new_key(),
        IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
        this_computer(),
        4,
    );
    second.port = 0;
    let error = Granted.start(second, handler(&seen)).await.err();
    assert!(error.is_some_and(|error| error != Refusal::PortInUse));
}

#[tokio::test]
async fn a_handle_thrown_away_without_stop_closes_the_port_all_the_same() {
    let door = open(this_computer(), 4).await;
    let port = door.handle.port();
    drop(door);
    for _ in 0..60 {
        if TcpStream::connect((LOOPBACK, port)).await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the port is still open");
}

#[tokio::test]
async fn the_key_of_the_door_is_in_no_answer_and_no_line_of_the_journal_and_nor_is_what_was_asked()
{
    use base64::{
        Engine,
        engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    };
    let door = open(this_computer(), 4).await;
    let port = door.handle.port();
    let mut told = Vec::new();
    for (method, path, header, body) in [
        ("POST", "/machine", Some("machine/1"), SECRET.as_bytes()),
        ("POST", "/machine", Some("machine/1"), b"deny".as_slice()),
        ("GET", "/machine", Some("machine/1"), b"".as_slice()),
        ("GET", "/", None, b"".as_slice()),
    ] {
        if let Some((_, answer)) = ask(port, &door.print, method, path, header, body).await {
            told.push(answer);
        }
    }
    let stranger = fingerprint(&new_key()).unwrap();
    assert!(connect(port, pinned(&stranger)).await.is_err());
    let seed = &door.key[door.key.len() - 32..];
    let secrets = [
        door.key.clone(),
        seed.to_vec(),
        hex(&door.key).into_bytes(),
        hex(seed).into_bytes(),
        STANDARD.encode(&door.key).into_bytes(),
        STANDARD.encode(seed).into_bytes(),
        URL_SAFE_NO_PAD.encode(&door.key).into_bytes(),
        URL_SAFE_NO_PAD.encode(seed).into_bytes(),
    ];
    let lines = door.journal.lock().unwrap().clone();
    assert!(
        lines.iter().any(|line| line.contains("200")),
        "the answers are written: {lines:?}"
    );
    for secret in &secrets {
        for answer in &told {
            assert!(!contains(answer, secret), "the key is in an answer");
        }
        for line in &lines {
            assert!(
                !contains(line.as_bytes(), secret),
                "the key is in the journal: {line}"
            );
        }
    }
    // What the machine said (a code, a token) is the handler's business and is not the journal's.
    for line in &lines {
        assert!(!line.contains(SECRET), "{line}");
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// The door of the machines is another listener: the main one is as it was, and a Host that is not this computer is refused on it.
#[tokio::test]
async fn the_main_listener_still_refuses_a_host_that_is_not_this_computer_as_before() {
    use crate::sessions::{Gate, Sessions, guard};
    use axum::{
        Router,
        body::Body,
        extract::Request,
        middleware::from_fn_with_state,
        routing::{get, post},
    };
    use tower::ServiceExt;
    let app = Router::new()
        .route(
            "/api/shared/machines/fleet",
            get(|| async { StatusCode::OK }),
        )
        .route(
            "/api/shared/machines/inbound",
            post(|| async { StatusCode::OK }),
        )
        .layer(from_fn_with_state(
            Gate {
                sessions: Sessions::default(),
                external: false,
                publication: app_core::access::Publication::new(0, None),
            },
            guard,
        ));
    for host in [
        "192.168.1.20:3000",
        "192.168.1.20",
        "10.0.0.5:3000",
        "studio.lan:8080",
        "[fd00::5]:3000",
    ] {
        for (method, path) in [
            ("GET", "/api/shared/machines/fleet"),
            ("POST", "/api/shared/machines/inbound"),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("host", host)
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::FORBIDDEN,
                "{method} {path} {host}"
            );
        }
    }
}
