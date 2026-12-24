//! shared/telegram: personal dialogs with agents and department group conversations carried to Telegram.
//! The bot, links of others and groups are the owner's to set up on the local address; each person links their
//! own Telegram with a one-time code and confirms it here; a participant also through a public link.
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
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::Response,
    routing::{delete, get, post, put},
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
                bots: bot::live(),
                directory: Arc::new(live::Records),
                receive: app_platform::ports::incoming::receiver(
                    "shared/message-media",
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
        .route("/link", post(issue).delete(unlink_self))
        .route("/link/confirm", post(confirm))
        .route("/repeat", post(repeat))
        .route("/bot", put(connect).delete(disconnect))
        .route("/links/{member}", delete(revoke))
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

/// The owner, on the local address only: the bot, links of others and repeating the chats.
fn owner(access: Option<Extension<Access>>) -> Result<Principal, Failure> {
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

fn body<T>(input: Result<Json<T>, JsonRejection>) -> Result<T, Failure> {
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
                    "state": "pending",
                    "telegramId": p.telegram_id,
                    "telegramName": p.telegram_name,
                    "telegramUsername": p.telegram_username,
                    "expiresAt": p.expires_at,
                }),
                (Some(l), _) => json!({
                    "state": "linked",
                    "telegramId": l.telegram_id,
                    "telegramName": l.account,
                    "linkedAt": l.linked_at,
                    "topics": l.topics.len(),
                }),
                _ => json!({ "state": "none" }),
            };
            json!({
                "ready": engine.ready(),
                "status": engine.status(),
                "bot": s.bot.as_ref().filter(|_| token).map(|b| json!({ "username": b.username })),
                "link": link,
            })
        })
        .map_err(|_| storage())?;
    if me.owner && !external {
        let admin = engine
            .read(|s| {
                json!({
                    "tokenStored": token,
                    "moved": s.moved,
                    "lacking": engine.lacking.lock().ok().and_then(|l| *l),
                    "links": s.links.iter().map(|(m, l)| json!({
                        "memberId": m, "name": l.name, "account": l.account, "telegramId": l.telegram_id, "linkedAt": l.linked_at,
                    })).collect::<Vec<_>>(),
                    "groups": s.groups.iter().map(|(chat, g)| json!({
                        "chatId": chat, "title": g.title, "topics": g.topics.len(), "blocked": g.blocked,
                    })).collect::<Vec<_>>(),
                    // Letters that already failed once: a fresh one is only on its way.
                    "stuck": {
                        "incoming": s.incoming.iter().filter(|i| i.attempts > 0).count(),
                        "outgoing": s.outgoing.iter().filter(|o| o.attempts > 0).count(),
                    },
                })
            })
            .map_err(|_| storage())?;
        out["admin"] = admin;
    }
    ok(out)
}

async fn issue(State(engine): State<Arc<Engine>>, access: Option<Extension<Access>>) -> Answer {
    let me = linker(access)?;
    let username = engine
        .read(|s| s.bot.as_ref().map(|b| b.username.clone()))
        .map_err(|_| storage())?
        .filter(|_| engine.keep().token().is_some())
        .ok_or_else(|| fail(StatusCode::CONFLICT, "no_bot"))?;
    let now = engine.now();
    let random = engine.random();
    let (code, expires_at) = engine
        .change(|s| s.issue_code(&me.id, &me.name, me.owner, now, random))
        .map_err(|_| storage())?;
    ok(json!({
        "code": code,
        "expiresAt": expires_at,
        "deepLink": format!("https://t.me/{username}?start={code}"),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Confirm {
    telegram_id: i64,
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
        .change(|s| s.confirm_link(&me.id, input.telegram_id, now))
        .map_err(|_| storage())?
        .map_err(|code| fail(StatusCode::CONFLICT, code))?;
    ok(json!({ "state": "linked", "telegramId": input.telegram_id }))
}

async fn unlink_self(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
) -> Answer {
    let (me, _) = person(access)?;
    engine.change(|s| s.unlink(&me.id)).map_err(|_| storage())?;
    ok(json!({ "state": "none" }))
}

async fn revoke(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
    Path(member): Path<String>,
) -> Answer {
    owner(access)?;
    if !engine
        .change(|s| s.unlink(&member))
        .map_err(|_| storage())?
    {
        return Err(fail(StatusCode::NOT_FOUND, "not_found"));
    }
    ok(json!({ "state": "none" }))
}

/// «Move to Telegram»: pressing it is the owner's consent. What the owner still has to do by hand is said back;
/// the rest is made by itself as soon as it is done.
async fn repeat(State(engine): State<Arc<Engine>>, access: Option<Extension<Access>>) -> Answer {
    owner(access)?;
    if engine.api().is_none() {
        return Err(fail(StatusCode::CONFLICT, "no_bot"));
    }
    engine.change(|s| s.moved = true).map_err(|_| storage())?;
    engine.brought.store(engine.now(), Ordering::Relaxed);
    let result = structure::bring(&engine).await;
    engine.note_lacking(result);
    ok(json!({ "lacking": result.err() }))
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
            s.moved = false;
            for link in s.links.values_mut() {
                link.topics.clear();
                link.heard.clear();
            }
            s.codes.clear();
            s.pending.clear();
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
