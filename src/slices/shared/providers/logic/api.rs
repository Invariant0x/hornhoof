//! The registry serialises profile changes. Each live turn has a separate
//! (profile, agent) reservation, which terminal reads can observe concurrently.
#[path = "account.rs"]
mod account;
#[path = "antigravity.rs"]
mod antigravity;
#[path = "attachments.rs"]
mod attachments;
mod capacity;
#[path = "chat.rs"]
mod chat;
#[path = "claude.rs"]
mod claude;
#[path = "client_api.rs"]
mod client_api;
#[path = "client_trial.rs"]
mod client_trial;
#[path = "client_turn.rs"]
mod client_turn;
#[path = "client_update.rs"]
mod client_update;
#[path = "clients.rs"]
mod clients;
#[path = "codex.rs"]
mod codex;
#[path = "console.rs"]
mod console;
#[path = "failure.rs"]
mod failure;
#[path = "fleet.rs"]
mod fleet;
#[path = "lane.rs"]
mod lane;
#[path = "limits_cache.rs"]
mod limits_cache;
#[path = "login.rs"]
mod login;
#[path = "machine.rs"]
mod machine;
#[path = "mirror.rs"]
mod mirror;
#[path = "native.rs"]
mod native;
#[path = "options.rs"]
mod options;
#[path = "profiles.rs"]
mod profiles;
pub(super) use profiles::forget_ship;
/// The bridge of this server, for `end_lines`.
static SERVING: std::sync::OnceLock<std::sync::Weak<Bridge>> = std::sync::OnceLock::new();
/// The ship put this computer out: its lines end before their work is taken and their sign-ins go.
pub(super) async fn end_lines() {
    if let Some(state) = SERVING.get().and_then(std::sync::Weak::upgrade) {
        state.end_lines().await;
    }
}
pub(super) async fn leave_task(task: &str) -> Result<(), &'static str> {
    lane::package_in::leave(task).await
}
#[path = "rates.rs"]
mod rates;
mod replay;
#[path = "reply_schema.rs"]
mod reply_schema;
#[path = "runtime.rs"]
mod runtime;
#[path = "session.rs"]
mod session;
#[path = "setup.rs"]
mod setup;
#[path = "setup_token.rs"]
mod setup_token;
#[path = "staging.rs"]
mod staging;
#[path = "tags.rs"]
mod tags;
#[path = "task_copy.rs"]
mod task_copy;
#[path = "threshold.rs"]
mod threshold;
#[path = "tokens.rs"]
mod tokens;
#[path = "trial_model.rs"]
mod trial_model;
#[path = "usage.rs"]
mod usage;
#[path = "vault_line.rs"]
mod vault_line;

// F54: decisions only the owner takes in a CLI's own screen (consent, trust, sign-in).
#[path = "consent.rs"]
mod consent;

use app_core::{
    activity::{self, State as ActivityState},
    pause,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{RawQuery, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

#[derive(Default)]
struct Provider {
    login: login::Login,
    draft: Option<profiles::Draft>,
}
impl Provider {
    fn staged(&self, id: Option<&str>) -> bool {
        self.draft.as_ref().is_some_and(|d| d.matches(id))
    }
    fn discard(&mut self, id: Option<&str>) {
        if self.staged(id) {
            self.draft = None
        }
    }
    /// The answer to the screen, and whether the attempt or the check ended `connected`.
    async fn finish(
        &mut self,
        target: &profiles::Target,
        runtime: &runtime::Runtime,
    ) -> (Response, bool) {
        let result = self.login.poll(target, runtime).await;
        let status = result.as_ref().ok().and_then(|v| v["status"].as_str());
        let connected = status == Some("connected");
        match status {
            Some("connected") => {
                if let Err(e) = profiles::confirm(&target.id, &mut self.draft) {
                    return (upstream(e), false);
                }
            }
            Some("waiting") => {}
            _ => {
                self.discard(Some(&target.id));
            }
        }
        (outcome(result), connected)
    }
}
#[derive(Default)]
struct Bridge {
    reset_versions: tokio::sync::Mutex<std::collections::BTreeMap<String, u64>>,
    /// The sign-in and profile state. A read of a pinned profile shares it for its profile lookup; a sign-in or a
    /// profile change holds it alone while it runs. A turn does not wait for it.
    auth: RwLock<Provider>,
    /// Shared by a turn from its profile's check to its reservation; held alone by what takes a sign-in away, so
    /// that none goes from under a turn. Nothing slow of a sign-in is done under it.
    removal: RwLock<()>,
    runtime: runtime::Runtime,
    codex: codex::Manager,
    hub: console::Hub,
    lanes: lane::Lanes,
    crew: mirror::Crew,
    mirrors: mirror::Mirrors,
    replays: replay::Replays,
    /// F45: the limits read from a provider CLI, one read per profile at a time, kept for a minute.
    limits: Arc<limits_cache::LimitsCache>,
    copies: task_copy::Copies,
    /// F69: the sessions of agents' lines that run on this machine for the server's fleet.
    fleet: runtime::fleet_chat::Sessions,
}
impl Bridge {
    #[cfg(test)]
    fn with_runtime(runtime: runtime::Runtime) -> Self {
        Self {
            runtime,
            ..Self::default()
        }
    }
    // Check before accepting an agent turn or opening the mirror as well as in the reconciliation loop.
    async fn reconcile_memory(&self, agent: &str) {
        let since = app_core::exclusion::memory_reset_at(agent);
        if since == 0 {
            return;
        }
        let mut versions = self.reset_versions.lock().await;
        if versions.get(agent).is_some_and(|&version| version >= since) {
            return;
        }
        self.codex.forget_agent(agent);
        self.hub.forget_agent(agent);
        self.lanes.revoke_agent_outside(agent, None).await;
        self.runtime.forget_agent(agent).await;
        self.mirrors.close_agent(agent).await;
        versions.insert(agent.to_owned(), since);
    }
    /// Lines and terminals nobody has used for long end; one with a reply running never does.
    async fn reap_lines(&self) {
        self.lanes.reap().await;
        self.codex
            .reap(std::time::Instant::now(), &session::codex_bin())
            .await;
        self.runtime.reap(std::time::Instant::now()).await;
    }
    /// The server stops, or the ship put this computer out: every line ends here, all at once.
    async fn end_lines(&self) {
        let fleet = self.fleet.end_all();
        tokio::join!(
            self.lanes.end_all(),
            self.codex.end_all(),
            self.runtime.shutdown(),
            async {
                for runtime in fleet {
                    runtime.shutdown().await;
                }
            }
        );
    }
    /// Live access of members excluded from the crew ends: their lanes and rooms are stopped.
    async fn stop_excluded(&self) {
        for agent in app_core::exclusion::excluded() {
            self.codex.forget_agent(&agent);
            self.codex.end_left(&agent);
            self.runtime.forget_agent(&agent).await;
            self.runtime.end_left(&agent);
        }
        self.lanes.revoke_excluded().await;
    }
    /// A member whose assignment moved to another profile (or to none) loses the lines of the old one
    /// at once, not after the idle time. The lines of the profile the member has now stay as they are.
    async fn close_old_lines(&self, crew: &Value) {
        for (agent, profile) in assigned_profiles(crew) {
            self.reconcile_memory(&agent).await;
            self.codex.forget_agent_outside(&agent, profile.as_deref());
            self.runtime
                .forget_agent_outside(&agent, profile.as_deref())
                .await;
            // The native lines of the F66 mirror end the same way.
            self.lanes
                .revoke_agent_outside(&agent, profile.as_deref())
                .await;
        }
    }
    fn clear(&self, id: &str) {
        self.limits.forget(id);
        self.hub.forget(id);
        self.lanes.revoke_profile_later(id);
        self.codex.forget(id);
    }
    /// The subscription goes (deleted, signed out, moved away): unlike a new sign-in, it takes along what its
    /// agents left running.
    fn take_away(&self, id: &str) {
        self.clear(id);
        self.lanes.end_left(id);
        self.codex.end_left_profile(id);
    }
}
type Shared = Arc<Bridge>;

/// Each agent of the crew with the profile its subscription has now.
fn assigned_profiles(crew: &Value) -> Vec<(String, Option<String>)> {
    let subscriptions = crew["subscriptions"].as_array();
    let profile_of = |subscription: &str| {
        subscriptions
            .into_iter()
            .flatten()
            .find(|s| s["id"].as_str() == Some(subscription))
            .and_then(|s| s["profileId"].as_str())
            .filter(|p| !p.trim().is_empty())
            .map(str::to_owned)
    };
    crew["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["kind"].as_str() == Some("agent"))
        .filter_map(|m| {
            let id = m["id"].as_str()?.to_owned();
            let profile = m["subscriptionId"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(profile_of);
            Some((id, profile))
        })
        .collect()
}

/// A request carries the letter, what the screen shows of it and the latest turns, all of it escaped.
const MAX_BODY: usize = 4 * runtime::filters::PROMPT_BYTES;
/// F69: the most a fleet machine's request for a turn may be, on its port (facts.rs) and its route. It is the
/// screen's request, at most MAX_BODY, with the machine's point put into it. What goes to the model is still bounded by PROMPT_BYTES.
pub(super) const FLEET_BODY: usize = 2 * MAX_BODY;
const MAX_MESSAGE: usize = runtime::filters::PROMPT_BYTES;
const MAX_HISTORY: usize = 20;
const MAX_TEXT: usize = MAX_MESSAGE;
const MAX_HISTORY_TOTAL: usize = 32_000;
const MAX_ERROR: usize = 300;
const LAUNCH_HEADROOM_BYTES: u64 = 4 * 1024 * 1024;

/// How often the server looks again at who was excluded from the crew.
const RECONCILE: std::time::Duration = std::time::Duration::from_millis(1500);

pub(super) fn router() -> Router {
    // Codex seam: a `codex_api` task's line gets the runtime's access, its gateway.
    let state: Shared = Arc::new(Bridge {
        codex: codex::Manager::with_access(runtime::codex_task_access),
        limits: limits_cache::shared(),
        ..Bridge::default()
    });
    let _ = SERVING.set(Arc::downgrade(&state));
    // F96: a version on trial refreshes no sign-in and closes no line before it is ready.
    let started_with = state.clone();
    app_platform::ports::update::after_ready(move || {
        let state = started_with;
        if tokio::runtime::Handle::try_current().is_ok() {
            // Before any line of this server: what an earlier one left goes.
            state.runtime.sweep_left();
            staging::sweep();
            // F72: the time since which this installation marks its turns is written at its first start.
            state.replays.marking_since();
            let weak = Arc::downgrade(&state);
            tokio::spawn(keep_lines(weak, app_platform::work::stopping::watch()));
        }
        client_api::keep_current(&state);
    });
    routes(state)
}

/// The tasks the board says are done or cancelled.
fn finished_tasks(board: &Value) -> std::collections::HashSet<String> {
    board["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| matches!(t["status"].as_str(), Some("done" | "cancelled")))
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .collect()
}

/// The server's own round over the lines: once at start, then on a short cycle, until the server stops and
/// every line is ended.
async fn keep_lines(
    weak: std::sync::Weak<Bridge>,
    mut stopping: tokio::sync::watch::Receiver<bool>,
) {
    let mut over = app_platform::storage::over_limit();
    let mut relieved = None;
    // An exclusion made while the server was down or by another slice takes effect within a moment.
    loop {
        let Some(state) = weak.upgrade() else { return };
        // F69: folders that a fleet machine's sessions left.
        let fleet = state.clone();
        let _ = tokio::task::spawn_blocking(move || fleet.fleet.tidy()).await;
        state.stop_excluded().await;
        let (crew, board) = tokio::task::spawn_blocking(|| {
            let read =
                app_platform::documents::read_records(&["shared/crew", "shared/assignments"]);
            let of = |name| read.as_ref().and_then(|r| r.values.get(name).cloned());
            (of("shared/crew"), of("shared/assignments"))
        })
        .await
        .unwrap_or_default();
        if let Some(board) = board {
            state.lanes.end_finished(&finished_tasks(&board)).await;
        }
        // A crew that could not be read ends no line.
        if let Some(crew) = crew {
            state.lanes.stop_unassigned(&crew).await;
            state.close_old_lines(&crew).await;
        }
        state.reap_lines().await;
        // A test keeps its lines whatever the machine that runs it has free.
        if !cfg!(test) {
            let free = app_platform::memory::free();
            capacity::relieve(&capacity::all(), free, &mut relieved).await;
        }
        drop(state);
        // Once after each check of the disk, not on every round.
        if over.has_changed().unwrap_or(false) && over.borrow_and_update().bytes > 0 {
            let _ = tokio::task::spawn_blocking(client_api::drop_former).await;
        }
        tokio::select! {
            () = tokio::time::sleep(RECONCILE) => {}
            _ = stopping.wait_for(|stopping| *stopping) => break,
        }
    }
    if let Some(state) = weak.upgrade() {
        state.end_lines().await;
    }
}

fn routes(state: Shared) -> Router {
    let guarded = Router::new()
        .route("/login", post(start_login))
        .route("/login/check", post(check_login))
        .route("/login/code", post(confirm_login))
        .route("/cancel", post(cancel))
        .route("/chat", post(chat_route))
        .route("/hand-in-again", post(hand_in_again))
        .route("/session", post(session_info))
        // F73: the duty engineer's look and key: the same handler, by the port that carries the owner.
        .route("/screen", post(session_info))
        .route("/profiles", get(profiles_list).post(profiles_change))
        .route("/rates", get(rates_read))
        .route("/tokens", get(tokens_read))
        .route("/models", get(models_read))
        .route("/client-versions", get(client_api::versions))
        .route("/update-client", post(client_api::update))
        .route_layer(middleware::from_fn(guard));
    guarded.with_state(state)
}

async fn guard(req: Request, next: Next) -> Response {
    // From outside the platform's gate has matched Host and Origin against the published address already, and lets
    // through only the routes this slice opens.
    let published = req.extensions().get::<app_core::access::Access>();
    if let Err(message) = check(req.headers(), published.is_some_and(|a| a.external)) {
        return fail(StatusCode::FORBIDDEN, message);
    }
    next.run(req).await
}

fn check(headers: &HeaderMap, published: bool) -> Result<(), &'static str> {
    let marker = headers.get("x-hornhoof").and_then(|v| v.to_str().ok());
    if marker != Some("bridge") {
        return Err("Request refused: no X-Hornhoof header");
    }
    if headers.get_all(header::HOST).iter().count() != 1 {
        return Err("Request refused: exactly one Host header is required");
    }
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .ok_or("Request refused: invalid Host")?;
    if !published && !local_authority(host) {
        return Err("Request refused: only a local address is allowed");
    }
    let origins = headers.get_all(header::ORIGIN).iter().count();
    if origins > 1 {
        return Err("Request refused: several Origin headers");
    }
    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin = origin
            .to_str()
            .map_err(|_| "Request refused: invalid Origin")?;
        let authority = origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .ok_or("Request refused: invalid Origin")?;
        if !authority.eq_ignore_ascii_case(host) {
            return Err("Request refused: Origin does not match Host");
        }
    }
    Ok(())
}

fn local_authority(authority: &str) -> bool {
    let (name, port) = if let Some(rest) = authority.strip_prefix("[::1]") {
        ("[::1]", rest)
    } else {
        match authority.find(':') {
            Some(i) => (&authority[..i], &authority[i..]),
            None => (authority, ""),
        }
    };
    let port_ok = port.is_empty()
        || port.strip_prefix(':').is_some_and(|p| {
            !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit())
        });
    port_ok && (name == "[::1]" || name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
}

fn fail(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

/// The one answer of every slice to work asked for or cut short by a company pause.
fn paused_response() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "error": pause::REFUSED_MESSAGE, "code": pause::REFUSED_CODE })),
    )
        .into_response()
}

