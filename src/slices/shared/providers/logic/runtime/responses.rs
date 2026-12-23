//! The Responses gateway of a Codex task line (agents/codex-responses-contract-v2.md, §10 first). Codex
//! reaches its model only here: one route, `POST <path>/v1/responses`, streamed back as SSE. The line has a
//! token of its own; the endpoint is the one the owner consented to, read anew on every request (G1), and
//! its key never leaves this module. The body is a closed set of fields; a turn admits at most
//! [`RESPONSES_PER_TURN`] requests, every one but its first charged before it is sent; one request of a line
//! is in flight at a time. HTTP/1.1 is read by hand, one request per connection, and the head is checked
//! before a byte of the body is read.
use super::endpoint::{Endpoint, bounded_fields};
use super::filters::{FRAME, Secret, ct_eq};
use super::gateway::Current;
use app_platform::storage::SliceStore;
use rand_core::{OsRng, RngCore};
use reqwest::Client;
use ring::hmac;
use serde_json::{Map, Value, json};
use std::{
    collections::VecDeque,
    io,
    net::{IpAddr, Ipv4Addr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    sync::watch,
    time::timeout,
};

#[cfg(test)]
use std::{future::Future, pin::Pin};

/// Upstream requests one turn of Codex admits (the captain's measure: a greeting 1, three reads of
/// `view_image` 4, a failure 1 with no retry; room for more reads and one compaction).
pub(in super::super) const RESPONSES_PER_TURN: u32 = 8;
/// The largest body: Codex sends the whole history with every request (`store:false`), images of
/// `view_image` included as data URLs (214 KB measured on a tenth turn without images).
pub(in super::super) const CODEX_BODY: usize = 8 * 1024 * 1024;
/// The largest SSE event assembled from the upstream (`response.completed` carries the whole response);
/// larger: the stream is cut with the constant error.
pub(in super::super) const SSE_EVENT_MAX: usize = 4 * 1024 * 1024;

const HEAD_MAX: usize = 16 << 10;
const IO: Duration = Duration::from_secs(20);
const ROUTE: &str = "/v1/responses";
/// What Codex reads instead of any error message of the provider.
const PROVIDER_ERROR: &str = "The provider reported an error.";
/// The tools of plan as measured (`features.multi_agent=false`, `features.goals=false`).
const TOOLS: [&str; 2] = ["request_user_input", "view_image"];
/// The top-level keys of Codex 0.175.0's body, as measured; nothing else is taken.
const TOP: [&str; 11] = [
    "client_metadata",
    "include",
    "input",
    "model",
    "parallel_tool_calls",
    "prompt_cache_key",
    "reasoning",
    "store",
    "stream",
    "tool_choice",
    "tools",
];
const REQUIRED: [&str; 5] = ["model", "input", "store", "stream", "include"];
/// Keys refused at any depth (B1): what would make the provider fetch or keep something.
const NEVER: [&str; 4] = [
    "file_id",
    "file_url",
    "previous_response_id",
    "conversation",
];
const IMAGES: [&str; 4] = [
    "data:image/png;base64,",
    "data:image/jpeg;base64,",
    "data:image/gif;base64,",
    "data:image/webp;base64,",
];
const EFFORTS: [&str; 6] = ["none", "minimal", "low", "medium", "high", "xhigh"];
const SUMMARIES: [&str; 4] = ["auto", "concise", "detailed", "none"];
const DETAILS: [&str; 3] = ["auto", "low", "high"];
/// Turns whose model is kept for `ran_model`.
const KEPT_RUNS: usize = 16;
/// The salt's file: the slice's canonical state file, as ran, reviewed and review-consent.
const SALT_FILE: &str = "state/providers.codex-cache-salt.json";

/// A refusal: the status and the JSON `error.code` (with the refused field for `field_refused`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in super::super) struct Refusal {
    pub(in super::super) status: u16,
    pub(in super::super) code: &'static str,
    pub(in super::super) field: Option<String>,
    /// The gateway's own words for Codex to show (M4), never the provider's.
    pub(in super::super) message: Option<&'static str>,
}

impl Refusal {
    fn new(status: u16, code: &'static str) -> Self {
        Self {
            status,
            code,
            field: None,
            message: None,
        }
    }

    fn field(name: impl Into<String>) -> Self {
        Self {
            status: 400,
            code: "field_refused",
            field: Some(name.into()),
            message: None,
        }
    }

    /// §7 M4: the provider refused (`status`, or `None` when it did not answer): `upstream_rejected` with
    /// the gateway's words, its 429 told apart.
    fn rejected(status: Option<u16>) -> Self {
        let message = if status == Some(429) {
            "Поставщик ограничил запросы"
        } else {
            "Поставщик отклонил запрос"
        };
        Self {
            message: Some(message),
            ..Self::new(400, "upstream_rejected")
        }
    }

    fn body(&self) -> String {
        let mut error = json!({ "code": self.code });
        if let Some(field) = &self.field {
            error["field"] = json!(field);
        }
        if let Some(message) = self.message {
            error["message"] = json!(message);
        }
        json!({ "error": error }).to_string()
    }
}

/// The line the gateway serves: its profile, employee and task (the key of the prompt cache, E1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) struct Line {
    pub(in super::super) profile: String,
    pub(in super::super) agent: String,
    pub(in super::super) task: String,
}

