//! The one test that talks to a real ADB server: it finds, binds and releases the single USB phone
//! attached to a native Linux host over loopback. It is `ignore`d, so an ordinary run lists it as
//! skipped and only an explicit filter runs it. Nothing that identifies the phone is ever printed:
//! values are compared inside `assert!` with a message of our own, never formatted.
use super::server::Platform;
use super::tests::{access, json_body, request};
use super::*;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

// What this slice never asks of ADB: it borrows a server, it never starts, opens or reroutes one.
const FORBIDDEN: [&str; 5] = ["start-server", "connect", "tcpip", "forward", "reverse"];

// Only the verb of an ADB call, so the log shows what was asked and never about which device.
fn verb(args: &[&str]) -> &'static str {
    if args.contains(&"-a") {
        return "-a";
    }
    let mut rest = args.iter().skip(4);
    let mut word = rest.next();
    if word == Some(&"-t") {
        rest.next();
        word = rest.next();
    }
    match word.copied() {
        Some("devices") => "devices",
        Some("exec-out") => "image",
        Some(other) if FORBIDDEN.contains(&other) => FORBIDDEN
            .iter()
            .copied()
            .find(|v| *v == other)
            .unwrap_or("other"),
        Some("shell") => match rest.nth(1) {
            Some(command) if command.starts_with("getprop") => "shell-identity",
            Some(command) if command.starts_with("input") => "input",
            _ => "shell-other",
        },
        _ => "other",
    }
}

#[tokio::test]
#[ignore = "real ADB: one authorized USB phone on this machine, run only by explicit filter"]
async fn a_real_usb_phone_is_found_bound_and_released_over_loopback() {
    // Preconditions come first: a wrong machine stops here, before any call to a phone.
    let in_container = super::super::resources().in_container();
    assert!(!in_container, "needs a host that is not a container");
    assert!(
        Platform::current(in_container) == Some(Platform::LinuxNative),
        "needs a native Linux host with the loopback ADB server"
    );
    let verbs = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let heard = verbs.clone();
    let adb = adb::Adb {
        in_container,
        real: Some(Arc::new(move |args| heard.lock().unwrap().push(verb(args)))),
        ..adb::Adb::default()
    };
    let bridge = Bridge::new(adb);
    let app = routes(bridge.clone()).layer(Extension(access(true, false)));

    let listing = app
        .clone()
        .oneshot(request(Method::GET, "/", Value::Null))
        .await
        .unwrap();
    assert!(listing.status() == 200, "the list of phones was refused");
    let listing = json_body(listing).await;
    let devices = listing["devices"].as_array().expect("a list of devices");
    assert!(devices.len() == 1, "exactly one attached phone is needed");
    assert!(
        devices[0]["status"] == "device" && devices[0]["wireless"] == false,
        "the one phone must be authorized and on USB"
    );
    let id = devices[0]["id"].as_str().expect("a device id").to_owned();
    eprintln!("R8: one authorized phone found");

    let open = request(Method::POST, "/open", json!({"device": id, "draft": false}));
    let opened = app.clone().oneshot(open).await.unwrap();
    assert!(opened.status() == 200, "the phone was not bound");
    let opened = json_body(opened).await;
    let session = opened["session"].as_str().filter(|s| !s.is_empty());
    let session = session.expect("a session").to_owned();
    eprintln!("R8: phone bound");

    let stop = request(Method::POST, "/stop", json!({"session": session}));
    let stopped = app.clone().oneshot(stop).await.unwrap();
    assert!(
        stopped.status().is_success(),
        "the session was not released"
    );
    assert!(!bridge.debug_state_counts().0, "a lease is left after stop");
    assert!(
        !bridge.debug_faulted_contains(&id),
        "the phone is marked faulted after stop"
    );
    // The old token is refused before any call to the phone is made.
    let frame = request(Method::POST, "/frame", json!({"session": session}));
    let refused = app.oneshot(frame).await.unwrap();
    assert!(
        refused.status() == 410,
        "the released session still answers"
    );
    eprintln!("R8: phone released");

    let verbs = verbs.lock().unwrap().clone();
    assert!(
        verbs.contains(&"devices") && verbs.contains(&"shell-identity"),
        "the list and the identity read must both have run"
    );
    assert!(
        verbs
            .iter()
            .all(|v| matches!(*v, "devices" | "shell-identity")),
        "only the list and the read-only identity probe may be asked of ADB"
    );
}
