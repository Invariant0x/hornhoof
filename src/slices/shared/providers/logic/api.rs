#[path = "assignment.rs"]
mod assignment;
#[path = "clients.rs"]
mod clients;
#[path = "core.rs"]
mod core;
/// Decision B: the hand-in of a task's branch, made inside the boundary.
#[path = "hand_in.rs"]
mod hand_in;
/// F91: the other computer's copy of a task, made from the ship's package.
#[path = "package_in.rs"]
mod package_in;
#[path = "place.rs"]
mod place;
#[path = "figures.rs"]
mod figures;
#[path = "keys.rs"]
mod keys;
#[path = "link.rs"]
mod link;
#[path = "looks.rs"]
mod looks;
#[path = "places.rs"]
mod places;
#[path = "profiles.rs"]
mod profiles;
#[path = "signin.rs"]
mod signin;
use signin::{No, SignIns, Ticket};

/// Operation `place`: what one agent works on.
pub(super) fn place(asked: &Value) -> Option<Value> {
    aicore::wait(place::place(&looks::ship(), asked))
}

/// F101: the ship put this computer out: the sign-ins at the core and the files here go.
pub(super) fn forget_ship() -> Result<(), String> {
    let removed = aicore::wait(core::forget_all(core::live()));
    removed.ok_or("The core does not answer")??;
    profiles::forget_files()
}

/// The ship put this computer out: what a task's copy has and the ship has not goes to the task's mail.
pub(super) async fn leave_task(task: &str) -> Result<(), &'static str> {
    package_in::leave(task).await
}
#[path = "task_copy.rs"]
mod task_copy;
#[path = "threshold.rs"]
mod threshold;


use app_platform::aicore;
use axum::{
    Json, Router,
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::Arc;

const MAX_BODY: usize = 256 * 1024;

pub(super) fn router() -> Router {
    routes(SignIns::new(looks::ship()))
}

fn routes(state: SignIns) -> Router {
    Router::new()
        .route("/login", post(start_login))
        .route("/login/check", post(check_login))
        .route("/login/code", post(confirm_login))
        .route("/cancel", post(cancel))
        .route("/profiles", get(profiles_list).post(profiles_change))
        .route("/rates", get(rates_read))
        .route("/tokens", get(tokens_read))
        .route("/models", get(models_read))
        .route("/client-versions", get(client_versions))
        .route_layer(middleware::from_fn(guard))
        .with_state(state)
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

fn refused(no: No) -> Response {
    let mut told = json!({ "error": no.why });
    if let Some(code) = no.code {
        told["code"] = json!(code);
    }
    (no.status, Json(told)).into_response()
}

fn answered(result: Result<Value, No>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(no) => refused(no),
    }
}

async fn ticketed(body: Body) -> Result<(Ticket, Option<String>), Response> {
    let mut value = read_object(body).await?;
    let code = value.as_object_mut().and_then(|o| o.remove("code"));
    let code = code.and_then(|c| c.as_str().map(str::to_owned));
    Ok((Ticket::parse(value).map_err(refused)?, code))
}

/// A call of another installation signs into the profile it names; this computer's own screen into the chosen one.
async fn start_login(
    State(state): State<SignIns>,
    delegated: Option<axum::Extension<app_core::access::Delegated>>,
    body: Body,
) -> Response {
    match ticketed(body).await {
        Ok((ticket, _)) => answered(state.start(ticket, delegated.is_some()).await),
        Err(response) => response,
    }
}

async fn check_login(State(state): State<SignIns>, body: Body) -> Response {
    match ticketed(body).await {
        Ok((ticket, _)) => answered(state.check(ticket).await),
        Err(response) => response,
    }
}

async fn confirm_login(State(state): State<SignIns>, body: Body) -> Response {
    match ticketed(body).await {
        Ok((ticket, Some(code))) => answered(state.code(ticket, &code).await),
        Ok((_, None)) => fail(StatusCode::BAD_REQUEST, "Enter the confirmation code"),
        Err(response) => response,
    }
}

async fn cancel(State(state): State<SignIns>, body: Body) -> Response {
    match ticketed(body).await {
        Ok((ticket, _)) => answered(state.cancel(ticket).await),
        Err(response) => response,
    }
}

fn rate_profile(headers: &HeaderMap) -> Option<&str> {
    let mut fields = headers.get_all("x-hornhoof-profile").iter();
    let id = fields.next()?.to_str().ok()?;
    (fields.next().is_none() && profiles::safe_id(id)).then_some(id)
}

async fn rates_read(State(state): State<SignIns>, headers: HeaderMap) -> Response {
    let Some(requested) = rate_profile(&headers) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid profile");
    };
    Json(state.looks.limits(requested).await).into_response()
}