/// The pause cut a model call that had begun: same code, `started: true`, and its own text.
fn paused_started_response() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": pause::REFUSED_STARTED_MESSAGE,
            "code": pause::REFUSED_CODE,
            "started": true,
        })),
    )
        .into_response()
}

/// The machine code of a refusal while the provider state is taken (`busy`).
const BUSY_CODE: &str = "busy";

/// What a read of a pinned profile holds of the provider state, for the moment of its profile lookup: shared
/// with any other read, refused only while a sign-in or a profile change runs.
fn read_state(state: &Bridge) -> Option<RwLockReadGuard<'_, Provider>> {
    state.auth.try_read().ok()
}

/// What a sign-in or a profile change holds of the provider state while it runs: alone.
fn change_state(state: &Bridge) -> Option<RwLockWriteGuard<'_, Provider>> {
    state.auth.try_write().ok()
}

fn busy() -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({ "error": "An operation is already running, try again later", "code": BUSY_CODE })),
    )
        .into_response()
}

fn clip(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn upstream(error: String) -> Response {
    let message = clip(error.trim(), MAX_ERROR);
    if message.is_empty() {
        fail(StatusCode::BAD_GATEWAY, "Provider error")
    } else {
        fail(StatusCode::BAD_GATEWAY, message)
    }
}

fn outcome(result: Result<Value, String>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(error) => upstream(error),
    }
}

async fn read_object(body: Body) -> Result<Value, Response> {
    read_object_within(body, MAX_BODY).await
}

async fn read_object_within(body: Body, most: usize) -> Result<Value, Response> {
    let bytes = axum::body::to_bytes(body, most)
        .await
        .map_err(|_| fail(StatusCode::PAYLOAD_TOO_LARGE, "The request is too large"))?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| fail(StatusCode::BAD_REQUEST, "Invalid JSON"))?;
    if !value.is_object() {
        return Err(fail(StatusCode::BAD_REQUEST, "A JSON object is expected"));
    }
    Ok(value)
}

enum Operation {
    Start,
    Check,
    Confirm(String),
    Cancel,
}

/// `named`: the call of another installation (a machine of the fleet asked by its server) signs into the profile it
/// names; this computer's own screen signs into the selected one.
async fn operate(state: Shared, mut value: Value, mut task: Operation, named: bool) -> Response {
    if let Operation::Confirm(ref mut code) = task {
        let Some(Value::String(input)) = value.as_object_mut().and_then(|o| o.remove("code"))
        else {
            return fail(StatusCode::BAD_REQUEST, "Enter the confirmation code");
        };
        *code = input;
    }
    let scope = match login::Ticket::parse(value) {
        Ok(scope) => scope,
        Err(message) => return fail(StatusCode::BAD_REQUEST, message),
    };
    // A form can unmount while the CLI is starting. Only a scoped
    // cancellation waits for that bounded handshake to finish.
    let mut provider = if matches!(task, Operation::Cancel) && scope.is_some() {
        state.auth.write().await
    } else {
        let Some(guard) = change_state(&state) else {
            return busy();
        };
        guard
    };
    if provider.login.pending() && !provider.login.matches(scope.as_ref()) {
        return busy();
    }
    let expected = scope.as_ref().map(|t| t.expected_profile.as_str());
    if matches!(task, Operation::Cancel) {
        provider.login.cancel().await;
        provider.discard(expected);
        if let Some(id) = expected {
            state.limits.forget(id);
        }
        return Json(json!({ "status": "offline" })).into_response();
    }
    let staged = provider.staged(expected);
    if !provider.login.pending() && matches!(task, Operation::Check) && scope.is_some() {
        // The attempt is over and may be asked again: its answer was lost on the way. A profile that was there
        // before stays confirmed through a failed attempt, and a sign-in can end well and not be saved.
        let connected = expected.is_some_and(|id| profiles::confirmed(id).is_ok())
            && provider.login.connected(scope.as_ref());
        return Json(if connected {
            json!({"status":"connected"})
        } else {
            provider.login.failure(scope.as_ref())
        })
        .into_response();
    }
    let selected = if staged && (provider.login.pending() || matches!(task, Operation::Start)) {
        provider.draft.as_mut().expect("scoped draft").target()
    } else {
        profiles::target(expected.filter(|_| named))
    };
    let Ok(target) = selected else {
        provider.discard(expected);
        if expected.is_some_and(|id| !profiles::exists(id)) {
            return fail(StatusCode::NOT_FOUND, profiles::GONE);
        }
        return upstream("The profile is unavailable".into());
    };
    if scope
        .as_ref()
        .is_some_and(|s| s.expected_profile != target.id)
    {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "The active profile has changed", "code": "profile_changed" })),
        )
            .into_response();
    }
    // A sign-in does not wait for a client the image does not hold: it says the client is coming and is asked again.
    let client = clients::Client::of_profile(&target.kind);
    if matches!(task, Operation::Start) && client_api::missing(client) {
        return client_api::coming(client);
    }
    if let Operation::Confirm(code) = task {
        if scope.is_none()
            || !matches!(target.kind.as_str(), "claude" | "antigravity")
            || !provider.login.pending()
        {
            return fail(StatusCode::CONFLICT, "The sign-in is already finished");
        }
        // The account of the profile is about to change: what was read for the old one is not kept.
        state.limits.forget(&target.id);
        return match provider.login.confirm(code) {
            Ok(_) => Json(json!({"status":"submitted"})).into_response(),
            Err(_) => fail(StatusCode::BAD_REQUEST, "Check the sign-in code"),
        };
    }
    if provider.login.pending() || matches!(task, Operation::Check) {
        let attempt = provider.login.pending();
        let (answer, connected) = provider.finish(&target, &state.runtime).await;
        // Only the end of an attempt (connected, failed, expired) leaves the profile with another account or
        // none, so that its stored limits are the old one's. A plain status read (no attempt) and a poll of an
        // attempt still waiting end nothing and keep them.
        if attempt && !provider.login.pending() {
            state.limits.forget(&target.id);
            // A running lane got its sign-in at its start. The next turn or terminal starts a new one with
            // the new sign-in; the chat sends it the conversation so far. A failed or given up attempt
            // leaves the old sign-in in place, and its lanes at work.
            if connected {
                state.lanes.renew_profile(&target.id).await;
            }
        }
        return answer;
    }
    if state.hub.busy(&target.id) {
        return busy();
    }
    // A profile written down as signed out may still hold the old credentials, which its client takes for a
    // sign-in: the button signs in anew.
    let closed = profiles::signed_out(&target.id) && !runtime::keeps(&target.kind);
    let connected = if staged || closed {
        Ok(false)
    } else {
        session::signed_in(&target, &state.runtime).await
    };
    match connected {
        Ok(true) => match profiles::set_connected(&target.id, true) {
            Ok(()) => Json(json!({ "status": "connected" })).into_response(),
            Err(e) => upstream(e),
        },
        Ok(false) => {
            if pause::is_paused() {
                return paused_response();
            }
            if !staged {
                // From here no turn takes the profile; one taken while its client was asked keeps it.
                let _turns = state.removal.write().await;
                if state.hub.busy(&target.id) {
                    return busy();
                }
                if let Err(e) = profiles::set_connected(&target.id, false) {
                    return upstream(e);
                }
            }
            state.clear(&target.id);
            let response = provider.login.start(&target, scope).await;
            if let Some(deadline) = provider.login.deadline() {
                // Also release an already-verified but abandoned staging
                // directory if the browser disappears before the next poll.
                let weak = Arc::downgrade(&state);
                tokio::spawn(async move {
                    tokio::time::sleep_until(deadline).await;
                    if let Some(state) = weak.upgrade() {
                        let mut provider = state.auth.write().await;
                        if provider.login.deadline() == Some(deadline) {
                            provider.login.expire().await;
                            provider.discard(Some(&target.id));
                        }
                    }
                });
            } else {
                provider.discard(Some(&target.id));
            }
            outcome(response)
        }
        Err(error) => upstream(error),
    }
}