/// The gateway's own `prompt_cache_key` of a line (E1): HMAC of the server's salt over the line's triple.
/// Codex's own key (its thread's id) never leaves; the provider sees an opaque key of this line.
fn cache_key(salt: &hmac::Key, line: &Line) -> String {
    let mut msg = b"codex-cache\0".to_vec();
    for part in [&line.profile, &line.agent, &line.task] {
        msg.extend_from_slice(part.as_bytes());
        msg.push(0);
    }
    hmac::sign(salt, &msg).as_ref()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One reading or making of the salt at a time in this server, so first calls at once make one.
static SALT: Mutex<()> = Mutex::new(());

/// The salt as kept: 64 hex digits, ASCII only (checked before any slicing), else none.
fn salt_of(hex: &str) -> Option<Vec<u8>> {
    let b = hex.as_bytes();
    if b.len() != 64 || !b.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    b.chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

/// The server's salt of the prompt cache keys, kept in the slice's store at its canonical path; made once,
/// only where there is none. A kept one that cannot be read is no salt (the line is refused) and is never
/// made over.
pub(in super::super) fn cache_salt(store: &SliceStore) -> Option<Vec<u8>> {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Salt {
        salt: String,
    }
    let _one = SALT.lock().unwrap_or_else(|e| e.into_inner());
    match store.read_json::<Salt>(SALT_FILE) {
        Ok(Some(kept)) => return salt_of(&kept.salt),
        Ok(None) => {}
        Err(_) => return None,
    }
    let mut salt = [0u8; 32];
    OsRng.fill_bytes(&mut salt);
    let hex: String = salt.iter().map(|b| format!("{b:02x}")).collect();
    store.write_json(SALT_FILE, &Salt { salt: hex }).ok()?;
    Some(salt.to_vec())
}

fn at(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn image_ok(url: &str) -> bool {
    IMAGES
        .iter()
        .any(|p| url.len() > p.len() && url.starts_with(p))
}

/// B1: on any depth, no object of type `input_file` or `item_reference`, none of [`NEVER`], and no
/// `image_url` but a data URL of an image of the four kinds (E5).
fn forbidden(v: &Value, path: &str) -> Result<(), Refusal> {
    match v {
        Value::Object(m) => {
            if let Some(kind) = m.get("type").and_then(Value::as_str)
                && (kind == "input_file" || kind == "item_reference")
            {
                return Err(Refusal::field(at(path, "type")));
            }
            for (k, x) in m {
                let here = at(path, k);
                if NEVER.contains(&k.as_str()) {
                    return Err(Refusal::field(here));
                }
                if k == "image_url" && !x.as_str().is_some_and(image_ok) {
                    return Err(Refusal::field(here));
                }
                forbidden(x, &here)?;
            }
        }
        Value::Array(items) => {
            for (i, x) in items.iter().enumerate() {
                forbidden(x, &format!("{path}[{i}]"))?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The object at `path` with keys only of `keys` (type included).
fn closed<'a>(v: &'a Value, keys: &[&str], path: &str) -> Result<&'a Map<String, Value>, Refusal> {
    let m = v.as_object().ok_or_else(|| Refusal::field(path))?;
    if let Some(k) = m.keys().find(|k| !keys.contains(&k.as_str())) {
        return Err(Refusal::field(at(path, k)));
    }
    Ok(m)
}

fn string(m: &Map<String, Value>, key: &str, path: &str, required: bool) -> Result<(), Refusal> {
    match m.get(key) {
        Some(Value::String(_)) => Ok(()),
        None if !required => Ok(()),
        _ => Err(Refusal::field(at(path, key))),
    }
}

fn one_of(
    m: &Map<String, Value>,
    key: &str,
    set: &[&str],
    path: &str,
    nullable: bool,
) -> Result<(), Refusal> {
    match m.get(key) {
        None => Ok(()),
        Some(Value::Null) if nullable => Ok(()),
        Some(Value::String(s)) if set.contains(&s.as_str()) => Ok(()),
        _ => Err(Refusal::field(at(path, key))),
    }
}

fn empty_array(m: &Map<String, Value>, key: &str, path: &str) -> Result<(), Refusal> {
    match m.get(key) {
        None => Ok(()),
        Some(Value::Array(a)) if a.is_empty() => Ok(()),
        _ => Err(Refusal::field(at(path, key))),
    }
}

/// A part of a message, a tool's output or a reasoning: only the kinds `allowed`, each with its keys (E2).
fn part(v: &Value, allowed: &[&str], path: &str) -> Result<(), Refusal> {
    let kind = v
        .get("type")
        .and_then(Value::as_str)
        .filter(|k| allowed.contains(k))
        .ok_or_else(|| Refusal::field(at(path, "type")))?;
    match kind {
        "input_text" | "summary_text" | "reasoning_text" => {
            let m = closed(v, &["type", "text"], path)?;
            string(m, "text", path, true)
        }
        "output_text" => {
            let m = closed(v, &["type", "text", "annotations", "logprobs"], path)?;
            string(m, "text", path, true)?;
            empty_array(m, "annotations", path)?;
            empty_array(m, "logprobs", path)
        }
        "input_image" => {
            let m = closed(v, &["type", "image_url", "detail"], path)?;
            string(m, "image_url", path, true)?;
            one_of(m, "detail", &DETAILS, path, false)
        }
        _ => Err(Refusal::field(at(path, "type"))),
    }
}

fn parts(v: Option<&Value>, allowed: &[&str], path: &str, text: bool) -> Result<(), Refusal> {
    match v {
        Some(Value::String(_)) if text => Ok(()),
        Some(Value::Array(items)) => {
            for (i, x) in items.iter().enumerate() {
                part(x, allowed, &format!("{path}[{i}]"))?;
            }
            Ok(())
        }
        _ => Err(Refusal::field(path)),
    }
}

/// One item of `input`, of the four kinds Codex sends (E2).
fn item(v: &Value, path: &str) -> Result<(), Refusal> {
    let kind = v.get("type").and_then(Value::as_str).unwrap_or_default();
    match kind {
        "message" => {
            let m = closed(v, &["type", "role", "content", "id", "status"], path)?;
            string(m, "id", path, false)?;
            string(m, "status", path, false)?;
            let allowed: &[&str] = match m.get("role").and_then(Value::as_str) {
                Some("user" | "developer") => &["input_text", "input_image"],
                Some("assistant") => &["output_text"],
                _ => return Err(Refusal::field(at(path, "role"))),
            };
            parts(m.get("content"), allowed, &at(path, "content"), true)
        }
        "reasoning" => {
            let m = closed(
                v,
                &["type", "id", "summary", "content", "encrypted_content"],
                path,
            )?;
            string(m, "id", path, false)?;
            string(m, "encrypted_content", path, true)?;
            parts(
                m.get("summary"),
                &["summary_text"],
                &at(path, "summary"),
                false,
            )?;
            match m.get("content") {
                None | Some(Value::Null) => Ok(()),
                content => parts(content, &["reasoning_text"], &at(path, "content"), false),
            }
        }
        "function_call" => {
            let m = closed(
                v,
                &["type", "id", "call_id", "name", "arguments", "status"],
                path,
            )?;
            string(m, "id", path, false)?;
            string(m, "status", path, false)?;
            string(m, "call_id", path, true)?;
            string(m, "arguments", path, true)?;
            one_of(m, "name", &TOOLS, path, false)?;
            string(m, "name", path, true)
        }
        "function_call_output" => {
            let m = closed(v, &["type", "call_id", "output"], path)?;
            string(m, "call_id", path, true)?;
            parts(
                m.get("output"),
                &["input_text", "input_image"],
                &at(path, "output"),
                true,
            )
        }
        _ => Err(Refusal::field(at(path, "type"))),
    }
}

/// `tools`: only plan's two functions, as measured.
fn tools(v: &Value) -> Result<(), Refusal> {
    let items = v.as_array().ok_or_else(|| Refusal::field("tools"))?;
    for (i, x) in items.iter().enumerate() {
        let path = format!("tools[{i}]");
        let m = closed(
            x,
            &["type", "name", "description", "strict", "parameters"],
            &path,
        )?;
        if m.get("type").and_then(Value::as_str) != Some("function") {
            return Err(Refusal::field(at(&path, "type")));
        }
        one_of(m, "name", &TOOLS, &path, false)?;
        string(m, "name", &path, true)?;
        string(m, "description", &path, false)?;
        if m.get("strict").is_some_and(|s| !s.is_boolean()) {
            return Err(Refusal::field(at(&path, "strict")));
        }
        if m.get("parameters").is_some_and(|p| !p.is_object()) {
            return Err(Refusal::field(at(&path, "parameters")));
        }
    }
    Ok(())
}

/// The body Codex sent, checked whole, and the body that goes up: `client_metadata` taken off,
/// `prompt_cache_key` the line's own. Any other key, kind or value: `field_refused` with where.
pub(in super::super) fn admit_body(
    body: &[u8],
    model: &str,
    salt: &hmac::Key,
    line: &Line,
) -> Result<Vec<u8>, Refusal> {
    let mut fields = bounded_fields(body).ok_or_else(|| Refusal::field("body"))?;
    let mut seen: Vec<String> = Vec::new();
    for k in fields.keys() {
        let lower = k.to_ascii_lowercase();
        if seen.contains(&lower) || !TOP.contains(&k.as_str()) {
            return Err(Refusal::field(k.clone()));
        }
        seen.push(lower);
    }
    if let Some(k) = REQUIRED.iter().find(|k| !fields.contains_key(**k)) {
        return Err(Refusal::field(*k));
    }
    for (k, v) in &fields {
        forbidden(v, k)?;
    }
    let is = |k: &str, want: &Value| fields.get(k) == Some(want);
    if fields.get("model").and_then(Value::as_str) != Some(model) {
        return Err(Refusal::field("model"));
    }
    if !is("store", &json!(false)) {
        return Err(Refusal::field("store"));
    }
    if !is("stream", &json!(true)) {
        return Err(Refusal::field("stream"));
    }
    if !is("include", &json!(["reasoning.encrypted_content"])) {
        return Err(Refusal::field("include"));
    }
    if fields.get("tool_choice").is_some_and(|v| v != "auto") {
        return Err(Refusal::field("tool_choice"));
    }
    if fields
        .get("parallel_tool_calls")
        .is_some_and(|v| !v.is_boolean())
    {
        return Err(Refusal::field("parallel_tool_calls"));
    }
    if let Some(r) = fields.get("reasoning") {
        let m = closed(r, &["effort", "summary"], "reasoning")?;
        one_of(m, "effort", &EFFORTS, "reasoning", true)?;
        one_of(m, "summary", &SUMMARIES, "reasoning", true)?;
    }
    if let Some(t) = fields.get("tools") {
        tools(t)?;
    }
    let input = fields
        .get("input")
        .and_then(Value::as_array)
        .ok_or_else(|| Refusal::field("input"))?;
    for (i, x) in input.iter().enumerate() {
        item(x, &format!("input[{i}]"))?;
    }
    if fields
        .get("client_metadata")
        .is_some_and(|v| !v.is_object())
    {
        return Err(Refusal::field("client_metadata"));
    }
    fields.remove("client_metadata");
    if let Some(v) = fields.get("prompt_cache_key") {
        if v.as_str().is_none_or(|s| s.len() > 256) {
            return Err(Refusal::field("prompt_cache_key"));
        }
        fields.insert("prompt_cache_key".into(), json!(cache_key(salt, line)));
    }
    serde_json::to_vec(&Value::Object(fields)).map_err(|_| Refusal::field("body"))
}

/// The headers of a request upstream: the gateway's own, nothing of Codex's; the key only here.
fn upstream_headers(key: &str) -> Vec<(String, String)> {
    vec![
        ("content-type".into(), "application/json".into()),
        ("accept".into(), "text/event-stream".into()),
        ("authorization".into(), format!("Bearer {key}")),
        ("user-agent".into(), "hornhoof-gateway".into()),
    ]
}

/// SSE events of the upstream, assembled across chunks (E4).
#[derive(Default)]
struct Sse {
    buf: Vec<u8>,
}

fn boundary(b: &[u8]) -> Option<usize> {
    let lf = b.windows(2).position(|w| w == b"\n\n").map(|p| p + 2);
    let crlf = b.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4);
    match (lf, crlf) {
        (Some(a), Some(c)) => Some(a.min(c)),
        (a, c) => a.or(c),
    }
}

impl Sse {
    /// The events `bytes` completed; `Err` when one outgrows [`SSE_EVENT_MAX`].
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, ()> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(end) = boundary(&self.buf) {
            if end > SSE_EVENT_MAX {
                return Err(());
            }
            out.push(self.buf.drain(..end).collect());
        }
        if self.buf.len() > SSE_EVENT_MAX {
            return Err(());
        }
        Ok(out)
    }
}

/// The constant error event that ends a stream the gateway cut.
fn cut_event() -> Vec<u8> {
    failed_event(false)
}

/// What Codex reads for any failure of the provider: the gateway's own code and message, nothing of the
/// provider's (its message, code, type, param, ids); `response.failed` keeps its kind so Codex ends the
/// turn the same way.
fn failed_event(response: bool) -> Vec<u8> {
    let (kind, data) = if response {
        let error = json!({"code": "upstream_rejected", "message": PROVIDER_ERROR});
        let response = json!({"status": "failed", "error": error});
        (
            "response.failed",
            json!({"type": "response.failed", "response": response}),
        )
    } else {
        let data = json!({"type": "error", "code": "upstream_rejected", "message": PROVIDER_ERROR});
        ("error", data)
    };
    format!("event: {kind}\ndata: {data}\n\n").into_bytes()
}

/// An event as it goes to Codex: an error of the provider as the gateway's own (V3), the model of a
/// completed response written down (`model`), every other event as it came.
fn pass_event(ev: &[u8], model: &mut dyn FnMut(&str)) -> Vec<u8> {
    // Codex reads only UTF-8 events; anything else is no event of a provider's that may go on.
    let Ok(text) = std::str::from_utf8(ev) else {
        return failed_event(false);
    };
    let mut name = None;
    let mut data = String::new();
    for line in text.lines() {
        if let Some(d) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(d.strip_prefix(' ').unwrap_or(d));
        } else if let Some(n) = line.strip_prefix("event:") {
            name = Some(n.trim().to_owned());
        }
    }
    let parsed = serde_json::from_str::<Value>(&data).ok();
    let kind = parsed
        .as_ref()
        .and_then(|v| v["type"].as_str())
        .map(str::to_owned)
        .or_else(|| name.clone())
        .unwrap_or_default();
    let named = |k: &str| kind == k || name.as_deref() == Some(k);
    // V3: a failure goes on as the gateway's own event, whole: nothing of the provider's diagnostics.
    if named("response.failed") {
        return failed_event(true);
    }
    if named("error") {
        return failed_event(false);
    }
    if kind == "response.completed"
        && let Some(m) = parsed
            .as_ref()
            .and_then(|v| v["response"]["model"].as_str())
    {
        model(m);
    }
    ev.to_vec()
}

/// A request to the provider and its answer, in tests.
#[cfg(test)]
pub(in super::super) struct MockReq {
    pub(in super::super) url: String,
    pub(in super::super) headers: Vec<(String, String)>,
    pub(in super::super) body: Vec<u8>,
}

#[cfg(test)]
pub(in super::super) struct MockRes {
    pub(in super::super) status: u16,
    pub(in super::super) content_type: String,
    pub(in super::super) chunks: tokio::sync::mpsc::Receiver<Vec<u8>>,
}

#[cfg(test)]
pub(in super::super) type MockHandler =
    Arc<dyn Fn(MockReq) -> Pin<Box<dyn Future<Output = Option<MockRes>> + Send>> + Send + Sync>;

pub(in super::super) enum Upstream {
    Http(Client),
    #[cfg(test)]
    Mock(MockHandler),
}

/// Charges the profile for one request (`profiles::charge`); `Err`: its limit is reached.
pub(in super::super) type Charge = Arc<dyn Fn() -> Result<(), ()> + Send + Sync>;

/// A turn of the line, from `begin_turn` to `end_turn` (V2, E3): its mark, what it still admits, whether
/// its first request was taken, and the signal that ends whatever of it is still streaming.
struct Turn {
    mark: u64,
    left: AtomicU32,
    first: AtomicBool,
    cancel: watch::Sender<bool>,
}

/// The models the provider named for the requests of one turn.
struct Run {
    mark: u64,
    models: Vec<String>,
}

struct Inner {
    upstream: Upstream,
    endpoint: Endpoint,
    addr: String,
    path: String,
    token: Secret,
    revoked: AtomicBool,
    current: Current,
    charge: Charge,
    salt: hmac::Key,
    line: Line,
    slot: Mutex<Option<Arc<Turn>>>,
    marks: AtomicU64,
    in_flight: AtomicBool,
    /// The profile folder the tokens of its answers are counted to.
    spent: std::sync::OnceLock<std::path::PathBuf>,
    runs: Mutex<VecDeque<Run>>,
}

impl Inner {
    fn end_turn(&self) {
        let turn = self.slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(turn) = turn {
            turn.cancel.send_replace(true);
        }
    }

    fn ran(&self, mark: u64, model: &str) {
        let mut runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(run) = runs.iter_mut().find(|r| r.mark == mark) {
            run.models.push(model.to_owned());
        }
    }
}

/// One request of the line in flight (B2): taken atomically, given back on drop whatever ends it.
struct Flight<'a>(&'a AtomicBool);

impl<'a> Flight<'a> {
    fn take(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, SeqCst, SeqCst)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for Flight<'_> {
    fn drop(&mut self) {
        self.0.store(false, SeqCst);
    }
}

/// The gateway of one Codex task line.
pub(in super::super) struct Responses {
    inner: Arc<Inner>,
    down: watch::Sender<bool>,
}

impl Responses {
    pub(in super::super) fn count_for(&self, home: &std::path::Path) {
        let _ = self.inner.spent.set(home.to_owned());
    }

    /// Listens on `127.0.0.1` for this line. `endpoint` is the consented one with its key; `current` says
    /// whether it still is (G1); `charge` charges the profile; `salt` keys the prompt cache (E1).
    pub(in super::super) async fn start(
        upstream: Upstream,
        endpoint: Endpoint,
        line: Line,
        current: Current,
        charge: Charge,
        salt: &[u8],
    ) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?.to_string();
        let mut raw = [0u8; 32];
        OsRng.fill_bytes(&mut raw);
        let token = Secret::new(raw.iter().map(|b| format!("{b:02x}")).collect());
        OsRng.fill_bytes(&mut raw[..16]);
        let path = format!(
            "/{}",
            raw[..16]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        let inner = Arc::new(Inner {
            upstream,
            endpoint,
            addr,
            path,
            token,
            revoked: AtomicBool::new(false),
            current,
            charge,
            salt: hmac::Key::new(hmac::HMAC_SHA256, salt),
            line,
            slot: Mutex::new(None),
            marks: AtomicU64::new(0),
            in_flight: AtomicBool::new(false),
            spent: Default::default(),
            runs: Mutex::new(VecDeque::new()),
        });
        let (down, mut down_rx) = watch::channel(false);
        let served = inner.clone();
        tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    a = listener.accept() => a,
                    _ = fired(&mut down_rx) => return,
                };
                let Ok((stream, peer)) = accepted else {
                    continue;
                };
                // E7: on Linux the go-between and Codex share a uid; the line's token is what proves.
                if peer.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST) {
                    continue;
                }
                let _ = stream.set_nodelay(true);
                tokio::spawn(serve(served.clone(), stream));
            }
        });
        Ok(Self { inner, down })
    }

    /// The base Codex is given (`model_providers.hornhoof.base_url`); it adds `/responses`.
    pub(in super::super) fn base_url(&self) -> String {
        format!("http://{}{}/v1", self.inner.addr, self.inner.path)
    }

    pub(in super::super) fn token(&self) -> &str {
        self.inner.token.as_str()
    }

    /// A turn begins: a new mark, the slot open with [`RESPONSES_PER_TURN`] requests; a turn still open
    /// ends first.
    pub(in super::super) fn begin_turn(&self) -> u64 {
        let mark = self.inner.marks.fetch_add(1, SeqCst) + 1;
        {
            let mut runs = self.inner.runs.lock().unwrap_or_else(|e| e.into_inner());
            runs.push_back(Run {
                mark,
                models: Vec::new(),
            });
            while runs.len() > KEPT_RUNS {
                runs.pop_front();
            }
        }
        let (cancel, _) = watch::channel(false);
        let turn = Arc::new(Turn {
            mark,
            left: AtomicU32::new(RESPONSES_PER_TURN),
            first: AtomicBool::new(true),
            cancel,
        });
        let old = self
            .inner
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(turn);
        if let Some(old) = old {
            old.cancel.send_replace(true);
        }
        mark
    }

    /// The turn ends (V2): the slot is closed before this returns, and what of it still streams is cut.
    pub(in super::super) fn end_turn(&self) {
        self.inner.end_turn();
    }

    /// The model the provider named for the turn `mark`: one name for every completed request of it;
    /// none completed, two names, or a turn not kept: `None`.
    pub(in super::super) fn ran_model(&self, mark: u64) -> Option<String> {
        let runs = self.inner.runs.lock().unwrap_or_else(|e| e.into_inner());
        let run = runs.iter().find(|r| r.mark == mark)?;
        let first = run.models.first()?;
        run.models.iter().all(|m| m == first).then(|| first.clone())
    }

    /// The line's access ends: its token is refused from now on, its turn and streams end.
    pub(in super::super) fn revoke(&self) {
        self.inner.revoked.store(true, SeqCst);
        self.inner.end_turn();
    }

    pub(in super::super) fn stop(&self) {
        self.revoke();
        self.down.send_replace(true);
    }
}

