//! Slice shared/inbox: the chat between the people of the ship and its agents. The page asks here.

#[path = "asked.rs"]
mod asked;
#[path = "chat.rs"]
pub(super) mod chat;
#[path = "crew.rs"]
mod crew;
#[path = "deliver.rs"]
pub(super) mod deliver;
#[path = "files.rs"]
mod files;
#[path = "groups.rs"]
mod groups;
#[path = "log.rs"]
mod log;
#[path = "ship.rs"]
mod ship;

#[cfg(test)]
#[path = "../tests/files_tests.rs"]
mod files_tests;
#[cfg(test)]
#[path = "../tests/letters_tests.rs"]
mod letters_tests;
#[cfg(test)]
#[path = "../tests/stand_in.rs"]
pub(super) mod stand_in;

use app_core::access::Access;
use app_platform::{
    BODY_BYTES,
    access::person,
    errors::{Refusal, body},
};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Query, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, post},
};
use chat::{Ask, Chat, Draft};
pub(super) use crew::bad;
use groups::Making;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

/// How long a summary is held that has nothing new.
const HELD: Duration = Duration::from_secs(20);
/// About the most bytes of letters in one answer.
pub(super) const PAGE: usize = 1_000_000;

pub(super) static CHAT: LazyLock<Arc<Chat>> =
    LazyLock::new(|| Arc::new(Chat::new(Box::new(ship::Live))));

type Who = Option<Extension<Access>>;
type Answer = Result<Json<Value>, Refusal>;
type Made = Result<(StatusCode, Json<Value>), Refusal>;

pub(super) fn router() -> Router {
    routes(CHAT.clone())
}

fn routes(chat: Arc<Chat>) -> Router {
    Router::new()
        .route("/send", post(send))
        .route("/letters", get(letters))
        .route("/read", post(read))
        .route("/summary", get(summary))
        .route("/groups", get(groups).post(make_group))
        .layer(DefaultBodyLimit::max(BODY_BYTES))
        .with_state(chat)
}

async fn send(
    State(chat): State<Arc<Chat>>,
    who: Who,
    draft: Result<Json<Draft>, JsonRejection>,
) -> Made {
    let letter = chat.send(&person(who)?, body(draft)?)?;
    Ok((StatusCode::CREATED, Json(json!({ "letter": letter }))))
}

async fn letters(State(chat): State<Arc<Chat>>, who: Who, Query(ask): Query<Ask>) -> Answer {
    let (letters, more) = chat.letters(&person(who)?, &ask, PAGE)?;
    Ok(Json(json!({ "letters": letters, "more": more })))
}

#[derive(Deserialize)]
struct Read {
    with: String,
    at: u64,
}

async fn read(
    State(chat): State<Arc<Chat>>,
    who: Who,
    read: Result<Json<Read>, JsonRejection>,
) -> Answer {
    let read = body(read)?;
    chat.read_up_to(&person(who)?, &read.with, read.at)?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct Since {
    after: Option<u64>,
}

async fn summary(State(chat): State<Arc<Chat>>, who: Who, Query(since): Query<Since>) -> Answer {
    let who = person(who)?;
    let mut news = chat.news.subscribe();
    if since.after == Some(*news.borrow_and_update()) {
        let _ = tokio::time::timeout(HELD, news.changed()).await;
    }
    chat.summary(&who).map(Json)
}

async fn groups(State(chat): State<Arc<Chat>>, who: Who) -> Answer {
    chat.groups(&person(who)?).map(Json)
}

async fn make_group(
    State(chat): State<Arc<Chat>>,
    who: Who,
    making: Result<Json<Making>, JsonRejection>,
) -> Made {
    let group = chat.make_group(&person(who)?, body(making)?)?;
    let group = json!({ "id": group.id, "name": group.name, "members": group.members });
    Ok((StatusCode::CREATED, Json(group)))
}