type Lent = Option<axum::Extension<app_core::access::Delegated>>;

async fn login_action(state: Shared, lent: Lent, body: Body, task: Operation) -> Response {
    match read_object(body).await {
        Ok(value) => operate(state, value, task, lent.is_some()).await,
        Err(e) => e,
    }
}

async fn start_login(State(state): State<Shared>, lent: Lent, body: Body) -> Response {
    login_action(state, lent, body, Operation::Start).await
}
async fn check_login(State(state): State<Shared>, lent: Lent, body: Body) -> Response {
    login_action(state, lent, body, Operation::Check).await
}
async fn confirm_login(State(state): State<Shared>, lent: Lent, body: Body) -> Response {
    login_action(state, lent, body, Operation::Confirm(String::new())).await
}
async fn cancel(State(state): State<Shared>, lent: Lent, body: Body) -> Response {
    login_action(state, lent, body, Operation::Cancel).await
}

fn rate_profile(headers: &HeaderMap) -> Option<&str> {
    let mut fields = headers.get_all("x-hornhoof-profile").iter();
    let id = fields.next()?.to_str().ok()?;
    (fields.next().is_none() && profiles::safe_id(id)).then_some(id)
}

/// `?behind`: the page asks with nobody at the figures.
fn looked(query: Option<&str>) -> bool {
    query != Some("behind")
}

async fn rates_read(
    State(state): State<Shared>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let looked = looked(query.as_deref());
    let Some(requested) = rate_profile(&headers) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid profile");
    };
    // A restored profile nobody has probed is probed now, by the list's own check (no limits are read for it).
    // A download that failed shows as the profile that is still not known.
    let _ = profiles::settle(requested, &state.runtime).await;
    let Some(provider) = read_state(&state) else {
        return busy();
    };
    // Only a confirmed profile: a draft starts no client to read limits.
    let Ok(target) = profiles::confirmed(requested) else {
        let why = match profiles::signed_out(requested) {
            true => usage::without("signed_out"),
            false => usage::unavailable(),
        };
        return Json(why).into_response();
    };
    // This query is pinned to an immutable profile ID. A background usage
    // read must not block connecting another profile or talking to its agent.
    drop(provider);
    // Figures of an earlier read are shown at once, and the CLI is read behind them.
    if let Some(stored) = state.limits.stored(requested) {
        let stored = threshold::told(&state.limits, requested, stored);
        let (state, id) = (state.clone(), requested.to_owned());
        tokio::spawn(async move {
            let limits = &state.limits;
            limits.from(&id, &target, &state.runtime, looked).await
        });
        return Json(stored).into_response();
    }
    // One CLI read per profile at a time, kept for a while, two profiles at once at most (limits_cache).
    let limits = &state.limits;
    let read = limits
        .from(requested, &target, &state.runtime, looked)
        .await;
    Json(threshold::told(&state.limits, requested, read)).into_response()
}

fn no_models() -> Value {
    json!({ "models": [], "available": false })
}

async fn models_read(State(state): State<Shared>, headers: HeaderMap) -> Response {
    let Some(requested) = rate_profile(&headers) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid profile");
    };
    let Some(provider) = read_state(&state) else {
        return busy();
    };
    // Only the exact confirmed profile is queried: no fallback to the active one.
    let Ok(target) = profiles::confirmed(requested) else {
        return Json(no_models()).into_response();
    };
    // The query is pinned to an immutable profile ID and must not block sign-in.
    drop(provider);
    Json(listed(&target).await).into_response()
}

/// The models a confirmed profile names, or the answer that none are known.
async fn listed(target: &profiles::Target) -> Value {
    let data = match target.kind.as_str() {
        "plan" => rates::models(target).await,
        "antigravity" => native::query_antigravity(target, true).await,
        "claude" => Some(json!({ "models": lane::assignment::claude_listed() })),
        _ => None,
    };
    let listed = data.filter(|d| d["models"].as_array().is_some_and(|m| !m.is_empty()));
    // F46 v2: the levels each model takes, for the effort a chat and a card are given.
    if let Some(models) = &listed {
        lane::assignment::remember_catalog(&target.id, models);
    }
    listed.unwrap_or_else(no_models)
}

/// `models` for another slice (operations.rs): the same answer as the route, on a thread and runtime of its
/// own, since an operation is synchronous and may be called from anywhere.
pub(super) fn models_of(profile: &str) -> Value {
    let Ok(target) = profiles::confirmed(profile) else {
        return no_models();
    };
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_or_else(|_| no_models(), |rt| rt.block_on(listed(&target)))
            })
            .join()
            .unwrap_or_else(|_| no_models())
    })
}

/// What the profile spent in tokens: the journals are read on from their marks now, `since` is the viewer's
/// midnight. A first reading of a long history goes on behind an answer that says so.
async fn tokens_read(State(state): State<Shared>, headers: HeaderMap) -> Response {
    let Some(requested) = rate_profile(&headers) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid profile");
    };
    // A header, as the profile: a paired computer is asked with no query.
    let since = headers
        .get("x-hornhoof-since")
        .and_then(|v| v.to_str().ok());
    let Some(since) = since.and_then(|s| s.parse::<u64>().ok()) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid time");
    };
    let Some(provider) = read_state(&state) else {
        return busy();
    };
    let Ok(target) = profiles::confirmed(requested) else {
        return Json(json!({ "available": false, "unread": true })).into_response();
    };
    drop(provider);
    let (home, kind) = (target.home.clone(), target.kind.clone());
    let reading = tokio::task::spawn_blocking(move || tokens::catch_up(&home, &kind));
    let counting = tokio::time::timeout(std::time::Duration::from_secs(3), reading)
        .await
        .is_err();
    let mut report = tokens::report(&target.home, &target.kind, since);
    if counting {
        report["counting"] = Value::Bool(true);
    }
    Json(report).into_response()
}

async fn profiles_list(State(state): State<Shared>) -> Response {
    let Some(_lock) = change_state(&state) else {
        return busy();
    };
    outcome(profiles::list(&state.runtime).await)
}

async fn profiles_change(
    State(state): State<Shared>,
    delegated: Option<axum::Extension<app_core::access::Delegated>>,
    body: Body,
) -> Response {
    let value = match read_object(body).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if matches!(value["action"].as_str(), Some("take" | "put" | "drop")) {
        return move_sign_in(&state, delegated.is_some(), &value).await;
    }
    if matches!(value["action"].as_str(), Some("spent" | "add-spent")) {
        return move_spent(delegated.is_some(), &value).await;
    }
    if let Err(message) = validate_profile(&value) {
        return fail(StatusCode::BAD_REQUEST, message);
    }
    let Some(mut provider) = change_state(&state) else {
        return busy();
    };
    if provider.login.pending() {
        return busy();
    }
    // A sign-in that leaves, with its profile or without: never under a turn of its own.
    let leaves = matches!(value["action"].as_str(), Some("delete" | "sign-out"));
    let left = leaves.then(|| value["id"].as_str().unwrap_or_default());
    let _turns = match left {
        Some(_) => Some(state.removal.write().await),
        None => None,
    };
    if left.is_some_and(|id| state.hub.busy(id)) {
        return busy();
    }
    let mut catalog = match profiles::change(
        &value,
        &mut provider.draft,
        &state.runtime,
        delegated.is_some(),
    )
    .await
    {
        Ok(catalog) => catalog,
        Err(error) if error == profiles::DELEGATED_DENIED => {
            return fail(StatusCode::FORBIDDEN, error);
        }
        Err(error) if error == profiles::GONE => return fail(StatusCode::NOT_FOUND, error),
        Err(error) => return upstream(error),
    };
    if let Some(id) = left {
        state.take_away(id)
    }
    if value["action"] == "add" && value["kind"].as_str().is_some_and(runtime::keeps) {
        let mut draft = provider.draft.take();
        let Some(candidate) = draft.as_mut() else {
            return fail(StatusCode::INTERNAL_SERVER_ERROR, "Missing profile");
        };
        let Ok(target) = candidate.target() else {
            return fail(StatusCode::INTERNAL_SERVER_ERROR, "Storage is unavailable");
        };
        let configured = state
            .runtime
            .call(&target, "setup", "configure", setup::settings(&value))
            .await;
        match configured {
            Ok(data) if data["connected"] == true => {
                if let Some(window) = data["window"].as_u64() {
                    catalog["window"] = json!(window);
                }
            }
            Ok(_) => return fail(StatusCode::BAD_GATEWAY, "Connection unverified"),
            Err(status) => return fail(status, "Model configuration failed"),
        }
        if profiles::confirm(&target.id, &mut draft).is_err() {
            let _ = state
                .runtime
                .call(&target, "setup", "forget", json!({}))
                .await;
            return fail(StatusCode::INTERNAL_SERVER_ERROR, "Failed to save profile");
        }
    }
    Json(catalog).into_response()
}

