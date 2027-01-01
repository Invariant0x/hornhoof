//! Session cookies belong to this installation, never to a game or API provider.
use crate::facts::{Pause, Remote, Who};
use app_core::access::{Access, Principal, SignOut};
use axum::{
    Json,
    body::{Body, HttpBody},
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::StreamExt;
use rand_core::{OsRng, RngCore};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock},
    time::{Duration, SystemTime},
};
use tokio::sync::watch;

#[cfg(test)]
#[path = "sessions_swap_tests.rs"]
mod swap_tests;

mod remembered;

const LIFETIME: Duration = Duration::from_secs(31 * 24 * 3600);
type Token = [u8; 32];

#[derive(Clone, Default)]
pub struct Sessions {
    live: Arc<Mutex<HashMap<Token, Session>>>,
    store: Option<crate::storage::Store>,
    /// Told of every session that goes: the requests under way look again whether theirs is there.
    changed: watch::Sender<()>,
}

fn lock_live(live: &Mutex<HashMap<Token, Session>>) -> MutexGuard<'_, HashMap<Token, Session>> {
    live.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The sessions of account `id` go, but those `kept` would be given back after a restart, who go on under the
/// name it has now; the expired go with them.
fn evict(table: &mut HashMap<Token, Session>, id: &str, kept: Option<&Principal>) -> bool {
    let (now, before) = (SystemTime::now(), table.len());
    table.retain(|_, s| {
        if s.expiry <= now {
            return false;
        }
        if s.user.id != id {
            return true;
        }
        match kept {
            Some(who) if remembered::account(&s.user) == remembered::account(who) => {
                s.user = who.clone();
                true
            }
            _ => false,
        }
    });
    table.len() != before
}

struct Session {
    user: Principal,
    /// The verified address outside it was signed in at; none at this computer. A browser session follows the same
    /// project origin across tunnel restarts. Invitations keep their own short-lived publication audience.
    lease: Option<String>,
    expiry: SystemTime,
    /// The live session of the same person that this one took the place of: a sign-out with that cookie closes this one too.
    replaces: Option<Token>,
}

/// What one request signs in and out with.
struct Caller {
    /// The name of its cookie, the verified address outside it came to, and the session its cookie named, live or not.
    name: String,
    lease: Option<String>,
    old: Option<Token>,
    /// Set by `begin` when it replaces the live session of the same person: from then on that one is the request's.
    next: OnceLock<Token>,
}