impl Drop for Responses {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn fired(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() || rx.changed().await.is_err() {
            return;
        }
    }
}

struct Head {
    method: String,
    path: String,
    heads: Vec<(String, String)>,
}

impl Head {
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.heads
            .iter()
            .filter(move |(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn one(&self, name: &str) -> Option<&str> {
        let mut all = self
            .heads
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.as_str());
        match (all.next(), all.next()) {
            (Some(v), None) => Some(v),
            _ => None,
        }
    }

    fn has(&self, name: &str) -> bool {
        self.all(name).next().is_some()
    }
}

/// The head of a request (up to the blank line) and whatever of the body came with it.
async fn read_head<S: AsyncRead + Unpin>(s: &mut S) -> Option<(Vec<u8>, Vec<u8>)> {
    let (mut buf, mut tmp) = (Vec::new(), [0u8; 4096]);
    loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = buf.split_off(p + 4);
            buf.truncate(p);
            return Some((buf, rest));
        }
        if buf.len() > HEAD_MAX {
            return None;
        }
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

fn parse_head(head: &[u8]) -> Option<Head> {
    let mut lines = std::str::from_utf8(head).ok()?.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path, ver) = (first.next()?, first.next()?, first.next()?);
    if ver != "HTTP/1.1" || first.next().is_some() {
        return None;
    }
    let mut heads = Vec::new();
    for l in lines {
        let (k, v) = l.split_once(':')?;
        if k.is_empty() || k.bytes().any(|b| !b.is_ascii_graphic() || b == b':') {
            return None;
        }
        heads.push((k.to_ascii_lowercase(), v.trim().to_owned()));
    }
    Some(Head {
        method: method.into(),
        path: path.into(),
        heads,
    })
}

