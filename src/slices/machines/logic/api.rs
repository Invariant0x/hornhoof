//! One installation may consume profiles from several sources, and independently
//! grant selected local profiles to other installations. No relay is allowed.
//!
//! Uses the V2 enrollment, presence and per-machine access model from
//! core/machines, workspace/machines and infrastructure/manager/machine_link.go.
//! The signed Rust transport has its own wire version.
#[path = "delegation.rs"]
mod delegation;
#[path = "directory.rs"]
mod directory;
#[path = "policy.rs"]
mod policy;
#[path = "protocol.rs"]
mod protocol;
#[path = "transport.rs"]
mod transport;

use app_core::{
    access::{Access, Publication},
    activity::{self, Source},
    pause,
};
use app_platform::ports::Port;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use directory::{Directory, Shared, online};
use protocol::{Command, Envelope, REPLY, Receipt, valid_id};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::PathBuf};

type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, Clone, Copy)]
struct Error(StatusCode, &'static str);
impl Error {
    const STORAGE: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "private-storage");
    const PAUSED: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        app_core::pause::REFUSED_CODE,
    );
    const DENIED: Self = Self(StatusCode::FORBIDDEN, "denied");
    const INVALID: Self = Self(StatusCode::BAD_REQUEST, "invalid");
    const CONFLICT: Self = Self(StatusCode::CONFLICT, "conflict");
    const LIMIT: Self = Self(StatusCode::TOO_MANY_REQUESTS, "limit");
    const UNREACHABLE: Self = Self(StatusCode::BAD_GATEWAY, "unreachable");
    const TIMEOUT: Self = Self(StatusCode::GATEWAY_TIMEOUT, "timeout");
    fn provider(status: u16) -> Self {
        Self(
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
            "provider",
        )
    }
    fn message(self) -> Value {
        json!({"error":self.1})
    }
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::STORAGE
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(self.message())).into_response()
    }
}

type Service = Option<Shared>;
pub(super) fn router() -> Router {
    let dir = std::env::var_os("HORNHOOF_PRIVATE_DIR")
        .filter(|path| !path.is_empty() && !cfg!(test))
        .and_then(|path| Directory::open(&PathBuf::from(path), transport::https()).ok());
    if let Some(dir) = &dir {
        directory::monitor(dir)
    }
    routes(dir)
}
fn routes(dir: Service) -> Router {
    Router::new()
        .route("/", get(list))
        .route("/issue", post(issue))
        .route("/pair", post(pair))
        .route("/cancel", post(cancel))
        .route("/revoke", post(revoke))
        .route("/inbound", post(inbound))
        .route("/{id}/providers/{*path}", get(proxy_get).post(proxy_post))
        .layer(DefaultBodyLimit::max(128 * 1024))
        .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-store"),
        ))
        .with_state(dir)
}
fn owner(access: &Access) -> Result<()> {
    if access.external || !access.user.as_ref().is_some_and(|u| u.owner) {
        return Err(Error::DENIED);
    }
    Ok(())
}
fn local(access: &Access, state: Service) -> Result<Shared> {
    owner(access)?;
    state.ok_or(Error::STORAGE)
}

