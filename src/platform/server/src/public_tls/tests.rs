use super::*;
use axum::{Router, routing::get};
use rustls::{
    ClientConfig, DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{ServerName, UnixTime},
};
use std::{future::IntoFuture, net::Ipv4Addr};
use tokio_rustls::TlsConnector;

/// The authority's side of the proof: it reads the certificate itself and trusts no chain.
#[derive(Debug)]
struct AsTheAuthority;

impl ServerCertVerifier for AsTheAuthority {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        crypto()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[tokio::test]
async fn the_listener_answers_the_authority_that_comes_for_the_proof() {
    let host = "proof.test.hornhoof.org";
    let digest = [7; 32];
    show(&SHOWN.proofs, host, proof(host, &digest).unwrap());
    let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = tcp.local_addr().unwrap();
    let _listening = listen(tcp).unwrap();

    let mut config = ClientConfig::builder_with_provider(crypto())
        .with_safe_default_protocol_versions()
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AsTheAuthority))
        .with_no_client_auth();
    config.alpn_protocols = vec![PROOF.to_vec()];
    let name = ServerName::try_from(host).unwrap();
    let tcp = TcpStream::connect(address).await.unwrap();
    let stream = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .unwrap();

    let connection = stream.get_ref().1;
    assert_eq!(connection.alpn_protocol(), Some(PROOF));
    let shown = &connection.peer_certificates().unwrap()[0];
    assert!(shown.windows(digest.len()).any(|bytes| bytes == digest));
    assert!(
        !serves(host),
        "a proof is not the certificate of the address"
    );
}

#[tokio::test]
async fn the_listener_shows_the_certificate_of_its_name_and_takes_nothing_without_tls() {
    let host = "listener.test.hornhoof.org";
    let made = rcgen::generate_simple_self_signed(vec![host.to_owned()]).unwrap();
    let (chain, key) = (made.cert.pem(), made.signing_key.serialize_pem());
    assert!(!serves(host));
    assert!(install(host, &chain, &key).is_ok());
    assert!(serves(host));

    let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = tcp.local_addr().unwrap();
    let router = Router::new().route("/", get(|| async { "ship" }));
    tokio::spawn(axum::serve(listen(tcp).unwrap(), router).into_future());
    let client = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_pem(chain.as_bytes()).unwrap())
        .resolve(host, address)
        .resolve("other.test.hornhoof.org", address)
        .no_proxy()
        .build()
        .unwrap();
    let page = |scheme: &str, name: &str| {
        client
            .get(format!("{scheme}://{name}:{}/", address.port()))
            .send()
    };

    let answer = page("https", host).await.unwrap();
    assert_eq!(answer.text().await.unwrap(), "ship");
    assert!(page("https", "other.test.hornhoof.org").await.is_err());
    assert!(page("http", host).await.is_err());
}
