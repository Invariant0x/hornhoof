//! The machine's side of the door: one `POST /machine` to a door whose key is known, over TLS 1.3 with that raw public
//! key (RFC 7250) and no other way. A request is made once, on a connection of its own, and is never repeated: a door
//! refuses the same packet a second time. Nothing of the body, the key or its print is written anywhere.
use super::crypto;
use crate::ports::door::{Ask, MAX_ANSWER, MAX_BODY, MAX_WITHIN, Net, Unsent};
use axum::{body::Bytes, http::StatusCode};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme,
    client::{
        Resumption,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{WebPkiSupportedAlgorithms, verify_tls13_signature_with_raw_key},
    pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime},
};
use sha2::{Digest, Sha256};
use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::timeout;

/// The term of the connection and the handshake together: past it nothing of the request has left.
const CONNECT: Duration = Duration::from_secs(6);
/// A door is not on a port that needs the rights of the system.
const LOWEST_PORT: u16 = 1024;

pub(super) async fn send(ask: Ask) -> Result<(StatusCode, Bytes), Unsent> {
    send_connecting_within(ask, CONNECT).await
}

/// [`send`] with the term of the connection and the handshake, which only the tests shorten.
async fn send_connecting_within(
    ask: Ask,
    connect: Duration,
) -> Result<(StatusCode, Bytes), Unsent> {
    let door = checked(&ask)?;
    let wrong = Arc::new(AtomicBool::new(false));
    let client = client(&ask.print, wrong.clone(), connect)?;
    let url = format!("https://{door}/machine");
    let outcome = timeout(ask.within, exchange(client, url, ask.body)).await;
    match outcome {
        // The check of the key says why the handshake failed: the text of an error is not read for it.
        _ if wrong.load(Ordering::SeqCst) => Err(Unsent::WrongKey),
        Ok(answer) => answer,
        Err(_) => Err(Unsent::Timeout),
    }
}

/// The address of the door, when the whole of the request will do; no connection is made before this has said so.
fn checked(ask: &Ask) -> Result<SocketAddr, Unsent> {
    // Read by the address alone and written back: no name, path, login or other spelling of an address passes.
    let door = ask
        .origin
        .strip_prefix("https://")
        .and_then(|rest| {
            let door: SocketAddr = rest.parse().ok()?;
            (door.to_string() == rest).then_some(door)
        })
        .ok_or(Unsent::Invalid("the origin is https://<IP>:<port>"))?;
    if matches!(door, SocketAddr::V6(v6) if v6.scope_id() != 0) || !private(door) {
        return Err(Unsent::Invalid("a door is on a private address"));
    }
    if door.port() < LOWEST_PORT {
        return Err(Unsent::Invalid("a door is on a port from 1024"));
    }
    let print = ask.print.as_bytes();
    if print.len() != 64 || !print.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(Unsent::Invalid("the print is 64 lower-case hex digits"));
    }
    if ask.body.len() > MAX_BODY {
        return Err(Unsent::Invalid("the body is too long"));
    }
    if ask.within.is_zero() || ask.within > MAX_WITHIN {
        return Err(Unsent::Invalid(
            "the term is above zero and at most MAX_WITHIN",
        ));
    }
    Ok(door)
}

/// The blocks of [`Net::inside_private`]: a door lets in no other network, so none is asked outside them.
fn private(door: SocketAddr) -> bool {
    let width = if door.is_ipv4() { 32 } else { 128 };
    Net::parse(&format!("{}/{width}", door.ip())).is_some_and(|one| one.inside_private())
}

/// A client for one request: no pool, proxy, redirect, retry or resumed session, and only the key that was named.
fn client(
    print: &str,
    wrong: Arc<AtomicBool>,
    connect: Duration,
) -> Result<reqwest::Client, Unsent> {
    let provider = crypto();
    let pinned = Pinned {
        print: print.to_owned(),
        wrong,
        algorithms: provider.signature_verification_algorithms,
    };
    let mut tls = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| Unsent::Unreachable)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(pinned))
        .with_no_client_auth();
    tls.resumption = Resumption::disabled();
    tls.enable_early_data = false;
    reqwest::Client::builder()
        .use_preconfigured_tls(tls)
        .https_only(true)
        .http1_only()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .pool_max_idle_per_host(0)
        .connect_timeout(connect)
        .build()
        .map_err(|_| Unsent::Unreachable)
}

async fn exchange(
    client: reqwest::Client,
    url: String,
    body: Bytes,
) -> Result<(StatusCode, Bytes), Unsent> {
    let mut answer = client
        .post(url)
        .header("x-hornhoof", "machine/1")
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await
        .map_err(|_| Unsent::Unreachable)?;
    let status = answer.status();
    // Counted as it is read: an answer need not declare its length.
    let mut read = Vec::new();
    while let Some(part) = answer.chunk().await.map_err(|_| Unsent::Unreachable)? {
        if part.len() > MAX_ANSWER - read.len() {
            return Err(Unsent::TooLarge);
        }
        read.extend_from_slice(&part);
    }
    Ok((status, Bytes::from(read)))
}

/// The key of a door: its print is the one named and the handshake is signed by it. The key is public, so a print
/// that fits proves nothing by itself.
#[derive(Debug)]
struct Pinned {
    print: String,
    /// Set when the door is not the one named.
    wrong: Arc<AtomicBool>,
    algorithms: WebPkiSupportedAlgorithms,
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
        if format!("{:x}", Sha256::digest(end_entity.as_ref())) != self.print {
            self.wrong.store(true, Ordering::SeqCst);
            return Err(TlsError::General("not the key that was named".into()));
        }
        Ok(ServerCertVerified::assertion())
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
        let key = SubjectPublicKeyInfoDer::from(cert.as_ref());
        verify_tls13_signature_with_raw_key(message, &key, dss, &self.algorithms)
            .inspect_err(|_| self.wrong.store(true, Ordering::SeqCst))
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests;
