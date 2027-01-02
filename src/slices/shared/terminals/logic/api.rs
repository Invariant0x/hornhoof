pub(super) mod declare;
mod environment;
pub(super) mod files;
pub(super) mod screen;
#[cfg(test)]
#[path = "../tests/stand_in.rs"]
mod stand_in;
pub(super) mod view;
pub(super) mod ways;

use app_core::{access::Access, pause};
use app_platform::errors::{Refusal, coded};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::PoisonError, time::Duration};

use declare::{core_refusal, declare, inspect};
use ways::Ways;

/// The longest a read waits for something new.
const WAIT: Duration = Duration::from_secs(25);
/// How often keys the program is not ready to take are sent again.
const AGAIN: (u32, Duration) = (50, Duration::from_millis(40));

type Said = Result<Json<Value>, Refusal>;

#[derive(Deserialize)]
struct Size {
    cols: u64,
    rows: u64,
}

#[derive(Deserialize)]
struct Since {
    #[serde(default)]
    after: u64,
    #[serde(default)]
    wait: u64,
}

#[derive(Deserialize)]
struct Dropped {
    file: String,
}

#[derive(Deserialize)]
struct Keys {
    keys: String,
}

pub(super) fn router() -> Router {
    routes(ways::ours())
}

fn routes(ways: &'static Ways) -> Router {
    Router::new()
        .route("/{agent}", get(about))
        .route("/{agent}/view", post(open))
        .route("/{agent}/view/{view}", get(read).delete(close))
        .route("/{agent}/view/{view}/keys", post(keys))
        .route("/{agent}/view/{view}/size", post(size))
        .route("/{agent}/file", post(file))
        .with_state(ways)
}

/// The core is asked on a thread that may block.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|_| Err(coded(StatusCode::INTERNAL_SERVER_ERROR, "internal")))
}

/// What is not done and why, as the page says it.
fn not_now(refused: &Value) -> Refusal {
    let code = refused["code"].as_str().unwrap_or("unknown");
    coded(StatusCode::CONFLICT, code)
}

fn gone() -> Refusal {
    coded(StatusCode::NOT_FOUND, "unknown_view")
}

async fn about(State(ways): State<&'static Ways>, Path(agent): Path<String>) -> Said {
    blocking(move || {
        let may = !pause::is_paused();
        let have = match (ways.core)("agent.get", json!({ "agent_id": agent })) {
            Ok(have) => have,
            Err(refused) if refused.code == "not_found" => {
                return Ok(Json(json!({ "state": "shut", "since": 0, "mayType": may })));
            }
            Err(refused) => return Err(not_now(&core_refusal(refused))),
        };
        let frame = inspect(ways, &agent).map_err(|refused| not_now(&refused))?;
        let state = frame["state"].as_str().unwrap_or_default();
        let (state, why) = view::words(state, frame["reason"].as_str());
        let since = (ways.standing)(&agent).map_or(0, |standing| standing.since);
        let mut said = json!({ "state": state, "since": since, "mayType": may });
        if let Some(why) = why {
            said["why"] = json!(why);
        }
        for key in ["model", "effort"] {
            if let Some(word) = have[key].as_str().filter(|word| *word != "default") {
                said[key] = json!(word);
            }
        }
        Ok(Json(said))
    })
    .await
}

/// Declares the agent, brings its terminal up when it has none, and gives a view of it in the looker's size. A
/// session that runs is shown whatever the declaration answers: the refusal is about what may begin.
async fn open(
    State(ways): State<&'static Ways>,
    Path(agent): Path<String>,
    Json(size): Json<Size>,
) -> Said {
    blocking(move || {
        let declared = declare(ways, &agent);
        let frame = inspect(ways, &agent);
        if !matches!(&frame, Ok(frame) if !frame["session_id"].is_null()) {
            declared.map_err(|refused| not_now(&refused))?;
            frame.map_err(|refused| not_now(&refused))?;
            if pause::is_paused() {
                return Err(coded(StatusCode::CONFLICT, "paused"));
            }
            let opened = (ways.core)("terminal.open", json!({ "agent_id": agent }));
            opened.map_err(|refused| not_now(&core_refusal(refused)))?;
        }
        let (view, mirror) = view::attach(ways, &agent).map_err(|refused| not_now(&refused))?;
        let may = !pause::is_paused();
        if may {
            resize(ways, &agent, &mirror, &size);
        }
        Ok(Json(json!({ "view": view, "mayType": may })))
    })
    .await
}