/// F97: what a moved subscription spent is read where it was (`spent`) and added where it lives (`add-spent`).
/// A line at work is no hindrance: the sums have their own lock.
async fn move_spent(delegated: bool, value: &Value) -> Response {
    if !delegated {
        return fail(StatusCode::FORBIDDEN, profiles::DELEGATED_DENIED);
    }
    let adding = value["action"] == "add-spent";
    let Ok(target) = profiles::target(Some(value["id"].as_str().unwrap_or_default())) else {
        // A profile that is gone has nothing to give, and nothing can be added to it yet.
        return match adding {
            false => Json(json!({ "spent": {} })).into_response(),
            true => busy(),
        };
    };
    let told = serde_json::from_value(value["spent"].clone());
    let done = tokio::task::spawn_blocking(move || match adding {
        false => tokens::give(&target.home, &target.kind).map(|spent| json!({ "spent": spent })),
        true => told
            .ok()
            .and_then(|told| tokens::take(&target.home, told).then(|| json!({}))),
    })
    .await
    .ok()
    .flatten();
    match done {
        Some(answer) => Json(answer).into_response(),
        None => busy(),
    }
}

/// F98: the sign-in of a profile leaves this installation or comes into it, on the owner's signed order only: what it
/// answers is the sign-in itself, which no browser may be given.
async fn move_sign_in(state: &Shared, delegated: bool, value: &Value) -> Response {
    if !delegated {
        return fail(StatusCode::FORBIDDEN, profiles::DELEGATED_DENIED);
    }
    let Some(provider) = change_state(state) else {
        return busy();
    };
    if provider.login.pending() {
        return busy();
    }
    let id = value["id"].as_str().unwrap_or_default();
    let _turns = state.removal.write().await;
    // `take` waits for the turns of the agent who moves (`""`: «+», which moves nobody): the page moves a sign-in
    // that rotates only with its last agent. An earlier ship's order names nobody and waits for everyone.
    let waits = match (value["action"].as_str(), value["agent"].as_str()) {
        (Some("take"), Some(agent)) => state.hub.busy_of(id, agent),
        _ => state.hub.busy(id),
    };
    if waits {
        return busy();
    }
    let done = match value["action"].as_str() {
        Some("take") => profiles::transfer::take(id, &state.runtime).await,
        Some("put") => profiles::transfer::put(value, &state.runtime)
            .await
            .map(|()| json!({"id": id})),
        _ => profiles::transfer::drop_sign_in(id, &state.runtime)
            .await
            .map(|()| json!({"id": id})),
    };
    if done.is_ok() {
        match value["action"].as_str() {
            Some("take") => {}
            Some("put") => state.clear(id),
            _ => state.take_away(id),
        }
    }
    match done {
        Ok(answer) => Json(answer).into_response(),
        Err(error) => {
            // What the person has to be told apart goes on as a code.
            let code = match error.as_str() {
                profiles::transfer::LOCAL_ADDRESS => "local-address",
                profiles::transfer::NOT_CONNECTED => "no-connection",
                profiles::transfer::KEY_REFUSED => "key-refused",
                _ => "",
            };
            let told = json!({"error": error, "code": code});
            (StatusCode::CONFLICT, Json(told)).into_response()
        }
    }
}

async fn session_info(
    State(state): State<Shared>,
    delegated: Option<axum::Extension<app_core::access::Delegated>>,
    access: Option<axum::Extension<app_core::access::Access>>,
    body: Body,
) -> Response {
    let value = match read_object(body).await {
        Ok(v) => v,
        Err(e) => return e,
    };
    // Who calls is the server's knowledge: a paired machine, the captain, or someone else.
    let owner = access.is_some_and(|axum::Extension(a)| a.user.as_ref().is_some_and(|u| u.owner));
    let caller = match (delegated.is_some(), owner) {
        (true, _) => mirror::Caller::Delegated,
        (false, true) => mirror::Caller::Owner,
        (false, false) => mirror::Caller::Other,
    };
    // Keystrokes answer with a machine code; the host words it.
    if matches!(value["action"].as_str(), Some("input" | "press")) {
        return match mirror::input(&state, value, caller).await {
            Ok(result) => Json(result).into_response(),
            Err((status, code)) => fail(status, code),
        };
    }
    match mirror::handle_with(&state, value, caller).await {
        Ok(result) => Json(result).into_response(),
        Err(status) => fail(status, "Session unavailable"),
    }
}

fn validate_profile(value: &Value) -> Result<(), &'static str> {
    let object = value.as_object().ok_or("A JSON object is expected")?;
    let action = object
        .get("action")
        .and_then(Value::as_str)
        .ok_or("The action field must be a string")?;
    let allowed: &[&str] = match action {
        "add" => &[
            "action", "kind", "name", "key", "protocol", "baseUrl", "model",
        ],
        "select" | "delete" | "sign-out" => &["action", "id"],
        "rename" => &["action", "id", "name"],
        _ => return Err("Unknown action"),
    };
    if object.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err("Extra fields in the request");
    }
    if action != "add" {
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .ok_or("The id field must be a string")?;
        if id.is_empty() || id.chars().count() > 64 {
            return Err("Invalid profile id");
        }
    }
    if action == "add" || action == "rename" {
        profiles::name_of(value)?;
    }
    if action == "add" {
        setup::validate(value)?;
    }
    Ok(())
}

/// The body of a chat request: the profile it names and the validated request.
async fn accept_chat(value: Value) -> Result<(String, Value), Response> {
    let expected = expected_profile(&value)
        .map_err(|message| fail(StatusCode::BAD_REQUEST, message))?
        .to_owned();
    let mut request =
        validate_chat(&value).map_err(|message| fail(StatusCode::BAD_REQUEST, message))?;
    // F91: the machine's own word that the task is the ship's.
    if value["received"] == true {
        request["received"] = json!(true);
    }
    if request["agentId"]
        .as_str()
        .is_some_and(app_core::exclusion::is_excluded)
    {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "The member is excluded from the crew",
        ));
    }
    Ok((expected, request))
}

/// The 409 of a repeat that gets no reply (`replay::MISMATCH`, `replay::UNKNOWN`): a code and no reason.
fn no_reply((code, error): (&str, &str)) -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({ "error": error, "code": code })),
    )
        .into_response()
}

/// A letter's request id: the model is never called twice for it. `Err` is the answer already
/// known (the kept reply, or busy while the first call runs).
fn begin_replay(
    state: &Shared,
    expected: &str,
    request: &Value,
) -> Result<Option<replay::Guard>, Response> {
    let Some(id) = request["requestId"].as_str() else {
        return Ok(None);
    };
    let agent = request["agentId"].as_str().unwrap_or("standalone");
    // Liza (R6, 4): the stored letter's task and turn must be this one's too.
    let task = request["taskId"].as_str();
    let letter = replay::Letter::of(task, task.map(|_| "work"));
    match state
        .replays
        .begin_letter(replay::key(expected, agent, id), letter)
    {
        replay::Begin::Done(reply) => Err(Json(json!({"reply":reply})).into_response()),
        replay::Begin::Running => Err(busy()),
        replay::Begin::Mismatch => Err(no_reply(replay::MISMATCH)),
        replay::Begin::Unknown => Err(no_reply(replay::UNKNOWN)),
        replay::Begin::Fresh(guard) => Ok(Some(guard)),
    }
}

/// The profile this request works with, checked against what the request asks of it.
fn chat_target(expected: &str, request: &Value) -> Result<profiles::Target, Response> {
    // An assigned profile is selected by ID for this request only. The
    // last tab that happened to change the wizard must never take its place.
    // Only a confirmed one: a draft or an unfinished sign-in is not a profile to talk to.
    // No such sign-in here is the owner's to make (F69): a bare 409 would read as a busy line.
    let Ok(target) = profiles::confirmed(expected) else {
        let body = json!({"error": "owner_action_required", "kind": "login"});
        return Err((StatusCode::CONFLICT, Json(body)).into_response());
    };
    if target.kind == "claude" {
        if let Err(e) = claude::options(request) {
            return Err(fail(StatusCode::BAD_REQUEST, e));
        }
    } else if matches!(target.kind.as_str(), "plan" | "api")
        && request["model"].as_str().is_some_and(|m| !codex_model(m))
    {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Model does not match profile",
        ));
    }
    Ok(target)
}

/// Room in the storage and the profile's request allowance, checked before the model is asked and paid
/// for. `Err` is the answer that ends the request. No sign-in is asked about: a client that has lost it says
/// so itself, in its screen or in the turn's failure.
async fn chat_allowed(
    state: &Shared,
    target: &profiles::Target,
    agent: &str,
    pause_gen: u64,
) -> Result<(), Response> {
    if pause::paused_since(pause_gen) {
        activity::report(agent, ActivityState::Cancelled);
        return Err(paused_response());
    }
    if !runtime::handles(&target.kind) {
        match room_to_launch().await {
            Ok(()) => {}
            Err(StatusCode::INSUFFICIENT_STORAGE) => {
                activity::report(agent, ActivityState::Limit);
                return Err(fail(
                    StatusCode::INSUFFICIENT_STORAGE,
                    "Not enough storage space",
                ));
            }
            Err(_) => {
                activity::report(agent, ActivityState::Failure);
                return Err(fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Storage is unavailable",
                ));
            }
        }
    }
    admit(state, target).await
}

/// What any CLI is launched under: room on the disk itself. The quota is not asked here.
async fn room_to_launch() -> Result<(), StatusCode> {
    let fits = tokio::task::spawn_blocking(|| {
        app_platform::storage::Store::configured().disk_has(LAUNCH_HEADROOM_BYTES)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    fits.then_some(()).ok_or(StatusCode::INSUFFICIENT_STORAGE)
}

/// The crew record as it is now, read off the runtime.
async fn crew_now(state: &Shared) -> Option<Value> {
    let crew = state.crew.0.clone();
    tokio::task::spawn_blocking(move || crew())
        .await
        .ok()
        .flatten()
}

/// F45: whether the project's threshold of the subscription is reached, by the crew record as it is now.
async fn at_threshold(state: &Shared, target: &profiles::Target) -> bool {
    let crew = crew_now(state).await;
    threshold::holds(crew.as_ref(), &state.limits, target)
}

fn threshold_response() -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({ "error": threshold::REACHED, "code": threshold::REACHED_CODE })),
    )
        .into_response()
}

