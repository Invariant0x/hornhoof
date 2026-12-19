//! Phone access belongs exclusively to the signed-in local owner.
//! Source mapping and changes to the V1 protocol are in SOURCE.md.
mod actions;
mod adb;
mod session;
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use app_core::access::Access;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Request, State, rejection::JsonRejection},
    http::{HeaderMap, Method, StatusCode, header, uri::Authority},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use session::Bridge;

type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Copy, Debug, PartialEq)]
enum Error {
    Denied,
    Invalid,
    Unavailable,
    Timeout,
    Unverified,
    Changed,
    Gone,
    Busy,
    Stale,
    Screen,
    Text,
    Share,
    Photo,
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Self::Denied => (StatusCode::FORBIDDEN, "denied"),
            Self::Invalid => (StatusCode::BAD_REQUEST, "invalid"),
            Self::Unavailable => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
            Self::Timeout => (StatusCode::GATEWAY_TIMEOUT, "timeout"),
            Self::Unverified => (StatusCode::CONFLICT, "unverified"),
            Self::Changed => (StatusCode::CONFLICT, "changed"),
            Self::Gone => (StatusCode::GONE, "gone"),
            Self::Busy => (StatusCode::CONFLICT, "busy"),
            Self::Stale => (StatusCode::CONFLICT, "stale"),
            Self::Screen => (StatusCode::BAD_GATEWAY, "screen"),
            Self::Text => (StatusCode::UNPROCESSABLE_ENTITY, "text"),
            Self::Share => (StatusCode::UNPROCESSABLE_ENTITY, "share"),
            Self::Photo => (StatusCode::UNPROCESSABLE_ENTITY, "photo"),
        };
        (status, Json(json!({"error":code}))).into_response()
    }
}
fn authorized(headers: &HeaderMap, method: &Method, access: &Access) -> bool {
    if access.external
        || !access.user.as_ref().is_some_and(|user| user.owner)
        || headers.get_all(header::HOST).iter().count() != 1
        || headers.get_all("x-hornhoof").iter().count() != 1
        || headers.get("x-hornhoof").is_none_or(|v| v != "bridge")
        || headers.get_all(header::ORIGIN).iter().count() > 1
        || headers
            .get("sec-fetch-site")
            .is_some_and(|v| v != "same-origin" && v != "none")
    {
        return false;
    }
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Ok(authority) = host.parse::<Authority>() else {
        return false;
    };
    if host.contains('@') || !matches!(authority.host(), "127.0.0.1" | "localhost" | "[::1]") {
        return false;
    }
    match headers.get(header::ORIGIN) {
        Some(origin) => origin.as_bytes() == format!("http://{host}").as_bytes(),
        None => method == Method::GET,
    }
}
async fn guard(req: Request, next: Next) -> Response {
    let ok = req
        .extensions()
        .get::<Access>()
        .is_some_and(|access| authorized(req.headers(), req.method(), access));
    let mut response = if ok {
        next.run(req).await
    } else {
        Error::Denied.into_response()
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "private, no-store".parse().unwrap());
    response
        .headers_mut()
        .insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    response
}
fn owner(access: &Access) -> Result<&str> {
    access
        .user
        .as_ref()
        .filter(|p| p.owner && !access.external)
        .map(|p| p.id.as_str())
        .ok_or(Error::Denied)
}
type Payload<T> = std::result::Result<Json<T>, JsonRejection>;
fn parse<T>(data: Payload<T>) -> Result<T> {
    data.map(|Json(value)| value).map_err(|_| Error::Invalid)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    device: String,
    #[serde(default)]
    draft: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Token {
    session: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    session: String,
    sequence: u64,
    operation: actions::Operation,
}

async fn list(State(bridge): State<Bridge>) -> Result<Response> {
    let devices = bridge.list().await?;
    Ok(Json(json!({"devices":devices})).into_response())
}
async fn open(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Selection>,
) -> Result<Response> {
    let pick = parse(payload)?;
    let selected = bridge
        .open(owner(&access)?, &pick.device, pick.draft)
        .await?;
    Ok(Json(json!({"session":selected.session,"device":selected.binding.device})).into_response())
}
async fn frame(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Token>,
) -> Result<Response> {
    let (sequence, bytes) = bridge
        .frame(owner(&access)?, &parse(payload)?.session)
        .await?;
    let mut response = ([(header::CONTENT_TYPE, "image/png")], bytes).into_response();
    response
        .headers_mut()
        .insert("x-phone-sequence", sequence.into());
    Ok(response)
}
async fn action(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Action>,
) -> Result<StatusCode> {
    let Action {
        session,
        sequence,
        operation,
    } = parse(payload)?;
    bridge
        .act(owner(&access)?, &session, sequence, operation)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn stop(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Token>,
) -> Result<StatusCode> {
    bridge.stop(owner(&access)?, &parse(payload)?.session)?;
    Ok(StatusCode::NO_CONTENT)
}
fn routes(bridge: Bridge) -> Router {
    Router::new()
        .route("/", get(list))
        .route("/open", post(open))
        .route("/frame", post(frame))
        .route(
            "/action",
            post(action).layer(DefaultBodyLimit::max(2 * 1024 * 1024 + 32 * 1024)),
        )
        .route("/stop", post(stop))
        .layer(middleware::from_fn(guard))
        .with_state(bridge)
}
pub(super) fn router() -> Router {
    routes(Bridge::new(adb::Adb::default()))
}