async fn put<S: AsyncWrite + Unpin>(s: &mut S, b: &[u8]) -> bool {
    s.write_all(b).await.is_ok()
}

fn reason(status: u16) -> &'static str {
    match status {
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        429 => "Too Many Requests",
        _ => "Error",
    }
}

async fn refuse<S: AsyncWrite + Unpin>(s: &mut S, r: &Refusal) {
    let body = r.body();
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        r.status,
        reason(r.status),
        body.len()
    );
    // The connection closes when it is dropped, after the line's request in flight is given back.
    if put(s, head.as_bytes()).await {
        let _ = put(s, body.as_bytes()).await;
        let _ = s.flush().await;
    }
}

async fn chunk<S: AsyncWrite + Unpin>(s: &mut S, bytes: &[u8]) -> bool {
    for p in bytes.chunks(FRAME) {
        let mut f = format!("{:x}\r\n", p.len()).into_bytes();
        f.extend_from_slice(p);
        f.extend_from_slice(b"\r\n");
        if !put(s, &f).await {
            return false;
        }
    }
    true
}

/// Serves one connection: one request, checked in the contract's order (§2), then relayed.
async fn serve<S: AsyncRead + AsyncWrite + Unpin>(g: Arc<Inner>, mut s: S) {
    // E6: a head that does not come whole, or does not parse, closes the connection with no answer.
    let Some((head, rest)) = timeout(IO, read_head(&mut s)).await.ok().flatten() else {
        return;
    };
    let Some(req) = parse_head(&head) else {
        return;
    };
    let route = format!("{}{ROUTE}", g.path);
    if req.method != "POST"
        || req.path != route
        || req.one("host") != Some(g.addr.as_str())
        || ["origin", "cookie", "upgrade", "expect"]
            .iter()
            .any(|h| req.has(h))
    {
        return refuse(&mut s, &Refusal::new(404, "not_found")).await;
    }
    let token = req
        .one("authorization")
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    if token.is_empty() || !ct_eq(token.as_bytes(), g.token.as_str().as_bytes()) {
        return refuse(&mut s, &Refusal::new(401, "lane_token")).await;
    }
    if g.revoked.load(SeqCst) {
        return refuse(&mut s, &Refusal::new(403, "lane_revoked")).await;
    }
    let current = g.current.clone();
    if !tokio::task::spawn_blocking(move || current())
        .await
        .unwrap_or(false)
    {
        g.revoked.store(true, SeqCst);
        g.end_turn();
        return refuse(&mut s, &Refusal::new(403, "endpoint_changed")).await;
    }
    let Some(_flight) = Flight::take(&g.in_flight) else {
        return refuse(&mut s, &Refusal::new(409, "request_in_flight")).await;
    };
    let turn = g
        .slot
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .filter(|t| !*t.cancel.borrow());
    let Some(turn) = turn else {
        return refuse(&mut s, &Refusal::new(403, "outside_turn")).await;
    };
    let encoded = req
        .one("content-encoding")
        .is_some_and(|e| !e.eq_ignore_ascii_case("identity"))
        || req.all("content-encoding").nth(1).is_some();
    if req.has("transfer-encoding") || encoded {
        return refuse(&mut s, &Refusal::new(415, "encoding_refused")).await;
    }
    let Some(len) = req
        .one("content-length")
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|v| v.parse::<usize>().ok())
    else {
        return refuse(&mut s, &Refusal::field("content-length")).await;
    };
    if len > CODEX_BODY {
        return refuse(&mut s, &Refusal::new(413, "body_too_large")).await;
    }
    // V6: the body is exactly Content-Length; anything after it on the connection is never read.
    let mut body = rest;
    body.truncate(len);
    let have = body.len();
    body.resize(len, 0);
    if timeout(IO, s.read_exact(&mut body[have..]))
        .await
        .ok()
        .and_then(Result::ok)
        .is_none()
    {
        return;
    }
    let up = match admit_body(&body, &g.endpoint.model, &g.salt, &g.line) {
        Ok(up) => up,
        Err(r) => return refuse(&mut s, &r).await,
    };
    // V1, E3: only a body that passed takes a place of the turn; its first one is the turn's own charge.
    if turn
        .left
        .fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1))
        .is_err()
    {
        return refuse(&mut s, &Refusal::new(403, "turn_limit")).await;
    }
    if !turn.first.swap(false, SeqCst) {
        let charge = g.charge.clone();
        let charged = tokio::task::spawn_blocking(move || charge())
            .await
            .is_ok_and(|r| r.is_ok());
        if !charged {
            return refuse(&mut s, &Refusal::new(429, "limit")).await;
        }
    }
    relay(&g, &turn, &mut s, up).await;
}

