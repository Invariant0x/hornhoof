use super::*;
use axum::{Router, routing::get};
use std::{future::IntoFuture, net::Ipv4Addr};

#[tokio::test]
async fn the_listener_shows_the_certificate_of_its_name_and_takes_nothing_without_tls() {
    let host = "listener.test.hornhoof.org";
    let made = rcgen::generate_simple_self_signed(vec![host.to_owned()]).unwrap();
    let (chain, key) = (made.cert.pem(), made.signing_key.serialize_pem());
    assert!(!serves(host));
    assert!(install(host, &chain, &key).is_some());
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
