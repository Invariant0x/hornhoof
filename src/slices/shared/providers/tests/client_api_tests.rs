//! F94: the versions and the update button are the local owner's only.
use super::super::client_update::UNFIT;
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

/// F94: an error stands only while there is something it failed for.
#[tokio::test]
async fn a_row_has_failed_only_when_something_is_left_to_fail() {
    let temp = resources().temp_short("row").unwrap();
    let shelf = temp.sub_create("shelf", 0o700).unwrap();
    let updater = Updater {
        shelf: Arc::new(clients::Shelf::new(shelf)),
        registry: String::new(),
        room: |_| true,
        trial: |_, _| Box::pin(async { Verdict::Fit }),
        image: |_| "/nonexistent/client".into(),
        node: "/nonexistent/node".into(),
    };
    updater.shelf.keep_image_version(Client::Claude, "1.0.0");
    for (error, available, unfit, state) in [
        (DOWNLOAD, None, None, "current"),
        (DOWNLOAD, Some("2.0.0"), None, "failed"),
        (UNFIT, Some("1.0.0"), Some("1.0.0"), "current"),
    ] {
        let record = clients::Record {
            error: Some(error.into()),
            available: available.map(str::to_owned),
            unfit: unfit.map(str::to_owned),
            ..Default::default()
        };
        updater.shelf.save(Client::Claude, &record).unwrap();
        assert_eq!(row(&updater, Client::Claude).await["state"], state);
    }
}

/// F94: Antigravity's publisher gives no checksums: the button asks it for nothing.
#[tokio::test]
async fn antigravity_is_never_asked_for_a_newer_version() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let temp = resources().temp_short("never").unwrap();
    let shelf = temp.sub_create("shelf", 0o700).unwrap();
    let updater = Updater {
        shelf: Arc::new(clients::Shelf::new(shelf)),
        registry: format!("http://{}", listener.local_addr().unwrap()),
        room: |_| true,
        trial: |_, _| Box::pin(async { Verdict::Fit }),
        image: |_| "/bin/true".into(),
        node: "/nonexistent/node".into(),
    };

    let response = answer(Shared::default(), updater.clone(), Client::Antigravity).await;
    assert_eq!(response.status(), StatusCode::OK);
    // Nothing runs behind the answer either.
    assert!(!updater.shelf.busy(Client::Antigravity));
    let asked = listener.accept().unwrap_err();
    assert_eq!(asked.kind(), std::io::ErrorKind::WouldBlock);
}