const SSE_HEAD: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";

fn is_sse(content_type: Option<&str>) -> bool {
    content_type.is_some_and(|ct| {
        ct.split(';')
            .next()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("text/event-stream"))
    })
}

/// Events of one upstream chunk to Codex; `false` when the stream is cut (too large an event, or Codex
/// gone).
async fn pass<S: AsyncWrite + Unpin>(
    g: &Inner,
    turn: &Turn,
    s: &mut S,
    sse: &mut Sse,
    bytes: &[u8],
) -> bool {
    let Ok(events) = sse.feed(bytes) else {
        let _ = chunk(s, &cut_event()).await;
        return false;
    };
    for ev in events {
        let out = pass_event(&ev, &mut |m: &str| g.ran(turn.mark, m));
        if !chunk(s, &out).await {
            return false;
        }
    }
    true
}

/// The request upstream with the gateway's own headers, and its stream back to Codex, event by event. A
/// failure of the provider is `upstream_rejected`, never its words.
async fn relay<S: AsyncWrite + Unpin>(g: &Inner, turn: &Turn, s: &mut S, body: Vec<u8>) {
    let mut cancel = turn.cancel.subscribe();
    let opened = tokio::select! {
        x = open(&g.upstream, &g.endpoint, body) => x,
        _ = fired(&mut cancel) => return,
    };
    let mut up = match opened {
        Ok(up) => up,
        Err(status) => return refuse(s, &Refusal::rejected(status)).await,
    };
    if !put(s, SSE_HEAD).await {
        return;
    }
    let mut sse = Sse::default();
    let mut meter = super::super::tokens::Meter::new(g.spent.get().map(|p| p.as_path()));
    loop {
        let next = tokio::select! {
            n = up.next() => n,
            _ = fired(&mut cancel) => return,
        };
        match next {
            Ok(Some(bytes)) => {
                meter.push(&bytes);
                if !pass(g, turn, s, &mut sse, &bytes).await {
                    return;
                }
            }
            Ok(None) => break,
            // Cut short upstream: no final chunk, so Codex sees the error.
            Err(()) => return,
        }
    }
    if put(s, b"0\r\n\r\n").await {
        let _ = s.flush().await;
    }
}

