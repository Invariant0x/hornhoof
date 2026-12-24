//! Owner-only journal. This data is deliberately outside the shared project
//! snapshot. The host supplies actual provider replies through a typed port.
#[cfg(test)]
#[path = "../tests/exclusion.rs"]
mod exclusion;
mod line;
#[cfg(test)]
#[path = "../tests/meeting_line.rs"]
mod meeting_line;
mod model;
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use app_core::access::{Access, Principal};
use app_platform::{
    origin,
    storage::{SliceStore, Store},
};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Request, State, rejection::JsonRejection},
    http::{Method, StatusCode, header, uri::Authority},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use model::{Journal, Meeting, Update};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Mutex;

const SLICE_ID: &str = "shared/team-log";
type Result<T> = std::result::Result<T, Error>;
static WRITE: Mutex<()> = Mutex::new(());
#[derive(Debug, PartialEq)]
enum Error {
    Denied,
    Invalid,
    Conflict,
    Storage,
    Limit,
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, key) = match self {
            Self::Denied => (StatusCode::FORBIDDEN, "denied"),
            Self::Invalid => (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
            Self::Conflict => (StatusCode::CONFLICT, "conflict"),
            Self::Storage => (StatusCode::SERVICE_UNAVAILABLE, "storage"),
            Self::Limit => (StatusCode::INSUFFICIENT_STORAGE, "limit"),
        };
        (status, Json(json!({"error":key}))).into_response()
    }
}
fn owner(req: &Request) -> Option<Principal> {
    let access = req.extensions().get::<Access>()?;
    let user = access.user.as_ref()?;
    let h = req.headers();
    if !user.owner
        || user.id.is_empty()
        || h.get_all(header::HOST).iter().count() != 1
        || origin::single(h).is_err()
        || h.get_all("x-hornhoof").iter().count() != 1
        || h.get("x-hornhoof")? != "bridge"
        || origin::cross_site(h)
    {
        return None;
    }
    let host = h.get(header::HOST)?.to_str().ok()?;
    // At the published address the platform's gate is the one that matches Host.
    let here = matches!(
        host.parse::<Authority>().ok()?.host(),
        "localhost" | "127.0.0.1" | "[::1]"
    );
    if host.contains('@') || !(here || access.external) {
        return None;
    }
    let trusted = match h.get(header::ORIGIN) {
        Some(v) => {
            let scheme = if access.external { "https" } else { "http" };
            v.as_bytes() == format!("{scheme}://{host}").as_bytes()
        }
        None => req.method() == Method::GET,
    };
    trusted.then(|| user.clone())
}
async fn guard(mut req: Request, next: Next) -> Response {
    let Some(user) = owner(&req) else {
        return Error::Denied.into_response();
    };
    req.extensions_mut().insert(user);
    next.run(req).await
}
/// The key of an owner's journal: the digest of his id, never the id.
fn owner_key(id: &str) -> String {
    format!("{:x}", Sha256::digest(id.as_bytes()))
}
fn journal_path(key: &str) -> String {
    format!("team-log/{key}.json")
}
fn path(user: &Principal) -> String {
    journal_path(&owner_key(&user.id))
}
fn read(store: &SliceStore, user: &Principal) -> Result<Journal> {
    Ok(store
        .read_json(&path(user))
        .map_err(|_| Error::Storage)?
        .unwrap_or_default())
}
async fn load(
    State(store): State<SliceStore>,
    Extension(user): Extension<Principal>,
) -> Result<Json<Journal>> {
    tokio::task::spawn_blocking(move || read(&store, &user).map(Json))
        .await
        .map_err(|_| Error::Storage)?
}
async fn save(
    State(store): State<SliceStore>,
    Extension(user): Extension<Principal>,
    body: std::result::Result<Json<Update>, JsonRejection>,
) -> Result<Json<Meeting>> {
    let Json(update) = body.map_err(|_| Error::Invalid)?;
    tokio::task::spawn_blocking(move || {
        let _lock = WRITE.lock().map_err(|_| Error::Storage)?;
        let mut journal = read(&store, &user)?;
        let (touch, key, before) = (
            line::touch(&update.event),
            owner_key(&user.id),
            line::agents(&journal),
        );
        let result = journal.update(&user, update)?;
        let after = line::agents(&journal);
        // The index first: a journal that cannot be indexed is not written. An agent leaves it only after the write.
        match touch {
            line::Touch::Members => line::seat(&store, &key, after.difference(&before))?,
            line::Touch::Send => line::seat(&store, &key, result.members.iter().map(|m| &m.id))?,
            line::Touch::Other => {}
        }
        store
            .write_json(&path(&user), &journal)
            .map_err(|_| Error::Storage)?;
        if matches!(touch, line::Touch::Members) {
            line::unseat(&store, &key, before.difference(&after));
        }
        Ok(Json(result))
    })
    .await
    .map_err(|_| Error::Storage)?
}
fn routes(store: SliceStore) -> Router {
    Router::new()
        .route("/", get(load).post(save))
        .layer(DefaultBodyLimit::max(384 * 1024))
        .layer(middleware::from_fn(guard))
        .with_state(store)
}

/// The slice's storage in the running project, for the operations other slices call.
pub(super) fn configured_store() -> SliceStore {
    Store::configured()
        .for_slice(SLICE_ID)
        .unwrap_or_else(|e| panic!("{e}"))
}

/// The same storage for an operation another slice calls: a store that cannot be opened is an answer, not a panic.
pub(super) fn operation_store()
-> std::result::Result<SliceStore, app_platform::operations::OperationError> {
    let internal = || app_platform::operations::OperationError::Internal;
    Store::try_configured()
        .map_err(|_| internal())?
        .for_slice(SLICE_ID)
        .map_err(|_| internal())
}

pub(super) fn ask_meeting_line(
    store: &SliceStore,
    who: &Principal,
    input: &serde_json::Value,
) -> std::result::Result<serde_json::Value, app_platform::operations::OperationError> {
    line::meeting_line(store, who, input)
}

pub(super) fn router() -> Router {
    routes(configured_store())
}
