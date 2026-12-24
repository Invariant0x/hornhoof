//! F94: the versions and the update button are the local owner's only.
use super::*;
use app_core::access::{Access, Delegated, Principal};
use std::sync::Arc;

#[tokio::test]
async fn only_the_local_owner_reads_versions_and_asks_for_an_update() {
    let person = |owner, external| {
        Extension(Access {
            user: Some(Principal {
                id: "u".into(),
                name: "U".into(),
                email: "u@example.test".into(),
                owner,
            }),
            external,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        })
    };
    let delegated = || Some(Extension(Delegated));
    assert!(local_owner(None, Some(person(true, false))).is_ok());
    for (from, access) in [
        (None, None),
        (None, Some(person(false, false))),
        (None, Some(person(true, true))),
        (delegated(), Some(person(true, false))),
    ] {
        let refused = local_owner(from, access).unwrap_err();
        assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    }
}

/// F94: while updating is off, neither the daily run nor the button asks the publisher for anything.
#[tokio::test]
async fn nothing_is_asked_of_the_registry_while_updating_is_off() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let temp = resources().temp_short("off").unwrap();
    let shelf = temp.sub_create("shelf", 0o700).unwrap();
    let updater = Updater {
        shelf: Arc::new(clients::Shelf::new(shelf)),
        registry: format!("http://{}", listener.local_addr().unwrap()),
        room: |_| true,
        trial: |_, _| Box::pin(async { Verdict::Fit }),
        image: |_| "/nonexistent/client".into(),
        node: "/nonexistent/node".into(),
    };

    assert!(wanted().is_empty());
    let response = answer(Shared::default(), updater, Client::Claude, "mira").await;
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let row: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        (&row["state"], &row["lane"]),
        (&json!("unsupported"), &json!("none"))
    );
    let asked = listener.accept().unwrap_err();
    assert_eq!(asked.kind(), std::io::ErrorKind::WouldBlock);
}