/// An upstream answer that is a stream of events, read chunk by chunk.
enum Stream {
    Http(reqwest::Response),
    #[cfg(test)]
    Mock(tokio::sync::mpsc::Receiver<Vec<u8>>),
}

impl Stream {
    /// The next chunk; `Ok(None)` at its end, `Err` when it was cut short.
    async fn next(&mut self) -> Result<Option<Vec<u8>>, ()> {
        match self {
            Self::Http(res) => res
                .chunk()
                .await
                .map(|c| c.map(|b| b.to_vec()))
                .map_err(|_| ()),
            #[cfg(test)]
            Self::Mock(rx) => Ok(rx.recv().await),
        }
    }
}

/// One request to `<base>/responses` with the gateway's own headers. `Err` with the provider's status when
/// it refused or did not answer with events, `Err(None)` when it did not answer at all.
async fn open(
    upstream: &Upstream,
    endpoint: &Endpoint,
    body: Vec<u8>,
) -> Result<Stream, Option<u16>> {
    let url = format!("{}/responses", endpoint.base_url.trim_end_matches('/'));
    let headers = upstream_headers(endpoint.key.as_str());
    match upstream {
        Upstream::Http(client) => {
            let mut req = client.post(url).body(body);
            for (k, v) in &headers {
                req = req.header(k.as_str(), v.as_str());
            }
            let res = req.send().await.map_err(|_| None)?;
            let status = res.status().as_u16();
            let events = is_sse(
                res.headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok()),
            );
            if res.status().is_success() && events {
                Ok(Stream::Http(res))
            } else {
                Err(Some(status))
            }
        }
        #[cfg(test)]
        Upstream::Mock(handler) => {
            let res = handler(MockReq { url, headers, body }).await.ok_or(None)?;
            if (200..300).contains(&res.status) && is_sse(Some(res.content_type.as_str())) {
                Ok(Stream::Mock(res.chunks))
            } else {
                Err(Some(res.status))
            }
        }
    }
}

