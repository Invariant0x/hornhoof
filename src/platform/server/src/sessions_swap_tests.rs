//! A request that replaces its own session (a person changes their own name or email) is answered with the cookie of the new
//! one; every other way of losing the session ends the request as before. The requests go through the guard itself; a sign-out and a sign-in
//! from elsewhere are called directly on the access of a request (`access.end`, `access.begin`).
use super::tests::{build_request, logout_cookie};
use super::*;
use axum::{Extension, Router, middleware::from_fn_with_state, routing::post};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::{Notify, mpsc};
use tower::ServiceExt;

/// The routes of the stand-in `session-probe` of the test catalog: one needs a sign-in, the other is also held during a pause.
const PROFILE: &str = "/api/session-probe/change";
const HELD: &str = "/api/session-probe/held";

fn captain(name: &str, email: &str) -> Principal {
    Principal {
        id: "captain".into(),
        name: name.into(),
        email: email.into(),
        owner: true,
    }
}

fn before() -> Principal {
    captain("Captain", "cap@example.test")
}

fn renamed() -> Principal {
    captain("Mira", "cap@example.test")
}

/// `name=value` of a `Set-Cookie`.
fn pair(set_cookie: &str) -> String {
    set_cookie.split(';').next().unwrap().to_owned()
}

/// Signs `who` in by a request that carries this cookie, if any, and gives the cookie of the new session.
fn sign_in(sessions: &Sessions, remote: bool, cookie: Option<&str>, who: Principal) -> String {
    let mut h = HeaderMap::new();
    let host = if remote {
        "app.example.test"
    } else {
        "127.0.0.1:3000"
    };
    h.insert(header::HOST, host.parse().unwrap());
    if let Some(cookie) = cookie {
        h.insert(header::COOKIE, cookie.parse().unwrap());
    }
    pair(&(sessions.context(&h, remote).begin)(who).unwrap())
}

/// The address the tests publish at, configured: its lease does not change.
fn published() -> app_core::access::Publication {
    app_core::access::Publication::new(0, Some("https://app.example.test".into()))
}

fn behind_guard(
    app: Router,
    sessions: &Sessions,
    remote: bool,
    publication: app_core::access::Publication,
) -> Router {
    app.layer(from_fn_with_state(
        Gate {
            sessions: sessions.clone(),
            external: remote,
            publication,
        },
        guard,
    ))
}

/// Set when the work of the handler is done or dropped.
struct Over(Arc<AtomicBool>);
impl Drop for Over {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct Profile {
    app: Router,
    /// The new cookie, sent by the handler once it has gone on past the replacement.
    swapped: mpsc::UnboundedReceiver<String>,
    /// The handler answers after this.
    answer: Arc<Notify>,
    over: Arc<AtomicBool>,
}

/// A route that changes who the caller is, as the guard sees it: the handler signs the caller in again as `to` on a blocking thread.
fn profile(sessions: &Sessions, remote: bool, path: &str, to: Principal) -> Profile {
    profile_at(sessions, published(), remote, path, to)
}

fn profile_at(
    sessions: &Sessions,
    publication: app_core::access::Publication,
    remote: bool,
    path: &str,
    to: Principal,
) -> Profile {
    let (sent, swapped) = mpsc::unbounded_channel();
    let answer = Arc::new(Notify::new());
    let over = Arc::new(AtomicBool::new(false));
    let (wait, mark) = (answer.clone(), over.clone());
    let sign_in_again = move |Extension(access): Extension<Access>| {
        let (to, sent, wait, mark) = (to.clone(), sent.clone(), wait.clone(), mark.clone());
        async move {
            let _over = Over(mark);
            let issued = tokio::task::spawn_blocking(move || (access.begin)(to))
                .await
                .unwrap()
                .unwrap();
            sent.send(pair(&issued)).unwrap();
            wait.notified().await;
            ([(header::SET_COOKIE, issued)], StatusCode::OK)
        }
    };
    let app = Router::new().route(path, post(sign_in_again).get(|| async { StatusCode::OK }));
    Profile {
        app: behind_guard(app, sessions, remote, publication),
        swapped,
        answer,
        over,
    }
}

/// The request that replaces its session, on its own task.
fn change(
    app: &Router,
    path: &str,
    remote: bool,
    cookie: &str,
) -> tokio::task::JoinHandle<Response> {
    let request = build_request(Method::POST, path, remote, Some(cookie));
    let app = app.clone();
    tokio::spawn(async move { app.oneshot(request).await.unwrap() })
}

/// A rename that has gone on past the replacement and waits to answer.
struct Underway {
    p: Profile,
    old: String,
    new: String,
    changing: tokio::task::JoinHandle<Response>,
}

async fn underway(sessions: &Sessions, path: &str) -> Underway {
    let old = sign_in(sessions, false, None, before());
    let mut p = profile(sessions, false, path, renamed());
    let changing = change(&p.app, path, false, &old);
    let new = within(
        "the request goes on after the replacement",
        p.swapped.recv(),
    )
    .await
    .unwrap();
    Underway {
        p,
        old,
        new,
        changing,
    }
}

/// What an ordinary request with this cookie gets.
async fn status(app: &Router, path: &str, remote: bool, cookie: &str) -> StatusCode {
    app.clone()
        .oneshot(build_request(Method::GET, path, remote, Some(cookie)))
        .await
        .unwrap()
        .status()
}

/// Generous for a loaded computer: a test that passes does not wait for it.
async fn within<T>(what: &str, job: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), job)
        .await
        .expect(what)
}

