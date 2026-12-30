//! shared/telegram: the bot, who people are in Telegram and the topics for departments and agents.
//! The bot is the owner's to set up. The bot knows a person by the nick written in their
//! card: their own, or anyone's for the owner.
//! Errors are machine codes: `{"error": "<code>"}`.

#[path = "bot.rs"]
pub(crate) mod bot;
#[path = "connection.rs"]
mod connection;
#[path = "engine.rs"]
pub(crate) mod engine;
#[path = "feed.rs"]
mod feed;
#[path = "files.rs"]
mod files;
#[path = "live.rs"]
mod live;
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

use app_core::access::Access;
use app_core::clock::now_ms;
use app_platform::{
    access::{captain, person},
    aicore,
    errors::{Refusal, body, coded},
    ports::{Port, company::Records},
};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, put},
};
use connection::Unconnected;
use engine::{Engine, Parts};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock, atomic::Ordering},
    time::Duration,
};

type Failure = Refusal;
type Answer = Result<Json<Value>, Failure>;

fn storage() -> Failure {
    coded(StatusCode::SERVICE_UNAVAILABLE, "storage_unavailable")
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
                    "telegram",
                    super::resources(),
                ),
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

/// Starts the worker once, at server start. It reaches other slices through the platform's checked port (P1).
pub(super) fn start(port: Port) {
    let Some(engine) = shared().filter(|e| e.attach(Arc::new(port))) else {
        return;
    };
    aicore::on_inbound("telegram", |event| {
        Box::pin(async move { shared()?.take(&event).await })
    });
    tokio::spawn(async move {
        loop {
            engine.keep_up().await;
            engine.carry().await;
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

async fn overview(State(engine): State<Arc<Engine>>, access: Option<Extension<Access>>) -> Answer {
    let me = person(access)?;
    let status = engine.status().await;
    let admin = me.owner;
    let out = engine
        .read(|s| {
            let mut out = json!({
                "me": me.id,
                "status": status,
                "bot": s.bot.as_ref().filter(|_| s.connected).map(|b| json!({ "username": b.username })),
                "nick": s.nicks.get(&me.id).map(|n| n.nick.as_str()).unwrap_or_default(),
                "linked": s.links.contains_key(&me.id),
            });
            if !admin {
                return out;
            }
            out["admin"] = json!({
                "lacking": engine.lacking.lock().ok().and_then(|l| *l),
                "stillInGroup": engine.still_in.lock().map(|s| s.clone()).unwrap_or_default(),
                "people": s.nicks.iter().map(|(m, n)| (m, &n.nick)).collect::<BTreeMap<_, _>>(),
                "groups": s.groups.iter().map(|(chat, g)| json!({
                    "chatId": chat, "title": g.title, "topics": g.topics.len(),
                })).collect::<Vec<_>>(),
            });
            out
        })
        .map_err(|_| storage())?;
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Typed {
    nick: String,
}

/// The «Telegram» field of a card: the person writes their own, the owner anyone's.
async fn nick(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
    Path(member): Path<String>,
    input: Result<Json<Typed>, JsonRejection>,
) -> Answer {
    let me = person(access)?;
    if !me.owner && member != me.id {
        return Err(coded(StatusCode::FORBIDDEN, "forbidden"));
    }
    let nick = model::nick_of(&body(input)?.nick)
        .ok_or_else(|| coded(StatusCode::BAD_REQUEST, "nick_invalid"))?;
    let (name, owner) = engine
        .account(&member)
        .ok_or_else(|| coded(StatusCode::SERVICE_UNAVAILABLE, "membership_unavailable"))?
        .ok_or_else(|| coded(StatusCode::NOT_FOUND, "not_found"))?;
    // A nick belongs to one person; one who has left the project holds none.
    let holder = engine
        .read(|s| {
            s.nicks
                .iter()
                .find(|(m, n)| !nick.is_empty() && n.nick == nick && **m != member)
                .map(|(m, _)| m.clone())
        })
        .map_err(|_| storage())?;
    if let Some(holder) = &holder {
        match engine.account(holder) {
            None => {
                return Err(coded(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "membership_unavailable",
                ));
            }
            Some(Some(_)) => return Err(coded(StatusCode::CONFLICT, "telegram_taken")),
            Some(None) => {}
        }
    }
    let saved = engine
        .change(|s| {
            if !nick.is_empty()
                && s.nicks.iter().any(|(m, n)| {
                    n.nick == nick && *m != member && holder.as_deref() != Some(m.as_str())
                })
            {
                return Err("telegram_taken");
            }
            if let Some(holder) = &holder
                && s.nicks.get(holder).is_some_and(|n| n.nick == nick)
            {
                s.nicks.remove(holder);
                s.unlink(holder);
            }
            s.set_nick(&member, model::Nick { nick, name, owner });
            Ok(())
        })
        .map_err(|_| storage())?;
    if saved == Err("telegram_taken") {
        return Err(coded(StatusCode::CONFLICT, "telegram_taken"));
    }
    engine.brought.store(0, Ordering::Relaxed);
    Ok(Json(json!({})))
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
    captain(access)?;
    let token = body(input)?.token.trim().to_owned();
    let id = bot::token_id(&token)
        .ok_or_else(|| coded(StatusCode::BAD_REQUEST, "token_invalid"))?;
    let _bot = engine.bot_change.lock().await;
    let username = engine.connect(id, &token).await.map_err(refusal)?;
    Ok(Json(json!({ "bot": { "username": username } })))
}

fn refusal(why: Unconnected) -> Failure {
    match why {
        Unconnected::TokenInvalid => coded(StatusCode::BAD_REQUEST, "token_invalid"),
        Unconnected::Unreachable => {
            coded(StatusCode::SERVICE_UNAVAILABLE, "telegram_unreachable")
        }
        Unconnected::Unsaved => storage(),
    }
}

async fn disconnect(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
) -> Answer {
    captain(access)?;
    let _bot = engine.bot_change.lock().await;
    engine.disconnect().await.map_err(refusal)?;
    Ok(Json(json!({ "bot": null })))
}

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
