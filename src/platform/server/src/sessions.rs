//! Session cookies belong to this installation, never to a game or API provider.
use crate::facts::{Pause, Remote, Who};
use app_core::access::{Access, Principal};
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::sync::watch;

const LIFETIME: Duration = Duration::from_secs(12 * 3600);
type Token = [u8; 32];

#[derive(Clone)]
pub struct Sessions {
    live: Arc<Mutex<HashMap<Token, Session>>>,
    changed: Arc<watch::Sender<u64>>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self {
            live: Arc::default(),
            changed: Arc::new(watch::channel(0).0),
        }
    }
}

fn lock_live(live: &Mutex<HashMap<Token, Session>>) -> MutexGuard<'_, HashMap<Token, Session>> {
    live.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn notify_change(changed: &watch::Sender<u64>) {
    changed.send_modify(|seq| *seq = seq.wrapping_add(1));
}

struct Session {
    user: Principal,
    external: bool,
    expiry: Instant,
}

fn cookie_name(headers: &HeaderMap, remote: bool) -> String {
    if remote {
        return "__Host-hh_session".into();
    }
    // Cookies on loopback share a host across ports. Namespace them by
    // the port the browser uses rather than the container's listen port.
    let port = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<axum::http::uri::Authority>().ok())
        .and_then(|a| a.port_u16())
        .unwrap_or(80);
    format!("hh_local_{port}")
}

fn cookie(name: &str, value: &str, ttl: u64, remote: bool) -> String {
    let secure = if remote { "; Secure" } else { "" };
    format!("{name}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={ttl}{secure}")
}

fn identifier(headers: &HeaderMap, name: &str) -> Option<Token> {
    let mut values = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|s| s.trim().split_once('='))
        .filter(|(key, _)| *key == name);
    let (_, token) = values.next()?;
    if values.next().is_some() || token.len() != 43 {
        return None;
    }
    Some(Sha256::digest(token.as_bytes()).into())
}

impl Sessions {
    #[cfg(test)]
    fn context(&self, headers: &HeaderMap, remote: bool) -> Access {
        self.context_with_token(headers, remote).0
    }

    fn is_live(&self, key: &Token, remote: bool) -> bool {
        let mut guard = lock_live(&self.live);
        let Some(value) = guard.get(key) else {
            return false;
        };
        if value.expiry <= Instant::now() {
            guard.remove(key);
            notify_change(&self.changed);
            return false;
        }
        value.external == remote
    }

    async fn wait_revoked(&self, key: Token, remote: bool) {
        let mut rx = self.changed.subscribe();
        loop {
            if !self.is_live(&key, remote) {
                return;
            }
            if rx.changed().await.is_err() {
                return;
            }
            let _ = *rx.borrow_and_update();
        }
    }

    fn context_with_token(&self, headers: &HeaderMap, remote: bool) -> (Access, Option<Token>) {
        let name = cookie_name(headers, remote);
        let end_name = name.clone();
        let old = identifier(headers, &name);
        let (user, active_token) = match old {
            Some(key) => {
                let mut guard = lock_live(&self.live);
                match guard.get(&key) {
                    Some(value) if value.expiry <= Instant::now() => {
                        guard.remove(&key);
                        notify_change(&self.changed);
                        (None, None)
                    }
                    Some(value) if value.external == remote => {
                        (Some(value.user.clone()), Some(key))
                    }
                    _ => (None, None),
                }
            }
            None => (None, None),
        };
        let sign_in = self.live.clone();
        let sign_in_changed = self.changed.clone();
        let sign_out = self.live.clone();
        let sign_out_changed = self.changed.clone();
        let access = Access {
            user,
            external: remote,
            begin: Arc::new(move |user| {
                let mut bytes = [0; 32];
                OsRng.try_fill_bytes(&mut bytes).ok()?;
                let secret = URL_SAFE_NO_PAD.encode(bytes);
                let key = Sha256::digest(secret.as_bytes()).into();
                let mut guard = lock_live(&sign_in);
                let now = Instant::now();
                let before = guard.len();
                guard.retain(|_, s| s.expiry > now && (s.user.id != user.id || s.user == user));
                let mut removed = guard.len() != before;
                if let Some(id) = old
                    && guard.get(&id).is_some_and(|s| s.external == remote)
                {
                    guard.remove(&id);
                    removed = true;
                }
                if removed {
                    notify_change(&sign_in_changed);
                }
                if guard.len() >= 1024 {
                    return None;
                }
                guard.insert(
                    key,
                    Session {
                        user,
                        external: remote,
                        expiry: now + LIFETIME,
                    },
                );
                Some(cookie(&name, &secret, LIFETIME.as_secs(), remote))
            }),
            end: Arc::new(move || {
                if let Some(id) = old {
                    let mut table = lock_live(&sign_out);
                    if table.get(&id).is_some_and(|s| s.external == remote) {
                        table.remove(&id);
                        notify_change(&sign_out_changed);
                    }
                }
                cookie(&end_name, "", 0, remote)
            }),
        };
        (access, active_token)
    }
}