/// The cookie an answer sets.
fn set_cookie(res: &Response) -> Option<String> {
    res.headers()
        .get(header::SET_COOKIE)
        .map(|value| pair(value.to_str().unwrap()))
}

async fn answered_with_the_new_cookie(remote: bool, to: Principal) {
    let _guard = crate::work::pause_test_guard().await;
    let sessions = Sessions::default();
    let old = sign_in(&sessions, remote, None, before());
    let p = profile(&sessions, remote, PROFILE, to);
    p.answer.notify_one();
    let res = within("an answer", change(&p.app, PROFILE, remote, &old))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let new = set_cookie(&res).expect("the cookie of the new session");
    assert_eq!(status(&p.app, PROFILE, remote, &new).await, StatusCode::OK);
    assert_eq!(
        status(&p.app, PROFILE, remote, &old).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn a_changed_name_is_answered_with_the_cookie_of_the_new_session() {
    answered_with_the_new_cookie(false, renamed()).await;
}

#[tokio::test]
async fn a_changed_email_is_answered_the_same_way_at_the_published_address() {
    answered_with_the_new_cookie(true, captain("Captain", "new@example.test")).await;
}

#[tokio::test]
async fn a_session_closed_before_the_replacement_gets_no_cookie() {
    let _guard = crate::work::pause_test_guard().await;
    let sessions = Sessions::default();
    let old = sign_in(&sessions, false, None, before());
    let to = renamed();
    let app = Router::new().route(
        PROFILE,
        post(move |Extension(access): Extension<Access>| {
            let to = to.clone();
            async move {
                // Both in one step of the request, so that it is not cut off between them.
                (access.end)();
                let issued = (access.begin)(to).unwrap();
                ([(header::SET_COOKIE, issued)], StatusCode::OK)
            }
        }),
    );
    let app = behind_guard(app, &sessions, false, published());
    let res = within("an answer", change(&app, PROFILE, false, &old))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(set_cookie(&res), None);
}

#[tokio::test]
async fn signing_in_as_someone_else_is_not_a_replacement() {
    let _guard = crate::work::pause_test_guard().await;
    let other = Principal {
        id: "crew-1".into(),
        ..before()
    };
    let demoted = Principal {
        owner: false,
        ..before()
    };
    for to in [other, demoted] {
        let sessions = Sessions::default();
        let old = sign_in(&sessions, false, None, before());
        let p = profile(&sessions, false, PROFILE, to);
        p.answer.notify_one();
        let res = within("an answer", change(&p.app, PROFILE, false, &old))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(set_cookie(&res), None);
    }
}

#[tokio::test]
async fn another_request_with_the_old_cookie_is_refused_and_closes_nothing() {
    let _guard = crate::work::pause_test_guard().await;
    let sessions = Sessions::default();
    let u = underway(&sessions, PROFILE).await;
    let app = &u.p.app;
    assert_eq!(
        status(app, PROFILE, false, &u.old).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(status(app, PROFILE, false, &u.new).await, StatusCode::OK);
    u.p.answer.notify_one();
    let res = within("an answer", u.changing).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(set_cookie(&res), Some(u.new));
}

#[tokio::test]
async fn the_new_session_closed_while_the_request_works_ends_it() {
    let _guard = crate::work::pause_test_guard().await;
    let sessions = Sessions::default();
    let u = underway(&sessions, PROFILE).await;
    assert!(!u.p.over.load(Ordering::SeqCst));
    logout_cookie(&sessions, &u.new);
    let res = within("the request is ended", u.changing).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(set_cookie(&res), None);
    assert!(u.p.over.load(Ordering::SeqCst));
}

#[tokio::test]
async fn logging_out_with_the_old_cookie_closes_the_session_that_replaced_it() {
    let _guard = crate::work::pause_test_guard().await;
    let sessions = Sessions::default();
    let u = underway(&sessions, PROFILE).await;
    logout_cookie(&sessions, &u.old);
    let res = within("the request is ended", u.changing).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(set_cookie(&res), None);
    assert_eq!(
        status(&u.p.app, PROFILE, false, &u.new).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn logging_out_with_the_old_cookie_leaves_another_sign_in_of_the_same_person() {
    let _guard = crate::work::pause_test_guard().await;
    let sessions = Sessions::default();
    let old = sign_in(&sessions, false, None, before());
    let new = sign_in(&sessions, false, Some(&old), renamed());
    let other = sign_in(&sessions, false, None, renamed());
    logout_cookie(&sessions, &old);
    let app = profile(&sessions, false, PROFILE, renamed()).app;
    assert_eq!(
        status(&app, PROFILE, false, &new).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(status(&app, PROFILE, false, &other).await, StatusCode::OK);
}

#[tokio::test]
async fn a_pause_set_after_the_replacement_still_holds_the_answer() {
    let _guard = crate::work::pause_test_guard().await;
    let sessions = Sessions::default();
    let u = underway(&sessions, HELD).await;
    app_core::pause::set(true);
    crate::work::sync_pause_watch();
    let res = within("an answer", u.changing).await.unwrap();
    app_core::pause::set(false);
    crate::work::sync_pause_watch();
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(set_cookie(&res), None);
    assert!(u.p.over.load(Ordering::SeqCst));
    // The layer's own answer: the page tells a pause by its code.
    let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["code"], app_core::pause::REFUSED_CODE);
}

#[tokio::test]
async fn rights_taken_by_another_sign_in_close_the_new_session_too() {
    let _guard = crate::work::pause_test_guard().await;
    let sessions = Sessions::default();
    let u = underway(&sessions, PROFILE).await;
    let demoted = Principal {
        owner: false,
        ..renamed()
    };
    sign_in(&sessions, false, None, demoted);
    let res = within("the request is ended", u.changing).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(set_cookie(&res), None);
    assert_eq!(
        status(&u.p.app, PROFILE, false, &u.new).await,
        StatusCode::UNAUTHORIZED
    );
}

#[test]
fn a_new_name_reaches_the_other_devices_and_a_new_address_signs_them_out() {
    let sessions = Sessions::default();
    let computer = sign_in(&sessions, false, None, before());
    let phone = sign_in(&sessions, true, None, before());
    let mut h = HeaderMap::new();
    h.insert(header::HOST, "app.example.test".parse().unwrap());
    h.insert(header::COOKIE, phone.parse().unwrap());
    let on_phone = || sessions.context(&h, true).user;
    let computer = sign_in(&sessions, false, Some(&computer), renamed());
    assert_eq!(on_phone(), Some(renamed()));
    let moved = captain("Mira", "mira@example.test");
    sign_in(&sessions, false, Some(&computer), moved);
    assert_eq!(on_phone(), None);
}

#[tokio::test]
async fn the_replacement_session_survives_reconnection_to_the_same_site() {
    let _guard = crate::work::pause_test_guard().await;
    let sessions = Sessions::default();
    let publication = app_core::access::Publication::new(443, None);
    publication.set(Some("https://app.example.test".into()));
    let mut h = HeaderMap::new();
    h.insert(header::HOST, "app.example.test".parse().unwrap());
    let (access, _) = sessions.context_with_token(&h, true, publication.origin());
    let old = pair(&(access.begin)(before()).unwrap());
    let p = profile_at(&sessions, publication.clone(), true, PROFILE, renamed());
    p.answer.notify_one();
    let res = within("an answer", change(&p.app, PROFILE, true, &old))
        .await
        .unwrap();
    let new = set_cookie(&res).expect("the cookie of the new session");
    assert_eq!(status(&p.app, PROFILE, true, &new).await, StatusCode::OK);
    publication.set(None);
    publication.set(Some("https://app.example.test".into()));
    assert_eq!(status(&p.app, PROFILE, true, &new).await, StatusCode::OK);
}
