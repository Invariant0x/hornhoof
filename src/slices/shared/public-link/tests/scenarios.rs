//! Scenarios of the owner's panel across restarts, refusals and releases; the fake client and helpers are those of `tests.rs`.
use super::*;

#[tokio::test]
async fn a_lost_connection_closes_the_address_and_restoring_does_not_register_again() {
    let (_data, publication, fake, app) = stand();
    let owner = || access(false, true);
    // The client starts, then drops by itself.
    fake.drops.store(true, Ordering::Relaxed);
    let created = call(&app, "POST", "/", json!({"name":"team-8"}), owner()).await;
    assert_eq!(created.0, 200);
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(
        publication.origin().is_none() && publication.audience().is_none(),
        "the external entrance is closed"
    );
    fake.drops.store(false, Ordering::Relaxed);
    let restored = call(&app, "POST", "/restore", Value::Null, owner()).await;
    assert_eq!(restored.1["state"], "active");
    assert_eq!(restored.1["url"], fixture().url());
    assert_eq!(publication.origin(), Some(fixture().url()));
    assert_eq!(fake.started.load(Ordering::Relaxed), 2);
    assert_eq!(fake.registered.load(Ordering::Relaxed), 1);
}

/// Every action of the panel, as `(method, path, body)`.
fn actions() -> [(&'static str, &'static str, Value); 2] {
    [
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
        call(&app, "POST", "/restore", Value::Null, access(true, false))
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
async fn restoring_says_why_nothing_can_be_done() {
    let (data, _publication, fake, app) = stand();
    let owner = || access(false, true);
    async fn refusal(app: &Router) -> (u16, Value) {
        call(app, "POST", "/restore", Value::Null, access(false, true)).await
    }
    // An empty installation without the client program.
    fake.unavailable.store(true, Ordering::Relaxed);
    let none = refusal(&app).await;
    assert_eq!((none.0, &none.1["error"]), (503, &json!(Failure::CLIENT.1)));
    // An address is saved, the server restarts and the client program is gone.
    fake.unavailable.store(false, Ordering::Relaxed);
    assert_eq!(
        call(&app, "POST", "/", json!({"name":"team-8"}), owner())
            .await
            .0,
        200
    );
    let restarted =
        |key| routes(fake.clone(), data.vault(key)).layer(Extension(Publication::new(9817, None)));
    fake.unavailable.store(true, Ordering::Relaxed);
    let saved = refusal(&restarted(Some(15))).await;
    assert_eq!(
        (saved.0, &saved.1["error"]),
        (503, &json!(Failure::CLIENT.1))
    );
    // The saved address with no installation key, or a wrong one, cannot be read.
    for (key, why) in [(None, Failure::MISSING_KEY), (Some(99), Failure::LOCKED)] {
        let locked = refusal(&restarted(key)).await;
        assert_eq!((locked.0, &locked.1["error"]), (503, &json!(why.1)));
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