/// F45: the answer of a turn the subscription's limit refused: the code of the threshold, which the queue
/// waits out by itself, with the time of the reset.
fn waiting_response(until: i64, said: &str) -> Response {
    let body = json!({"error": clip(said.trim(), MAX_ERROR), "code": threshold::REACHED_CODE,
        "reason": "limit", "reset": until});
    (StatusCode::TOO_MANY_REQUESTS, Json(body)).into_response()
}

/// The turn begins on the profile: at the project's threshold, 429; a profile that cannot be marked, 502.
async fn admit(state: &Shared, target: &profiles::Target) -> Result<(), Response> {
    if at_threshold(state, target).await {
        return Err(threshold_response());
    }
    if profiles::mark_confirmed(&target.id).is_err() {
        return Err(upstream("The profile is unavailable".into()));
    }
    Ok(())
}

/// A model call that was not finished (dropped, cut short by a pause) is reported as cancelled.
struct CancelGuard {
    agent: String,
    active: bool,
}
impl Drop for CancelGuard {
    fn drop(&mut self) {
        if self.active {
            activity::report(&self.agent, ActivityState::Cancelled);
        }
    }
}

/// The answer to the caller once the model has answered; `managed` lines report their own signals.
fn chat_answer(
    result: Result<String, String>,
    turn: &console::Turn,
    agent: &str,
    managed: bool,
    hand_in: Option<Value>,
) -> Response {
    let report = |state| {
        if !managed {
            activity::report(agent, state);
        }
    };
    match result {
        Ok(reply) if !runtime::filters::reply_within_bounds(&reply) => {
            // The work is done (and its hand-in answered) even when the reply is too large to give.
            report(ActivityState::Failure);
            upstream(chat::REPLY_TOO_LARGE.into())
        }
        Ok(reply) => {
            turn.complete(&reply);
            report(ActivityState::Finished);
            let mut body = json!({ "reply": reply });
            // Decision B: the work turn's hand-in is part of its answer, refused or not.
            if let Some(hand_in) = hand_in {
                body["handIn"] = hand_in;
            }
            Json(body).into_response()
        }
        // Another turn runs in the line, or there is no room for one more: the letter waits.
        Err(error) if error == lane::BUSY => {
            report(ActivityState::Cancelled);
            busy()
        }
        Err(error) => match consent::refused(&error) {
            // F54: the owner's decision is due in the CLI's own screen; not a failure of the line.
            Some(kind) => {
                report(ActivityState::Waiting);
                let body = json!({"error": "owner_action_required", "kind": kind});
                (StatusCode::CONFLICT, Json(body)).into_response()
            }
            None => {
                // F45: refused at the limit before any work: the letter waits, as at the project's threshold.
                if let Some((until, said)) = failure::waiting(&error) {
                    report(ActivityState::Waiting);
                    return waiting_response(until, said);
                }
                report(ActivityState::Failure);
                match failure::of(&error) {
                    // Still the 502 it was; its `reason` says what the owner can do about it.
                    Some((reason, said)) => {
                        let body = json!({"error": clip(said.trim(), MAX_ERROR), "reason": reason});
                        (StatusCode::BAD_GATEWAY, Json(body)).into_response()
                    }
                    None => upstream(error),
                }
            }
        },
    }
}

/// F91: the executor's turn on a task. A task with a repository runs only in its copy: without a ready
/// copy, or asked by an agent the task is not assigned to, the turn does not start (409 with the reason).
/// A turn without a task has no copy. task-copies is asked before every turn on a task: when it says the agent has no copy of the task (any more), the task's lanes of that
/// agent end and their folders go.
async fn task_work(state: &Shared, request: &Value) -> Result<Option<task_copy::Ready>, Response> {
    let (Some(task), Some(agent)) = (request["taskId"].as_str(), request["agentId"].as_str())
    else {
        return Ok(None);
    };
    let (ask, who, what) = (
        copies_of(state, request).path_of,
        agent.to_owned(),
        task.to_owned(),
    );
    let answer = tokio::task::spawn_blocking(move || task_copy::ask(ask, &who, &what))
        .await
        .unwrap_or(Err("copies_unavailable"));
    let transient = matches!(answer, Err("busy" | "copies_unavailable" | "storage"));
    if answer == Err("busy") {
        let lines: [Arc<dyn capacity::Lines>; 2] =
            [Arc::new(state.lanes.clone()), state.codex.lines()];
        capacity::end_task_line(&lines).await;
    }
    if answer.is_err() && !transient {
        state.lanes.close_task(agent, task).await;
        // Seam 2: the task's Codex line ends with them (server, folder, home) before the answer.
        state.codex.close_task(agent, task).await;
    }
    answer.map(Some).map_err(task_refused)
}

/// F91 A: a task's lane that did not start because its copy is no longer the lent folder at its path
/// ([`lane::COPY_MOVED`]) is the turn's refusal `unsafe_path` (409), like any other refusal of the copy.
/// The hook-up: an OpenCode lane of a task whose gateway cannot be had (the profile not signed in, its
/// endpoint gone) did not start and asked no model: `opencode_task_unavailable` (409), never an ordinary
/// chat in its place.
fn copy_moved(result: &Result<String, String>) -> Option<Response> {
    match result {
        Err(error) if error == lane::COPY_MOVED => Some(task_refused("unsafe_path")),
        Err(error) if error == lane::OPENCODE_NO_GATEWAY => {
            Some(refused_as(error, "opencode_task_unavailable"))
        }
        Err(error) if error == codex::TASK_UNAVAILABLE => {
            Some(refused_as(CODEX_TASK_UNAVAILABLE, "codex_task_unavailable"))
        }
        Err(error) if error == chat::PROFILE_NOT_SUPPORTED => {
            Some(refused_as(error, "profile_not_supported"))
        }
        _ => None,
    }
}

/// F91: a task of the ship this computer works for (`received`, the word of the machine's order) has its
/// copy from the ship's package; any other has it from task-copies here.
fn copies_of(state: &Shared, request: &Value) -> task_copy::Copies {
    if request["received"] == true {
        lane::package_in::received()
    } else {
        state.copies
    }
}

/// The hook-up: a task's turn takes its copy only on a profile whose CLI has a task's lane
/// ([`lane::Cli::for_task`]: Claude, Kimi, Antigravity, and OpenCode for an OpenCode runtime) or a line of
/// its own (Codex on a `codex_api` profile, [`codex::takes_copy`]).
fn copy_unsupported(kind: &str) -> bool {
    lane::Cli::for_task(kind).is_none() && !codex::takes_copy(kind)
}

/// Seam 1: what a task's turn on a Codex profile answers when its line cannot be had.
const CODEX_TASK_UNAVAILABLE: &str =
    "Codex cannot start a turn now: the Codex API profile has no gateway";

fn task_refused(reason: &'static str) -> Response {
    let error = "The task works in its own copy of the repository, and the copy is unavailable";
    // What passes by itself is answered as a busy line is, with no `reason`: waited for, never counted.
    if reason == "busy" {
        let body = json!({ "error": error, "code": BUSY_CODE });
        return (StatusCode::CONFLICT, Json(body)).into_response();
    }
    refused_as(error, reason)
}

/// A task's turn that did not start (409): what happened, and its `reason`.
fn refused_as(error: &str, reason: &'static str) -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({ "error": error, "reason": reason })),
    )
        .into_response()
}

/// A chat: a turn of this installation's own profile, or (F69 P3) the turn of an agent's line on a fleet
/// machine, which the request says by its `runtime` and only the installation acting for the machine may ask.
async fn chat_route(
    State(state): State<Shared>,
    delegated: Option<axum::Extension<app_core::access::Delegated>>,
    body: Body,
) -> Response {
    let most = if delegated.is_some() {
        FLEET_BODY
    } else {
        MAX_BODY
    };
    let value = match read_object_within(body, most).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if value.get("runtime").is_some() {
        return fleet_chat(&state, delegated.is_some(), value).await;
    }
    // The turn a machine runs for its server is its order's: breaking the order off breaks the turn off.
    if delegated.is_some() {
        return turn_with_opening(&state, value).await;
    }
    chat_reply_to(&state, value).await
}

#[cfg(test)]
async fn chat_reply(State(state): State<Shared>, body: Body) -> Response {
    match read_object(body).await {
        Ok(value) => chat_reply_to(&state, value).await,
        Err(response) => response,
    }
}

async fn chat_reply_to(state: &Shared, value: Value) -> Response {
    let state = state.clone();
    // F54: the turn is the server's own task, not the request's: whoever asked may go away and the turn goes
    // on to its end. Only a pause, a person or the client itself ends it.
    let turn = tokio::spawn(async move { turn_with_opening(&state, value).await });
    turn.await.unwrap_or_else(|_| {
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The turn was interrupted",
        )
    })
}
/// Liza B (captain, 3): a turn that opened the task's copy marked it; answered, refused, failed or cut
/// with no lane holding the task, the mark ends with it. A live lane keeps it until it stops.
async fn turn_with_opening(state: &Shared, value: Value) -> Response {
    // F96: held while the turn runs, its preparation and hand-in included; a server that is leaving takes none.
    let Some(_turn) = app_platform::activity::turn() else {
        return fail(StatusCode::CONFLICT, "Hornhoof is restarting for an update");
    };
    let mut opening = opening_of(state);
    let response = chat_turn(state, value, &mut opening).await;
    opening.end().await;
    response
}

/// The guard of a chat turn's opening of a task's copy: its mark ends with the turn unless a live lane of a
/// CLI or a live task's Codex line holds it (seam 3).
fn opening_of(state: &Shared) -> lane::Opening {
    let codex = state.clone();
    state
        .lanes
        .opening_beside(Arc::new(move |agent: &str, task: &str, token: &str| {
            codex.codex.holds_mark(agent, task, token)
        }))
}

/// F69, the operations other slices have of this one (operations.rs): the crew is this server's own, read now,
/// and the line is the one `fleet::lane` finds in it.
pub(super) fn fleet_lane(
    agent: &str,
    message: Option<&str>,
    request: Option<(&str, Option<&str>)>,
) -> Value {
    let crew = (mirror::Crew::default().0)().unwrap_or(Value::Null);
    let replays = replay::Replays::default();
    let asked = request.map(|(id, task)| fleet::Asked {
        replays: &replays,
        id,
        task,
    });
    fleet::lane(&crew, agent, message, asked, &runtime::Runtime::default())
}

/// The files of a letter for a machine that runs its own profile (`letter_files`, operations.rs).
pub(super) fn letter_files(agent: &str, message: &str, shown: Option<&str>) -> Value {
    attachments::for_machine(agent, message, shown)
}

/// F45: the rule of the threshold on another computer's figures (`threshold`, operations.rs).
pub(super) fn threshold_of(figures: &Value, provider: &str) -> Value {
    threshold::judged(figures, provider)
}

/// F45: what the crew slice is told of the profiles it asks about (`usage`, operations.rs).
pub(super) fn usage_report(profiles: &[&str]) -> Value {
    threshold::report(&limits_cache::shared(), profiles)
}