#[derive(Deserialize, Default)]
struct Listing {
    #[serde(default)]
    inventory: bool,
}
async fn list(
    Query(options): Query<Listing>,
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Extension(publication): Extension<Publication>,
    Extension(port): Extension<Port>,
) -> Result<Json<Value>> {
    owner(&access)?;
    let origin = publication.origin();
    let Some(dir) = dir else {
        return Ok(Json(
            json!({"ready":false,"remotes":[],"peers":[],"profiles":[],"origin":origin}),
        ));
    };
    let audience = publication.audience();
    let mut response = dir.read(|book| {
        let remotes: Vec<_> = book
            .remotes
            .iter()
            .map(|(id, remote)| {
                json!({
                    "id": id, "name": remote.name, "platform": "Hornhoof",
                    "online": online(remote.seen)
                })
            })
            .collect();
        let peers: Vec<_> = book
            .peers
            .iter()
            .map(|(id, peer)| {
                json!({
                    "id": id, "name": peer.name, "online": online(peer.seen),
                    "profiles":peer.profiles,"allowNew":peer.allow_new,"allowLocalModels":peer.allow_local_models
                })
            })
            .collect();
        let expires = book
            .offer
            .as_ref()
            .filter(|o| o.expires > protocol::now() && Some(&o.audience) == audience.as_ref())
            .map(|o| o.expires);
        json!({
            "ready": true, "remotes": remotes, "peers": peers,
            "origin": origin, "expiresAt": expires
        })
    })?;
    // Presence polling never requires a provider session or a login lock.
    if options.inventory {
        return Ok(Json(json!({"remotes": response["remotes"].take()})));
    }
    response["profiles"] = match policy::catalog(&port).await {
        Ok(value) => policy::profiles(&value, None)["profiles"].take(),
        Err(_) => Value::Null,
    };
    Ok(Json(response))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Share {
    name: String,
    profiles: Vec<String>,
    allow_new: bool,
    #[serde(default)]
    allow_local_models: bool,
    consent: bool,
}
async fn issue(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Extension(publication): Extension<Publication>,
    Extension(port): Extension<Port>,
    Json(data): Json<Share>,
) -> Result<Json<Value>> {
    let dir = local(&access, dir)?;
    if !data.consent || (data.allow_local_models && !data.allow_new) {
        return Err(Error::DENIED);
    }
    let origin = publication.origin().ok_or(Error::INVALID)?;
    let audience = publication.audience().ok_or(Error::INVALID)?;
    let profiles: BTreeSet<_> = data.profiles.into_iter().collect();
    if !profiles.is_empty() {
        let catalog = policy::catalog(&port).await?;
        if !profiles.iter().all(|id| {
            catalog["profiles"]
                .as_array()
                .is_some_and(|list| list.iter().any(|p| p["id"] == *id))
        }) {
            return Err(Error::DENIED);
        }
    }
    dir.issue(
        origin,
        audience,
        data.name,
        profiles,
        data.allow_new,
        data.allow_local_models,
    )
    .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    link: String,
    name: String,
}
async fn pair(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Json(data): Json<Pair>,
) -> Result<Json<Value>> {
    let dir = local(&access, dir)?;
    let id = dir.pair(&data.link, data.name).await?;
    Ok(Json(json!({"id":id})))
}
async fn cancel(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
) -> Result<StatusCode> {
    local(&access, dir)?.update(|book| {
        book.offer = None;
        Ok(())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revoke {
    id: String,
    side: String,
}
async fn revoke(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Extension(port): Extension<Port>,
    Json(data): Json<Revoke>,
) -> Result<StatusCode> {
    let dir = local(&access, dir)?;
    if !valid_id(&data.id) {
        return Err(Error::INVALID);
    }
    match data.side.as_str() {
        "peer" => {
            let peer = dir.update(|book| book.peers.remove(&data.id).ok_or(Error::INVALID))?;
            dir.cancel_login(&port, &data.id, &peer.grant).await;
        }
        "remote" => {
            let target = dir.update(|book| book.remotes.remove(&data.id).ok_or(Error::INVALID))?;
            let _ = dir.exchange(&data.id, &target, Command::Detach).await;
        }
        _ => return Err(Error::INVALID),
    }
    Ok(StatusCode::NO_CONTENT)
}

impl Directory {
    async fn receive(
        &self,
        port: &Port,
        origin: &str,
        audience: &str,
        wire: Envelope,
    ) -> Result<Envelope> {
        let (from, packet) = self.verify(wire, origin)?;
        let accepted = self.admit(&from, &packet, audience)?;
        let result = match packet.command {
            Command::Call { path, body } => {
                self.dispatch(port, &from, &packet.grant, &path, body).await
            }
            Command::Detach => {
                self.cancel_login(port, &from, &packet.grant).await;
                Ok((200, accepted))
            }
            Command::Ping | Command::Pair { .. } => Ok((200, accepted)),
        };
        let (status, data) = result.unwrap_or_else(|error| (error.0.as_u16(), error.message()));
        self.identity.sign(
            REPLY,
            &Receipt {
                to: from,
                nonce: packet.nonce,
                status,
                data,
            },
        )
    }
}
async fn inbound(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Extension(publication): Extension<Publication>,
    Extension(port): Extension<Port>,
    headers: HeaderMap,
    Json(wire): Json<Envelope>,
) -> Result<Json<Envelope>> {
    if !access.external
        || access.user.is_some()
        || headers.contains_key(header::COOKIE)
        || headers.contains_key(header::ORIGIN)
        || headers.get("x-hornhoof").is_none_or(|v| v != "machine/1")
        || headers
            .get(header::CONTENT_TYPE)
            .is_none_or(|v| v != "application/json")
    {
        return Err(Error::DENIED);
    }
    let origin = publication.origin().ok_or(Error::DENIED)?;
    if headers.get(header::HOST).and_then(|h| h.to_str().ok()) != origin.strip_prefix("https://") {
        return Err(Error::DENIED);
    }
    let audience = publication.audience().ok_or(Error::DENIED)?;
    dir.ok_or(Error::DENIED)?
        .receive(&port, &origin, &audience, wire)
        .await
        .map(Json)
}

type DataResult = Result<(StatusCode, Json<Value>)>;
async fn proxy_get(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Path((id, path)): Path<(String, String)>,
    headers: HeaderMap,
) -> DataResult {
    let dir = local(&access, dir)?;
    let body = if matches!(path.as_str(), "rates" | "models") {
        if headers.get_all("x-hornhoof-profile").iter().count() != 1 {
            return Err(Error::INVALID);
        }
        let profile = headers
            .get("x-hornhoof-profile")
            .and_then(|v| v.to_str().ok())
            .filter(|id| !id.is_empty() && id.len() <= 64)
            .ok_or(Error::INVALID)?;
        Some(json!({"expectedProfile":profile}))
    } else {
        None
    };
    proxy(dir, id, path, body).await
}
async fn proxy_post(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Path((id, path)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> DataResult {
    if matches!(path.as_str(), "rates" | "models")
        || !body.is_object()
        || body.to_string().len() > 65536
    {
        return Err(Error::INVALID);
    }
    proxy(local(&access, dir)?, id, path, Some(body)).await
}
/// A call that is still running tells the operations watch once a minute, so that a long honest
/// call is not taken for silence. The beat stops after an hour: a call hung for longer goes quiet
/// and the duty officer sees it. Only the agent id is reported.
const BEAT: std::time::Duration = std::time::Duration::from_secs(60);
async fn with_beat<F: std::future::Future>(
    agent: Option<&str>,
    every: std::time::Duration,
    call: F,
) -> F::Output {
    let Some(agent) = agent else {
        return call.await;
    };
    let beat = async {
        for _ in 0..60 {
            tokio::time::sleep(every).await;
            activity::report(Source::Agent, agent, activity::State::Progress);
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        result = call => result,
        () = beat => unreachable!("the beat does not end"),
    }
}

struct AgentActivity(Option<String>);
impl AgentActivity {
    fn start(agent: Option<String>) -> Self {
        if let Some(id) = agent.as_deref() {
            activity::report(Source::Agent, id, activity::State::Working);
        }
        Self(agent)
    }
    fn finish(mut self, state: activity::State) {
        if let Some(id) = self.0.take() {
            activity::report(Source::Agent, &id, state);
        }
    }
}
impl Drop for AgentActivity {
    fn drop(&mut self) {
        if let Some(id) = self.0.take() {
            activity::report(Source::Agent, &id, activity::State::Cancelled);
        }
    }
}
fn status_state(status: StatusCode) -> activity::State {
    match status {
        StatusCode::UNAUTHORIZED => activity::State::SignIn,
        StatusCode::TOO_MANY_REQUESTS => activity::State::Limit,
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT => activity::State::Timeout,
        StatusCode::SERVICE_UNAVAILABLE | StatusCode::BAD_GATEWAY => activity::State::Offline,
        _ => activity::State::Failure,
    }
}
fn error_state(error: Error) -> activity::State {
    if error.1 == Error::STORAGE.1 {
        return activity::State::Failure;
    }
    status_state(error.0)
}
fn has_reply(data: &Value) -> bool {
    data.get("reply")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
}

async fn proxy(dir: Shared, id: String, path: String, body: Option<Value>) -> DataResult {
    if !policy::safe_path(&path, body.is_some()) {
        return Err(Error::DENIED);
    }
    if path == "profiles"
        && body
            .as_ref()
            .is_some_and(|v| !matches!(v["action"].as_str(), Some("select" | "add")))
    {
        return Err(Error::DENIED);
    }
    if let Some(request) = body.as_ref() {
        match path.as_str() {
            "chat" | "session" => delegation::validate(&path, request)?,
            "profiles" if request["action"] == "add" => delegation::validate_add(request, true)?,
            _ => {}
        }
    }
    let session = if path == "session" {
        body.clone()
    } else {
        None
    };
    let is_chat = path == "chat";
    let chat_agent = is_chat
        .then(|| {
            body.as_ref()
                .and_then(|request| delegation::field(request, "agentId").ok())
                .map(str::to_owned)
        })
        .flatten();
    let pause_epoch = pause::epoch();
    if is_chat {
        if pause::paused_since(pause_epoch) {
            return Err(Error::PAUSED);
        }
        if let Err(err) = dir.remote(&id) {
            if err.0 != StatusCode::BAD_REQUEST
                && let Some(agent) = chat_agent.as_deref()
            {
                activity::report(Source::Agent, agent, error_state(err));
            }
            return Err(err);
        }
    }
    let guard = AgentActivity::start(chat_agent);
    // A long call through another computer beats like a local one.
    let beat_for = guard.0.clone();
    let result = match with_beat(
        beat_for.as_deref(),
        BEAT,
        dir.call(&id, Command::Call { path, body }),
    )
    .await
    {
        Ok(receipt) => receipt.response(),
        Err(err) => Err(err),
    };
    if is_chat && pause::paused_since(pause_epoch) {
        guard.finish(activity::State::Cancelled);
        return Err(Error::PAUSED);
    }
    let (status, mut data) = match result {
        Ok(response) => response,
        Err(err) => {
            guard.finish(error_state(err));
            return Err(err);
        }
    };
    if is_chat {
        let state = if status.is_success() {
            if has_reply(&data) {
                activity::State::Finished
            } else {
                activity::State::Failure
            }
        } else {
            status_state(status)
        };
        guard.finish(state);
    }
    if status.is_success()
        && let Some(request) = session
    {
        data =
            delegation::session_response(&data, &request, delegation::field(&request, "agentId")?)?;
    }
    Ok((status, Json(data)))
}
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
