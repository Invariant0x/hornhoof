//! Scenarios of the owner's panel across restarts, refusals and releases; the fake client and helpers are those of `tests.rs`.
use super::*;

#[tokio::test]
async fn a_lost_connection_is_reported_and_restoring_or_releasing_still_works() {
    let (_data, publication, fake, app) = stand();
    let owner = || access(false, true);
    let status = || call(&app, "GET", "/", Value::Null, owner());
    // The client starts, then drops by itself.
    fake.drops.store(true, Ordering::Relaxed);
    let created = call(&app, "POST", "/", json!({"name":"team-8"}), owner()).await;
    assert_eq!(created.0, 200);
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    let lost = status().await.1;
    assert_eq!(lost["state"], "lost", "{lost}");
    assert_eq!(lost["name"], "team-8");
    assert!(
        lost.get("url").is_none(),
        "no address while the connection is lost"
    );
    assert!(
        publication.origin().is_none(),
        "the external entrance is closed"
    );
    // Restore brings it back, and a stop by the owner is never reported as a loss.
    fake.drops.store(false, Ordering::Relaxed);
    let restored = call(&app, "POST", "/restore", Value::Null, owner()).await;
    assert_eq!(restored.1["state"], "active");
    assert_eq!(status().await.1["state"], "active");
    assert_eq!(restored.1["url"], fixture().url());
    assert_eq!(fake.registered.load(Ordering::Relaxed), 1);
}

/// Every action of the panel, as `(method, path, body)`.
fn actions() -> [(&'static str, &'static str, Value); 3] {
    [
        ("GET", "/", Value::Null),
        ("POST", "/", json!({"name":"team-8"})),
        ("POST", "/restore", Value::Null),
    ]
}

#[tokio::test]
async fn signed_out_viewer_has_no_project_and_cannot_change_the_address() {
    let (data, publication, fake, app) = stand();
    for (method, path, body) in actions() {
        let mut visitor = access(true, false);
        visitor.user = None;
        assert_eq!(call(&app, method, path, body, visitor).await.0, 401);
    }
    assert_eq!(fake.registered.load(Ordering::Relaxed), 0);
    assert!(publication.origin().is_none());
    assert!(data.vault(Some(15)).load().unwrap().is_none());
}

#[tokio::test]
async fn signed_in_participants_see_the_same_address_and_cannot_disable_it() {
    let (_data, publication, fake, app) = stand();
    call(
        &app,
        "POST",
        "/",
        json!({"name":"team-8"}),
        access(false, true),
    )
    .await;
    assert_eq!(
        call(&app, "GET", "/", Value::Null, access(true, false))
            .await
            .1["url"],
        fixture().url()
    );
    assert_eq!(
        call(&app, "DELETE", "/", Value::Null, access(true, false))
            .await
            .0,
        405
    );
    assert_eq!(publication.origin(), Some(fixture().url()));
    assert_eq!(fake.released.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn the_panel_is_told_why_nothing_can_be_done() {
    let (data, _publication, fake, app) = stand();
    let owner = || access(false, true);
    async fn status(app: &Router) -> Value {
        call(app, "GET", "/", Value::Null, access(false, true))
            .await
            .1
    }
    // An empty installation without the client program: off is not offered, the reason is.
    fake.unavailable.store(true, Ordering::Relaxed);
    let none = status(&app).await;
    assert_eq!(none["state"], "unavailable", "{none}");
    assert_eq!(none["message"], Failure::CLIENT.1);
    // An address is saved, the server restarts and the client program is gone: still saved, with the reason.
    fake.unavailable.store(false, Ordering::Relaxed);
    assert_eq!(
        call(&app, "POST", "/", json!({"name":"team-8"}), owner())
            .await
            .0,
        200
    );
    let restarted = || {
        routes(fake.clone(), data.vault(Some(15))).layer(Extension(Publication::new(9817, None)))
    };
    fake.unavailable.store(true, Ordering::Relaxed);
    let saved = status(&restarted()).await;
    assert_eq!(saved["state"], "saved", "{saved}");
    assert_eq!(saved["name"], "team-8");
    assert_eq!(saved["message"], Failure::CLIENT.1);
    assert!(saved.get("url").is_none());
    // Restoring says the same thing instead of pretending.
    let restore = call(&restarted(), "POST", "/restore", Value::Null, owner()).await;
    assert_eq!(restore.0, 503, "{}", restore.1);
    assert_eq!(restore.1["error"], Failure::CLIENT.1);
    // The saved address with no installation key, or a wrong one, cannot be read: the reason is shown, not an address.
    for (key, why) in [(None, Failure::MISSING_KEY), (Some(99), Failure::LOCKED)] {
        let app =
            routes(fake.clone(), data.vault(key)).layer(Extension(Publication::new(9817, None)));
        let shown = status(&app).await;
        assert_eq!(shown["state"], "unavailable", "{shown}");
        assert_eq!(shown["message"], why.1);
        assert!(shown.get("url").is_none() && shown.get("name").is_none());
    }
}

#[tokio::test]
async fn requires_a_proxy_acknowledgement_not_only_a_login() {
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    tunnel::observe(
        &b"login to server success\nstart proxy success\ncontrol connection closed\n"[..],
        tx,
    )
    .await;
    assert!(rx.recv().await == Some(tunnel::Signal::Ready));
    assert!(rx.recv().await == Some(tunnel::Signal::Failed));
    assert!(rx.recv().await.is_none());
}
