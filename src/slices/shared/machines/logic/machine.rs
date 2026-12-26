//! F69 step 4C.5: a machine of the fleet does the calls it is given. A Call order is accepted (it is for this machine, whole and in bounds), the
//! agent's chat is run through the `Port` as the installation acting for a machine of the fleet (`Caller::Delegated`) with a `runtime` in the body:
//! the lane the server named and the loopback endpoint of a relay that lives as long as the call. The line of the machine speaks to that relay,
//! and the relay sends only the body of what it was asked to the server, in parts (`Model`), and takes the answer in pieces (`Answer`). The
//! answer of the call goes up as a Reply.
//! A call that carries a task needs a working copy of it (a `Workspace`): until there is one, it is refused `workspace-not-ready`.
use super::{
    Result,
    client::Client,
    copies::CHUNK,
    directory::Directory,
    fleet::{Lane, MAX_BYTES, MODEL_MOST, tag_holds, token_tag},
    package::{MAX_PACKAGE, is_commit},
    protocol::{Command, UP_CHUNK, nonce},
};
use app_platform::ports::{Caller, Port};
use axum::{
    Router,
    body::to_bytes,
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::task::JoinHandle;

/// The most the line may ask of the relay at a time: what the server takes as a request of the model.
pub const MAX_LINE_BODY: usize = MODEL_MOST;

/// A Call order as this machine accepts it.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub order: String,
    pub session: String,
    pub token: String,
    pub agent: String,
    pub task: Option<String>,
    pub lane: Lane,
    pub request: Value,
}
/// The order, when it is a call for this machine and whole: the fields the server puts in it, none empty or out of bounds. Anything else is not
/// a call this machine can take.
pub fn accepted(order: &Value, me: &str) -> Option<Order> {
    let text = |value: &Value, most: usize| {
        value
            .as_str()
            .filter(|text| !text.is_empty() && text.len() <= most)
            .map(str::to_owned)
    };
    if order["op"] != "call" || order["machineId"].as_str() != Some(me) {
        return None;
    }
    let task = match &order["task"] {
        Value::Null => None,
        task => Some(text(task, 100)?),
    };
    let model = match &order["lane"]["model"] {
        Value::Null => None,
        model => Some(text(model, 200)?),
    };
    if !order["lane"].is_object() || !order["request"].is_object() {
        return None;
    }
    Some(Order {
        order: text(&order["order"], 100)?,
        session: text(&order["session"], 200)?,
        token: text(&order["token"], 200)?,
        agent: text(&order["agent"], 100)?,
        task,
        lane: Lane {
            kind: text(&order["lane"]["kind"], 64)?,
            protocol: text(&order["lane"]["protocol"], 64)?,
            model,
        },
        request: order["request"].clone(),
    })
}