/// `YYYY-MM-DD`, a month 01–12 and a day 01–31.
fn dated(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !digits(0..4)
        || !digits(5..7)
        || !digits(8..10)
    {
        return false;
    }
    let (month, day) = (&s[5..7], &s[8..10]);
    ("01"..="12").contains(&month) && ("01"..="31").contains(&day)
}

/// The captain's rule of `test` for `codex_api`: the provider's model is the profile's, or its dated
/// snapshot `<model>-YYYY-MM-DD`, with the name exact up to the date. Prefixes, case and other suffixes are
/// not a match.
pub(in super::super) fn model_matches(profile: &str, actual: &str) -> bool {
    !profile.is_empty()
        && (actual == profile
            || actual
                .strip_prefix(profile)
                .and_then(|rest| rest.strip_prefix('-'))
                .is_some_and(dated))
}

/// The provider's name as the owner is shown it: up to 64 of `[A-Za-z0-9._:-]`, else `unrecognized`.
pub(in super::super) fn shown_model(actual: &str) -> String {
    let plain = !actual.is_empty()
        && actual.len() <= 64
        && actual
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'));
    if plain {
        actual.to_owned()
    } else {
        "unrecognized".to_owned()
    }
}

/// How long a connection check waits for the whole answer, here and in `opencode::probe`: a large local model is
/// first read into memory, which takes minutes. An address nobody answers fails at the connect timeout.
pub(super) const PROBE_TIME: Duration = Duration::from_secs(300);

