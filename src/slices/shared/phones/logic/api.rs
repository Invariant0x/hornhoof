//! Phone access belongs to the signed-in project members; the V1 mapping is in SOURCE.md.
mod actions;
mod adb;
#[cfg(test)]
#[path = "../tests/controls.rs"]
mod controls;
mod driver;
mod fleet;
mod joint;
mod keys;
mod lending;
mod line;
mod lines;
mod listing;
mod local;
mod machines;
mod nearby;
mod orders;
mod pairing;
mod people;
#[cfg(test)]
#[path = "../tests/phones_access.rs"]
mod phones_access;
#[cfg(test)]
#[path = "../tests/phones_agent.rs"]
mod phones_agent;
#[cfg(test)]
#[path = "../tests/phones_fleet.rs"]
mod phones_fleet;
#[cfg(test)]
#[path = "../tests/phones_found.rs"]
mod phones_found;
#[cfg(test)]
#[path = "../tests/phones_joint.rs"]
mod phones_joint;

#[cfg(test)]
#[path = "../tests/phones_line.rs"]
mod phones_line;
#[cfg(test)]
#[path = "../tests/phones_lines.rs"]
mod phones_lines;
#[cfg(test)]
#[path = "../tests/phones_mine.rs"]
mod phones_mine;

#[cfg(test)]
#[path = "../tests/phones_online.rs"]
mod phones_online;
#[cfg(test)]
#[path = "../tests/phones_pairing.rs"]
mod phones_pairing;
#[cfg(test)]
#[path = "../tests/phones_presence.rs"]
mod phones_presence;
#[cfg(test)]
#[path = "../tests/phones_registry.rs"]
mod phones_registry;
#[cfg(test)]
#[path = "../tests/phones_reported.rs"]
mod phones_reported;
#[cfg(test)]
#[path = "../tests/phones_rig.rs"]
mod phones_rig;
#[cfg(test)]
#[path = "../tests/phones_screen.rs"]
mod phones_screen;
#[cfg(test)]
#[path = "../tests/phones_seam.rs"]
mod phones_seam;

#[cfg(test)]
#[path = "../tests/phones_stand.rs"]
mod phones_stand;
#[cfg(test)]
#[path = "../tests/platform.rs"]
mod platform;
mod presence;
#[cfg(all(test, unix))]
#[path = "../tests/process.rs"]
mod process;
#[cfg(test)]
#[path = "../tests/real_adb.rs"]
mod real_adb;
mod registry;
mod server;
mod session;
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
#[cfg(test)]
#[path = "../tests/usb_phone.rs"]
mod usb_phone;
mod view;