async fn models_read(State(state): State<SignIns>, headers: HeaderMap) -> Response {
    let Some(requested) = rate_profile(&headers) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid profile");
    };
    Json(state.looks.models(requested).await).into_response()
}

/// `models` for another slice (operations.rs): the same answer as the route.
pub(super) fn models_of(profile: &str) -> Option<Value> {
    let looks = looks::ship();
    aicore::wait(async move { looks.models(profile).await })
}

/// `limits` for another slice (operations.rs): the same answer as the `rates` route.
pub(super) fn limits_of(profile: &str) -> Option<Value> {
    limits_in(looks::ship(), profile)
}

fn limits_in(looks: Arc<looks::Looks>, profile: &str) -> Option<Value> {
    aicore::wait(async move { looks.limits(profile).await })
}

/// The core counts the tokens and answers in the shape the page has; `since` is the viewer's midnight.
async fn tokens_read(State(state): State<SignIns>, headers: HeaderMap) -> Response {
    let Some(requested) = rate_profile(&headers) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid profile");
    };
    let since = headers
        .get("x-hornhoof-since")
        .and_then(|v| v.to_str().ok());
    let Some(since) = since.and_then(|s| s.parse::<u64>().ok()) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid time");
    };
    Json(state.spent(requested, since).await).into_response()
}

async fn profiles_list(State(state): State<SignIns>) -> Response {
    answered(state.list().await)
}

async fn profiles_change(
    State(state): State<SignIns>,
    delegated: Option<axum::Extension<app_core::access::Delegated>>,
    body: Body,
) -> Response {
    let value = match read_object(body).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if let Err(message) = validate_profile(&value, delegated.is_some()) {
        return fail(StatusCode::BAD_REQUEST, message);
    }
    answered(state.change(&value, delegated.is_some()).await)
}

/// `take` and `put` carry a sign-in: only the fleet asks them, never a page.
fn validate_profile(value: &Value, delegated: bool) -> Result<(), &'static str> {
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
        "take" if delegated => &["action", "id", "last"],
        "put" if delegated => &["action", "id", "name", "kind", "package"],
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
    if action == "add" {
        profiles::name_of(value)?;
    }
    Ok(())
}

/// The versions of the clients are the captain's only; another installation is refused.
fn captain(
    delegated: Option<axum::Extension<app_core::access::Delegated>>,
    access: Option<axum::Extension<app_core::access::Access>>,
) -> Result<(), Response> {
    if delegated.is_none() && app_platform::access::captain(access).is_ok() {
        return Ok(());
    }
    Err(fail(
        StatusCode::FORBIDDEN,
        "Client versions are available only to the owner",
    ))
}

async fn client_versions(
    State(state): State<SignIns>,
    delegated: Option<axum::Extension<app_core::access::Delegated>>,
    access: Option<axum::Extension<app_core::access::Access>>,
) -> Response {
    match captain(delegated, access) {
        Ok(()) => match clients::versions(&state.looks.core).await {
            Ok(told) => Json(told).into_response(),
            Err(why) => refused(why.into()),
        },
        Err(refused) => refused,
    }
}

/// F45: the rule of the threshold on another computer's figures (`threshold`, operations.rs).
pub(super) fn threshold_of(figures: &Value, provider: &str) -> Value {
    threshold::judged(figures, provider)
}

/// F45: what the crew slice is told of the profiles it asks about (`usage`, operations.rs).
pub(super) fn usage_report(asked: &[&str]) -> Option<Value> {
    let looks = looks::ship();
    let known = aicore::wait(core::profiles(&looks.core))?.unwrap_or_default();
    Some(threshold::report(asked, &known, &looks))
}

/// The copy of a task of the ship on this computer (`package_in::of_ship`), for `shared/machines`.
pub(super) async fn task_copy(task: &str, give: bool) -> Result<std::path::PathBuf, &'static str> {
    package_in::of_ship(task, give).await
}

/// "Done" on the board hands the work in: the branch of the task's copy, for the board to take. `None`: no
/// runtime to make it on.
pub(super) fn hand_in(agent: &str, task: &str) -> Option<Value> {
    let runtime = tokio::runtime::Handle::try_current().ok()?;
    let copies = task_copy::Copies::default();
    Some(runtime.block_on(hand_in::of_task(copies, agent, task)))
}

#[cfg(test)]
#[path = "../tests/api_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/alone.rs"]
mod alone;


#[cfg(test)]
#[path = "../tests/models_operation_tests.rs"]
mod models_operation_tests;

#[cfg(test)]
#[path = "../tests/fake_core.rs"]
mod fake_core;

#[cfg(test)]
#[path = "../tests/routes_tests.rs"]
mod routes_tests;