/// Why the owner's `test` did not confirm the profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in super::super) enum Probe {
    /// The provider named another model (`actual`), or none (`None`): 409 `model_mismatch`.
    Mismatch {
        expected: String,
        actual: Option<String>,
    },
    /// The provider refused the probe or did not answer it: 400 `upstream_rejected`, none of its words.
    Rejected,
}

impl Probe {
    pub(in super::super) fn status(&self) -> u16 {
        match self {
            Self::Mismatch { .. } => 409,
            Self::Rejected => 400,
        }
    }

    /// The answer to the owner: the owner's words and the code, with the names shown as plain names.
    pub(in super::super) fn body(&self) -> Value {
        match self {
            Self::Mismatch { expected, actual } => {
                let expected = shown_model(expected);
                let actual = actual.as_deref().map(shown_model);
                let error = match &actual {
                    Some(a) => format!(
                        "Поставщик ответил моделью «{a}», а в профиле «{expected}». Подключение не подтверждено"
                    ),
                    None => "Поставщик не назвал модель — подключение не подтверждено".to_owned(),
                };
                json!({"error": error, "code": "model_mismatch", "expected": expected, "actual": actual})
            }
            Self::Rejected => json!({
                "error": "Поставщик отклонил запрос — подключение не подтверждено",
                "code": "upstream_rejected",
            }),
        }
    }
}

/// The owner's `test` of a `codex_api` profile, and only on the owner's action: one request with the
/// gateway's own headers. The model of its `response.completed` confirms the profile when it matches
/// ([`model_matches`]); the actual name is what is kept, and the profile is not changed. Charging, sealing
/// and the consent are the caller's, and none of them happen on `Err`.
pub(in super::super) async fn probe(
    upstream: &Upstream,
    endpoint: &Endpoint,
) -> Result<String, Probe> {
    let body = json!({
        "model": endpoint.model,
        "input": [{"type": "message", "role": "user", "content": [{"type": "input_text", "text": "Reply with OK."}]}],
        "store": false,
        "stream": true,
    });
    let run = async {
        let mut up = open(upstream, endpoint, body.to_string().into_bytes())
            .await
            .map_err(|_| Probe::Rejected)?;
        let (mut sse, mut model) = (Sse::default(), None);
        while let Some(bytes) = up.next().await.map_err(|()| Probe::Rejected)? {
            for ev in sse.feed(&bytes).map_err(|()| Probe::Rejected)? {
                pass_event(&ev, &mut |m: &str| model = Some(m.to_owned()));
            }
        }
        Ok::<_, Probe>(model)
    };
    let model = timeout(PROBE_TIME, run)
        .await
        .map_err(|_| Probe::Rejected)??;
    match model.filter(|m| !m.is_empty()) {
        Some(m) if model_matches(&endpoint.model, &m) => Ok(m),
        actual => Err(Probe::Mismatch {
            expected: endpoint.model.clone(),
            actual,
        }),
    }
}

#[cfg(test)]
#[path = "../../tests/runtime/responses_tests.rs"]
mod tests;
