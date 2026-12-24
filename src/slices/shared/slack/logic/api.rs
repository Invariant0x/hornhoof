//! shared/slack: personal dialogs with agents and department group conversations carried to Slack.
//! The app, links of others, channels and decisions are the owner's to set up on the local address; each person
//! links their own Slack account with a one-time code and confirms it here; a participant also through a public link.
//! Errors are machine codes: `{"error": "<code>"}`.

#[path = "admin.rs"]
mod admin;
#[path = "answers.rs"]
mod answers;
#[path = "content.rs"]
mod content;
#[path = "engine.rs"]
pub(crate) mod engine;
#[path = "flow.rs"]
mod flow;
#[path = "intake.rs"]
mod intake;
#[path = "live.rs"]
mod live;
#[path = "model.rs"]
pub(crate) mod model;
#[path = "outflow.rs"]
mod outflow;
#[path = "queue.rs"]
pub(crate) mod queue;
#[path = "reactions.rs"]
mod reactions;
#[path = "structure.rs"]
mod structure;
#[path = "web.rs"]
pub(crate) mod web;

use app_core::clock::now_ms;
use app_core::{
    access::{Access, Principal},
    relay,
};
use app_platform::{documents::CREW_PREFIX, ports::Port};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::Response,
    routing::{delete, get, post, put},
};
use engine::{Engine, Parts};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

pub(super) type Failure = (StatusCode, Json<Value>);
pub(super) type Answer = Result<(StatusCode, Json<Value>), Failure>;

pub(super) fn fail(status: StatusCode, code: &str) -> Failure {
    (status, Json(json!({ "error": code, "code": code })))
}

pub(super) fn ok(value: Value) -> Answer {
    Ok((StatusCode::OK, Json(value)))
}

pub(super) fn storage() -> Failure {
    fail(StatusCode::SERVICE_UNAVAILABLE, "storage_unavailable")
}

/// What an error of Slack means to the one who asked: a refused app, a limit, or no answer.
pub(super) fn slack_failure(error: &web::WebError) -> Failure {
    if error.app_refused() {
        fail(StatusCode::BAD_REQUEST, "app_refused")
    } else if error.rate_limited() {
        fail(StatusCode::TOO_MANY_REQUESTS, "rate_limited")
    } else if error.permanent() {
        fail(StatusCode::BAD_GATEWAY, "service_refused")
    } else {
        fail(StatusCode::SERVICE_UNAVAILABLE, "service_unavailable")
    }
}

fn random16() -> [u8; 16] {
    use ring::rand::SecureRandom;
    let mut bytes = [0u8; 16];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .unwrap_or_else(|_| panic!("no system randomness"));
    bytes
}

fn shared() -> Option<Arc<Engine>> {
    static ENGINE: OnceLock<Option<Arc<Engine>>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let files = live::Files::configured().ok()?;
            Engine::new(Parts {
                keep: Arc::new(files),
                clients: web::live(),
                directory: Arc::new(live::Records),
                clock: Arc::new(now_ms),
                random: Arc::new(random16),
                paused: Arc::new(app_core::pause::is_paused),
                receive: app_platform::ports::incoming::receiver(
                    "shared/message-media",
                    super::resources(),
                ),
            })
            .ok()
        })
        .clone()
}

pub(super) fn router() -> Router {
    match shared() {
        Some(engine) => routes(engine),
        None => Router::new().fallback(|| async { storage() }),
    }
}

