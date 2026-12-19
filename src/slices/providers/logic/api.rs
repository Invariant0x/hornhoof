//! The registry serialises profile changes. Each live turn has a separate
//! (profile, agent) reservation, which terminal reads can observe concurrently.
#[path = "antigravity.rs"]
mod antigravity;
#[path = "chat.rs"]
mod chat;
#[path = "claude.rs"]
mod claude;
#[path = "codex.rs"]
mod codex;
#[path = "console.rs"]
mod console;
#[path = "lane.rs"]
mod lane;
#[path = "login.rs"]
mod login;
#[path = "mirror.rs"]
mod mirror;
#[path = "native.rs"]
mod native;
#[path = "options.rs"]
mod options;
#[path = "profiles.rs"]
mod profiles;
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
#[path = "staging.rs"]
mod staging;
#[path = "usage.rs"]
mod usage;

use app_core::{
    activity::{self, Source, State as ActivityState},
    pause,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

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
    async fn finish(&mut self, target: &profiles::Target, runtime: &runtime::Runtime) -> Response {
        let result = self.login.poll(target, runtime).await;
        match result.as_ref().ok().and_then(|v| v["status"].as_str()) {
            Some("connected") => {
                if let Err(e) = profiles::confirm(&target.id, &mut self.draft) {
                    activity::report(Source::Subscription, &target.id, ActivityState::Failure);
                    return upstream(e);
                }
                activity::report(Source::Subscription, &target.id, ActivityState::Finished);
            }
            Some("waiting") => {}
            _ => {
                self.discard(Some(&target.id));
                activity::report(Source::Subscription, &target.id, ActivityState::Failure);
            }
        }
        outcome(result)
    }
}
#[derive(Default)]
struct Bridge {
    auth: Mutex<Provider>,
    runtime: runtime::Runtime,
    codex: codex::Manager,
    hub: console::Hub,
    lanes: lane::Lanes,
    crew: mirror::Crew,
    mirrors: mirror::Mirrors,
    replays: replay::Replays,
}
impl Bridge {
    #[cfg(test)]
    fn with_runtime(runtime: runtime::Runtime) -> Self {
        Self {
            runtime,
            ..Self::default()
        }
    }
    /// Live access of members excluded from the crew ends: their lanes and rooms are stopped.
    async fn stop_excluded(&self) {
        for agent in app_core::exclusion::excluded() {
            self.codex.forget_agent(&agent);
            self.runtime.forget_agent(&agent).await;
        }
        self.lanes.revoke_excluded().await;
    }
    /// A member whose assignment moved to another profile (or to none) loses the lines of the old one
    /// at once, not after the idle time. The lines of the profile the member has now stay as they are.
    async fn close_old_lines(&self, crew: &Value) {
        for (agent, profile) in assigned_profiles(crew) {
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
        self.hub.forget(id);
        self.lanes.revoke_profile_later(id);
        self.codex.forget(id);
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

const MAX_BODY: usize = runtime::filters::PROMPT_BYTES;
const MAX_MESSAGE: usize = runtime::filters::INSTRUCTION_CHARS;
const MAX_HISTORY: usize = 20;
const MAX_TEXT: usize = MAX_MESSAGE;
const MAX_HISTORY_TOTAL: usize = 32_000;
const MAX_ERROR: usize = 300;
const CLI_HEADROOM_BYTES: u64 = 4 * 1024 * 1024;

/// How often the server looks again at who was excluded from the crew.
const RECONCILE: std::time::Duration = std::time::Duration::from_millis(1500);

pub(super) fn router() -> Router {
    let state = Shared::default();
    if tokio::runtime::Handle::try_current().is_ok() {
        let weak = Arc::downgrade(&state);
        tokio::spawn(async move {
            // Once at start, then on a short cycle, so an exclusion made while the server was down
            // or by another slice takes effect within a moment.
            loop {
                let Some(state) = weak.upgrade() else { break };
                state.stop_excluded().await;
                let crew = tokio::task::spawn_blocking(|| {
                    app_platform::documents::read_records(&["workspace/crew"])
                        .and_then(|r| r.values.get("workspace/crew").cloned())
                })
                .await
                .ok()
                .flatten();
                if let Some(crew) = crew {
                    state.close_old_lines(&crew).await;
                }
                drop(state);
                tokio::time::sleep(RECONCILE).await;
            }
        });
    }
    let guarded = Router::new()
        .route("/login", get(poll_login).post(start_login))
        .route("/login/check", post(check_login))
        .route("/login/code", post(confirm_login))
        .route("/cancel", post(cancel))
        .route("/disconnect", post(disconnect))
        .route("/chat", post(chat_reply))
        .route("/session", post(session_info))
        .route("/profiles", get(profiles_list).post(profiles_change))
        .route("/rates", get(rates_read))
        .route("/models", get(models_read))
        .route_layer(middleware::from_fn(guard));
    Router::new()
        .route("/", get(status))
        .merge(guarded)
        .layer(middleware::map_response(no_store))
        .with_state(state)
}

async fn no_store(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
}

async fn guard(req: Request, next: Next) -> Response {
    if let Err(message) = check(req.headers()) {
        return fail(StatusCode::FORBIDDEN, message);
    }
    next.run(req).await
}

fn check(headers: &HeaderMap) -> Result<(), &'static str> {
    let marker = headers.get("x-hornhoof").and_then(|v| v.to_str().ok());
    if marker != Some("bridge") {
        return Err("Запрос отклонён: нет заголовка X-Hornhoof");
    }
    if headers.get_all(header::HOST).iter().count() != 1 {
        return Err("Запрос отклонён: требуется один заголовок Host");
    }
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .ok_or("Запрос отклонён: некорректный Host")?;
    if !local_authority(host) {
        return Err("Запрос отклонён: допустим только локальный адрес");
    }
    let origins = headers.get_all(header::ORIGIN).iter().count();
    if origins > 1 {
        return Err("Запрос отклонён: несколько заголовков Origin");
    }
    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin = origin
            .to_str()
            .map_err(|_| "Запрос отклонён: некорректный Origin")?;
        let authority = origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .ok_or("Запрос отклонён: некорректный Origin")?;
        if !authority.eq_ignore_ascii_case(host) {
            return Err("Запрос отклонён: Origin не совпадает с Host");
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

/// A call that is still running tells the operations watch once a minute, so that a long honest
/// call is not taken for silence. The beat stops after an hour: a call hung for longer goes quiet
/// and the duty officer sees it. Only the agent id is reported.
const BEAT: std::time::Duration = std::time::Duration::from_secs(60);
async fn with_beat<F: std::future::Future>(
    agent: Option<&str>,
    every: std::time::Duration,
    call: F,
) -> F::Output {
    let Some(agent) = agent else {
        return call.await;
    };
    let beat = async {
        for _ in 0..60 {
            tokio::time::sleep(every).await;
            activity::report(Source::Agent, agent, ActivityState::Progress);
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        result = call => result,
        () = beat => unreachable!("the beat does not end"),
    }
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

fn busy() -> Response {
    fail(
        StatusCode::CONFLICT,
        "Операция уже выполняется, повторите позже",
    )
}

fn clip(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn upstream(error: String) -> Response {
    let message = clip(error.trim(), MAX_ERROR);
    if message.is_empty() {
        fail(StatusCode::BAD_GATEWAY, "Ошибка провайдера")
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

fn offline() -> Response {
    Json(json!({ "status": "offline" })).into_response()
}

async fn read_object(body: Body) -> Result<Value, Response> {
    let bytes = axum::body::to_bytes(body, MAX_BODY)
        .await
        .map_err(|_| fail(StatusCode::PAYLOAD_TOO_LARGE, "Слишком большой запрос"))?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| fail(StatusCode::BAD_REQUEST, "Некорректный JSON"))?;
    if !value.is_object() {
        return Err(fail(StatusCode::BAD_REQUEST, "Ожидается JSON-объект"));
    }
    Ok(value)
}

async fn read_empty(body: Body) -> Result<(), Response> {
    let value = read_object(body).await?;
    if value.as_object().is_some_and(|o| o.is_empty()) {
        Ok(())
    } else {
        Err(fail(StatusCode::BAD_REQUEST, "Ожидается пустой объект {}"))
    }
}

async fn status(State(state): State<Shared>) -> Response {
    let Ok(_lock) = state.auth.try_lock() else {
        return busy();
    };
    let status = match profiles::target(None) {
        Ok(target) => match session::signed_in(&target, &state.runtime).await {
            Ok(true) => "connected",
            Ok(false) => "offline",
            Err(_) => "unavailable",
        },
        Err(_) => "unavailable",
    };
    Json(json!({ "status": status })).into_response()
}

enum Operation {
    Start,
    Check,
    Confirm(String),
    Cancel,
}

async fn operate(state: Shared, mut value: Value, mut task: Operation) -> Response {
    if let Operation::Confirm(ref mut code) = task {
        let Some(Value::String(input)) = value.as_object_mut().and_then(|o| o.remove("code"))
        else {
            return fail(StatusCode::BAD_REQUEST, "Укажите код подтверждения");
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
        state.auth.lock().await
    } else {
        let Ok(guard) = state.auth.try_lock() else {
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
            activity::report(Source::Subscription, id, ActivityState::Cancelled);
        }
        return offline();
    }
    let staged = provider.staged(expected);
    if !provider.login.pending() && matches!(task, Operation::Check) && scope.is_some() {
        return Json(json!({"status":"failed"})).into_response();
    }
    let selected = if staged && (provider.login.pending() || matches!(task, Operation::Start)) {
        provider.draft.as_mut().expect("scoped draft").target()
    } else {
        profiles::target(None)
    };
    let Ok(target) = selected else {
        provider.discard(expected);
        return upstream("Профиль недоступен".into());
    };
    if scope
        .as_ref()
        .is_some_and(|s| s.expected_profile != target.id)
    {
        return fail(StatusCode::CONFLICT, "Активный профиль изменился");
    }
    if let Operation::Confirm(code) = task {
        if scope.is_none()
            || !matches!(target.kind.as_str(), "claude" | "antigravity")
            || !provider.login.pending()
        {
            return fail(StatusCode::CONFLICT, "Вход уже завершён");
        }
        return match provider.login.confirm(code) {
            Ok(_) => Json(json!({"status":"submitted"})).into_response(),
            Err(_) => fail(StatusCode::BAD_REQUEST, "Проверьте код входа"),
        };
    }
    if provider.login.pending() || matches!(task, Operation::Check) {
        return provider.finish(&target, &state.runtime).await;
    }
    if state.hub.busy(&target.id) {
        return busy();
    }
    let connected = if staged {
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
                activity::report(Source::Subscription, &target.id, ActivityState::Cancelled);
                return paused_response();
            }
            if !staged && let Err(e) = profiles::set_connected(&target.id, false) {
                return upstream(e);
            }
            state.clear(&target.id);
            activity::report(Source::Subscription, &target.id, ActivityState::Waiting);
            let response = provider.login.start(&target, scope).await;
            if let Some(deadline) = provider.login.deadline() {
                // Also release an already-verified but abandoned staging
                // directory if the browser disappears before the next poll.
                let weak = Arc::downgrade(&state);
                tokio::spawn(async move {
                    tokio::time::sleep_until(deadline).await;
                    if let Some(state) = weak.upgrade() {
                        let mut provider = state.auth.lock().await;
                        if provider.login.deadline() == Some(deadline) {
                            provider.login.cancel().await;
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

async fn login_action(state: Shared, body: Body, task: Operation) -> Response {
    match read_object(body).await {
        Ok(value) => operate(state, value, task).await,
        Err(e) => e,
    }
}

async fn start_login(State(state): State<Shared>, body: Body) -> Response {
    login_action(state, body, Operation::Start).await
}
async fn poll_login(State(state): State<Shared>) -> Response {
    operate(state, json!({}), Operation::Check).await
}
async fn check_login(State(state): State<Shared>, body: Body) -> Response {
    login_action(state, body, Operation::Check).await
}
async fn confirm_login(State(state): State<Shared>, body: Body) -> Response {
    login_action(state, body, Operation::Confirm(String::new())).await
}
async fn cancel(State(state): State<Shared>, body: Body) -> Response {
    login_action(state, body, Operation::Cancel).await
}

async fn disconnect(State(state): State<Shared>, body: Body) -> Response {
    if let Err(response) = read_empty(body).await {
        return response;
    }
    let Ok(provider) = state.auth.try_lock() else {
        return busy();
    };
    if provider.login.pending() {
        return busy();
    }
    let Ok(target) = profiles::target(None) else {
        return upstream("Профиль недоступен".into());
    };
    if state.hub.busy(&target.id) {
        return busy();
    }
    match session::disconnect(&target, &state.runtime).await {
        Ok(()) => {
            state.clear(&target.id);
            activity::report(Source::Subscription, &target.id, ActivityState::Offline);
            match profiles::set_connected(&target.id, false) {
                Ok(()) => offline(),
                Err(e) => upstream(e),
            }
        }
        Err(e) => upstream(e),
    }
}

fn rate_profile(headers: &HeaderMap) -> Option<&str> {
    let mut fields = headers.get_all("x-hornhoof-profile").iter();
    let id = fields.next()?.to_str().ok()?;
    (fields.next().is_none() && profiles::safe_id(id)).then_some(id)
}

async fn rates_read(State(state): State<Shared>, headers: HeaderMap) -> Response {
    let Some(requested) = rate_profile(&headers) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid profile");
    };
    let Ok(provider) = state.auth.try_lock() else {
        return busy();
    };
    let Ok(target) = profiles::target(Some(requested)) else {
        return Json(usage::unavailable()).into_response();
    };
    if target.kind == "claude" {
        return Json(usage::unavailable()).into_response();
    }
    // This query is pinned to an immutable profile ID. A background usage
    // read must not block connecting another profile or talking to its agent.
    drop(provider);
    if target.kind == "antigravity" {
        let data = native::query_antigravity(&target, false).await;
        return Json(data.unwrap_or_else(usage::unavailable)).into_response();
    }
    if target.kind == "plan"
        && matches!(session::signed_in(&target, &state.runtime).await, Ok(true))
        && let Ok(data) = rates::read(&target).await
    {
        return Json(data).into_response();
    }
    Json(usage::unavailable()).into_response()
}

fn no_models() -> Value {
    json!({ "models": [], "available": false })
}

async fn models_read(State(state): State<Shared>, headers: HeaderMap) -> Response {
    let Some(requested) = rate_profile(&headers) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid profile");
    };
    let Ok(provider) = state.auth.try_lock() else {
        return busy();
    };
    // Only the exact confirmed profile is queried: no fallback to the active one.
    let Ok(target) = profiles::confirmed(requested) else {
        return Json(no_models()).into_response();
    };
    // The query is pinned to an immutable profile ID and must not block sign-in.
    drop(provider);
    let data = match target.kind.as_str() {
        "plan" => rates::models(&target).await.ok(),
        "antigravity" => native::query_antigravity(&target, true).await,
        _ => None,
    };
    let listed = data.filter(|d| d["models"].as_array().is_some_and(|m| !m.is_empty()));
    Json(listed.unwrap_or_else(no_models)).into_response()
}

async fn profiles_list(State(state): State<Shared>) -> Response {
    let Ok(_lock) = state.auth.try_lock() else {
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
    if let Err(message) = validate_profile(&value) {
        return fail(StatusCode::BAD_REQUEST, message);
    }
    let Ok(mut provider) = state.auth.try_lock() else {
        return busy();
    };
    if provider.login.pending() {
        return busy();
    }
    let deleted = (value["action"] == "delete").then(|| value["id"].as_str().unwrap_or_default());
    if deleted.is_some_and(|id| state.hub.busy(id)) {
        return busy();
    }
    let catalog = match profiles::change(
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
        Err(error) => return upstream(error),
    };
    if let Some(id) = deleted {
        state.clear(id)
    }
    if value["action"] == "add" && value["kind"].as_str().is_some_and(runtime::handles) {
        let mut draft = provider.draft.take();
        let Some(candidate) = draft.as_mut() else {
            return fail(StatusCode::INTERNAL_SERVER_ERROR, "Missing profile");
        };
        let Ok(target) = candidate.target() else {
            return fail(StatusCode::INTERNAL_SERVER_ERROR, "Storage unavailable");
        };
        let configured = state
            .runtime
            .call(&target, "setup", "configure", setup::settings(&value))
            .await;
        match configured {
            Ok(data) if data["connected"] == true => {}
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

async fn session_info(
    State(state): State<Shared>,
    delegated: Option<axum::Extension<app_core::access::Delegated>>,
    body: Body,
) -> Response {
    let value = match read_object(body).await {
        Ok(v) => v,
        Err(e) => return e,
    };
    match mirror::handle_with(&state, value, delegated.is_some()).await {
        Ok(result) => Json(result).into_response(),
        Err(status) => fail(status, "Session unavailable"),
    }
}

fn validate_profile(value: &Value) -> Result<(), &'static str> {
    let object = value.as_object().ok_or("Ожидается JSON-объект")?;
    let action = object
        .get("action")
        .and_then(Value::as_str)
        .ok_or("Поле action должно быть строкой")?;
    let allowed: &[&str] = match action {
        "add" => &[
            "action", "kind", "name", "key", "protocol", "baseUrl", "model",
        ],
        "select" | "delete" => &["action", "id"],
        "rename" => &["action", "id", "name"],
        "limit" => &["action", "id", "limit"],
        _ => return Err("Неизвестное действие"),
    };
    if object.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err("Лишние поля в запросе");
    }
    if action != "add" {
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .ok_or("Поле id должно быть строкой")?;
        if id.is_empty() || id.chars().count() > 64 {
            return Err("Некорректный id профиля");
        }
    }
    if action == "add" || action == "rename" {
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .ok_or("Поле name должно быть строкой")?
            .trim();
        if name.is_empty() {
            return Err("Название пустое");
        }
        if name.chars().count() > 40 {
            return Err("Название слишком длинное");
        }
    }
    match action {
        "add" => setup::validate(value)?,
        "limit" => {
            let limit = object
                .get("limit")
                .and_then(Value::as_u64)
                .ok_or("Поле limit должно быть неотрицательным целым")?;
            if limit > 1_000_000 {
                return Err("Лимит слишком большой");
            }
        }
        _ => {}
    }
    Ok(())
}

/// The body of a chat request: the profile it names and the validated request.
async fn accept_chat(body: Body) -> Result<(String, Value), Response> {
    let value = read_object(body).await?;
    let expected = expected_profile(&value)
        .map_err(|message| fail(StatusCode::BAD_REQUEST, message))?
        .to_owned();
    let request =
        validate_chat(&value).map_err(|message| fail(StatusCode::BAD_REQUEST, message))?;
    if request["agentId"]
        .as_str()
        .is_some_and(app_core::exclusion::is_excluded)
    {
        return Err(fail(StatusCode::FORBIDDEN, "Сотрудник исключён из экипажа"));
    }
    Ok((expected, request))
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
    match state.replays.begin(replay::key(expected, agent, id)) {
        replay::Begin::Done(reply) => Err(Json(json!({"reply":reply})).into_response()),
        replay::Begin::Running => Err(busy()),
        replay::Begin::Fresh(guard) => Ok(Some(guard)),
    }
}

/// The profile this request works with, checked against what the request asks of it.
fn chat_target(
    provider: &Provider,
    expected: &str,
    request: &Value,
) -> Result<profiles::Target, Response> {
    if provider.login.pending() {
        return Err(fail(
            StatusCode::CONFLICT,
            "Идёт вход, дождитесь его завершения",
        ));
    }
    // An assigned profile is selected by ID for this request only. The
    // last tab that happened to change the wizard must never take its place.
    let Ok(target) = profiles::target(Some(expected)) else {
        return Err(fail(StatusCode::CONFLICT, "Профиль недоступен"));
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

/// Sign-in, room in the storage and the profile's request allowance, checked before the model is
/// asked and paid for. `Err` is the answer that ends the request.
async fn chat_allowed(
    state: &Shared,
    target: &profiles::Target,
    agent: &str,
    pause_gen: u64,
) -> Result<(), Response> {
    match session::signed_in(target, &state.runtime).await {
        Ok(true) => {}
        Ok(false) => {
            state.clear(&target.id);
            activity::report(Source::Subscription, &target.id, ActivityState::SignIn);
            if let Err(e) = profiles::set_connected(&target.id, false) {
                return Err(upstream(e));
            }
            return Err(fail(StatusCode::UNAUTHORIZED, "Требуется вход"));
        }
        Err(_) => return Err(fail(StatusCode::BAD_GATEWAY, "Ошибка провайдера")),
    }
    if pause::paused_since(pause_gen) {
        activity::report(Source::Agent, agent, ActivityState::Cancelled);
        return Err(paused_response());
    }
    if !runtime::handles(&target.kind) {
        let headroom = tokio::task::spawn_blocking(|| {
            app_platform::storage::Store::configured().ensure_headroom(CLI_HEADROOM_BYTES)
        })
        .await;
        match headroom {
            Ok(Ok(_)) => {}
            Ok(Err(e)) if e.is_quota() => {
                activity::report(Source::Agent, agent, ActivityState::Limit);
                return Err(fail(
                    StatusCode::INSUFFICIENT_STORAGE,
                    "Недостаточно места в хранилище",
                ));
            }
            _ => {
                activity::report(Source::Agent, agent, ActivityState::Failure);
                return Err(fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Хранилище недоступно",
                ));
            }
        }
    }
    if profiles::charge(&target.id).is_err() {
        activity::report(Source::Subscription, &target.id, ActivityState::Limit);
        return Err(fail(
            StatusCode::TOO_MANY_REQUESTS,
            "Лимит запросов исчерпан",
        ));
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
            activity::report(Source::Agent, &self.agent, ActivityState::Cancelled);
        }
    }
}

/// The answer to the caller once the model has answered; `managed` lines report their own signals.
fn chat_answer(
    result: Result<String, String>,
    turn: &console::Turn,
    agent: &str,
    managed: bool,
) -> Response {
    let report = |state| {
        if !managed {
            activity::report(Source::Agent, agent, state);
        }
    };
    match result {
        Ok(reply) if !runtime::filters::reply_within_bounds(&reply) => {
            report(ActivityState::Failure);
            upstream(chat::REPLY_TOO_LARGE.into())
        }
        Ok(reply) => {
            turn.complete(&reply);
            report(ActivityState::Finished);
            Json(json!({"reply":reply})).into_response()
        }
        Err(error) => {
            report(ActivityState::Failure);
            upstream(error)
        }
    }
}

async fn chat_reply(State(state): State<Shared>, body: Body) -> Response {
    let (expected, request) = match accept_chat(body).await {
        Ok(accepted) => accepted,
        Err(response) => return response,
    };
    let mut replay = match begin_replay(&state, &expected, &request) {
        Ok(guard) => guard,
        Err(response) => return response,
    };
    // Wait briefly for another agent's credential check. We never queue
    // behind a model turn or replay a request that may already be billed.
    let Ok(provider) =
        tokio::time::timeout(std::time::Duration::from_secs(5), state.auth.lock()).await
    else {
        return busy();
    };
    let target = match chat_target(&provider, &expected, &request) {
        Ok(target) => target,
        Err(response) => return response,
    };
    let agent = request["agentId"]
        .as_str()
        .unwrap_or("standalone")
        .to_owned();
    if pause::is_paused() {
        activity::report(Source::Agent, &agent, ActivityState::Cancelled);
        return paused_response();
    }
    let pause_gen = pause::epoch();
    let Ok(turn) = state.hub.reserve(&target.id, &agent) else {
        return busy();
    };
    if let Err(response) = chat_allowed(&state, &target, &agent, pause_gen).await {
        return response;
    }
    drop(provider);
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
        activity::report(Source::Agent, &agent, ActivityState::Working);
    }
    // Every way of calling a model (OpenCode, Codex, Claude, the others) beats while it runs.
    let result = with_beat(
        Some(&agent),
        BEAT,
        chat::reply(
            &target,
            request,
            &state.runtime,
            &state.codex,
            &state.lanes,
            &turn,
        ),
    )
    .await;
    cancel_guard.active = false;
    // The reply is paid for even if a pause cancels the answer: a repeat of this letter gets it back.
    if let (Some(guard), Ok(reply)) = (replay.as_mut(), result.as_ref())
        && runtime::filters::reply_within_bounds(reply)
    {
        guard.finish(reply);
    }
    if pause::paused_since(pause_gen) {
        if !managed {
            activity::report(Source::Agent, &agent, ActivityState::Cancelled);
        }
        return paused_started_response();
    }
    chat_answer(result, &turn, &agent, managed)
}

fn expected_profile(value: &Value) -> Result<&str, &'static str> {
    match value.get("expectedProfile").and_then(Value::as_str) {
        Some(id) if !id.is_empty() && id.chars().count() <= 64 => Ok(id),
        _ => Err("Поле expectedProfile должно быть строкой"),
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

pub(super) fn valid_model_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/ :()".contains(&b))
}

fn validate_chat(value: &Value) -> Result<Value, &'static str> {
    let object = value.as_object().ok_or("Ожидается JSON-объект")?;
    let message = object
        .get("message")
        .and_then(Value::as_str)
        .ok_or("Поле message должно быть строкой")?;
    if message.trim().is_empty() {
        return Err("Сообщение пустое");
    }
    if message
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
    {
        return Err("Недопустимые символы в сообщении");
    }
    if message.chars().count() > MAX_MESSAGE {
        return Err("Сообщение слишком длинное");
    }
    let entries: &[Value] = match object.get("history") {
        None | Some(Value::Null) => &[],
        Some(Value::Array(items)) => items,
        Some(_) => return Err("Поле history должно быть массивом"),
    };
    if entries.len() > MAX_HISTORY {
        return Err("История слишком длинная");
    }
    let mut total = 0usize;
    let mut history = Vec::with_capacity(entries.len());
    for entry in entries {
        let role = entry
            .get("role")
            .and_then(Value::as_str)
            .ok_or("Некорректная запись истории")?;
        if role != "user" && role != "assistant" {
            return Err("Некорректная роль в истории");
        }
        let text = entry
            .get("text")
            .and_then(Value::as_str)
            .ok_or("Некорректная запись истории")?;
        let length = text.chars().count();
        if length > MAX_TEXT {
            return Err("Запись истории слишком длинная");
        }
        total += length;
        if total > MAX_HISTORY_TOTAL {
            return Err("История слишком длинная");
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
            Some("low" | "medium" | "high" | "xhigh") => input["effort"] = effort.clone(),
            _ => return Err("Проверьте уровень рассуждения"),
        }
    }
    if let Some(locale) = object.get("language") {
        if !matches!(locale.as_str(), Some("ru" | "en" | "pt-BR")) {
            return Err("Неизвестный язык");
        }
        input["language"] = locale.clone()
    }
    if let Some(schema) = object.get("responseSchema") {
        if !reply_schema::valid_schema(schema) {
            return Err("Некорректная схема ответа");
        }
        input["responseSchema"] = schema.clone();
    }
    Ok(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, HeaderValue::from_static(value));
        }
        map
    }

    #[test]
    fn requires_bridge_header() {
        assert!(check(&headers(&[("host", "127.0.0.1:3000")])).is_err());
        assert!(
            check(&headers(&[
                ("host", "127.0.0.1:3000"),
                ("x-hornhoof", "other")
            ]))
            .is_err()
        );
        assert!(
            check(&headers(&[
                ("host", "127.0.0.1:3000"),
                ("x-hornhoof", "bridge")
            ]))
            .is_ok()
        );
    }

    #[test]
    fn requires_local_host() {
        for host in ["127.0.0.1", "localhost:5173", "[::1]:8080", "LOCALHOST"] {
            let map = headers(&[("host", host), ("x-hornhoof", "bridge")]);
            assert!(check(&map).is_ok(), "{host}");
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
            assert!(check(&map).is_err(), "{host}");
        }
        assert!(check(&headers(&[("x-hornhoof", "bridge")])).is_err());
    }

    #[test]
    fn origin_must_match_host() {
        let vite = headers(&[
            ("host", "localhost:5173"),
            ("origin", "http://localhost:5173"),
            ("x-hornhoof", "bridge"),
        ]);
        assert!(check(&vite).is_ok());
        let foreign = headers(&[
            ("host", "localhost:5173"),
            ("origin", "http://evil.com"),
            ("x-hornhoof", "bridge"),
        ]);
        assert!(check(&foreign).is_err());
        let null = headers(&[
            ("host", "127.0.0.1:3000"),
            ("origin", "null"),
            ("x-hornhoof", "bridge"),
        ]);
        assert!(check(&null).is_err());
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
        let dir = std::env::temp_dir().join(format!("hh-chat-replay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state: Shared = Arc::new(Bridge {
            replays: replay::Replays::in_dir(dir.clone()),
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
            replays: replay::Replays::in_dir(dir.clone()),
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
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chat_limits() {
        assert!(validate_chat(&json!({ "message": "привет", "history": [] })).is_ok());
        assert!(validate_chat(&json!({ "message": "   " })).is_err());
        assert!(validate_chat(&json!({ "message": "x".repeat(MAX_MESSAGE + 1) })).is_err());
        let instructions = "я".repeat(24_000);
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
        let payload = json!({"message":"🚀".repeat(24_000)}).to_string();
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
#[path = "../tests/flow_tests.rs"]
mod flow_tests;
