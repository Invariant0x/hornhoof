//! shared/slack: personal dialogs with agents and department group conversations carried to Slack.
//! The app, links of others, channels and decisions are the owner's to set up; each person
//! links their own Slack account with a one-time code and confirms it here; a participant also through a public link.
//! Errors are machine codes: `{"error": "<code>"}`.

#[path = "admin.rs"]
mod admin;
#[path = "codes.rs"]
mod codes;
#[path = "connection.rs"]
mod connection;
#[path = "engine.rs"]
pub(crate) mod engine;
#[path = "feed.rs"]
mod feed;
#[path = "live.rs"]
mod live;
#[path = "look.rs"]
mod look;
#[path = "manage.rs"]
pub(crate) mod manage;
#[path = "model.rs"]
pub(crate) mod model;
#[path = "reactions.rs"]
mod reactions;
#[path = "structure.rs"]
mod structure;
#[path = "talk.rs"]
mod talk;
#[path = "words.rs"]
mod words;

use app_core::{
    access::{Access, Principal},
    clock::now_ms,
};
use app_platform::{
    access::person,
    aicore,
    errors::{Refusal, body, coded},
    ports::{Port, company::Records},
};
use app_platform::{operations::call, tools::allowed};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{delete, get, post, put},
};
use engine::{Engine, Parts};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};

pub(super) type Failure = Refusal;
pub(super) type Answer = Result<Json<Value>, Failure>;

pub(super) fn storage() -> Failure {
    coded(StatusCode::SERVICE_UNAVAILABLE, "storage_unavailable")
}

/// What an error of Slack means to the one who asked: a refused app, a limit, or no answer.
pub(super) fn slack_failure(error: &manage::SlackError) -> Failure {
    if error.app_refused() {
        coded(StatusCode::BAD_REQUEST, "app_refused")
    } else if error.rate_limited() {
        coded(StatusCode::TOO_MANY_REQUESTS, "rate_limited")
    } else if error.permanent() {
        coded(StatusCode::BAD_GATEWAY, "service_refused")
    } else {
        coded(StatusCode::SERVICE_UNAVAILABLE, "service_unavailable")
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
                core: Arc::new(|op, body| Box::pin(aicore::ask(op, body))),
                directory: Arc::new(Records {
                    membership: live::MEMBERSHIP,
                    inbox: engine::INBOX,
                    resources: super::resources(),
                }),
                receive: app_platform::ports::incoming::receiver(
                    "shared/message-media",
                    super::resources(),
                ),
                carry: app_platform::ports::incoming::carrier(
                    "shared/message-media",
                    "slack",
                    super::resources(),
                ),
                clock: Arc::new(now_ms),
                random: Arc::new(random16),
                paused: Arc::new(app_core::pause::is_paused),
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

/// Starts looking after Slack once, at server start. The loop reaches other slices through the platform's
/// checked port.
pub(super) fn start(port: Port) {
    let Some(engine) = shared().filter(|e| e.attach(Arc::new(port))) else {
        return;
    };
    aicore::on_inbound("slack", |event| {
        Box::pin(async move { shared()?.take(&event).await })
    });
    tokio::spawn(engine.follow());
}

/// The tool `slack`, for `operations.rs`: `connect` takes the app's token from the vault record named, `move` is
/// the page's «Move to Slack». Blocks.
pub(super) fn tool(who: &Principal, input: &Value) -> Value {
    let secret = |name: &str| {
        let who = app_platform::documents::crew_principal("slack", "Service");
        let asker = input["agent"].as_str().unwrap_or_default();
        let asker = app_platform::documents::stored_member_name("shared/crew", asker);
        let reason = format!("connect the Slack app, asked by {asker}");
        let ask = json!({ "entry": name, "reason": reason });
        app_platform::tools::key_of(app_platform::operations::call(
            "shared/vault",
            &who,
            "secret",
            ask,
            super::resources(),
        ))
    };
    let may = || {
        allowed(call(
            "shared/crew",
            who,
            "may",
            json!({}),
            super::resources(),
        ))
    };
    let Some(engine) = shared() else {
        return app_platform::tools::not_now();
    };
    app_platform::tools::waited(asked(&engine, input, may, secret))
}

async fn asked(
    engine: &Arc<Engine>,
    input: &Value,
    may: impl Fn() -> bool,
    secret: impl Fn(&str) -> Option<String>,
) -> Value {
    if !may() {
        return json!({ "refused": app_platform::tools::NOT_A_MEMBERS });
    }
    let done = if input["do"] == "move" {
        let language = input["language"].as_str().unwrap_or_default().to_owned();
        let moved = structure::move_to_slack(engine, language).await;
        moved.map(|()| "The chats are moving to Slack.")
    } else {
        let name = input["key"].as_str().unwrap_or_default().trim();
        let Some(token) = secret(name) else {
            let why = format!("The vault gave no record named \"{name}\".");
            return json!({ "refused": why });
        };
        let connected = admin::connect_app(engine, &token).await;
        connected.map(|()| "The Slack app is connected.")
    };
    match done {
        Ok(words) => json!({ "done": words }),
        Err((_, Json(why))) => json!({ "refused": why_of(why["code"].as_str()) }),
    }
}

/// The page's codes in words for an agent.
fn why_of(code: Option<&str>) -> &'static str {
    match code {
        Some("token_invalid") => "The record holds no Slack bot token (xoxb-…).",
        Some("app_refused") => "Slack does not take the token of that record.",
        Some("no_app") => "No Slack app is connected yet: connect it first.",
        Some("paused") => "The ship is paused.",
        Some("rate_limited" | "service_refused" | "service_unavailable") => {
            "Slack does not answer now."
        }
        _ => "The ship could not do it.",
    }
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
        .with_state(engine)
}

async fn overview(State(engine): State<Arc<Engine>>, access: Option<Extension<Access>>) -> Answer {
    let me = person(access)?;
    let now = engine.now();
    let token = engine.keep().token().is_some();
    let mut out = engine
        .read(|s| {
            let link = match (s.links.get(&me.id), s.pending.get(&me.id)) {
                (_, Some(p)) if p.expires_at > now => {
                    json!({ "state": "pending", "slackId": p.slack_id })
                }
                (Some(_), _) => json!({ "state": "linked" }),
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
    if me.owner {
        out["admin"] = admin::panel(&engine).map_err(|_| storage())?;
    }
    Ok(Json(out))
}

async fn issue(State(engine): State<Arc<Engine>>, access: Option<Extension<Access>>) -> Answer {
    let me = person(access)?;
    if engine.connection().is_none() {
        return Err(coded(StatusCode::CONFLICT, "no_app"));
    }
    let (now, random) = (engine.now(), engine.random());
    let code = engine
        .change(|s| s.issue_code(&me.id, &me.name, me.owner, now, random))
        .map_err(|_| storage())?;
    Ok(Json(json!({ "instruction": format!("link {code}") })))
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
    let me = person(access)?;
    let input = body(input)?;
    let now = engine.now();
    engine
        .change(|s| s.confirm_link(&me.id, &input.slack_id, now))
        .map_err(|_| storage())?
        .map_err(|code| coded(StatusCode::CONFLICT, code))?;
    Ok(Json(json!({})))
}

async fn unlink_self(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
) -> Answer {
    let me = person(access)?;
    engine.change(|s| s.unlink(&me.id)).map_err(|_| storage())?;
    structure::admit_all(&engine).await;
    Ok(Json(json!({})))
}

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
