//! shared/telegram: personal dialogs with agents and department group conversations carried to Telegram.
//! The bot is the owner's to set up on the local address. The bot knows a person by the nick written in their
//! card: their own, or anyone's for the owner.
//! Errors are machine codes: `{"error": "<code>"}`.

#[path = "bot.rs"]
pub(crate) mod bot;
#[path = "content.rs"]
mod content;
#[path = "engine.rs"]
pub(crate) mod engine;
#[path = "live.rs"]
mod live;
#[path = "model.rs"]
pub(crate) mod model;
#[path = "structure.rs"]
mod structure;

use app_core::access::{Access, Principal};
use app_core::clock::now_ms;
use app_core::relay;
use app_platform::{documents::CREW_PREFIX, ports::Port};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, put},
};
use engine::{Engine, Parts};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, OnceLock, atomic::Ordering},
    time::Duration,
};

type Failure = (StatusCode, Json<Value>);
type Answer = Result<(StatusCode, Json<Value>), Failure>;

fn fail(status: StatusCode, code: &str) -> Failure {
    (status, Json(json!({ "error": code })))
}

fn ok(value: Value) -> Answer {
    Ok((StatusCode::OK, Json(value)))
}

fn storage() -> Failure {
    fail(StatusCode::SERVICE_UNAVAILABLE, "storage_unavailable")
}

fn unreachable() -> Failure {
    fail(StatusCode::SERVICE_UNAVAILABLE, "telegram_unreachable")
}