/// F69: how the turn of a fleet machine for this letter ended (`fleet::done`).
pub(super) fn fleet_done(
    agent: &str,
    (id, task): (&str, Option<&str>),
    reply: Option<&str>,
) -> Value {
    let crew = (mirror::Crew::default().0)().unwrap_or(Value::Null);
    let replays = replay::Replays::default();
    let asked = fleet::Asked {
        replays: &replays,
        id,
        task,
    };
    fleet::done(&crew, agent, &asked, reply)
}

/// F69: one model request of a fleet machine's line, answered whole. The operation is synchronous: the request
/// runs on the runtime of the process, which the caller is in (a blocking thread of it), and is waited for here;
/// without a runtime nothing is relayed (`unavailable`), never a panic.
pub(super) fn relay_model(agent: &str, request: Value) -> Value {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return fleet::refused("unavailable");
    };
    let crew = (mirror::Crew::default().0)().unwrap_or(Value::Null);
    let agent = agent.to_owned();
    let (done, answer) = std::sync::mpsc::channel();
    handle.spawn(async move {
        let sent = fleet::relay(&crew, &agent, &request, &runtime::Runtime::default()).await;
        let _ = done.send(sent);
    });
    answer
        .recv()
        .unwrap_or_else(|_| fleet::refused("unavailable"))
}

/// F72: how the turn of a letter ended (`lane::outcome`), in the words of the operation.
pub(super) fn turn_outcome(
    (agent, profile): (&str, &str),
    (request, task, turn): (&str, Option<&str>, Option<&str>),
    text: &str,
    since: Option<u64>,
) -> Value {
    use lane::outcome::{Asked, Outcome};
    let asked = Asked {
        agent,
        profile,
        request,
        letter: replay::Letter::of(task, turn),
        text,
        since,
    };
    let replays = replay::Replays::default();
    let found = lane::outcome::outcome(&replays, &asked, |profile| {
        profiles::confirmed(profile).ok()
    });
    match found {
        Outcome::Answered(reply) => json!({"outcome": "answered", "reply": reply}),
        Outcome::Running => json!({"outcome": "running"}),
        Outcome::NotSent => json!({"outcome": "not_sent"}),
        Outcome::Unknown => json!({"outcome": "unknown"}),
    }
}

/// F69 P3: a turn of an agent's line on a fleet machine, over the machine's own relay (`runtime`): the request
/// is the chat's (message, history, language) and the point is the one it names. Nothing of this installation's
/// profile state, crew, hub marks or replays is looked at or held for it. Only the installation acting
/// for the machine asks it (403 otherwise); a point that is not the machine's loopback is 400, before anything is
/// started.
async fn fleet_chat(state: &Shared, delegated: bool, request: Value) -> Response {
    // F96: as any turn, it is waited for by an update.
    let Some(_turn) = app_platform::activity::turn() else {
        return fail(StatusCode::CONFLICT, "Hornhoof is restarting for an update");
    };
    if !delegated {
        return fail(
            StatusCode::FORBIDDEN,
            "Only for an installation carrying out a fleet machine's order",
        );
    }
    let Ok(point) = runtime::fleet_chat::point(&request["runtime"]) else {
        return fail(
            StatusCode::BAD_REQUEST,
            "Invalid model endpoint of a fleet machine",
        );
    };
    let Some(agent) = request["agentId"]
        .as_str()
        .filter(|id| console::agent_id(id))
    else {
        return fail(StatusCode::BAD_REQUEST, "agentId is required");
    };
    let asked = match validate_chat(&request) {
        Ok(asked) => asked,
        Err(message) => return fail(StatusCode::BAD_REQUEST, message),
    };
    // A fleet machine's line gets no files: a letter with one is refused, not sent as a line of text. Only the
    // letter is looked at, so a file of an earlier one does not close the conversation.
    if attachments::names_files(asked["message"].as_str().unwrap_or_default()) {
        return refused_as(chat::ATTACHMENTS_UNSUPPORTED, "attachments_unsupported");
    }
    let (prompt, system) = match chat::fleet_prompts(&asked) {
        Ok(prompts) => prompts,
        Err(message) => return fail(StatusCode::BAD_REQUEST, message),
    };
    let answer = match state.fleet.chat(&point, agent, &prompt, &system).await {
        Ok(answer) => answer,
        Err(StatusCode::PAYLOAD_TOO_LARGE) => return upstream(chat::REPLY_TOO_LARGE.into()),
        Err(status) => return fail(status, "The fleet machine's line is unavailable"),
    };
    match chat::finalize_reply(answer["reply"].as_str().unwrap_or_default()) {
        Ok(reply) => Json(json!({ "reply": reply })).into_response(),
        Err(error) => upstream(error),
    }
}

/// Whether `agent` is to be refused here, a turn of theirs or their terminal (`machine::bound_elsewhere`).
async fn works_elsewhere(state: &Shared, agent: &str) -> bool {
    let crew = crew_now(state).await;
    crew.is_some_and(|crew| machine::bound_elsewhere(&crew, agent))
}

/// One chat turn; `opening` keeps the agent and the task whose copy it opened (and so marked).
async fn chat_turn(state: &Shared, value: Value, opening: &mut lane::Opening) -> Response {
    let (expected, request) = match accept_chat(value).await {
        Ok(accepted) => accepted,
        Err(response) => return response,
    };
    if let Some(agent) = request["agentId"].as_str() {
        state.reconcile_memory(agent).await;
    }
    // F45 step 10 (K4): before the profile is looked at, a task's copy opened or a line started.
    if let Some(agent) = request["agentId"].as_str()
        && works_elsewhere(state, agent).await
    {
        return refused_as(machine::WORKS_ELSEWHERE, "other_machine");
    }
    let task = match task_work(state, &request).await {
        Ok(task) => task,
        Err(response) => return response,
    };
    let mut replay = match begin_replay(state, &expected, &request) {
        Ok(guard) => guard,
        Err(response) => return response,
    };
    // A restored profile nobody has probed is probed now, by the list's own check (no turn).
    if let Err(code) = profiles::settle(&expected, &state.runtime).await {
        return client_api::not_fetched(code);
    }
    // Wait briefly for a sign-in being taken away. Shared with the other turns: nothing slow is done under it,
    // so one agent's start never holds another's.
    let Ok(listed) =
        tokio::time::timeout(std::time::Duration::from_secs(5), state.removal.read()).await
    else {
        return busy();
    };
    let target = match chat_target(&expected, &request) {
        Ok(target) => target,
        Err(response) => return response,
    };
    // Only a lane keeps a folder of its own to work in: another way of calling a model gets no copy.
    if task.is_some() && copy_unsupported(&target.kind) {
        return task_refused("copy_unsupported");
    }
    // F65 H3: what a task's OpenCode lane can be refused for without starting it is refused here, before
    // the turn is held or its copy opened, so a turn that cannot run costs nothing: a lane that
    // could have no gateway. chat::reply refuses it too, for a race.
    if task.is_some() {
        let agent = request["agentId"].as_str().unwrap_or("standalone");
        let opencode = lane::Cli::for_task(&target.kind) == Some(lane::Cli::OpenCode);
        if opencode && !state.lanes.gateway_ready(&target, agent).await {
            return refused_as(lane::OPENCODE_NO_GATEWAY, "opencode_task_unavailable");
        }
    }
    // The turn is held before the lock is let go: a profile with a held turn is neither signed into, disconnected
    // nor removed, so what `chat_target` found stays.
    let agent = request["agentId"]
        .as_str()
        .unwrap_or("standalone")
        .to_owned();
    // An API or local model has one session for an agent: there the crew's letters share the talk's turn.
    let crew = request["line"] == "crew" && task.is_none() && !runtime::handles(&target.kind);
    let line = task.as_ref().map(|ready| ready.task.as_str());
    let line = line.or(crew.then_some(console::CREW));
    let Ok(turn) = state.hub.reserve(&target.id, &agent, line) else {
        return busy();
    };
    drop(listed);
    // The turn waits for a client that is being fetched; a turn that cannot get it is not begun.
    if let Err(code) = client_api::ready(clients::Client::of_profile(&target.kind)).await {
        return client_api::not_fetched(code);
    }
    // D1: the turn is held before it opens the copy (a future dropped during the opening ends its mark
    // too), with its token (H2).
    let token = task
        .as_ref()
        .map(|ready| opening.mark(&ready.agent, &ready.task));
    // The copy's own folder, held; no other folder takes its place when it cannot be had. task-copies
    // runs Git, off the runtime.
    let opened = match task.clone().zip(token.clone()) {
        Some((ready, token)) => {
            let open = copies_of(state, &request).open;
            tokio::task::spawn_blocking(move || task_copy::folder(open, &ready, &token))
                .await
                .unwrap_or(Err("copies_unavailable"))
                .map(Some)
        }
        None => Ok(None),
    };
    let task = match opened {
        Ok(dir) => task
            .zip(dir)
            .zip(token)
            .map(|((ready, dir), token)| lane::TaskWork {
                task: ready.task,
                dir,
                token,
            }),
        Err(reason) => return task_refused(reason),
    };
    let received = request["received"] == true;
    if let Some(work) = task.as_ref().filter(|_| received)
        && let Err(reason) = state.lanes.received(&work.dir, &work.task, false).await
    {
        return task_refused(reason);
    }
    if pause::is_paused() {
        activity::report(&agent, ActivityState::Cancelled);
        return paused_response();
    }
    let pause_gen = pause::epoch();
    if let Err(response) = chat_allowed(state, &target, &agent, pause_gen).await {
        return response;
    }
    turn.begin(
        request["displayMessage"]
            .as_str()
            .or_else(|| request["message"].as_str())
            .unwrap_or_default(),
    );
    let managed = runtime::handles(&target.kind);
    let mut cancel_guard = CancelGuard {
        agent: agent.clone(),
        active: !managed,
    };
    if !managed {
        activity::report(&agent, ActivityState::Working);
    }
    let due = lane::hand_in::due(&request) && !received;
    // F72: the letter is marked just before its client is asked.
    let mut sent = |trace| replay.as_mut().map_or(Ok(()), |guard| guard.sent(trace));
    let works = task.is_some();
    let result = chat::reply(
        &target,
        request,
        &state.runtime,
        &state.codex,
        &state.lanes,
        &turn,
        (task, &mut sent),
    )
    .await;
    cancel_guard.active = false;
    let refused = copy_moved(&result);
    // A turn that never began, or that the client refused (its limit, its sign-in) with nothing done: the same
    // letter may be given again.
    if let (Some(guard), Err(error)) = (replay.as_mut(), result.as_ref())
        && (refused.is_some() || failure::nothing_done(error, works))
    {
        guard.refused();
    }
    if let Some(refused) = refused {
        return refused;
    }
    // Decision B: the executor's work turn hands its clone's branch in, and says so in its answer.
    // F91: the work of a received task goes to its mail; its lanes end, since the folder may go with it.
    if received && let Some((agent, task)) = opening.opened() {
        let given = match task_copy::folder(
            lane::package_in::received().open,
            &task_copy::Ready {
                task: task.to_owned(),
                agent: agent.to_owned(),
            },
            &task_copy::new_token(),
        ) {
            Ok(copy) => state.lanes.received(&copy, task, true).await,
            Err(reason) => Err(reason),
        };
        state.lanes.close_task(agent, task).await;
        state.codex.close_task(agent, task).await;
        if let Err(reason) = given {
            return task_refused(reason);
        }
    }
    let hand_in = match (&result, opening.opened()) {
        (Ok(_), Some((agent, task))) if due => match codex_hand_in(state, agent, task).await {
            None => state.lanes.hand_in(agent, task).await,
            done => done,
        },
        _ => None,
    };
    // The reply is paid for even if a pause cancels the answer: a repeat of this letter gets it back.
    if let (Some(guard), Ok(reply)) = (replay.as_mut(), result.as_ref())
        && runtime::filters::reply_within_bounds(reply)
    {
        guard.finish(reply);
    }
    if pause::paused_since(pause_gen) {
        if !managed {
            activity::report(&agent, ActivityState::Cancelled);
        }
        return paused_started_response();
    }
    // A client that says its sign-in is gone closes its profile: the person is told and signs in again.
    // A key the runtime keeps is no client's sign-in.
    if result.as_ref().is_err_and(|e| failure::signed_out(e)) && !runtime::keeps(&target.kind) {
        state.clear(&target.id);
        if let Err(e) = profiles::set_connected(&target.id, false) {
            eprintln!("providers: the profile was not closed: {e}");
        }
    }
    chat_answer(result, &turn, &agent, managed, hand_in)
}