use app_core::access::{Access, Principal};
use app_platform::{operations::OperationError, origin};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Request, State, rejection::JsonRejection},
    http::{HeaderMap, Method, StatusCode, header, uri::Authority},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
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
    Screen,
    Text,
    Share,
    Photo,
    NotAllowed,
    Unknown,
    PhoneBusy,
    SessionGone,
    Stopped,                     // its person stopped lending it
    NotThere(presence::Problem), // adb does not list it ready, and why
    NoKey,                       // the machines make no key now
    Delivered,                   // an order went to the machine and what became of it is not known
    Code,                        // no phone that shows a code took this one
    NotSeen,                     // adb does not see the phone that would be paired
    PairedUnseen,                // paired, and adb does not see it to connect
    NoQr,                        // no computer here can hear a phone that scanned a QR
}
impl Error {
    fn of_phone(self) -> (StatusCode, &'static str) {
        match self {
            Self::Unknown => (StatusCode::NOT_FOUND, "phone_unknown"),
            Self::PhoneBusy => (StatusCode::CONFLICT, "phone_busy"),
            Self::SessionGone => (StatusCode::CONFLICT, "phone_session_gone"),
            Self::Stopped => (StatusCode::CONFLICT, "phone_stopped"),
            Self::NotThere(problem) => (StatusCode::SERVICE_UNAVAILABLE, problem.code()),
            Self::NoKey => (StatusCode::SERVICE_UNAVAILABLE, "phone_key_unavailable"),
            Self::Delivered => (StatusCode::BAD_GATEWAY, "outcome_unknown"),
            _ => (StatusCode::FORBIDDEN, "phone_not_allowed"),
        }
    }
    fn words(self) -> Option<&'static str> {
        match self {
            Self::NotThere(problem) => Some(problem.message()),
            Self::Stopped => Some("The phone's person has stopped lending it."),
            Self::NoKey => Some(keys::WORDS),
            _ => None,
        }
    }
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
            Self::Screen => (StatusCode::BAD_GATEWAY, "screen"),
            Self::Text => (StatusCode::UNPROCESSABLE_ENTITY, "text"),
            Self::Share => (StatusCode::UNPROCESSABLE_ENTITY, "share"),
            Self::Photo => (StatusCode::UNPROCESSABLE_ENTITY, "photo"),
            Self::Code => (StatusCode::CONFLICT, "code"),
            Self::NotSeen => (StatusCode::CONFLICT, "not_seen"),
            Self::PairedUnseen => (StatusCode::CONFLICT, "paired_unseen"),
            Self::NoQr => (StatusCode::CONFLICT, "no_qr"),
            Self::NotAllowed
            | Self::Unknown
            | Self::PhoneBusy
            | Self::SessionGone
            | Self::Stopped
            | Self::NotThere(_)
            | Self::NoKey
            | Self::Delivered => self.of_phone(),
        };
        let mut body = json!({"error":code});
        if let Some(words) = self.words() {
            body["message"] = words.into();
        }
        private((status, Json(body)).into_response())
    }
}
fn private(mut response: Response) -> Response {
    let h = response.headers_mut();
    h.insert(header::CACHE_CONTROL, "private, no-store".parse().unwrap());
    h.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    response
}
fn authorized(headers: &HeaderMap, method: &Method, access: &Access) -> bool {
    if access.user.is_none()
        || headers.get_all(header::HOST).iter().count() != 1
        || headers.get_all("x-hornhoof").iter().count() != 1
        || headers.get("x-hornhoof").is_none_or(|v| v != "bridge")
        || origin::single(headers).is_err()
        || origin::cross_site(headers)
    {
        return false;
    }
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Ok(authority) = host.parse::<Authority>() else {
        return false;
    };
    if host.contains('@')
        || (!access.external && !matches!(authority.host(), "127.0.0.1" | "localhost" | "[::1]"))
    {
        return false;
    }
    let scheme = if access.external { "https" } else { "http" };
    match headers.get(header::ORIGIN) {
        Some(origin) => origin.as_bytes() == format!("{scheme}://{host}").as_bytes(),
        None => method == Method::GET,
    }
}
async fn guard(req: Request, next: Next) -> Response {
    let ok = req
        .extensions()
        .get::<Access>()
        .is_some_and(|access| authorized(req.headers(), req.method(), access));
    let response = if ok {
        next.run(req).await
    } else {
        Error::Denied.into_response()
    };
    private(response)
}
fn person(access: &Access) -> Result<&Principal> {
    access.user.as_ref().ok_or(Error::NotAllowed)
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
        .open(&person(&access)?.id, &pick.device, pick.draft)
        .await?;
    Ok(Json(json!({"session":selected.session,"device":selected.binding.device})).into_response())
}
async fn frame(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Token>,
) -> Result<Response> {
    let bytes = bridge
        .frame(&person(&access)?.id, &parse(payload)?.session)
        .await?;
    Ok(([(header::CONTENT_TYPE, "image/png")], bytes).into_response())
}
/// The video of the open screen as one answer, for as long as it is read.
async fn video(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Token>,
) -> Result<Response> {
    let ((width, height), pieces) = bridge
        .video(&person(&access)?.id, &parse(payload)?.session)
        .await?;
    let pieces = futures_util::stream::unfold(pieces, |mut pieces| async {
        let piece = pieces.recv().await?;
        Some((Ok::<_, std::convert::Infallible>(piece), pieces))
    });
    let headers = [
        (header::CONTENT_TYPE.as_str(), "video/h264".to_owned()),
        ("x-phone-size", format!("{width}x{height}")),
        ("x-accel-buffering", "no".to_owned()),
    ];
    Ok((headers, Body::from_stream(pieces)).into_response())
}
async fn action(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Action>,
) -> Result<StatusCode> {
    let Action { session, operation } = parse(payload)?;
    bridge
        .act(&person(&access)?.id, &session, operation)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn stop(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Token>,
) -> Result<StatusCode> {
    bridge.stop(&person(&access)?.id, &parse(payload)?.session)?;
    Ok(StatusCode::NO_CONTENT)
}
fn routes(bridge: Bridge) -> Router {
    let people = Router::new()
        .route("/phones", get(people::phones).post(people::add))
        .route("/phones/reported", get(people::reported))
        .route("/phones/pair", post(people::pair))
        .route("/phones/{id}", get(people::phone))
        .route("/phones/{id}/stop", post(people::pause_lending))
        .route("/phones/{id}/resume", post(people::resume_lending));
    Router::new()
        .route("/", get(list))
        .route("/open", post(open))
        .route("/frame", post(frame))
        .route("/video", post(video))
        .route(
            "/action",
            post(action).layer(DefaultBodyLimit::max(2 * 1024 * 1024 + 32 * 1024)),
        )
        .route("/stop", post(stop))
        .merge(people)
        .layer(middleware::from_fn(guard))
        .with_state(bridge)
}
pub(super) fn router() -> Router {
    // Whether the server runs in a container is the platform's answer, not read here.
    let mut adb = adb::Adb::new(super::resources().in_container());
    // On Linux without Docker Desktop the container has no name for its computer, so there is no server to borrow.
    let unnamed = || std::net::ToSocketAddrs::to_socket_addrs("host.docker.internal:5037").is_err();
    if adb.in_container && unnamed() {
        let home = super::resources().dir("adb").ok();
        adb.own = home.map(|home| home.path().to_owned());
    }
    let bridge = Bridge::joined(adb);
    line::install(&bridge);
    routes(bridge)
}
/// What the platform's handler of the operations asks of this slice (`operations.rs`).
pub(super) fn operation(op: &str, input: Value) -> std::result::Result<Value, OperationError> {
    line::call(op, input)
}