/// Starts reading Slack and the worker once, at server start. The worker reaches other slices through the
/// platform's checked port.
pub(super) fn start(port: Port) {
    let Some(engine) = shared().filter(|e| e.attach(Arc::new(port))) else {
        return;
    };
    let reader = Arc::clone(&engine);
    tokio::spawn(async move {
        let mut failures = 0u32;
        loop {
            let wait = match reader.poll_once().await {
                Ok(_) => {
                    failures = 0;
                    reader.pause()
                }
                Err(error) => {
                    failures = failures.saturating_add(1);
                    let ms = relay::retry_at(0, failures, error.retry_after);
                    Duration::from_millis(ms)
                }
            };
            tokio::time::sleep(wait).await;
        }
    });
    tokio::spawn(async move {
        loop {
            engine.work_once().await;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
}

pub(crate) fn routes(engine: Arc<Engine>) -> Router {
    Router::new()
        .route("/", get(overview))
        .route("/link", post(issue).delete(unlink_self))
        .route("/link/confirm", post(confirm))
        .route("/app", put(admin::connect).delete(admin::disconnect))
        .route("/links/{member}", delete(admin::revoke))
        .route("/repeat", post(structure::repeat))
        .layer(DefaultBodyLimit::max(4096))
        .layer(middleware::map_response(no_store))
        .with_state(engine)
}

async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// The signed-in person and whether they came through a public link (`access.external`).
fn person(access: Option<Extension<Access>>) -> Result<(Principal, bool), Failure> {
    let access = access
        .map(|Extension(a)| a)
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "unauthorized"))?;
    let user = access
        .user
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "unauthorized"))?;
    if user.id.starts_with(CREW_PREFIX) || user.id.trim().is_empty() {
        return Err(fail(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok((user, access.external))
}

/// The owner, on the local address only: the app, links of others, channels and decisions.
pub(super) fn owner(access: Option<Extension<Access>>) -> Result<Principal, Failure> {
    let (user, external) = person(access)?;
    if external || !user.owner {
        return Err(fail(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok(user)
}

/// Who may take a new link: not the owner's profile through a public link. The owner's link gives the owner's
/// rights in the messenger, and the owner's control is local only. Seeing and dropping a link adds no right.
fn linker(access: Option<Extension<Access>>) -> Result<Principal, Failure> {
    let (user, external) = person(access)?;
    if external && user.owner {
        return Err(fail(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok(user)
}

pub(super) fn body<T>(input: Result<Json<T>, JsonRejection>) -> Result<T, Failure> {
    input
        .map(|Json(v)| v)
        .map_err(|_| fail(StatusCode::BAD_REQUEST, "bad_request"))
}

async fn overview(State(engine): State<Arc<Engine>>, access: Option<Extension<Access>>) -> Answer {
    let (me, external) = person(access)?;
    let now = engine.now();
    let token = engine.keep().token().is_some();
    let mut out = engine
        .read(|s| {
            let link = match (s.links.get(&me.id), s.pending.get(&me.id)) {
                (_, Some(p)) if p.expires_at > now => json!({
                    "state": "pending", "slackId": p.slack_id, "slackName": p.slack_name, "expiresAt": p.expires_at,
                }),
                (Some(l), _) => json!({
                    "state": "linked", "slackId": l.slack_id, "linkedAt": l.linked_at, "threads": l.threads.len(),
                }),
                _ => json!({ "state": "none" }),
            };
            json!({
                "ready": engine.ready(),
                "status": engine.status(),
                "app": s.app.as_ref().filter(|_| token).map(|a| json!({ "team": a.team, "botName": a.bot_name, "url": a.url })),
                "sending": s.consent.send,
                "link": link,
            })
        })
        .map_err(|_| storage())?;
    if me.owner && !external {
        out["admin"] = admin::panel(&engine, token).map_err(|_| storage())?;
    }
    ok(out)
}

async fn issue(State(engine): State<Arc<Engine>>, access: Option<Extension<Access>>) -> Answer {
    let me = linker(access)?;
    let ready =
        engine.read(|s| s.app.is_some()).map_err(|_| storage())? && engine.keep().token().is_some();
    if !ready {
        return Err(fail(StatusCode::CONFLICT, "no_app"));
    }
    let (now, random) = (engine.now(), engine.random());
    let (code, expires_at) = engine
        .change(|s| s.issue_code(&me.id, &me.name, me.owner, now, random))
        .map_err(|_| storage())?;
    ok(json!({ "code": code, "expiresAt": expires_at, "instruction": format!("link {code}") }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Confirm {
    slack_id: String,
}

async fn confirm(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
    input: Result<Json<Confirm>, JsonRejection>,
) -> Answer {
    let me = linker(access)?;
    let input = body(input)?;
    let now = engine.now();
    engine
        .change(|s| s.confirm_link(&me.id, &input.slack_id, now))
        .map_err(|_| storage())?
        .map_err(|code| fail(StatusCode::CONFLICT, code))?;
    ok(json!({ "state": "linked", "slackId": input.slack_id }))
}

async fn unlink_self(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
) -> Answer {
    let (me, _) = person(access)?;
    engine.change(|s| s.unlink(&me.id)).map_err(|_| storage())?;
    structure::admit_all(&engine).await;
    ok(json!({ "state": "none" }))
}

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