impl Caller {
    /// Its live session: signed in at the same address, with time left. The token is read under the lock of the
    /// sessions: under one hold of it the old session goes and the new one comes.
    fn session<'a>(&self, table: &'a HashMap<Token, Session>) -> Option<&'a Session> {
        let session = table.get(self.next.get().or(self.old.as_ref())?)?;
        (session.lease == self.lease && session.expiry > SystemTime::now()).then_some(session)
    }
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
    /// Tests sign external sessions in under the fixed origin their gates use.
    #[cfg(test)]
    fn context(&self, headers: &HeaderMap, remote: bool) -> Access {
        let lease = remote.then(|| "https://app.example.test".to_string());
        self.context_with_token(headers, lease).0
    }

    fn is_live(&self, own: &Caller) -> bool {
        own.session(&lock_live(&self.live)).is_some()
    }

    async fn wait_revoked(&self, own: &Caller) {
        let mut changes = self.changed.subscribe();
        loop {
            let expiry = own
                .session(&lock_live(&self.live))
                .map(|session| session.expiry);
            let Some(left) = expiry.and_then(|at| at.duration_since(SystemTime::now()).ok()) else {
                return;
            };
            tokio::select! {
                result = changes.changed() => if result.is_err() { return; },
                _ = tokio::time::sleep(left) => return,
            }
        }
    }

    /// What a request may do, and the request itself when it came with a live session. External sessions are scoped
    /// to the verified origin. Local sessions use a separate cookie.
    fn context_with_token(
        &self,
        headers: &HeaderMap,
        lease: Option<String>,
    ) -> (Access, Option<Arc<Caller>>) {
        let external = lease.is_some();
        let name = cookie_name(headers, external);
        let caller = Arc::new(Caller {
            old: identifier(headers, &name),
            name,
            lease,
            next: OnceLock::new(),
        });
        let user = caller
            .session(&lock_live(&self.live))
            .map(|s| s.user.clone());
        let own = user.is_some().then(|| caller.clone());
        let (sign_in, signing_in) = (self.clone(), caller.clone());
        let sign_out = self.clone();
        let access = Access {
            user,
            external,
            begin: Arc::new(move |user| sign_in.begin(&signing_in, user)),
            end: Arc::new(move || sign_out.end(&caller)),
        };
        (access, own)
    }

    /// `Access::begin`: a new session of `user`, in place of the one the request carried; gives its `Set-Cookie`.
    fn begin(&self, caller: &Caller, user: Principal) -> Option<String> {
        let mut bytes = [0; 32];
        OsRng.try_fill_bytes(&mut bytes).ok()?;
        let secret = URL_SAFE_NO_PAD.encode(bytes);
        let key = Sha256::digest(secret.as_bytes()).into();
        let external = caller.lease.is_some();
        let mut guard = lock_live(&self.live);
        // Asked before anything goes: is this the same person signing in again over their own live session?
        let same = |s: &Session| s.user.id == user.id && s.user.owner == user.owner;
        let replaces = caller
            .old
            .filter(|_| caller.session(&guard).is_some_and(same));
        let mut removed = evict(&mut guard, &user.id, Some(&user));
        if let Some(id) = caller.old
            && guard
                .get(&id)
                .is_some_and(|s| s.lease.is_some() == external)
        {
            guard.remove(&id);
            removed = true;
        }
        if removed {
            self.changed.send_replace(());
        }
        if guard.len() >= 1024 {
            return None;
        }
        guard.insert(
            key,
            Session {
                user,
                lease: caller.lease.clone(),
                expiry: SystemTime::now() + LIFETIME,
                replaces,
            },
        );
        // The owner at their own computer gets in even when nothing can be written: there they repair it.
        if !self.save_sessions(&guard) && external {
            guard.remove(&key);
            return None;
        }
        if replaces.is_some() {
            caller.next.get_or_init(|| key);
        }
        Some(cookie(&caller.name, &secret, LIFETIME.as_secs(), external))
    }

    /// `Access::end`: closes the session of the cookie and the one that took its place, so that a sign-out wins over a replacement that
    /// is still on its way; gives the `Set-Cookie` that clears the browser.
    fn end(&self, caller: &Caller) -> String {
        let external = caller.lease.is_some();
        if let Some(id) = caller.old {
            let mut table = lock_live(&self.live);
            let before = table.len();
            table.retain(|key, s| {
                s.lease.is_some() != external || (*key != id && s.replaces != Some(id))
            });
            if table.len() != before {
                if !self.save_sessions(&table) {
                    self.drop_saved();
                }
                self.changed.send_replace(());
            }
        }
        cookie(&caller.name, "", 0, external)
    }

    /// Every sign-in of the account `id` ends now, but `kept` (the one the request itself came with), and
    /// requests under way with the others are cut.
    fn end_account(&self, id: &str, kept: Option<Token>) {
        let mut table = lock_live(&self.live);
        let own = kept.and_then(|key| table.remove_entry(&key));
        let ended = evict(&mut table, id, None);
        table.extend(own);
        if ended {
            if !self.save_sessions(&table) {
                self.drop_saved();
            }
            self.changed.send_replace(());
        }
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
    let body =
        json!({"error": app_core::pause::REFUSED_MESSAGE, "code": app_core::pause::REFUSED_CODE});
    (StatusCode::SERVICE_UNAVAILABLE, Json(body)).into_response()
}

fn unauthorized() -> Response {
    reject(StatusCode::UNAUTHORIZED, "Sign in to the project")
}