/// The hand-in of the Codex line that works in the task's copy; `None`: a CLI's lane is asked then.
async fn codex_hand_in(state: &Shared, agent: &str, task: &str) -> Option<Value> {
    let copies = state.lanes.copies();
    state.codex.hand_in(agent, task, copies).await
}

/// Liza B (captain, 2): `POST hand-in-again {taskId, agentId}` — the work turn's hand-in alone, never a
/// turn of the CLI (nothing paid again): the clone's commit and the outbox stay as the turn left them.
/// For the task's executor (the member `agentId`) or the owner, never from outside; the hand-in is made
/// as the member, whose right task-copies checks anew. Answers `{handIn}` as the chat does.
async fn hand_in_again(
    State(state): State<Shared>,
    access: Option<axum::Extension<app_core::access::Access>>,
    body: Body,
) -> Response {
    let value = match read_object(body).await {
        Ok(v) => v,
        Err(e) => return e,
    };
    let id = |field: &str| {
        value[field]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 100)
            .map(str::to_owned)
    };
    let (Some(task), Some(agent)) = (id("taskId"), id("agentId")) else {
        return fail(StatusCode::BAD_REQUEST, "taskId and agentId are required");
    };
    let caller = access.and_then(|axum::Extension(a)| (!a.outsider()).then_some(a.user).flatten());
    let allowed = caller.is_some_and(|p| {
        p.owner || app_platform::documents::crew_actor(&p) == Some(agent.as_str())
    });
    if !allowed {
        return fail(
            StatusCode::FORBIDDEN,
            "Only the assignee or the owner may hand in the work",
        );
    }
    let done = match codex_hand_in(&state, &agent, &task).await {
        Some(done) => done,
        None => state.lanes.hand_in_again(&agent, &task).await,
    };
    Json(json!({ "handIn": done })).into_response()
}

fn expected_profile(value: &Value) -> Result<&str, &'static str> {
    match value.get("expectedProfile").and_then(Value::as_str) {
        Some(id) if !id.is_empty() && id.chars().count() <= 64 => Ok(id),
        _ => Err("The expectedProfile field must be a string"),
    }
}