async fn read(
    State(ways): State<&'static Ways>,
    Path((agent, view)): Path<(String, String)>,
    Query(since): Query<Since>,
) -> Said {
    let wait = Duration::from_millis(since.wait).min(WAIT);
    let said = ways.lookers.read(&agent, &view, since.after, wait).await;
    said.map(Json).ok_or_else(gone)
}

async fn close(
    State(ways): State<&'static Ways>,
    Path((agent, view)): Path<(String, String)>,
) -> Said {
    blocking(move || {
        view::detach(ways, &agent, &view);
        Ok(Json(json!({})))
    })
    .await
}

/// Keys go to the session the mirror shows, in the order they came.
async fn keys(
    State(ways): State<&'static Ways>,
    Path((agent, view)): Path<(String, String)>,
    Json(typed): Json<Keys>,
) -> Said {
    blocking(move || {
        let mirror = ways.lookers.mirror(&agent, &view).ok_or_else(gone)?;
        if pause::is_paused() {
            return Err(coded(StatusCode::LOCKED, "paused"));
        }
        let asking = mirror.asking.lock();
        let _asking = asking.unwrap_or_else(PoisonError::into_inner);
        let screen = mirror.screen.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(session) = screen.session.clone() else {
            return Err(coded(StatusCode::CONFLICT, "not_now"));
        };
        let body = json!({ "agent_id": agent, "session_id": session, "watch_id": screen.watch,
            "text": typed.keys });
        drop(screen);
        send(ways, body).map_err(|refused| not_now(&refused))?;
        Ok(Json(json!({})))
    })
    .await
}

/// `terminal.input`. Sent again only while the core says that it took nothing yet.
pub(super) fn send(ways: &Ways, body: Value) -> Result<(), Value> {
    let (times, pause) = AGAIN;
    let mut tried = 1;
    loop {
        match (ways.core)("terminal.input", body.clone()) {
            Ok(_) => return Ok(()),
            Err(refused) if refused.code == "busy" && refused.retryable && tried < times => {
                tried += 1;
                std::thread::sleep(pause);
            }
            Err(refused) => return Err(core_refusal(refused)),
        }
    }
}

/// The terminal takes the size of the last looker who may type. A size it does not take changes nothing.
fn resize(ways: &Ways, agent: &str, mirror: &view::Mirror, size: &Size) {
    let screen = mirror.screen.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(session) = screen.session.clone() else {
        return;
    };
    let body = json!({ "agent_id": agent, "session_id": session, "watch_id": screen.watch,
        "cols": size.cols.clamp(2, 400), "rows": size.rows.clamp(2, 160) });
    drop(screen);
    if let Err(refused) = (ways.core)("terminal.resize", body) {
        eprintln!("terminals: a size is not taken: {}", refused.code);
    }
}

async fn size(
    State(ways): State<&'static Ways>,
    Path((agent, view)): Path<(String, String)>,
    Json(size): Json<Size>,
) -> Said {
    blocking(move || {
        let mirror = ways.lookers.mirror(&agent, &view).ok_or_else(gone)?;
        if !pause::is_paused() {
            resize(ways, &agent, &mirror, &size);
        }
        Ok(Json(json!({})))
    })
    .await
}

/// A file of the chat, laid for whoever may type: its path at the agent.
async fn file(
    State(ways): State<&'static Ways>,
    Path(agent): Path<String>,
    Extension(access): Extension<Access>,
    Json(dropped): Json<Dropped>,
) -> Said {
    blocking(move || {
        if pause::is_paused() {
            return Err(coded(StatusCode::LOCKED, "paused"));
        }
        let nobody = || coded(StatusCode::FORBIDDEN, "forbidden");
        let person = access.user.ok_or_else(nobody)?;
        let path = files::dropped(ways, &person, &agent, &dropped.file);
        let path = path.map_err(|refused| not_now(&refused))?;
        Ok(Json(json!({ "path": path })))
    })
    .await
}

#[cfg(test)]
#[path = "../tests/page_tests.rs"]
mod tests;