/// What a relay answers for: the call it belongs to, the way to the server, and whether it still lives.
struct Relay {
    dir: Arc<Directory>,
    client: Client,
    session: String,
    token: String,
    /// The tag of the token of the line: what a request is compared with.
    local_tag: Vec<u8>,
    port: u16,
    alive: AtomicBool,
}
/// The relay of a call: a server on 127.0.0.1 only, on a port of the system's choosing, that exists as long as this does.
struct Running {
    state: Arc<Relay>,
    serving: JoinHandle<()>,
    /// The token the line is given: only it is let in.
    local: String,
}
impl Running {
    async fn start(dir: &Arc<Directory>, client: &Client, order: &Order) -> std::io::Result<Self> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let local = nonce().map_err(|_| std::io::Error::other("no randomness"))?;
        let local_tag = token_tag(&local).map_err(|_| std::io::Error::other("no randomness"))?;
        let state = Arc::new(Relay {
            dir: dir.clone(),
            client: client.clone(),
            session: order.session.clone(),
            token: order.token.clone(),
            local_tag,
            port,
            alive: AtomicBool::new(true),
        });
        let router = Router::new().fallback(relay).with_state(state.clone());
        let serving = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Ok(Self {
            state,
            serving,
            local,
        })
    }
    fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}", self.state.port)
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        // No new connection (the listener goes with the task), and a connection that was kept open is told so.
        self.state.alive.store(false, Ordering::SeqCst);
        self.serving.abort();
    }
}
fn said(code: StatusCode, word: &str) -> Response {
    (code, axum::Json(json!({"error": word}))).into_response()
}
/// A request of the line: only for this call (its token, compared in constant time; a bearer or `x-api-key`, as the protocol of the line sends it,
/// and every one that is given must be it), from the loopback host, a JSON body of at most `MAX_LINE_BODY`. The body is read only after the
/// rest is in order, and not at all when the length it declares is over that.
/// Only the body goes on to the server; nothing of the headers, and nothing of it is written down.
async fn relay(State(state): State<Arc<Relay>>, request: Request) -> Response {
    if !state.alive.load(Ordering::SeqCst) {
        return said(StatusCode::SERVICE_UNAVAILABLE, "call-over");
    }
    let (parts, body) = request.into_parts();
    let headers = &parts.headers;
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    if ![
        format!("127.0.0.1:{}", state.port),
        format!("localhost:{}", state.port),
    ]
    .iter()
    .any(|own| host == Some(own.as_str()))
    {
        return said(StatusCode::FORBIDDEN, "host");
    }
    let bearers = headers
        .get_all(header::AUTHORIZATION)
        .iter()
        .map(|value| value.to_str().ok()?.strip_prefix("Bearer "));
    let keys = headers
        .get_all("x-api-key")
        .iter()
        .map(|value| value.to_str().ok());
    let given: Vec<Option<&str>> = bearers.chain(keys).collect();
    let holds = |token: &Option<&str>| {
        token.is_some_and(|token| tag_holds(token, &state.local_tag).unwrap_or(false))
    };
    if given.is_empty() || !given.iter().all(holds) {
        return said(StatusCode::UNAUTHORIZED, "token");
    }
    // The server counts every request it is sent as one of the model, so the line's other questions stop here (OpenCode's gateway
    // also asks `/api/show` of its endpoint). These two are the gateway's requests of the model, for Anthropic and OpenAI lines.
    if !["/v1/messages", "/chat/completions"].contains(&parts.uri.path()) {
        return said(StatusCode::NOT_FOUND, "path");
    }
    if parts.method != Method::POST {
        return said(StatusCode::METHOD_NOT_ALLOWED, "method");
    }
    // Over `MAX_LINE_BODY` nothing goes to the server: by the length that is declared, or by the bytes that come.
    let too_large = || said(StatusCode::PAYLOAD_TOO_LARGE, "too-large");
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok()?.parse::<usize>().ok());
    if declared.is_some_and(|length| length > MAX_LINE_BODY) {
        return too_large();
    }
    let Ok(body) = to_bytes(body, MAX_LINE_BODY).await else {
        return too_large();
    };
    if serde_json::from_slice::<Value>(&body).is_err() {
        return said(StatusCode::BAD_REQUEST, "body");
    }
    state
        .ask_model(&body)
        .await
        .unwrap_or_else(|(code, word)| (code, axum::Json(word)).into_response())
}
/// What the line is told instead of an answer of the model.
type Refusal = (StatusCode, Value);
fn bad_model_answer() -> Refusal {
    (
        StatusCode::BAD_GATEWAY,
        json!({"error": "bad-model-answer"}),
    )
}
impl Relay {
    /// One command of the call to the server: what a 200 says, or what the line is told.
    async fn ask_server(
        &self,
        command: impl Fn() -> Command,
    ) -> std::result::Result<Value, Refusal> {
        let asked = self
            .dir
            .exchange_waiting(
                &self.client.server,
                &self.client.server_remote(),
                || self.alive.load(Ordering::SeqCst),
                command,
            )
            .await;
        match asked {
            Ok(receipt) if receipt.status == 200 => Ok(receipt.data),
            // The server's refusal of the request is told to the line with its number and word; any other answer is the relay's failure.
            Ok(receipt) => {
                let code = StatusCode::from_u16(receipt.status)
                    .ok()
                    .filter(|_| [400, 409, 413, 429, 503].contains(&receipt.status))
                    .unwrap_or(StatusCode::BAD_GATEWAY);
                Err((code, receipt.data))
            }
            Err(_) => Err((
                StatusCode::BAD_GATEWAY,
                json!({"error": "server-unreachable"}),
            )),
        }
    }
    /// The request goes up in parts under an id of its own, and the answer comes down in pieces: the line is told the answer whole.
    async fn ask_model(&self, body: &[u8]) -> std::result::Result<Response, Refusal> {
        let ask = nonce().map_err(|_| bad_model_answer())?;
        let count = body.len().div_ceil(UP_CHUNK);
        let mut told = Value::Null;
        for (n, part) in body.chunks(UP_CHUNK).enumerate() {
            told = self
                .ask_server(|| Command::Model {
                    r#box: self.session.clone(),
                    token: self.token.clone(),
                    ask: ask.clone(),
                    offset: (n * UP_CHUNK) as u64,
                    data: STANDARD.encode(part),
                    done: n + 1 == count,
                })
                .await?;
        }
        // The gateway takes longer than one request is held: asked again until it has answered.
        while told["pending"] == true {
            told = self
                .ask_server(|| Command::Answer {
                    r#box: self.session.clone(),
                    token: self.token.clone(),
                    ask: ask.clone(),
                    offset: 0,
                })
                .await?;
        }
        let code = told["status"]
            .as_u64()
            // A final status only: the server passes 100..=599, and an interim one would only confuse the line.
            .filter(|code| (200..=599).contains(code))
            .and_then(|code| u16::try_from(code).ok())
            .and_then(|code| StatusCode::from_u16(code).ok())
            .ok_or_else(bad_model_answer)?;
        let kind =
            HeaderValue::from_str(told["contentType"].as_str().ok_or_else(bad_model_answer)?)
                .unwrap_or_else(|_| HeaderValue::from_static("application/json"));
        let bytes = self.take_answer(&ask, told).await?;
        let mut answer = (code, bytes).into_response();
        answer.headers_mut().insert(header::CONTENT_TYPE, kind);
        Ok(answer)
    }
    /// The body of an answer from its first piece on, every piece checked against what the ones before said.
    async fn take_answer(
        &self,
        ask: &str,
        mut piece: Value,
    ) -> std::result::Result<Vec<u8>, Refusal> {
        let (mut bytes, mut size) = (Vec::new(), None);
        loop {
            let (Some(total), Some(at), Some(text), Some(done)) = (
                piece["size"].as_u64(),
                piece["offset"].as_u64(),
                piece["data"].as_str(),
                piece["done"].as_bool(),
            ) else {
                return Err(bad_model_answer());
            };
            let chunk = STANDARD.decode(text).map_err(|_| bad_model_answer())?;
            if at != bytes.len() as u64
                || total > MODEL_MOST as u64
                || size.is_some_and(|before| before != total)
                || chunk.len() > CHUNK
                || bytes.len() as u64 + chunk.len() as u64 > total
                || (chunk.is_empty() && !done)
            {
                return Err(bad_model_answer());
            }
            size = Some(total);
            bytes.extend(chunk);
            if done {
                return if bytes.len() as u64 == total {
                    Ok(bytes)
                } else {
                    Err(bad_model_answer())
                };
            }
            let offset = bytes.len() as u64;
            piece = self
                .ask_server(|| Command::Answer {
                    r#box: self.session.clone(),
                    token: self.token.clone(),
                    ask: ask.to_owned(),
                    offset,
                })
                .await?;
        }
    }
}

