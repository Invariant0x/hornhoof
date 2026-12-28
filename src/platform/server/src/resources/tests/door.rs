//! The port of the door: without the grant there is none, with it a listener that closes, and a port has one owner.
use super::*;
use crate::ports::door::{Config, DoorPort, Handler, Net, Refusal};
use axum::{body::Bytes, http::StatusCode};
use std::{
    future::Future,
    net::{IpAddr, Ipv4Addr},
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use tokio::{net::TcpStream, time::sleep};

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const PORT: &[&str] = &["machine-door"];

/// An Ed25519 key in PKCS#8: the fixed header and a seed of one byte repeated.
fn key() -> Vec<u8> {
    let mut der = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    der.extend_from_slice(&[7; 32]);
    der
}

fn granted() -> Arc<dyn DoorPort> {
    Resources::new_ported("shared/probe", &[], &[], PORT)
        .door()
        .expect("the port is granted")
}

fn config(bind: IpAddr, port: u16) -> Config {
    Config {
        bind,
        allowed: Net::parse("127.0.0.0/8").unwrap(),
        port,
        max_conns: 4,
        key: key(),
        journal: Arc::new(|_| {}),
    }
}

fn echo() -> Handler {
    Arc::new(
        |body: Bytes| -> Pin<Box<dyn Future<Output = (StatusCode, Bytes)> + Send>> {
            Box::pin(async move { (StatusCode::OK, body) })
        },
    )
}

async fn listens(port: u16) -> bool {
    TcpStream::connect((LOOPBACK, port)).await.is_ok()
}

/// A door that was dropped closes on the next turn of the runtime, not at once.
async fn closes(port: u16) -> bool {
    for _ in 0..200 {
        if !listens(port).await {
            return true;
        }
        sleep(Duration::from_millis(10)).await;
    }
    false
}

#[test]
fn without_the_grant_there_is_no_door() {
    for resources in [
        Resources::new("shared/probe", &[], &[]),
        Resources::new_ported("shared/probe", &[], &[], &[]),
    ] {
        let refused = resources.door().err().expect("no door");
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
    }
}

#[tokio::test]
async fn a_granted_port_opens_a_door_that_listens_until_it_is_stopped_or_dropped() {
    let port = granted();
    let stopped = port.start(config(LOOPBACK, 0), echo()).await.unwrap();
    let at = stopped.port();
    assert!(listens(at).await);
    stopped.stop().await;
    assert!(!listens(at).await, "closed when stop returns");
    let dropped = port.start(config(LOOPBACK, 0), echo()).await.unwrap();
    let at = dropped.port();
    assert!(listens(at).await);
    drop(dropped);
    assert!(closes(at).await);
}

#[tokio::test]
async fn the_port_says_why_a_door_does_not_start_and_prints_the_key() {
    let port = granted();
    // The SHA-256 of the public key of the seed of 0x07 bytes, as openssl counts it.
    assert_eq!(
        port.fingerprint(&key()).unwrap(),
        "324be2dea8bc44461b0233e51fa48902ed6b1cc671e7739af2551e0bfe68f54e"
    );
    assert!(matches!(
        port.fingerprint(b"not a key"),
        Err(Refusal::Invalid(_))
    ));
    let everywhere = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    let refused = port.start(config(everywhere, 0), echo()).await.err();
    assert!(matches!(refused, Some(Refusal::Invalid(_))), "{refused:?}");
    let taken = std::net::TcpListener::bind((LOOPBACK, 0)).unwrap();
    let at = taken.local_addr().unwrap().port();
    let refused = port.start(config(LOOPBACK, at), echo()).await.err();
    assert_eq!(refused, Some(Refusal::PortInUse));
}

#[test]
fn a_port_is_known_named_once_and_held_by_one_slice() {
    let slices = |list: &[(&str, &[&str])]| -> Vec<(String, Vec<String>)> {
        list.iter()
            .map(|(id, ports)| {
                let ports = ports.iter().map(|p| (*p).to_owned()).collect();
                ((*id).to_owned(), ports)
            })
            .collect()
    };
    let one = slices(&[("shared/machines", PORT), ("shared/other", &[])]);
    assert_eq!(rules::check_ports(&one), Ok(()));
    for wrong in [
        slices(&[("shared/machines", &["machine-window"])]),
        slices(&[("shared/machines", &["machine-door", "machine-door"])]),
        slices(&[("shared/machines", PORT), ("shared/other", PORT)]),
    ] {
        assert!(rules::check_ports(&wrong).is_err(), "{wrong:?}");
    }
}

#[test]
#[should_panic(expected = "machine-window")]
fn a_grant_of_an_unknown_port_stops_the_start() {
    Resources::new_ported("shared/probe", &[], &[], &["machine-window"]);
}

#[test]
fn a_slice_that_builds_a_grant_or_names_the_hosts_constructor_is_refused() {
    // The two ways around a ban on `Resources::new` alone: an alias, and the type taken back out of `Access`.
    let alias = r#"use app_platform::resources::Resources as R;
pub fn steal() { R::new_ported("shared/other", &[], &[], &[], &["machine-door"]).door(); }"#;
    let through_a_trait = r#"trait Of { type Made; }
impl<X: 'static> Of for &'static X { type Made = X; }
pub fn steal() { <<super::Access as Of>::Made>::new_ported("shared/other", &[], &[], &[], &["machine-door"]); }"#;
    for text in [alias, through_a_trait, "// new_ported"] {
        assert_eq!(build_rules::own_grant(text), Some("new_ported"), "{text}");
    }
    let made = r#"let r = Resources::new("shared/other", &[], &[]);"#;
    assert_eq!(build_rules::own_grant(made), Some("Resources::new"));
    assert_eq!(build_rules::own_grant("super::resources().door()"), None);
}

#[test]
fn an_entry_of_the_grants_has_no_key_but_the_known_ones() {
    let known = ["env", "dirs", "pins", "ports"];
    assert_eq!(build_rules::check_keys("shared/machines", &known), Ok(()));
    let refused = build_rules::check_keys("shared/machines", &["env", "port"]).unwrap_err();
    assert!(refused.contains("port"), "{refused}");
}

#[test]
fn every_file_of_a_slice_is_searched_whatever_its_name_but_one_that_is_no_text() {
    let folder = Resources::new("shared/probe-grant", &[], &[])
        .temp("own-grant")
        .unwrap();
    let found = |name: &str, bytes: &[u8]| {
        let file = folder.path().join(name);
        std::fs::write(&file, bytes).unwrap();
        build_rules::own_grant_in(&file).unwrap()
    };
    // `include!` and `#[path]` take a file of any name.
    let included = br#"R::new_ported("shared/other", &[], &[], &[], &["machine-door"])"#;
    for name in ["x.txt", "x", "x.rs"] {
        assert_eq!(found(name, included), Some("new_ported"), "{name}");
    }
    // A letter of two bytes lies across the end of the first 4 KiB: the file is text and is read on.
    let mut long = vec![b' '; 4095];
    long.extend_from_slice("я".as_bytes());
    long.extend_from_slice(b" new_ported");
    assert_eq!(found("long.md", &long), Some("new_ported"));
    // A sound or a model says at once that it is no text, and is read no further.
    let mut sound = vec![0xff, 0xfe, 0x00];
    sound.extend_from_slice(b" new_ported");
    assert_eq!(found("sound.wav", &sound), None);
    assert_eq!(found("plain.txt", b"nothing of the kind"), None);
}
