//! Owner-only journal. This data is deliberately outside the shared project
//! snapshot. The host supplies actual provider replies through a typed port.
mod model;
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use app_core::access::{Access, Principal};
use app_platform::storage::{SliceStore, Store};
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

const SLICE_ID: &str = "workspace/team-log";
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
        || access.external
        || user.id.is_empty()
        || h.get_all(header::HOST).iter().count() != 1
        || h.get_all(header::ORIGIN).iter().count() > 1
        || h.get_all("x-hornhoof").iter().count() != 1
        || h.get("x-hornhoof")? != "bridge"
        || h.get("sec-fetch-site")
            .is_some_and(|v| v != "same-origin" && v != "none")
    {
        return None;
    }
    let host = h.get(header::HOST)?.to_str().ok()?;
    if host.contains('@')
        || !matches!(
            host.parse::<Authority>().ok()?.host(),
            "localhost" | "127.0.0.1" | "[::1]"
        )
    {
        return None;
    }
    let trusted = match h.get(header::ORIGIN) {
        Some(v) => v.as_bytes() == format!("http://{host}").as_bytes(),
        None => req.method() == Method::GET,
    };
    trusted.then(|| user.clone())
}
async fn guard(mut req: Request, next: Next) -> Response {
    let mut response = if let Some(user) = owner(&req) {
        req.extensions_mut().insert(user);
        next.run(req).await
    } else {
        Error::Denied.into_response()
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "private, no-store".parse().unwrap());
    response
}
fn path(user: &Principal) -> String {
    format!("team-log/{:x}.json", Sha256::digest(user.id.as_bytes()))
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
        let result = journal.update(&user, update)?;
        store
            .write_json(&path(&user), &journal)
            .map_err(|_| Error::Storage)?;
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

pub(super) fn router() -> Router {
    let store = Store::configured()
        .for_slice(SLICE_ID)
        .unwrap_or_else(|e| panic!("{e}"));
    routes(store)
}