/// The copy of a task a call works in, on this machine: made from the package the server sent, and given back as a package of what the agent
/// made. Who makes it (task-copies on this machine, F68) is not this slice's: the seam is all it knows. The folder never comes to this slice, and
/// the body of the chat never carries a path: providers lends it by the session.
pub trait Workspace: Send + Sync {
    /// Can a copy be made at all: asked before anything is fetched.
    fn ready(&self) -> bool;
    /// The copy of the task for the session, from the bundle the server sent.
    fn make(
        &self,
        session: &str,
        task: &str,
        bundle: Vec<u8>,
    ) -> std::result::Result<(), WorkspaceError>;
    /// What the session made: None when it made nothing to hand in.
    fn bundle(&self, session: &str) -> std::result::Result<Option<Made>, WorkspaceError>;
}
/// What a session made, as task-copies gives it: the bundle and the head commit of the task's branch in it (task-copies reads the bundle; this slice
/// reads no Git).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub bundle: Vec<u8>,
    pub commit: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceError {
    NotReady,
}
/// The workspace of a build that has none: nothing is made up.
pub(super) struct NoWorkspace;
impl Workspace for NoWorkspace {
    fn ready(&self) -> bool {
        false
    }
    fn make(&self, _: &str, _: &str, _: Vec<u8>) -> std::result::Result<(), WorkspaceError> {
        Err(WorkspaceError::NotReady)
    }
    fn bundle(&self, _: &str) -> std::result::Result<Option<Made>, WorkspaceError> {
        Err(WorkspaceError::NotReady)
    }
}
/// A reply that says no: the number of the status and the word, as the caller of the call is told.
fn refused(code: u16, word: &str) -> (&'static str, Value) {
    ("refused", json!({"status": code, "body": {"error": word}}))
}
/// Why a step of a call failed: the number and the word the caller of the call is told.
type Failure = (u16, String);
fn failure(code: u16, word: &str) -> Failure {
    (code, word.to_owned())
}
/// What a step with the server answered when it did not say yes: its own number and word.
fn told_no(status: u16, data: &Value, otherwise: &str) -> Failure {
    (
        status,
        data["error"].as_str().unwrap_or(otherwise).to_owned(),
    )
}
impl Directory {
    /// F64: what a line of this computer asks of the vault, asked of the ship it joined; nothing of the answer is kept or written down.
    pub(super) async fn ship_vault(&self, client: Option<Client>, input: Value) -> (u16, Value) {
        let unreachable = || {
            let word = "The ship does not answer: keys are taken from it";
            (503, json!({"error": word}))
        };
        let Some(client) = client else {
            return unreachable();
        };
        let text = |key: &str| input[key].as_str().map(str::to_owned);
        let command = Command::Vault {
            agent: text("agent").unwrap_or_default(),
            name: text("name"),
            reason: text("reason"),
            notes: input.get("notes").cloned(),
            phone: input.get("phone").cloned(),
            file: input.get("file").cloned(),
            computer: input.get("computer").cloned(),
        };
        let remote = client.server_remote();
        match self.exchange(&client.server, &remote, command).await {
            Ok(receipt) if receipt.status == 200 => (
                receipt.data["status"].as_u64().unwrap_or(502) as u16,
                receipt.data["body"].clone(),
            ),
            Ok(_) => (403, json!({"error": "The ship gives this turn no keys"})),
            Err(_) => unreachable(),
        }
    }
    /// The package of the task, whole, from the server: `Fetch` in order from offset 0 until it says it is done, every chunk checked against what
    /// the one before said (the offset it was asked for, the size, bounded, base64, never more than the size).
    pub(super) async fn fetch_package(
        self: &Arc<Self>,
        client: &Client,
        session: &str,
        token: &str,
        have: Option<&str>,
    ) -> std::result::Result<Vec<u8>, Failure> {
        let remote = client.server_remote();
        let bad = || failure(502, "bad-package");
        let (mut bytes, mut size) = (Vec::new(), None);
        loop {
            let receipt = self
                .exchange_waiting(
                    &client.server,
                    &remote,
                    || true,
                    || Command::Fetch {
                        session: session.to_owned(),
                        token: token.to_owned(),
                        offset: bytes.len() as u64,
                        have: have.map(str::to_owned),
                    },
                )
                .await
                .map_err(|_| failure(503, "server-unreachable"))?;
            if receipt.status != 200 {
                return Err(told_no(receipt.status, &receipt.data, "fetch-failed"));
            }
            let told = &receipt.data;
            let (Some(total), Some(at), Some(text), Some(done)) = (
                told["size"].as_u64(),
                told["offset"].as_u64(),
                told["data"].as_str(),
                told["done"].as_bool(),
            ) else {
                return Err(bad());
            };
            let chunk = STANDARD.decode(text).map_err(|_| bad())?;
            if at != bytes.len() as u64
                || total > MAX_PACKAGE
                || size.is_some_and(|before| before != total)
                || chunk.len() > CHUNK
                || bytes.len() as u64 + chunk.len() as u64 > total
                || (chunk.is_empty() && !done)
            {
                return Err(bad());
            }
            size = Some(total);
            bytes.extend(chunk);
            if done {
                return if bytes.len() as u64 == total {
                    Ok(bytes)
                } else {
                    Err(bad())
                };
            }
        }
    }
    /// What the agent made goes up: in chunks in order, the last with the head commit of the task's branch; the server keeps and accepts it.
    pub(super) async fn hand_in(
        self: &Arc<Self>,
        client: &Client,
        session: &str,
        token: &str,
        bundle: &[u8],
        head: &str,
    ) -> std::result::Result<(), Failure> {
        self.send_up(client, bundle, head, |offset, data, done| {
            Command::Package {
                session: session.to_owned(),
                token: token.to_owned(),
                offset,
                data,
                done,
            }
        })
        .await
    }
    /// A bundle to the ship in chunks in order, each as `command` puts it; the last names `head`.
    pub(super) async fn send_up(
        self: &Arc<Self>,
        client: &Client,
        bundle: &[u8],
        head: &str,
        command: impl Fn(u64, String, Option<String>) -> Command + Send + Sync,
    ) -> std::result::Result<(), Failure> {
        let remote = client.server_remote();
        let mut offset = 0u64;
        let chunks: Vec<&[u8]> = bundle.chunks(UP_CHUNK).collect();
        for (n, chunk) in chunks.iter().enumerate() {
            let last = n + 1 == chunks.len();
            let receipt = self
                .exchange_waiting(
                    &client.server,
                    &remote,
                    || true,
                    || {
                        command(
                            offset,
                            STANDARD.encode(chunk),
                            last.then(|| head.to_owned()),
                        )
                    },
                )
                .await
                .map_err(|_| failure(503, "server-unreachable"))?;
            if receipt.status != 200 {
                return Err(told_no(receipt.status, &receipt.data, "hand-in-failed"));
            }
            offset += chunk.len() as u64;
        }
        Ok(())
    }
    /// What the call comes to: the status word of the reply and its data. A call that carries a task needs a copy of it: the workspace says first
    /// whether one can be made (else `workspace-not-ready`, and nothing is fetched), the package comes down, the copy is made, and only then the
    /// chat runs; when the chat is a 200 what the agent made goes up before the reply. No port or no relay is a runtime that is not ready; what
    /// the chat answers goes up as it is (`ok` for a 200, `refused` for the rest), and a reply that is more than a reply may carry is said so here.
    async fn do_call(self: &Arc<Self>, client: &Client, order: &Order) -> (&'static str, Value) {
        match self.call_through(client, order).await {
            Ok(done) => done,
            Err((code, word)) => refused(code, &word),
        }
    }
    async fn call_through(
        self: &Arc<Self>,
        client: &Client,
        order: &Order,
    ) -> std::result::Result<(&'static str, Value), Failure> {
        let workspace = self.workspace();
        if order.task.is_some() && !workspace.ready() {
            return Err(failure(503, "workspace-not-ready"));
        }
        let port = self
            .port()
            .ok_or_else(|| failure(503, "runtime-not-ready"))?;
        if let Some(task) = &order.task {
            let package = self
                .fetch_package(client, &order.session, &order.token, None)
                .await?;
            let (copy, session, task) = (workspace.clone(), order.session.clone(), task.clone());
            tokio::task::spawn_blocking(move || copy.make(&session, &task, package))
                .await
                .map_err(|_| failure(503, "workspace-failed"))?
                .map_err(|error| match error {
                    WorkspaceError::NotReady => failure(503, "workspace-not-ready"),
                })?;
        }
        let relay = Running::start(self, client, order)
            .await
            .map_err(|_| failure(503, "runtime-not-ready"))?;
        let mut body = order.request.clone();
        // The form providers reads: the session only for a call with a task (it lends the copy of the task by it), and inside `runtime`.
        body["runtime"] = json!({
            "kind": order.lane.kind,
            "protocol": order.lane.protocol,
            "model": order.lane.model,
            "endpoint": relay.endpoint(),
            "token": relay.local,
        });
        if order.task.is_some() {
            body["runtime"]["session"] = json!(order.session);
        }
        let answered = chat(&port, body).await;
        drop(relay);
        let (code, answer) = answered.ok_or_else(|| failure(503, "runtime-not-ready"))?;
        if let (200, Some(_)) = (code, &order.task) {
            let (copy, session) = (workspace, order.session.clone());
            let made = tokio::task::spawn_blocking(move || copy.bundle(&session))
                .await
                .map_err(|_| failure(503, "workspace-failed"))?
                .map_err(|_| failure(503, "workspace-failed"))?;
            // Nothing made is nothing to hand in.
            if let Some(Made { bundle, commit }) = made.filter(|made| !made.bundle.is_empty()) {
                // Refused here, before a byte goes up, what the server would refuse at the last chunk.
                if bundle.len() as u64 > MAX_PACKAGE || !is_commit(&commit) {
                    return Err(failure(502, "bad-package"));
                }
                self.hand_in(client, &order.session, &order.token, &bundle, &commit)
                    .await?;
            }
        }
        let data = json!({"status": code, "body": answer});
        if data.to_string().len() > MAX_BYTES {
            return Err(failure(502, "reply-too-large"));
        }
        Ok((if code == 200 { "ok" } else { "refused" }, data))
    }
    /// Does the call and answers the order, whatever went wrong in it.
    pub(super) async fn run_call(self: &Arc<Self>, client: &Client, order: Order) -> Result<()> {
        let (word, data) = self.do_call(client, &order).await;
        self.deliver(client, &order.order, word, data).await
    }
}
/// The chat of the agent on this installation, as the installation acting for a machine of the fleet: the status and the body, none when the
/// port could not be reached.
async fn chat(port: &Port, body: Value) -> Option<(u16, Value)> {
    port.call(
        "shared/providers",
        Method::POST,
        "chat",
        Caller::Delegated,
        Some(body),
    )
    .await
    .ok()
    .map(|(status, data)| (status.as_u16(), data))
}