// Accept native Codex catalogue slugs (including "o…" and custom OpenAI names).
// A different personal CLI family is never a valid route for this profile.
fn codex_model(name: &str) -> bool {
    options::native_slug(name)
        && !["claude-", "gemini-", "glm-", "kimi-"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

fn valid_model_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/ :()".contains(&b))
}

fn validate_chat(value: &Value) -> Result<Value, &'static str> {
    let object = value.as_object().ok_or("A JSON object is expected")?;
    let message = object
        .get("message")
        .and_then(Value::as_str)
        .ok_or("The message field must be a string")?;
    if message.trim().is_empty() {
        return Err("The message is empty");
    }
    if message
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
    {
        return Err("The message has characters that are not allowed");
    }
    if message.chars().count() > MAX_MESSAGE {
        return Err("The message is too long");
    }
    let entries: &[Value] = match object.get("history") {
        None | Some(Value::Null) => &[],
        Some(Value::Array(items)) => items,
        Some(_) => return Err("The history field must be an array"),
    };
    if entries.len() > MAX_HISTORY {
        return Err("The history is too long");
    }
    let mut total = 0usize;
    let mut history = Vec::with_capacity(entries.len());
    for entry in entries {
        let role = entry
            .get("role")
            .and_then(Value::as_str)
            .ok_or("Invalid history entry")?;
        if role != "user" && role != "assistant" {
            return Err("Invalid role in the history");
        }
        let text = entry
            .get("text")
            .and_then(Value::as_str)
            .ok_or("Invalid history entry")?;
        let length = text.chars().count();
        if length > MAX_TEXT {
            return Err("A history entry is too long");
        }
        total += length;
        if total > MAX_HISTORY_TOTAL {
            return Err("The history is too long");
        }
        history.push(json!({ "role": role, "text": text }));
    }
    let mut input = json!({ "message": message, "history": history });
    if let Some(shown) = object.get("displayMessage") {
        let display = shown
            .as_str()
            .filter(|s| {
                !s.trim().is_empty()
                    && s.chars().count() <= MAX_MESSAGE
                    && !s
                        .chars()
                        .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
            })
            .ok_or("Invalid user message")?;
        input["displayMessage"] = json!(display);
    }
    if let Some(id) = object.get("requestId") {
        let id = id
            .as_str()
            .filter(|id| {
                !id.is_empty() && id.chars().count() <= 80 && !id.chars().any(char::is_control)
            })
            .ok_or("Invalid request id")?;
        input["requestId"] = json!(id);
    }
    if let Some(agent) = object.get("agentId") {
        let id = agent
            .as_str()
            .filter(|id| console::agent_id(id))
            .ok_or("Invalid agent")?;
        input["agentId"] = json!(id);
    }
    // Only the executor's turn on a task names it, and always with the agent who takes the turn.
    if let Some(task) = object.get("taskId") {
        let id = task
            .as_str()
            .filter(|id| {
                !id.is_empty() && id.chars().count() <= 100 && !id.chars().any(char::is_control)
            })
            .ok_or("Invalid task")?;
        if input.get("agentId").is_none() {
            return Err("Invalid task");
        }
        input["taskId"] = json!(id);
    }
    // A turn on a task is the executor's work, said or not. Only with the task.
    if let Some(kind) = object.get("taskTurn") {
        let kind = kind
            .as_str()
            .filter(|kind| *kind == "work")
            .ok_or("Invalid task")?;
        if input.get("taskId").is_none() {
            return Err("Invalid task");
        }
        input["taskTurn"] = json!(kind);
    }
    // A letter of colleagues, the board or the ship goes on the agent's second line.
    if object.get("line").is_some_and(|line| line == "crew") {
        input["line"] = json!("crew");
    }
    if let Some(model) = object.get("model") {
        let name = model.as_str().ok_or("Invalid model")?;
        if !valid_model_name(name) {
            return Err("Invalid model");
        }
        input["model"] = model.clone();
    }
    if let Some(effort) = object.get("effort") {
        match effort.as_str() {
            Some("auto") => (),
            Some(level) if app_core::EFFORTS.contains(&level) => input["effort"] = effort.clone(),
            _ => return Err("Check the reasoning effort"),
        }
    }
    if let Some(locale) = object.get("language") {
        if !locale
            .as_str()
            .is_some_and(app_core::crew_words::is_language)
        {
            return Err("Unknown language");
        }
        input["language"] = locale.clone()
    }
    if let Some(schema) = object.get("responseSchema") {
        if !reply_schema::valid_schema(schema) {
            return Err("Invalid response schema");
        }
        input["responseSchema"] = schema.clone();
    }
    Ok(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, HeaderValue::from_static(value));
        }
        map
    }

    /// The executor's turn on a task names it (`taskId`, contract `chat-request.json`): an id of up to 100
    /// characters, never empty or with control characters, and only with the agent who takes the turn.
    /// A chat or a meeting names none, and then there is none in the request.
    #[test]
    fn a_turn_names_its_task_only_with_its_agent() {
        let ok =
            validate_chat(&json!({ "message": "m", "agentId": "mira", "taskId": "t-1" })).unwrap();
        assert_eq!(ok["taskId"], "t-1");
        let plain = validate_chat(&json!({ "message": "m", "agentId": "mira" })).unwrap();
        assert!(plain.get("taskId").is_none());
        for bad in [
            json!(""),
            json!("x".repeat(101)),
            json!("t\u{0007}1"),
            json!(7),
            json!(null),
        ] {
            let body = json!({ "message": "m", "agentId": "mira", "taskId": bad });
            assert_eq!(validate_chat(&body).err(), Some("Invalid task"), "{body}");
        }
        let alone = json!({ "message": "m", "taskId": "t-1" });
        assert_eq!(validate_chat(&alone).err(), Some("Invalid task"));
        let longest = "т".repeat(100);
        let body = json!({ "message": "m", "agentId": "mira", "taskId": longest });
        assert_eq!(validate_chat(&body).unwrap()["taskId"], longest);
    }

    /// A turn on a task may say it is the work (`taskTurn`, contract `chat-request.json`), only with its task.
    #[test]
    fn a_turn_on_a_task_is_the_work_and_names_its_task() {
        let turn = |kind: Value| json!({ "message": "m", "agentId": "rita", "taskId": "t-1", "taskTurn": kind });
        let work = validate_chat(&turn(json!("work"))).unwrap();
        assert_eq!(work["taskTurn"], "work");
        for bad in [json!("review"), json!("copy"), json!(1), json!(null)] {
            let body = turn(bad);
            assert_eq!(validate_chat(&body).err(), Some("Invalid task"), "{body}");
        }
        let alone = json!({ "message": "m", "agentId": "rita", "taskTurn": "work" });
        assert_eq!(validate_chat(&alone).err(), Some("Invalid task"));
    }

    #[test]
    fn requires_bridge_header() {
        assert!(check(&headers(&[("host", "127.0.0.1:3000")]), false).is_err());
        assert!(
            check(
                &headers(&[("host", "127.0.0.1:3000"), ("x-hornhoof", "other")]),
                false
            )
            .is_err()
        );
        assert!(
            check(
                &headers(&[("host", "127.0.0.1:3000"), ("x-hornhoof", "bridge")]),
                false
            )
            .is_ok()
        );
    }

    #[test]
    fn requires_local_host() {
        for host in ["127.0.0.1", "localhost:5173", "[::1]:8080", "LOCALHOST"] {
            let map = headers(&[("host", host), ("x-hornhoof", "bridge")]);
            assert!(check(&map, false).is_ok(), "{host}");
        }
        for host in [
            "evil.com",
            "localhost.evil.com",
            "127.0.0.1.nip.io",
            "localhost:",
            "[::1]x",
            "10.0.0.1:80",
        ] {
            let map = headers(&[("host", host), ("x-hornhoof", "bridge")]);
            assert!(check(&map, false).is_err(), "{host}");
        }
        assert!(check(&headers(&[("x-hornhoof", "bridge")]), false).is_err());
        // Through the published address the platform's gate is the one that matches Host.
        let outside = headers(&[("host", "ship.example"), ("x-hornhoof", "bridge")]);
        assert!(check(&outside, true).is_ok() && check(&outside, false).is_err());
    }

    #[test]
    fn origin_must_match_host() {
        let vite = headers(&[
            ("host", "localhost:5173"),
            ("origin", "http://localhost:5173"),
            ("x-hornhoof", "bridge"),
        ]);
        assert!(check(&vite, false).is_ok());
        let foreign = headers(&[
            ("host", "localhost:5173"),
            ("origin", "http://evil.com"),
            ("x-hornhoof", "bridge"),
        ]);
        assert!(check(&foreign, false).is_err());
        let null = headers(&[
            ("host", "127.0.0.1:3000"),
            ("origin", "null"),
            ("x-hornhoof", "bridge"),
        ]);
        assert!(check(&null, false).is_err());
    }

    #[test]
    fn carries_validated_agent_options() {
        let prefs = json!({"message":"план","model":"gpt-5","effort":"high"});
        assert_eq!(validate_chat(&prefs).unwrap()["effort"], "high");
        assert!(validate_chat(&json!({"message":"план","model":"--not-a-model"})).is_err());
        assert!(validate_chat(&json!({"message":"план","effort":"invalid"})).is_err());
    }

    #[tokio::test]
    async fn a_letters_request_id_never_reaches_the_model_twice() {
        // No profile and no runtime exist here: a handler that reached the model would fail.
        // The test's own folder in the slice's temporary space, removed when dropped.
        let dir = super::super::resources().temp("chat-replay").unwrap();
        /// task-copies: every task has its copy, so a turn on one gets as far as its letter.
        fn plain(
            _: &app_core::access::Principal,
            _: &str,
            input: Value,
        ) -> Result<Value, app_platform::operations::OperationError> {
            let task = input["taskId"].as_str().unwrap_or_default();
            Ok(json!({ "outcome": "ready", "branch": format!("task-{task}") }))
        }
        let state: Shared = Arc::new(Bridge {
            replays: replay::Replays::in_dir(dir.try_clone().unwrap()),
            copies: task_copy::Copies {
                path_of: plain,
                ..task_copy::Copies::default()
            },
            ..Bridge::default()
        });
        let ask = |request: Value| {
            let state = state.clone();
            async move {
                let res = chat_reply(State(state), Body::from(request.to_string())).await;
                let status = res.status();
                let bytes = axum::body::to_bytes(res.into_body(), MAX_BODY)
                    .await
                    .unwrap();
                (
                    status,
                    serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
                )
            }
        };
        let request = json!({"expectedProfile":"p1","agentId":"mira","message":"hello","requestId":"letter-1"});
        // the answer of the first call arrived (even during a pause) and was kept
        let mut guard = match state.replays.begin(replay::key("p1", "mira", "letter-1")) {
            replay::Begin::Fresh(g) => g,
            _ => panic!("fresh"),
        };
        let (status, body) = ask(request.clone()).await;
        assert_eq!(
            status,
            StatusCode::CONFLICT,
            "while the first call runs: {body}"
        );
        guard.finish("paid answer");
        let (status, body) = ask(request.clone()).await;
        assert_eq!(
            (status, body["reply"].as_str()),
            (StatusCode::OK, Some("paid answer"))
        );
        // Liza (R6, 4): the same request id with another task or turn is not that letter: refused, never
        // another letter's paid reply.
        // (replay.rs covers the turn.)
        for task in ["t1", "t2"] {
            let mut other = request.clone();
            other["taskId"] = json!(task);
            let (status, body) = ask(other).await;
            assert_eq!(
                (status, body["code"].as_str()),
                (StatusCode::CONFLICT, Some("request_mismatch")),
                "{task}: {body}"
            );
            assert!(body["reply"].is_null(), "{body}");
        }
        let (status, _) = ask(
            json!({"expectedProfile":"p1","agentId":"mira","message":"hello","requestId":"x\u{7}"}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        // another agent with the same request id is another request and gets no stored reply
        let (_, body) = ask(
            json!({"expectedProfile":"p1","agentId":"bo","message":"hello","requestId":"letter-1"}),
        )
        .await;
        assert!(body["reply"].is_null(), "{body}");
        // after a restart (new state over the same directory) the reply still comes from disk
        let restarted: Shared = Arc::new(Bridge {
            replays: replay::Replays::in_dir(dir.try_clone().unwrap()),
            ..Bridge::default()
        });
        let res = chat_reply(State(restarted), Body::from(request.to_string())).await;
        let bytes = axum::body::to_bytes(res.into_body(), MAX_BODY)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap()["reply"],
            "paid answer"
        );
    }

    #[test]
    fn chat_limits() {
        assert!(validate_chat(&json!({ "message": "привет", "history": [] })).is_ok());
        assert!(validate_chat(&json!({ "message": "   " })).is_err());
        assert!(validate_chat(&json!({ "message": "x".repeat(MAX_MESSAGE + 1) })).is_err());
        let instructions = "я".repeat(100_000);
        assert_eq!(
            validate_chat(&json!({"message":instructions})).unwrap()["message"],
            instructions
        );
        assert!(
            validate_chat(
                &json!({ "message": "hi", "history": [{ "role": "system", "text": "x" }] })
            )
            .is_err()
        );
    }

    #[test]
    fn rates_need_one_explicit_profile() {
        assert_eq!(
            rate_profile(&headers(&[("x-hornhoof-profile", "main")])),
            Some("main")
        );
        assert_eq!(
            rate_profile(&headers(&[("x-hornhoof-profile", "paf1")])),
            Some("paf1")
        );
        assert!(rate_profile(&headers(&[])).is_none());
        assert!(rate_profile(&headers(&[("x-hornhoof-profile", "../main")])).is_none());
        assert!(
            rate_profile(&headers(&[
                ("x-hornhoof-profile", "p1"),
                ("x-hornhoof-profile", "p2")
            ]))
            .is_none()
        );
    }

    #[tokio::test]
    async fn json_bytes_have_a_separate_bound_from_message_characters() {
        let payload = json!({"message":"🚀".repeat(MAX_BODY / 4)}).to_string();
        let response = read_object(Body::from(payload)).await.unwrap_err();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn expected_profile_required() {
        assert_eq!(
            expected_profile(&json!({ "expectedProfile": "p1" })),
            Ok("p1")
        );
        assert!(expected_profile(&json!({})).is_err());
        assert!(expected_profile(&json!({ "expectedProfile": "" })).is_err());
        assert!(expected_profile(&json!({ "expectedProfile": 5 })).is_err());
        assert!(expected_profile(&json!({ "expectedProfile": "x".repeat(65) })).is_err());
    }

    #[test]
    fn response_schema_validation_is_tight_and_optional() {
        let valid = json!({
            "type": "object",
            "properties": {
                "title": { "type": "string", "minLength": 1, "maxLength": 80 },
                "items": {
                    "type": "array",
                    "items": { "type": "string", "minLength": 1, "maxLength": 40 },
                    "minItems": 1,
                    "maxItems": 3
                }
            },
            "required": ["title", "items"],
            "additionalProperties": false
        });
        let plain = validate_chat(&json!({ "message": "привет" })).unwrap();
        assert!(plain.get("responseSchema").is_none());
        let ok = validate_chat(&json!({ "message": "план", "responseSchema": valid })).unwrap();
        assert_eq!(ok["responseSchema"], valid);

        // Build deeply nested (> MAX_DEPTH) schema.
        let mut deep = json!({ "type": "string", "maxLength": 10 });
        for _ in 0..9 {
            deep = json!({
                "type": "object",
                "properties": { "a": deep },
                "required": ["a"],
                "additionalProperties": false
            });
        }
        // Build oversized output budget (> 4096 chars): 12 props * 360 > 4096.
        let mut wide_props = serde_json::Map::new();
        let mut wide_req = Vec::new();
        for i in 0..12 {
            let k = format!("k{i}");
            wide_props.insert(k.clone(), json!({ "type": "string", "maxLength": 360 }));
            wide_req.push(json!(k));
        }
        let oversized = json!({
            "type": "object",
            "properties": wide_props,
            "required": wide_req,
            "additionalProperties": false
        });
        // Reject forbidden properties, non-object root, bad bounds, oversized and recursive input.
        for bad in [
            json!(null),
            json!({ "type": "string", "maxLength": 10 }),
            json!({
                "type": "object",
                "properties": { "x": { "$ref": "#/$defs/x", "type": "string", "maxLength": 10 } },
                "required": ["x"],
                "additionalProperties": false
            }),
            json!({
                "type": "object",
                "properties": { "x": { "type": "string", "maxLength": 10, "pattern": ".*" } },
                "required": ["x"],
                "additionalProperties": false
            }),
            json!({
                "type": "object",
                "properties": { "x": { "type": "string", "maxLength": 10 } },
                "required": ["x"],
                "additionalProperties": true
            }),
            json!({
                "type": "object",
                "properties": { "x": { "type": "string", "minLength": 20, "maxLength": 10 } },
                "required": ["x"],
                "additionalProperties": false
            }),
            deep,
            oversized,
        ] {
            assert!(
                validate_chat(&json!({ "message": "план", "responseSchema": bad })).is_err(),
                "must reject {bad}"
            );
        }
    }
}

#[cfg(test)]
#[path = "../tests/read_busy_tests.rs"]
mod read_busy_tests;

#[cfg(test)]
#[path = "../tests/confirmed_tests.rs"]
mod confirmed_tests;

#[cfg(test)]
#[path = "../tests/flow_tests.rs"]
mod flow_tests;

#[cfg(test)]
#[path = "../tests/models_operation_tests.rs"]
mod models_operation_tests;
