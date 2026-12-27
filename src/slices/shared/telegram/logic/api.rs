//! shared/telegram: personal dialogs with agents and department group conversations carried to Telegram.
//! The bot is the owner's to set up. The bot knows a person by the nick written in their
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

use app_core::access::Access;
use app_core::clock::now_ms;
use app_core::relay;
use app_platform::{
    access::{captain, person},
    errors::{Refusal, body, coded},
    ports::{Port, company::Records},
};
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
    collections::BTreeMap,
    sync::{Arc, OnceLock, atomic::Ordering},
    time::Duration,
};

type Failure = Refusal;
type Answer = Result<Json<Value>, Failure>;

fn storage() -> Failure {
    coded(StatusCode::SERVICE_UNAVAILABLE, "storage_unavailable")
}

fn unreachable() -> Failure {
    coded(StatusCode::SERVICE_UNAVAILABLE, "telegram_unreachable")
}

fn shared() -> Option<Arc<Engine>> {
    static ENGINE: OnceLock<Option<Arc<Engine>>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let files = live::Files::configured().ok()?;
            Engine::new(Parts {
                keep: Arc::new(files),
                bots: bot::live(),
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

async fn overview(State(engine): State<Arc<Engine>>, access: Option<Extension<Access>>) -> Answer {
    let me = person(access)?;
    let token = engine.keep().token().is_some();
    let admin = me.owner;
    let out = engine
        .read(|s| {
            let mut out = json!({
                "me": me.id,
                "status": engine.status(),
                "bot": s.bot.as_ref().filter(|_| token).map(|b| json!({ "username": b.username })),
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
    if !bot::token_shape(&token) {
        return Err(coded(StatusCode::BAD_REQUEST, "token_invalid"));
    }
    let api = engine.api_for(&token);
    let me = match api.call("getMe", json!({})).await {
        Ok(me) => me,
        Err(e) if matches!(e.code, Some(401 | 404)) => {
            return Err(coded(StatusCode::BAD_REQUEST, "token_invalid"));
        }
        Err(_) => return Err(unreachable()),
    };
    let (Some(id), Some(username), true) = (
        me["id"].as_i64(),
        me["username"].as_str(),
        me["is_bot"].as_bool() == Some(true),
    ) else {
        return Err(coded(StatusCode::BAD_REQUEST, "token_invalid"));
    };
    let _bot = engine.bot_change.lock().await;
    api.call("deleteWebhook", json!({ "drop_pending_updates": false }))
        .await
        .map_err(|_| unreachable())?;
    let refused = coded(StatusCode::SERVICE_UNAVAILABLE, "no_private_storage");
    let replaced = token_with_state(&engine, Some(&token), refused, |s| s.set_bot(id, username))?;
    if replaced {
        engine.reset_runtime();
    } else {
        engine.set_status("idle");
        engine.brought.store(0, Ordering::Relaxed);
        if let Ok(mut lacking) = engine.lacking.lock() {
            *lacking = None;
        }
    }
    Ok(Json(json!({ "bot": { "username": username } })))
}

/// [`relay::with_token`] on this slice's keeper and state.
fn token_with_state<T>(
    engine: &Engine,
    token: Option<&str>,
    refused: Failure,
    f: impl FnOnce(&mut model::State) -> T,
) -> Result<T, Failure> {
    let keep = engine.keep();
    let set = |token: Option<&str>| keep.set_token(token);
    let change = || engine.change(f).map_err(|_| storage());
    relay::with_token(keep.token(), token, set, refused, change)
}

async fn disconnect(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
) -> Answer {
    captain(access)?;
    let _bot = engine.bot_change.lock().await;
    // The bot, its groups and the topics stay: Telegram does not say them again when the same bot comes back.
    token_with_state(&engine, None, storage(), |s| {
        // What is said while the bot is away stays where it was said: each group begins at its end again,
        // and a person's topic gets the last lines of their dialogue at most.
        for group in s.groups.values_mut() {
            for topic in group.topics.values_mut() {
                relay::feed_restart(&mut topic.after, &mut topic.feed_started);
            }
        }
        for link in s.links.values_mut() {
            link.heard.clear();
        }
        s.incoming.clear();
        s.awaiting.clear();
        s.outgoing.clear();
        s.replies.clear();
        s.inflight.clear();
        s.overflow.clear();
    })?;
    engine.reset_runtime();
    Ok(Json(json!({ "bot": null })))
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