async fn run_while_unpaused(req: Request, next: Next) -> Response {
    let generation = app_core::pause::epoch();
    let res = tokio::select! {
        biased;
        _ = crate::work::wait_paused_since(generation) => return paused_rejection(),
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
    sessions: &Sessions,
    own: Option<&Caller>,
    suppress_on_pause: bool,
) -> Response {
    let run = async move {
        if suppress_on_pause {
            run_while_unpaused(req, next).await
        } else {
            next.run(req).await
        }
    };
    let Some(own) = own else {
        return run.await;
    };
    let res = tokio::select! {
        biased;
        _ = sessions.wait_revoked(own) => return unauthorized(),
        res = run => res,
    };
    if !sessions.is_live(own) {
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

fn local_peer(peer: std::net::IpAddr) -> bool {
    if peer.is_loopback() {
        return true;
    }
    // In the desktop kit Docker publishes the port on host loopback and
    // forwards from the gateway of this installation's private network.
    static GATEWAY: OnceLock<Option<std::net::IpAddr>> = OnceLock::new();
    GATEWAY.get_or_init(|| {
        if !std::path::Path::new("/.dockerenv").exists() {
            return None;
        }
        let routes = std::fs::read_to_string("/proc/net/route").ok()?;
        let mut fields = routes
            .lines()
            .map(str::split_whitespace)
            .find(|fields| fields.clone().nth(1) == Some("00000000"))?;
        let gateway = u32::from_str_radix(fields.nth(2)?, 16).ok()?;
        Some(std::net::Ipv4Addr::from(gateway.to_le_bytes()).into())
    }) == &Some(peer)
}

pub async fn guard(State(gate): State<Gate>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let policy = crate::catalog::get().route_policy(path, req.method());
    let remote = gate.external;
    let api = path.starts_with("/api/");
    if !remote && (!api || matches!(path, "/api/features" | "/api/health")) {
        return next.run(req).await;
    }
    let fail = || reject(StatusCode::FORBIDDEN, "No access");
    // Only signed machine traffic can keep using the permanent host after a web rename.
    let gate = if remote && policy.who == Who::Machine {
        Gate {
            publication: gate.publication.transport(),
            ..gate
        }
    } else {
        gate
    };
    let public = gate.publication.origin();
    let Some(origin) = trusted_origin(req.headers(), remote, public.as_deref()) else {
        return fail();
    };
    // A reconnect to the same origin keeps browser sessions. A different domain cannot use them.
    let lease = remote.then(|| origin.clone());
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
        let (access, _) = gate.sessions.context_with_token(h, lease);
        req.extensions_mut().insert(access);
        req.extensions_mut().insert(gate.publication);
        let mut res = run_while_unpaused(req, next).await;
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return res;
    }
    // An unreadable Origin is refused as before: its bytes never equal the ASCII origin.
    if !crate::origin::single(h).is_ok_and(|sent| sent.is_none_or(|sent| sent == origin))
        || crate::origin::cross_site(h)
    {
        return fail();
    }
    if req.method() != axum::http::Method::GET
        && (h.get("x-hornhoof").is_none_or(|v| v != "bridge") || !h.contains_key(header::ORIGIN))
    {
        return fail();
    }
    let (access, own) = gate.sessions.context_with_token(req.headers(), lease);
    if access.outsider() && policy.remote == Remote::Closed {
        return fail();
    }
    let open = match policy.who {
        Who::Public => true,
        Who::PublicLocal => !remote,
        _ => false,
    };
    let watched = if !open {
        let Some(user) = &access.user else {
            return unauthorized();
        };
        if !user.owner && policy.who == Who::Owner {
            return fail();
        }
        own
    } else {
        None
    };
    let suppress_on_pause = suppressed_when_paused(req.method(), path, policy.pause);
    if !remote
        && req.method() == Method::POST
        && policy.remote == Remote::Closed
        && let Some(axum::extract::ConnectInfo(addr)) = req
            .extensions()
            .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        && local_peer(addr.ip())
    {
        req.extensions_mut().insert(app_core::access::LocalBrowser);
    }
    req.extensions_mut().insert(access);
    req.extensions_mut().insert(gate.publication);
    let sessions = gate.sessions.clone();
    let caller = watched.clone();
    req.extensions_mut().insert(SignOut(Arc::new(move |id| {
        let kept = caller
            .as_ref()
            .and_then(|c| c.next.get().or(c.old.as_ref()).copied());
        sessions.end_account(id, kept);
    })));
    if let Some(own) = watched
        .clone()
        .filter(|_| req.headers().contains_key(header::UPGRADE))
    {
        let table = gate.sessions.clone();
        req.extensions_mut()
            .insert(crate::access::SessionEnd(Arc::new(move || {
                let (table, own) = (table.clone(), own.clone());
                Box::pin(async move { table.wait_revoked(&own).await })
            })));
    }
    let own = watched.as_deref();
    let mut response = dispatch_guarded(req, next, &gate.sessions, own, suppress_on_pause).await;
    // A body with no length of its own (a phone's screen, a file) is written long after this: it ends with the session.
    if let Some(own) = watched
        && response.body().size_hint().exact().is_none()
    {
        let sessions = gate.sessions;
        let body = std::mem::take(response.body_mut()).into_data_stream();
        let body = body.take_until(async move { sessions.wait_revoked(&own).await });
        *response.body_mut() = Body::from_stream(body);
    }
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
        assert!(raw.contains("Max-Age=2678400"));
        raw.split(';').next().unwrap().to_owned()
    }

    pub(super) fn build_request(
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
            .route("/api/shared/schedules", get(ok).post(ok))
            .route("/api/shared/control", get(ok).post(ok))
            .route(
                "/api/shared/control/pause",
                post(|| async {
                    app_core::pause::set(true);
                    StatusCode::OK
                }),
            )
            .route(
                "/api/shared/control/resume",
                post(|| async {
                    app_core::pause::set(false);
                    StatusCode::OK
                }),
            )
            .route("/api/shared/providers", get(ok))
            .route("/api/shared/providers/chat", post(ok))
            .route("/api/shared/providers/login", post(ok))
            .route("/api/shared/providers/cancel", post(ok))
            .route("/api/shared/machines/{id}/providers/chat", post(ok))
            .route("/api/shared/phones/1/tap", post(ok))
            .route("/api/shared/phones/1/disconnect", post(ok))
            .route("/api/shared/phones/1", delete(ok))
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
    async fn the_captain_passes_from_outside_as_at_home_and_nobody_else_gains() {
        let _guard = crate::work::pause_test_guard().await;
        let sessions = Sessions::default();
        let local_owner = issue_cookie(&sessions, false, true);
        let local_member = issue_cookie(&sessions, false, false);
        let remote_owner = issue_cookie(&sessions, true, true);
        let remote_member = issue_cookie(&sessions, true, false);

        let local_app = guarded_app(sessions.clone(), false);
        let remote_app = guarded_app(sessions, true);

        // shared/schedules: the owner only, closed outside to everyone else
        assert_eq!(
            local_app
                .clone()
                .oneshot(build_request(
                    Method::GET,
                    "/api/shared/schedules",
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
                    "/api/shared/schedules",
                    false,
                    Some(&local_member)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        for (cookie, expected) in [
            (Some(&remote_owner), StatusCode::OK),
            (Some(&remote_member), StatusCode::FORBIDDEN),
            (None, StatusCode::FORBIDDEN),
        ] {
            let request = build_request(
                Method::GET,
                "/api/shared/schedules",
                true,
                cookie.map(String::as_str),
            );
            let reply = remote_app.clone().oneshot(request).await.unwrap();
            assert_eq!(reply.status(), expected);
        }
        assert_eq!(
            local_app
                .clone()
                .oneshot(build_request(
                    Method::POST,
                    "/api/shared/schedules",
                    false,
                    Some(&local_owner)
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // shared/control: signed in, only GET for members, no remote changes
        assert_eq!(
            local_app
                .clone()
                .oneshot(build_request(
                    Method::GET,
                    "/api/shared/control",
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
                    "/api/shared/control",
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
                    "/api/shared/control",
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
                    "/api/shared/control",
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
                    "/api/shared/control",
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
                    "/api/shared/control/pause",
                    true,
                    Some(&remote_owner)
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
                    "/api/shared/control/pause",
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

        let remote_chat = format!("/api/shared/machines/{}/providers/chat", "a".repeat(64));
        for path in [
            "/api/shared/providers/chat",
            remote_chat.as_str(),
            "/api/shared/phones/1/tap",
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
            (Method::GET, "/api/shared/providers"),
            (Method::POST, "/api/shared/providers/login"),
            (Method::POST, "/api/shared/providers/cancel"),
            (Method::POST, "/api/shared/phones/1/disconnect"),
            (Method::DELETE, "/api/shared/phones/1"),
            (Method::POST, "/api/shared/control/resume"),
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

    fn build_inbound_request() -> HttpRequest<Body> {
        HttpRequest::builder()
            .method(Method::POST)
            .uri("/api/shared/machines/inbound")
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
                "/api/shared/providers/chat",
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
                "/api/shared/machines/inbound",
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
                "/api/shared/control/pause",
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
        let la = local_app.clone();
        let cookie = owner.clone();
        let local_task = tokio::spawn(async move {
            la.oneshot(build_request(
                Method::POST,
                "/api/shared/providers/chat",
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
                    "/api/shared/control/pause",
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

    pub(super) fn logout_cookie(sessions: &Sessions, cookie: &str) -> String {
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
            "/api/shared/schedules",
            cleaned.clone(),
            entered.clone(),
        );

        let win1_app = app.clone();
        let win1_cookie = owner_a.clone();
        let inflight = tokio::spawn(async move {
            win1_app
                .oneshot(build_request(
                    Method::POST,
                    "/api/shared/schedules",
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
                    "/api/shared/schedules",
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
                "/api/shared/schedules",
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
    async fn an_account_signed_out_everywhere_is_refused_at_once_and_the_other_goes_on() {
        let _guard = crate::work::pause_test_guard().await;
        let sessions = Sessions::default();
        let captain = issue_cookie(&sessions, false, true);
        let headers = HeaderMap::from_iter([(header::HOST, "127.0.0.1:3000".parse().unwrap())]);
        let crew = Principal {
            id: "u-crew".into(),
            name: "Leo".into(),
            email: "leo@example.test".into(),
            owner: false,
        };
        let raw = (sessions.context(&headers, false).begin)(crew).unwrap();
        let cookie = raw.split(';').next().unwrap().to_owned();
        let cleaned = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(tokio::sync::Notify::new());
        let app = slow_guarded_app(
            sessions.clone(),
            "/api/shared/notes",
            cleaned.clone(),
            entered.clone(),
        );
        let ask = |cookie: &str| {
            let request = build_request(Method::GET, "/api/shared/notes", false, Some(cookie));
            app.clone().oneshot(request)
        };
        let request = build_request(Method::POST, "/api/shared/notes", false, Some(&cookie));
        let inflight = tokio::spawn(app.clone().oneshot(request));
        entered.notified().await;

        sessions.end_account("u-crew", None);

        let res = tokio::time::timeout(Duration::from_secs(1), inflight)
            .await
            .expect("the request under way is cut")
            .unwrap()
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert!(cleaned.load(Ordering::SeqCst));
        assert_eq!(
            ask(&cookie).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(ask(&captain).await.unwrap().status(), StatusCode::OK);
    }

    #[test]
    fn ending_an_account_keeps_the_sign_in_the_request_came_with() {
        let sessions = Sessions::default();
        let leo = Principal {
            id: "u-crew".into(),
            name: "Leo".into(),
            email: "leo@example.test".into(),
            owner: false,
        };
        let sign_in = |remote| {
            let begin = sessions.context(&HeaderMap::new(), remote).begin;
            let cookie = (begin)(leo.clone()).unwrap();
            let token = cookie.split(['=', ';']).nth(1).unwrap();
            let key: Token = Sha256::digest(token.as_bytes()).into();
            key
        };
        let (here, away) = (sign_in(false), sign_in(true));
        sessions.end_account("u-crew", Some(away));
        let live = lock_live(&sessions.live);
        assert!(live.contains_key(&away) && !live.contains_key(&here));
    }

    #[tokio::test]
    async fn an_answer_still_being_read_ends_with_its_session() {
        let _guard = crate::work::pause_test_guard().await;
        let sessions = Sessions::default();
        let cookie = issue_cookie(&sessions, false, true);
        // As a phone's screen: the answer is there at once and its body goes on.
        let endless = || async {
            Body::from_stream(futures_util::stream::pending::<
                Result<Vec<u8>, std::io::Error>,
            >())
        };
        let app = Router::new()
            .route("/api/shared/notes", get(endless))
            .layer(from_fn_with_state(
                Gate {
                    sessions: sessions.clone(),
                    external: false,
                    publication: app_core::access::Publication::default(),
                },
                guard,
            ));
        let request = build_request(Method::GET, "/api/shared/notes", false, Some(&cookie));
        let res = app.oneshot(request).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let mut read = tokio::spawn(axum::body::to_bytes(res.into_body(), 1024));
        let early = tokio::time::timeout(Duration::from_millis(100), &mut read).await;
        assert!(early.is_err(), "the body goes on while signed in");

        let _ = logout_cookie(&sessions, &cookie);

        let bytes = tokio::time::timeout(Duration::from_secs(1), read)
            .await
            .expect("the body ends with the session")
            .unwrap()
            .unwrap();
        assert!(bytes.is_empty());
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
            "/api/shared/providers/chat",
            cleaned.clone(),
            entered.clone(),
        );

        let cookie = owner.clone();
        let task = tokio::spawn(async move {
            app.oneshot(build_request(
                Method::POST,
                "/api/shared/providers/chat",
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
            "/api/shared/schedules",
            cleaned.clone(),
            entered.clone(),
        );

        let task_cookie = owner_cookie.clone();
        let inflight = tokio::spawn(async move {
            app.oneshot(build_request(
                Method::POST,
                "/api/shared/schedules",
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

    #[tokio::test]
    async fn the_same_address_keeps_sessions_after_a_reconnect_but_another_address_does_not() {
        let sessions = Sessions::default();
        let publication = app_core::access::Publication::new(443, None);
        publication.set(Some("https://app.example.test".into()));
        let gate = |remote: bool| {
            Router::new()
                .route("/api/shared/control", get(|| async { StatusCode::OK }))
                .layer(from_fn_with_state(
                    Gate {
                        sessions: sessions.clone(),
                        external: remote,
                        publication: publication.clone(),
                    },
                    guard,
                ))
        };
        // Sign in the way the login route does: through the access of a request at the address now.
        let sign_in = |remote: bool| {
            let host = if remote {
                "app.example.test"
            } else {
                "127.0.0.1:3000"
            };
            let mut h = HeaderMap::new();
            h.insert(header::HOST, host.parse().unwrap());
            let lease = remote.then(|| publication.origin()).flatten();
            let (access, _) = sessions.context_with_token(&h, lease);
            let raw = (access.begin)(Principal {
                id: if remote { "crew-1" } else { "captain" }.into(),
                name: "Someone".into(),
                email: "user@example.test".into(),
                owner: !remote,
            })
            .unwrap();
            raw.split(';').next().unwrap().to_owned()
        };
        let status = |remote: bool, cookie: String| {
            let app = gate(remote);
            let request = build_request(Method::GET, "/api/shared/control", remote, Some(&cookie));
            async move { app.oneshot(request).await.unwrap().status() }
        };
        let old = sign_in(true);
        let local = sign_in(false);
        assert_eq!(status(true, old.clone()).await, StatusCode::OK);

        publication.set(None);
        assert_eq!(status(true, old.clone()).await, StatusCode::FORBIDDEN);
        assert_eq!(status(false, local.clone()).await, StatusCode::OK);

        publication.set(Some("https://app.example.test".into()));
        assert_eq!(status(true, old.clone()).await, StatusCode::OK);
        publication.set(Some("https://other.example.test".into()));
        assert_eq!(status(true, old).await, StatusCode::FORBIDDEN);
        publication.set(Some("https://app.example.test".into()));
        let fresh = sign_in(true);
        assert_eq!(status(true, fresh).await, StatusCode::OK);
        assert_eq!(status(false, local).await, StatusCode::OK);
    }
}