fn shared() -> Option<Arc<Engine>> {
    static ENGINE: OnceLock<Option<Arc<Engine>>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let files = live::Files::configured().ok()?;
            Engine::new(Parts {
                keep: Arc::new(files),
                bots: bot::live(),
                directory: Arc::new(live::Records),
                receive: app_platform::ports::incoming::receiver(
                    "shared/message-media",
                    super::resources(),
                ),
                carry: Arc::new(|input| {
                    let service = app_platform::documents::crew_principal("telegram", "Service");
                    app_platform::operations::call(
                        "shared/message-media",
                        &service,
                        "carry",
                        input,
                        super::resources(),
                    )
                }),
                clock: Arc::new(now_ms),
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

/// Starts polling and the worker once, at server start. The worker reaches other slices through the
/// platform's checked port (P1).
pub(super) fn start(port: Port) {
    let Some(engine) = shared().filter(|e| e.attach(Arc::new(port))) else {
        return;
    };
    let poller = Arc::clone(&engine);
    tokio::spawn(async move {
        let mut failures = 0u32;
        loop {
            if poller.api().is_none() {
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            }
            match poller.poll_once(engine::POLL_TIMEOUT_S).await {
                Ok(_) => failures = 0,
                Err(error) => {
                    failures = failures.saturating_add(1);
                    // The wait from now: what Telegram asked for, else the doubling.
                    let wait = relay::retry_at(0, failures, error.retry_after);
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                }
            }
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
        .route("/nick/{member}", put(nick))
        .route("/bot", put(connect).delete(disconnect))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(engine)
}

/// The signed-in person and whether they came through a public link (`access.external`).
fn person(access: Option<Extension<Access>>) -> Result<(Principal, bool), Failure> {
    let Some(Extension(access)) = access else {
        return Err(fail(StatusCode::UNAUTHORIZED, "unauthorized"));
    };
    let user = access
        .user
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "unauthorized"))?;
    if user.id.starts_with(CREW_PREFIX) || user.id.trim().is_empty() {
        return Err(fail(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok((user, access.external))
}

/// The owner, on the local address only: the bot.
fn owner(access: Option<Extension<Access>>) -> Result<Principal, Failure> {
    let (user, external) = person(access)?;
    if external || !user.owner {
        return Err(fail(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok(user)
}

fn body<T>(input: Result<Json<T>, JsonRejection>) -> Result<T, Failure> {
    input
        .map(|Json(v)| v)
        .map_err(|_| fail(StatusCode::BAD_REQUEST, "bad_request"))
}

async fn overview(State(engine): State<Arc<Engine>>, access: Option<Extension<Access>>) -> Answer {
    let (me, external) = person(access)?;
    let token = engine.keep().token().is_some();
    let admin = me.owner && !external;
    let out = engine
        .read(|s| {
            let mut out = json!({
                "me": me.id,
                "writes": !(me.owner && external),
                "ready": engine.ready(),
                "status": engine.status(),
                "bot": s.bot.as_ref().filter(|_| token).map(|b| json!({ "username": b.username })),
                "nick": s.nicks.get(&me.id).map(|n| n.nick.as_str()).unwrap_or_default(),
                "linked": s.links.contains_key(&me.id),
            });
            if !admin {
                return out;
            }
            out["admin"] = json!({
                "tokenStored": token,
                "lacking": engine.lacking.lock().ok().and_then(|l| *l),
                "people": s.nicks.keys().chain(s.links.keys()).map(|m| (m.clone(), json!({
                    "nick": s.nicks.get(m).map(|n| n.nick.as_str()).unwrap_or_default(),
                    "linked": s.links.contains_key(m),
                }))).collect::<serde_json::Map<_, _>>(),
                "groups": s.groups.iter().map(|(chat, g)| json!({
                    "chatId": chat, "title": g.title, "topics": g.topics.len(), "blocked": g.blocked,
                })).collect::<Vec<_>>(),
                // Letters that already failed once: a fresh one is only on its way.
                "stuck": {
                    "incoming": s.incoming.iter().filter(|i| i.attempts > 0).count(),
                    "outgoing": s.outgoing.iter().filter(|o| o.attempts > 0).count(),
                },
            });
            out
        })
        .map_err(|_| storage())?;
    ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Typed {
    nick: String,
}

/// The «Telegram» field of a card: the person writes their own, the owner anyone's. The owner's rights in the
/// messenger come with the owner's binding, so through a public link the owner writes nothing.
async fn nick(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
    Path(member): Path<String>,
    input: Result<Json<Typed>, JsonRejection>,
) -> Answer {
    let (me, external) = person(access)?;
    if (me.owner && external) || (!me.owner && member != me.id) {
        return Err(fail(StatusCode::FORBIDDEN, "forbidden"));
    }
    let nick = model::nick_of(&body(input)?.nick)
        .ok_or_else(|| fail(StatusCode::BAD_REQUEST, "nick_invalid"))?;
    let (name, owner) = engine
        .account(&member)
        .ok_or_else(|| fail(StatusCode::SERVICE_UNAVAILABLE, "membership_unavailable"))?
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "not_found"))?;
    // A nick belongs to one person; one who has left the project holds none.
    let holder = engine
        .read(|s| {
            s.nicks
                .iter()
                .find(|(m, n)| !nick.is_empty() && n.nick == nick && **m != member)
                .map(|(m, _)| m.clone())
        })
        .map_err(|_| storage())?;
    if let Some(holder) = &holder
        && !matches!(engine.account(holder), Some(None))
    {
        return Err(fail(StatusCode::CONFLICT, "telegram_taken"));
    }
    engine
        .change(|s| {
            if let Some(holder) = &holder {
                s.nicks.remove(holder);
                s.unlink(holder);
            }
            s.set_nick(&member, model::Nick { nick, name, owner });
        })
        .map_err(|_| storage())?;
    engine.brought.store(0, Ordering::Relaxed);
    ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connect {
    token: String,
}

async fn connect(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
    input: Result<Json<Connect>, JsonRejection>,
) -> Answer {
    owner(access)?;
    let token = body(input)?.token.trim().to_owned();
    if !bot::token_shape(&token) {
        return Err(fail(StatusCode::BAD_REQUEST, "token_invalid"));
    }
    let api = engine.api_for(&token);
    let me = match api.call("getMe", json!({})).await {
        Ok(me) => me,
        Err(e) if matches!(e.code, Some(401 | 404)) => {
            return Err(fail(StatusCode::BAD_REQUEST, "token_invalid"));
        }
        Err(_) => return Err(unreachable()),
    };
    let (Some(id), Some(username), true) = (
        me["id"].as_i64(),
        me["username"].as_str(),
        me["is_bot"].as_bool() == Some(true),
    ) else {
        return Err(fail(StatusCode::BAD_REQUEST, "token_invalid"));
    };
    api.call("deleteWebhook", json!({ "drop_pending_updates": false }))
        .await
        .map_err(|_| unreachable())?;
    engine
        .keep()
        .set_token(Some(&token))
        .map_err(|_| fail(StatusCode::SERVICE_UNAVAILABLE, "no_private_storage"))?;
    let replaced = engine
        .change(|s| s.set_bot(id, username))
        .map_err(|_| storage())?;
    engine.set_status("idle");
    ok(json!({ "bot": { "username": username }, "replaced": replaced }))
}

async fn disconnect(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
) -> Answer {
    owner(access)?;
    let _ = engine.keep().set_token(None);
    engine
        .change(|s| {
            s.bot = None;
            for link in s.links.values_mut() {
                link.topics.clear();
                link.heard.clear();
            }
            s.groups.clear();
            s.incoming.clear();
            s.awaiting.clear();
            s.outgoing.clear();
            s.replies.clear();
        })
        .map_err(|_| storage())?;
    ok(json!({ "bot": null }))
}

#[cfg(test)]
#[path = "../tests/bot_api_tests.rs"]
mod bot_api_tests;
#[cfg(test)]
#[path = "../tests/secret_tests.rs"]
mod secret_tests;
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