#[derive(Clone)]
pub struct Gate {
    pub sessions: Sessions,
    pub external: bool,
    pub publication: app_core::access::Publication,
}

fn reject(code: StatusCode, reason: &str) -> Response {
    (code, Json(json!({"error":reason}))).into_response()
}

fn paused_rejection() -> Response {
    let mut res = reject(StatusCode::SERVICE_UNAVAILABLE, "Работа на паузе");
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

fn unauthorized() -> Response {
    reject(StatusCode::UNAUTHORIZED, "Войдите в проект")
}

async fn run_while_unpaused(req: Request, next: Next) -> Response {
    let generation = app_core::pause::epoch();
    if app_core::pause::paused_since(generation) {
        return paused_rejection();
    }
    let res = tokio::select! {
        biased;
        _ = crate::work::wait_paused_since(generation) => {
            return paused_rejection();
        }
        res = next.run(req) => res,
    };
    if app_core::pause::paused_since(generation) {
        return paused_rejection();
    }
    res
}

async fn dispatch_guarded(
    req: Request,
    next: Next,
    sessions: Sessions,
    live_token: Option<Token>,
    remote: bool,
    suppress_on_pause: bool,
    control_mutation: bool,
) -> Response {
    match live_token {
        Some(token) => {
            run_authenticated(
                req,
                next,
                sessions,
                token,
                remote,
                suppress_on_pause,
                control_mutation,
            )
            .await
        }
        None if suppress_on_pause => run_while_unpaused(req, next).await,
        None => {
            let res = next.run(req).await;
            if control_mutation {
                crate::work::sync_pause_watch();
            }
            res
        }
    }
}

async fn run_authenticated(
    req: Request,
    next: Next,
    sessions: Sessions,
    token: Token,
    remote: bool,
    suppress_on_pause: bool,
    control_mutation: bool,
) -> Response {
    if suppress_on_pause {
        let generation = app_core::pause::epoch();
        if app_core::pause::paused_since(generation) {
            return paused_rejection();
        }
        let res = tokio::select! {
            biased;
            _ = sessions.wait_revoked(token, remote) => return unauthorized(),
            _ = crate::work::wait_paused_since(generation) => return paused_rejection(),
            res = next.run(req) => res,
        };
        if !sessions.is_live(&token, remote) {
            return unauthorized();
        }
        if app_core::pause::paused_since(generation) {
            return paused_rejection();
        }
        return res;
    }
    let res = tokio::select! {
        biased;
        _ = sessions.wait_revoked(token, remote) => return unauthorized(),
        res = next.run(req) => res,
    };
    if control_mutation {
        crate::work::sync_pause_watch();
    }
    if !sessions.is_live(&token, remote) {
        return unauthorized();
    }
    res
}

fn is_teardown(path: &str) -> bool {
    matches!(
        path.trim_end_matches('/').rsplit('/').next(),
        Some("cancel" | "stop" | "disconnect" | "detach" | "unpair" | "close")
    )
}

/// Whether a write to a route that its slice marked as held during a pause is refused now.
fn suppressed_when_paused(method: &Method, path: &str, pause: Pause) -> bool {
    if matches!(
        *method,
        Method::GET | Method::HEAD | Method::OPTIONS | Method::DELETE
    ) {
        return false;
    }
    match pause {
        Pause::Allow => false,
        Pause::Hold => true,
        Pause::HoldUnlessTeardown => !is_teardown(path),
    }
}

fn trusted_origin(headers: &HeaderMap, remote: bool, base: Option<&str>) -> Option<String> {
    if headers.get_all(header::HOST).iter().count() != 1 {
        return None;
    }
    let authority = headers.get(header::HOST)?.to_str().ok()?;
    if remote {
        let url = format!("https://{authority}");
        return base.filter(|s| *s == url).map(str::to_string);
    }
    let parsed = authority.parse::<axum::http::uri::Authority>().ok()?;
    if authority.contains('@') || !matches!(parsed.host(), "localhost" | "127.0.0.1" | "[::1]") {
        return None;
    }
    Some(format!("http://{authority}"))
}

pub async fn guard(State(gate): State<Gate>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let policy = crate::catalog::get().route_policy(path, req.method());
    let remote = gate.external;
    let api = path.starts_with("/api/");
    if !remote && (!api || matches!(path, "/api/features" | "/api/health")) {
        return next.run(req).await;
    }
    let fail = || reject(StatusCode::FORBIDDEN, "Доступ закрыт");
    let public = gate.publication.origin();
    let Some(origin) = trusted_origin(req.headers(), remote, public.as_deref()) else {
        return fail();
    };
    if !api {
        return next.run(req).await;
    }
    let h = req.headers();
    // Machine traffic has no browser session. Only this one route accepts
    // signed server-to-server requests at the published HTTPS origin.
    if policy.who == Who::Machine {
        if !remote
            || req.method() != axum::http::Method::POST
            || h.contains_key(header::ORIGIN)
            || h.contains_key(header::COOKIE)
            || h.contains_key("sec-fetch-site")
            || h.get("x-hornhoof").is_none_or(|v| v != "machine/1")
            || h.get(header::CONTENT_TYPE)
                .is_none_or(|v| v != "application/json")
        {
            return fail();
        }
        let (access, _) = gate.sessions.context_with_token(h, true);
        req.extensions_mut().insert(access);
        req.extensions_mut().insert(gate.publication);
        let mut res = run_while_unpaused(req, next).await;
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return res;
    }
    if h.get_all(header::ORIGIN).iter().count() > 1
        || h.get(header::ORIGIN)
            .is_some_and(|v| v.as_bytes() != origin.as_bytes())
        || h.get("sec-fetch-site")
            .is_some_and(|v| v != "same-origin" && v != "none")
    {
        return fail();
    }
    if req.method() != axum::http::Method::GET
        && (h.get("x-hornhoof").is_none_or(|v| v != "bridge") || !h.contains_key(header::ORIGIN))
    {
        return fail();
    }
    let (access, token) = gate.sessions.context_with_token(req.headers(), remote);
    if remote && policy.remote == Remote::Closed {
        return fail();
    }
    let open = match policy.who {
        Who::Public => true,
        Who::PublicLocal => !remote,
        _ => false,
    };
    let live_token = if !open {
        let Some(user) = &access.user else {
            return unauthorized();
        };
        if !user.owner && policy.who == Who::Owner {
            return fail();
        }
        token
    } else {
        None
    };
    let suppress_on_pause = suppressed_when_paused(req.method(), path, policy.pause);
    let control_mutation = policy.sets_pause;
    req.extensions_mut().insert(access);
    req.extensions_mut().insert(gate.publication);
    let mut response = dispatch_guarded(
        req,
        next,
        gate.sessions,
        live_token,
        remote,
        suppress_on_pause,
        control_mutation,
    )
    .await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        body::Body,
        http::Request as HttpRequest,
        middleware::from_fn_with_state,
        routing::{delete, get, post},
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use tower::ServiceExt;

    fn issue_cookie(sessions: &Sessions, remote: bool, owner: bool) -> String {
        let mut h = HeaderMap::new();
        h.insert(
            header::HOST,
            if remote {
                "app.example.test"
            } else {
                "127.0.0.1:3000"
            }
            .parse()
            .unwrap(),
        );
        let ctx = sessions.context(&h, remote);
        let raw = (ctx.begin)(Principal {
            id: if owner { "captain" } else { "crew-1" }.into(),
            name: if owner { "Owner" } else { "Member" }.into(),
            email: "user@example.test".into(),
            owner,
        })
        .unwrap();
        raw.split(';').next().unwrap().to_owned()
    }

    fn build_request(
        method: Method,
        path: &str,
        remote: bool,
        cookie: Option<&str>,
    ) -> HttpRequest<Body> {
        let host = if remote {
            "app.example.test"
        } else {
            "127.0.0.1:3000"
        };
        let origin = if remote {
            "https://app.example.test"
        } else {
            "http://127.0.0.1:3000"
        };
        let mut builder = HttpRequest::builder()
            .method(method.clone())
            .uri(path)
            .header(header::HOST, host)
            .header(header::ORIGIN, origin);
        if method != Method::GET {
            builder = builder.header("x-hornhoof", "bridge");
        }
        if let Some(cookie) = cookie {
            builder = builder.header(header::COOKIE, cookie);
        }
        builder.body(Body::empty()).unwrap()
    }

    fn guarded_app(sessions: Sessions, remote: bool) -> Router {
        let publication =
            app_core::access::Publication::new(0, Some("https://app.example.test".into()));
        let ok = || async { StatusCode::OK };
        Router::new()
            .route("/api/workspace/schedules", get(ok).post(ok))
            .route("/api/workspace/control", get(ok).post(ok))
            .route(
                "/api/workspace/control/pause",
                post(|| async {
                    app_core::pause::set(true);
                    StatusCode::OK
                }),
            )
            .route(
                "/api/workspace/control/resume",
                post(|| async {
                    app_core::pause::set(false);
                    StatusCode::OK
                }),
            )
            .route("/api/workspace/providers", get(ok))
            .route("/api/workspace/providers/chat", post(ok))
            .route("/api/workspace/providers/login", post(ok))
            .route("/api/workspace/providers/cancel", post(ok))
            .route("/api/workspace/machines/{id}/providers/chat", post(ok))
            .route("/api/workspace/operations/check", post(ok))
            .route("/api/workspace/operations/cancel", post(ok))
            .route("/api/workspace/phones/1/tap", post(ok))
            .route("/api/workspace/phones/1/disconnect", post(ok))
            .route("/api/workspace/phones/1", delete(ok))
            .layer(from_fn_with_state(
                Gate {
                    sessions,
                    external: remote,
                    publication,
                },
                guard,
            ))
    }

    #[test]
    fn logout_invalidates_token_and_external_cookie_has_a_separate_scope() {
        let sessions = Sessions::default();
        let actor = Principal {
            id: "captain".into(),
            name: "Owner".into(),
            email: "user@example.test".into(),
            owner: true,
        };
        let signin = sessions.context(&HeaderMap::new(), false);
        let issued = (signin.begin)(actor.clone()).unwrap();
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            issued.split(';').next().unwrap().parse().unwrap(),
        );
        let auth = sessions.context(&h, false);
        assert_eq!(auth.user, Some(actor));
        assert!(sessions.context(&h, true).user.is_none());
        (auth.end)();
        assert!(sessions.context(&h, false).user.is_none());
    }

    #[tokio::test]
    async fn schedules_is_local_owner_only_and_control_allows_get_only_for_members_and_remote() {
        let _guard = crate::work::pause_test_guard().await;
        let sessions = Sessions::default();
        let local_owner = issue_cookie(&sessions, false, true);
        let local_member = issue_cookie(&sessions, false, false);
        let remote_owner = issue_cookie(&sessions, true, true);
        let remote_member = issue_cookie(&sessions, true, false);

        let local_app = guarded_app(sessions.clone(), false);
        let remote_app = guarded_app(sessions, true);

        // workspace/schedules: local owner only
        assert_eq!(
            local_app
                .clone()
                .oneshot(build_request(
                    Method::GET,
                    "/api/workspace/schedules",
                    false,
                    None
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            local_app
                .clone()
                .oneshot(build_request(
                    Method::GET,
                    "/api/workspace/schedules",
                    false,
                    Some(&local_member)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            remote_app
                .clone()
                .oneshot(build_request(
                    Method::GET,
                    "/api/workspace/schedules",
                    true,
                    Some(&remote_owner)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            local_app
                .clone()
                .oneshot(build_request(
                    Method::POST,
                    "/api/workspace/schedules",
                    false,
                    Some(&local_owner)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // workspace/control: signed in, only GET for members, no remote changes
        assert_eq!(
            local_app
                .clone()
                .oneshot(build_request(
                    Method::GET,
                    "/api/workspace/control",
                    false,
                    None
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            local_app
                .clone()
                .oneshot(build_request(
                    Method::GET,
                    "/api/workspace/control",
                    false,
                    Some(&local_member)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            local_app
                .clone()
                .oneshot(build_request(
                    Method::POST,
                    "/api/workspace/control",
                    false,
                    Some(&local_member)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            remote_app
                .clone()
                .oneshot(build_request(
                    Method::GET,
                    "/api/workspace/control",
                    true,
                    Some(&remote_member)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            remote_app
                .clone()
                .oneshot(build_request(
                    Method::GET,
                    "/api/workspace/control",
                    true,
                    Some(&remote_owner)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            remote_app
                .clone()
                .oneshot(build_request(
                    Method::POST,
                    "/api/workspace/control/pause",
                    true,
                    Some(&remote_owner)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            local_app
                .clone()
                .oneshot(build_request(
                    Method::POST,
                    "/api/workspace/control/pause",
                    false,
                    Some(&local_owner)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn pause_suppresses_writes_without_blocking_resume_status_login_or_teardown() {
        let _guard = crate::work::pause_test_guard().await;
        let sessions = Sessions::default();
        let owner = issue_cookie(&sessions, false, true);
        let app = guarded_app(sessions, false);

        app_core::pause::set(true);
        crate::work::sync_pause_watch();

        let remote_chat = format!("/api/workspace/machines/{}/providers/chat", "a".repeat(64));
        for path in [
            "/api/workspace/providers/chat",
            remote_chat.as_str(),
            "/api/workspace/operations/check",
            "/api/workspace/phones/1/tap",
        ] {
            assert_eq!(
                app.clone()
                    .oneshot(build_request(Method::POST, path, false, Some(&owner)))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::SERVICE_UNAVAILABLE,
                "{path}"
            );
        }

        for (method, path) in [
            (Method::GET, "/api/workspace/providers"),
            (Method::POST, "/api/workspace/providers/login"),
            (Method::POST, "/api/workspace/providers/cancel"),
            (Method::POST, "/api/workspace/operations/cancel"),
            (Method::POST, "/api/workspace/phones/1/disconnect"),
            (Method::DELETE, "/api/workspace/phones/1"),
            (Method::POST, "/api/workspace/control/resume"),
        ] {
            assert_eq!(
                app.clone()
                    .oneshot(build_request(method, path, false, Some(&owner)))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::OK,
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn pause_cancels_inflight_provider_chat_with_cleanup() {
        let _guard = crate::work::pause_test_guard().await;
        let sessions = Sessions::default();
        let owner = issue_cookie(&sessions, false, true);

        let cleaned = Arc::new(AtomicBool::new(false));
        let cleaned_flag = cleaned.clone();

        struct CleanupDrop(Arc<AtomicBool>);
        impl Drop for CleanupDrop {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let publication = app_core::access::Publication::default();
        let app = Router::new()
            .route(
                "/api/workspace/providers/chat",
                post(move || {
                    let flag = cleaned_flag.clone();
                    async move {
                        let _cleanup = CleanupDrop(flag);
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        StatusCode::OK
                    }
                }),
            )
            .route(
                "/api/workspace/control/pause",
                post(|| async {
                    app_core::pause::set(true);
                    StatusCode::OK
                }),
            )
            .layer(from_fn_with_state(
                Gate {
                    sessions,
                    external: false,
                    publication,
                },
                guard,
            ));

        let chat_app = app.clone();
        let chat_cookie = owner.clone();
        let inflight = tokio::spawn(async move {
            chat_app
                .oneshot(build_request(
                    Method::POST,
                    "/api/workspace/providers/chat",
                    false,
                    Some(&chat_cookie),
                ))
                .await
                .unwrap()
                .status()
        });

        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(
            app.oneshot(build_request(
                Method::POST,
                "/api/workspace/control/pause",
                false,
                Some(&owner),
            ))
            .await
            .unwrap()
            .status(),
            StatusCode::OK
        );

        assert_eq!(inflight.await.unwrap(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(cleaned.load(Ordering::SeqCst));
    }

    fn build_inbound_request() -> HttpRequest<Body> {
        HttpRequest::builder()
            .method(Method::POST)
            .uri("/api/workspace/machines/inbound")
            .header(header::HOST, "app.example.test")
            .header("x-hornhoof", "machine/1")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap()
    }

    #[tokio::test]
    async fn pause_suppresses_and_cancels_concurrent_calls_including_machine_inbound() {
        let _guard = crate::work::pause_test_guard().await;
        let sessions = Sessions::default();
        let owner = issue_cookie(&sessions, false, true);
        let publication =
            app_core::access::Publication::new(0, Some("https://app.example.test".into()));

        let local_cleaned = Arc::new(AtomicBool::new(false));
        let inbound_cleaned = Arc::new(AtomicBool::new(false));
        let inbound_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));

        struct DropMark(Arc<AtomicBool>);
        impl Drop for DropMark {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let lc = local_cleaned.clone();
        let ic = inbound_cleaned.clone();
        let ih = inbound_hits.clone();
        let base = Router::new()
            .route(
                "/api/workspace/providers/chat",
                post(move || {
                    let flag = lc.clone();
                    async move {
                        let _mark = DropMark(flag);
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        StatusCode::OK
                    }
                }),
            )
            .route(
                "/api/workspace/machines/inbound",
                post(move || {
                    let flag = ic.clone();
                    let hits = ih.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        let _mark = DropMark(flag);
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        StatusCode::OK
                    }
                }),
            )
            .route(
                "/api/workspace/control/pause",
                post(|| async {
                    app_core::pause::set(true);
                    StatusCode::OK
                }),
            );

        let local_app = base.clone().layer(from_fn_with_state(
            Gate {
                sessions: sessions.clone(),
                external: false,
                publication: publication.clone(),
            },
            guard,
        ));
        let remote_app = base.layer(from_fn_with_state(
            Gate {
                sessions,
                external: true,
                publication,
            },
            guard,
        ));

        // Pre-paused blocks machine inbound before reaching handler.
        app_core::pause::set(true);
        crate::work::sync_pause_watch();
        let res = remote_app
            .clone()
            .oneshot(build_inbound_request())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(inbound_hits.load(Ordering::SeqCst), 0);

        // Resume, launch concurrent local chat and remote machine inbound, then pause.
        app_core::pause::set(false);
        crate::work::sync_pause_watch();
        let la = local_app.clone();
        let cookie = owner.clone();
        let local_task = tokio::spawn(async move {
            la.oneshot(build_request(
                Method::POST,
                "/api/workspace/providers/chat",
                false,
                Some(&cookie),
            ))
            .await
            .unwrap()
            .status()
        });
        let ra = remote_app.clone();
        let inbound_task =
            tokio::spawn(
                async move { ra.oneshot(build_inbound_request()).await.unwrap().status() },
            );

        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(
            local_app
                .oneshot(build_request(
                    Method::POST,
                    "/api/workspace/control/pause",
                    false,
                    Some(&owner),
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        assert_eq!(local_task.await.unwrap(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(inbound_task.await.unwrap(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(local_cleaned.load(Ordering::SeqCst));
        assert!(inbound_cleaned.load(Ordering::SeqCst));
        assert_eq!(inbound_hits.load(Ordering::SeqCst), 1);
    }

    fn slow_guarded_app(
        sessions: Sessions,
        path: &str,
        cleaned: Arc<AtomicBool>,
        entered: Arc<tokio::sync::Notify>,
    ) -> Router {
        struct CleanupDrop(Arc<AtomicBool>);
        impl Drop for CleanupDrop {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        Router::new()
            .route(
                path,
                post(move || {
                    let flag = cleaned.clone();
                    let notify = entered.clone();
                    async move {
                        let _cleanup = CleanupDrop(flag);
                        notify.notify_one();
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        StatusCode::OK
                    }
                })
                .get(|| async { StatusCode::OK }),
            )
            .layer(from_fn_with_state(
                Gate {
                    sessions,
                    external: false,
                    publication: app_core::access::Publication::default(),
                },
                guard,
            ))
    }

    fn logout_cookie(sessions: &Sessions, cookie: &str) -> String {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "127.0.0.1:3000".parse().unwrap());
        h.insert(header::COOKIE, cookie.parse().unwrap());
        (sessions.context(&h, false).end)()
    }

    #[tokio::test]
    async fn revoking_session_in_second_window_cancels_inflight_request_and_rejects_retry() {
        let _guard = crate::work::pause_test_guard().await;
        let sessions = Sessions::default();
        let owner_a = issue_cookie(&sessions, false, true);
        let owner_b = issue_cookie(&sessions, false, true);

        let cleaned = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(tokio::sync::Notify::new());
        let app = slow_guarded_app(
            sessions.clone(),
            "/api/workspace/schedules",
            cleaned.clone(),
            entered.clone(),
        );

        let win1_app = app.clone();
        let win1_cookie = owner_a.clone();
        let inflight = tokio::spawn(async move {
            win1_app
                .oneshot(build_request(
                    Method::POST,
                    "/api/workspace/schedules",
                    false,
                    Some(&win1_cookie),
                ))
                .await
                .unwrap()
        });
        entered.notified().await;

        let cleared_1 = logout_cookie(&sessions, &owner_a);
        let cleared_2 = logout_cookie(&sessions, &owner_a);
        assert!(cleared_1.contains("Max-Age=0"));
        assert_eq!(cleared_1, cleared_2);

        let res = tokio::time::timeout(Duration::from_secs(1), inflight)
            .await
            .expect("revocation must cancel in-flight request promptly")
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        assert!(cleaned.load(Ordering::SeqCst));

        assert_eq!(
            app.clone()
                .oneshot(build_request(
                    Method::GET,
                    "/api/workspace/schedules",
                    false,
                    Some(&owner_a),
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.oneshot(build_request(
                Method::GET,
                "/api/workspace/schedules",
                false,
                Some(&owner_b),
            ))
            .await
            .unwrap()
            .status(),
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn revoking_session_cancels_inflight_pause_held_route_with_cleanup() {
        let _guard = crate::work::pause_test_guard().await;
        let sessions = Sessions::default();
        let owner = issue_cookie(&sessions, false, true);
        let cleaned = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(tokio::sync::Notify::new());
        let app = slow_guarded_app(
            sessions.clone(),
            "/api/workspace/providers/chat",
            cleaned.clone(),
            entered.clone(),
        );

        let cookie = owner.clone();
        let task = tokio::spawn(async move {
            app.oneshot(build_request(
                Method::POST,
                "/api/workspace/providers/chat",
                false,
                Some(&cookie),
            ))
            .await
            .unwrap()
            .status()
        });
        entered.notified().await;
        let _ = logout_cookie(&sessions, &owner);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), task)
                .await
                .expect("revocation must cancel in-flight Pause::Hold call")
                .unwrap(),
            StatusCode::UNAUTHORIZED
        );
        assert!(cleaned.load(Ordering::SeqCst));
    }

    #[test]
    fn relogin_with_changed_privileges_evicts_stale_sessions_and_cross_scope_probe_keeps_local() {
        let sessions = Sessions::default();
        let mut local_headers = HeaderMap::new();
        local_headers.insert(header::HOST, "127.0.0.1:3000".parse().unwrap());

        let owner = Principal {
            id: "u-1".into(),
            name: "Captain".into(),
            email: "cap@example.test".into(),
            owner: true,
        };
        let raw_1 = (sessions.context(&local_headers, false).begin)(owner.clone()).unwrap();
        let cookie_1 = raw_1.split(';').next().unwrap().to_owned();
        let secret_1 = cookie_1.split_once('=').unwrap().1;

        let mut win1_h = local_headers.clone();
        win1_h.insert(header::COOKIE, cookie_1.parse().unwrap());
        assert_eq!(sessions.context(&win1_h, false).user, Some(owner.clone()));

        // Cross-scope probe carrying the local token secret in the external cookie name must be
        // rejected WITHOUT destroying the valid local session.
        let mut ext_probe = HeaderMap::new();
        ext_probe.insert(header::HOST, "app.example.test".parse().unwrap());
        ext_probe.insert(
            header::COOKIE,
            format!("__Host-hh_session={secret_1}").parse().unwrap(),
        );
        let ext_ctx = sessions.context(&ext_probe, true);
        assert!(ext_ctx.user.is_none());
        let _ = (ext_ctx.end)();
        assert_eq!(
            sessions.context(&win1_h, false).user,
            Some(owner.clone()),
            "cross-scope probe/logout must not revoke a local session"
        );

        // Second window signing in with identical Principal keeps Window 1 alive.
        let _raw_2 = (sessions.context(&local_headers, false).begin)(owner.clone()).unwrap();
        assert_eq!(sessions.context(&win1_h, false).user, Some(owner.clone()));

        // Privilege change (owner: true -> false) with the same id & email evicts stale owner sessions.
        let demoted = Principal {
            owner: false,
            ..owner
        };
        let _raw_3 = (sessions.context(&local_headers, false).begin)(demoted).unwrap();
        assert!(
            sessions.context(&win1_h, false).user.is_none(),
            "stale owner session must be evicted when role changes"
        );
    }

    #[tokio::test]
    async fn demoting_owner_cancels_inflight_request_with_cleanup() {
        let _guard = crate::work::pause_test_guard().await;
        let sessions = Sessions::default();
        let mut local_headers = HeaderMap::new();
        local_headers.insert(header::HOST, "127.0.0.1:3000".parse().unwrap());
        let owner = Principal {
            id: "u-demote".into(),
            name: "Captain".into(),
            email: "cap@example.test".into(),
            owner: true,
        };
        let raw_owner = (sessions.context(&local_headers, false).begin)(owner.clone()).unwrap();
        let owner_cookie = raw_owner.split(';').next().unwrap().to_owned();

        let cleaned = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(tokio::sync::Notify::new());
        let app = slow_guarded_app(
            sessions.clone(),
            "/api/workspace/schedules",
            cleaned.clone(),
            entered.clone(),
        );

        let task_cookie = owner_cookie.clone();
        let inflight = tokio::spawn(async move {
            app.oneshot(build_request(
                Method::POST,
                "/api/workspace/schedules",
                false,
                Some(&task_cookie),
            ))
            .await
            .unwrap()
        });
        entered.notified().await;

        let demoted = Principal {
            owner: false,
            ..owner
        };
        let _ = (sessions.context(&local_headers, false).begin)(demoted).unwrap();

        let res = tokio::time::timeout(Duration::from_secs(1), inflight)
            .await
            .expect("demotion must cancel in-flight owner request promptly")
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        assert!(cleaned.load(Ordering::SeqCst));
    }
}
