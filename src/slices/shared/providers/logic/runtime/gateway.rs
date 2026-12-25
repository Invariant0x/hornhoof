//! Localhost gateway between OpenCode and the real provider. The upstream key
//! never leaves this module: the child only sees a per-session token. HTTP/1.1
//! is parsed by hand (Content-Length only, Connection: close) so the stream
//! needs no extra features. SSE is relayed chunk by chunk in bounded frames.
use super::endpoint::{Endpoint, Protocol, bounded_fields, completion_path, headers};
use super::filters::{BODY, FRAME, Secret, ct_eq, wipe};
use app_core::pause;
use rand_core::{OsRng, RngCore};
use reqwest::{Client, RequestBuilder};
use serde_json::{Map, Value, json};
use std::{
    io,
    net::{IpAddr, Ipv4Addr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering::SeqCst},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
    time::timeout,
};

#[cfg(test)]
use std::{future::Future, pin::Pin};

const HEAD_MAX: usize = 16 << 10;
const IO: Duration = Duration::from_secs(20);
pub(super) const REJECTED: &str = r#"{"error":{"message":"The provider rejected the request."}}"#;
const STRUCTURED_TEMPERATURE: f64 = 0.1;

#[cfg(test)]
pub(in super::super) struct MockReq {
    pub(in super::super) url: String,
    pub(in super::super) auth_header: Option<(String, String)>,
    pub(in super::super) body: Vec<u8>,
}

#[cfg(test)]
pub(in super::super) struct MockRes {
    pub(in super::super) status: u16,
    pub(in super::super) content_type: String,
    pub(in super::super) chunks: Vec<Vec<u8>>,
}

#[cfg(test)]
pub(in super::super) type MockHandler =
    Arc<dyn Fn(MockReq) -> Pin<Box<dyn Future<Output = Option<MockRes>> + Send>> + Send + Sync>;

#[derive(Clone)]
pub(super) enum Upstream {
    Http(Client),
    #[cfg(test)]
    Mock(MockHandler),
}

impl From<Client> for Upstream {
    fn from(client: Client) -> Self {
        Self::Http(client)
    }
}

/// Model description handed to OpenCode: `url` is the gateway base url, `key` is the session token.
#[derive(Clone)]
pub(super) struct ClientModel {
    pub(super) id: String,
    pub(super) protocol: Protocol,
    pub(super) url: String,
    pub(super) key: String,
    pub(super) agent: String,
    pub(super) limits: Limits,
}

/// What a model takes and answers, in tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) struct Limits {
    pub(in super::super) context: u64,
    pub(in super::super) output: u64,
}

/// Generous, for a model whose list says nothing.
impl Default for Limits {
    fn default() -> Self {
        Self {
            context: 200_000,
            output: 32_000,
        }
    }
}

/// The JSON a provider answers about itself with; `Null` when it does not.
async fn asked(e: &Endpoint, request: RequestBuilder) -> Value {
    let answer = async {
        let reply = headers(e, request).send().await.ok()?;
        let body = reply.error_for_status().ok()?.bytes().await.ok()?;
        serde_json::from_slice(&body).ok()
    };
    let answer = timeout(Duration::from_secs(5), answer).await;
    answer.ok().flatten().unwrap_or_default()
}

/// The context in Ollama's `/api/show`: `model_info` names it `<arch>.context_length`.
pub(super) fn shown_context(shown: &Value) -> Option<u64> {
    shown["model_info"]
        .as_object()?
        .iter()
        .find(|(name, _)| name.ends_with(".context_length"))?
        .1
        .as_u64()
        .filter(|n| *n > 0)
}

/// The window our name for an Ollama model is given, unless the model itself takes less.
const WINDOW: u64 = 32_768;
/// What Ollama runs a model in when nobody set a window, on a computer without a large graphics card.
const OLLAMA_WINDOW: u64 = 4096;

/// Ollama's own API stands beside the compatible one, without `/v1`.
fn beside(e: &Endpoint, path: &str) -> String {
    let root = e.base_url.strip_suffix("/v1").unwrap_or(&e.base_url);
    format!("{root}/api/{path}")
}

/// `/api/show` of the endpoint's model.
async fn shown(client: &Client, e: &Endpoint) -> Value {
    let show = client
        .post(beside(e, "show"))
        .body(json!({"model": e.called()}).to_string());
    asked(e, show).await
}

/// The window Ollama runs the model in now; `None` while it is not loaded.
pub(super) async fn loaded(client: &Client, e: &Endpoint) -> Option<u64> {
    let running = asked(e, client.get(beside(e, "ps"))).await;
    let latest = format!("{}:latest", e.called());
    running["models"]
        .as_array()?
        .iter()
        .find(|m| m["name"] == e.called() || m["name"] == latest.as_str())?["context_length"]
        .as_u64()
}

/// The window the model's own parameters set, as `/api/show` lists them.
fn set_window(shown: &Value) -> Option<u64> {
    shown["parameters"]
        .as_str()?
        .lines()
        .find_map(|line| line.strip_prefix("num_ctx")?.trim().parse().ok())
}

/// Ollama cuts the start of a prompt longer than its window without a word, and the window is small unless the
/// model says otherwise. So the chosen model gets a second name of ours for the same files, with a real window,
/// and Ollama is called by it. The name is one for all who connect the model and stays: it is only a manifest.
/// A window as large that the person set on the model is left as it is. `true`: an Ollama that would not make
/// the name.
pub(super) async fn widen(client: &Client, e: &mut Endpoint) -> bool {
    let shown = shown(client, e).await;
    let Some(most) = shown_context(&shown) else {
        return false;
    };
    let window = WINDOW.min(most);
    if set_window(&shown).is_some_and(|set| set >= window) {
        return false;
    }
    let tagged = e.model.rsplit('/').next().is_some_and(|m| m.contains(':'));
    let name = format!("{}{}hornhoof", e.model, if tagged { "-" } else { ":" });
    let body = json!({"model": name, "from": e.model, "stream": false,
        "parameters": {"num_ctx": window}});
    let create = client.post(beside(e, "create")).body(body.to_string());
    if asked(e, create).await["status"] != "success" {
        return true;
    }
    e.served = name;
    false
}

/// The sizes of `model` in a provider's list of models, under the names OpenRouter, Anthropic, vLLM,
/// LM Studio and llama.cpp give them.
pub(super) fn limits_of(list: &Value, model: &str) -> Limits {
    let entry = list["data"]
        .as_array()
        .and_then(|all| all.iter().find(|m| m["id"] == model));
    let first = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| entry?.pointer(n)?.as_u64().filter(|n| *n > 0))
    };
    let guess = Limits::default();
    let context = first(&[
        "/context_length",
        "/max_model_len",
        "/max_context_length",
        "/max_input_tokens",
        "/meta/n_ctx_train",
    ])
    .unwrap_or(guess.context);
    let output = first(&[
        "/top_provider/max_completion_tokens",
        "/max_completion_tokens",
        "/max_tokens",
    ])
    .unwrap_or(guess.output.min(context / 4));
    Limits { context, output }
}

/// Counts one request against the profile's limit; `Err`: the limit is reached.
pub(in super::super) type Charge = Arc<dyn Fn() -> Result<(), ()> + Send + Sync>;

pub(in super::super) fn charge_of(profile: &str) -> Charge {
    let profile = profile.to_owned();
    Arc::new(move || super::super::profiles::charge(&profile).map_err(|_| ()))
}

/// Every request that goes to the provider counts, in both gateways: a turn's first one is the turn's own
/// charge, taken before it began; each further one, a client's retry included, is charged here.
pub(super) async fn within_limit(charge: &Charge, first: &AtomicBool) -> bool {
    if first.swap(false, SeqCst) {
        return true;
    }
    let charge = charge.clone();
    tokio::task::spawn_blocking(move || charge())
        .await
        .is_ok_and(|r| r.is_ok())
}

/// What the client and the person read when the limit stops a turn.
pub(super) const LIMIT_WORDS: &str = "The profile's weekly request limit is used up";

struct Turn {
    first: AtomicBool,
    cancel: watch::Receiver<bool>,
    status: AtomicU16,
    asked: AtomicU32,
    schema: Option<Arc<Value>>,
    /// The signal's sender of a turn nobody here began ([`Turn::typed`]).
    _own: Option<watch::Sender<bool>>,
}

struct Inner {
    upstream: Upstream,
    model: Endpoint,
    addr: String,
    path: String,
    token: Secret,
    /// F07/F66 O5: set by `stop` (and on drop): its token is refused from then on, whatever still reaches it.
    revoked: AtomicBool,
    /// F65 G1: a lane's gateway asks on every request whether its endpoint is still the one it started over;
    /// not (or not known): revoked.
    current: Option<Current>,
    slot: Mutex<Option<Arc<Turn>>>,
    /// The profile folder the tokens of its answers are counted to.
    spent: std::sync::OnceLock<std::path::PathBuf>,
    charge: std::sync::OnceLock<Charge>,
}

impl Turn {
    /// What a person types in the terminal goes out with no turn of ours begun: every request of it is charged.
    fn typed() -> Self {
        let (own, cancel) = watch::channel(false);
        Self {
            first: AtomicBool::new(false),
            cancel,
            status: AtomicU16::new(0),
            asked: AtomicU32::new(0),
            schema: None,
            _own: Some(own),
        }
    }

    /// An upstream status of the turn: a failure stays; a success follows a success.
    fn record(&self, status: u16) {
        let _ = self.status.fetch_update(SeqCst, SeqCst, |old| {
            (old == 0 || (200..300).contains(&old)).then_some(status)
        });
    }
}

pub(super) struct Gateway {
    inner: Arc<Inner>,
    down: watch::Sender<bool>,
}

/// F65 G1: whether a lane gateway's endpoint is still the one it started over (read anew; blocking).
pub(super) type Current = Arc<dyn Fn() -> bool + Send + Sync>;

/// F65 G1: revokes a gateway without holding it (the runtime's `forget_agent*`).
#[derive(Clone)]
pub(super) struct Revoke(std::sync::Weak<Inner>);

impl Revoke {
    pub(super) fn revoke(&self) {
        if let Some(inner) = self.0.upgrade() {
            inner.revoked.store(true, SeqCst);
        }
    }

    /// The gateway is gone.
    pub(super) fn gone(&self) -> bool {
        self.0.strong_count() == 0
    }
}

struct Req {
    method: String,
    path: String,
    heads: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Gateway {
    pub(super) async fn start(
        upstream: impl Into<Upstream>,
        e: Endpoint,
        id: &str,
    ) -> io::Result<Self> {
        Self::start_checked(upstream, e, id, None).await
    }

    /// Like [`Gateway::start`]; with `current`, every request first asks it (F65 G1).
    pub(super) async fn start_checked(
        upstream: impl Into<Upstream>,
        e: Endpoint,
        id: &str,
        current: Option<Current>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?.to_string();
        let mut raw = [0u8; 32];
        OsRng.fill_bytes(&mut raw);
        let token = Secret::new(format!(
            "hh-{}",
            raw.iter().map(|b| format!("{b:02x}")).collect::<String>()
        ));
        wipe(&mut raw);
        let inner = Arc::new(Inner {
            upstream: upstream.into(),
            model: e,
            addr,
            path: format!("/internal/model/{id}"),
            token,
            revoked: AtomicBool::new(false),
            current,
            slot: Mutex::new(None),
            spent: Default::default(),
            charge: Default::default(),
        });
        let (down, rx) = watch::channel(false);
        let shared = inner.clone();
        tokio::spawn(async move {
            let mut stop = rx.clone();
            loop {
                tokio::select! {
                    _ = fired(&mut stop) => return,
                    accepted = listener.accept() => match accepted {
                        Ok((s, _)) => {
                            let (g, mut r) = (shared.clone(), rx.clone());
                            tokio::spawn(async move {
                                tokio::select! { _ = serve(g, s) => {}, _ = fired(&mut r) => {} }
                            });
                        }
                        Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                    },
                }
            }
        });
        Ok(Self { inner, down })
    }

    /// Its answers' tokens go to the profile folder `home`, its requests to `charge`.
    pub(super) fn count_for(&self, home: &std::path::Path, charge: Charge) {
        let _ = self.inner.spent.set(home.to_owned());
        let _ = self.inner.charge.set(charge);
    }

    pub(super) fn model_for(&self, agent: &str) -> ClientModel {
        let m = &self.inner.model;
        let mut url = format!("http://{}{}", self.inner.addr, self.inner.path);
        if m.protocol == Protocol::Anthropic {
            url.push_str("/v1");
        }
        ClientModel {
            id: m.model.clone(),
            protocol: m.protocol,
            url,
            key: self.inner.token.as_str().to_string(),
            agent: agent.to_string(),
            limits: Limits::default(),
        }
    }

    /// The model's sizes, asked of the provider's own list.
    pub(super) async fn limits(&self) -> Limits {
        let m = &self.inner.model;
        let path = match m.protocol {
            Protocol::Anthropic => "v1/models?limit=1000",
            Protocol::OpenAi => "models",
        };
        match &self.inner.upstream {
            Upstream::Http(client) => {
                let get = client.get(format!("{}/{path}", m.base_url));
                let listed = limits_of(&asked(m, get).await, &m.model);
                if listed != Limits::default() {
                    return listed;
                }
                // Ollama's list tells no sizes, and it silently cuts the start of a longer prompt.
                let shown = shown(client, m).await;
                let Some(most) = shown_context(&shown) else {
                    return listed;
                };
                // Not the model's own maximum, but the window Ollama runs it in.
                let window = match set_window(&shown) {
                    Some(window) => window,
                    None => loaded(client, m).await.unwrap_or(OLLAMA_WINDOW),
                };
                let entry = json!({"id": m.model, "context_length": window.min(most)});
                limits_of(&json!({"data": [entry]}), &m.model)
            }
            #[cfg(test)]
            Upstream::Mock(_) => Limits::default(),
        }
    }

    /// Opens the turn of a letter: its requests are admitted until [`Gateway::end`]; cancel (or a dropped sender)
    /// aborts them. The turn's status is the first failure, else the last success.
    pub(super) fn begin(&self, cancel: watch::Receiver<bool>, schema: Option<Arc<Value>>) {
        let turn = Turn {
            first: AtomicBool::new(true),
            cancel,
            status: AtomicU16::new(0),
            asked: AtomicU32::new(0),
            schema,
            _own: None,
        };
        *self.inner.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(turn));
    }

    /// Closes the admission and returns the upstream status (0 if nothing was sent).
    pub(super) fn end(&self) -> u16 {
        self.inner
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .map_or(0, |t| t.status.load(SeqCst))
    }

    /// The requests the turn has had so far, and whether one is still being answered (`serve` holds the turn
    /// while it does).
    pub(super) fn requests(&self) -> (u32, bool) {
        self.inner
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map_or((0, false), |t| {
                (t.asked.load(SeqCst), Arc::strong_count(t) > 1)
            })
    }

    pub(super) fn stop(&self) {
        self.inner.revoked.store(true, SeqCst);
        self.end();
        self.down.send_replace(true);
    }

    pub(super) fn token(&self) -> &str {
        self.inner.token.as_str()
    }

    pub(super) fn revoker(&self) -> Revoke {
        Revoke(Arc::downgrade(&self.inner))
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.inner.revoked.store(true, SeqCst);
        self.down.send_replace(true);
    }
}

/// Resolves when the flag is set or its sender is gone.
async fn fired(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() || rx.changed().await.is_err() {
            return;
        }
    }
}

async fn put(s: &mut TcpStream, b: &[u8]) -> bool {
    matches!(timeout(IO, s.write_all(b)).await, Ok(Ok(())))
}

async fn reply(s: &mut TcpStream, code: u16, body: &str) {
    let m = format!(
        "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = put(s, m.as_bytes()).await;
    let _ = s.shutdown().await;
}

fn single_header<'a>(r: &'a Req, name: &str) -> Option<&'a str> {
    let mut it = r
        .heads
        .iter()
        .filter(|(k, _)| k == name)
        .map(|(_, v)| v.as_str());
    let first = it.next()?;
    it.next().is_none().then_some(first)
}

fn has_header(r: &Req, name: &str) -> bool {
    r.heads.iter().any(|(k, _)| k == name)
}

pub(super) fn sanitize_content_type(raw: Option<&str>) -> &str {
    raw.filter(|ct| !ct.is_empty() && ct.len() <= 256 && !ct.bytes().any(|b| b < 0x20 || b == 0x7f))
        .unwrap_or("application/json")
}

async fn read_req(s: &mut TcpStream) -> Option<Req> {
    let (mut buf, mut tmp) = (Vec::new(), [0u8; 4096]);
    let end = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        if buf.len() > HEAD_MAX {
            return None;
        }
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    if end > HEAD_MAX {
        return None;
    }
    let mut lines = std::str::from_utf8(&buf[..end]).ok()?.split("\r\n");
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
        heads.push((k.to_ascii_lowercase(), v.trim().to_string()));
    }
    if heads
        .iter()
        .any(|(k, _)| k == "transfer-encoding" || k == "expect")
    {
        return None;
    }
    let mut cl = heads.iter().filter(|(k, _)| k == "content-length");
    let len = match (cl.next(), cl.next()) {
        (None, _) => 0,
        (Some((_, v)), None) => v.parse::<usize>().ok()?,
        _ => return None,
    };
    if len > BODY {
        return None;
    }
    let mut body = buf[end + 4..].to_vec();
    if body.len() > len {
        return None;
    }
    let at = body.len();
    body.resize(len, 0);
    s.read_exact(&mut body[at..]).await.ok()?;
    Some(Req {
        method: method.into(),
        path: path.into(),
        heads,
        body,
    })
}

async fn write_chunked_head(s: &mut TcpStream, status: u16, ct: &str) -> bool {
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: {ct}\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
    );
    put(s, head.as_bytes()).await
}

async fn write_chunks(s: &mut TcpStream, bytes: &[u8]) -> bool {
    for p in bytes.chunks(FRAME.max(1)) {
        let mut f = format!("{:x}\r\n", p.len()).into_bytes();
        f.extend_from_slice(p);
        f.extend_from_slice(b"\r\n");
        if !put(s, &f).await {
            return false;
        }
    }
    true
}

fn structured_body(mut fields: Map<String, Value>, schema: &Value) -> Option<Vec<u8>> {
    fields.insert("temperature".into(), json!(STRUCTURED_TEMPERATURE));
    fields.insert(
        "response_format".into(),
        json!({
            "type": "json_schema",
            "json_schema": {
                "name": "result",
                "strict": true,
                "schema": schema,
            }
        }),
    );
    let out = serde_json::to_vec(&fields).ok()?;
    (out.len() <= BODY).then_some(out)
}

/// What a mock upstream is shown of the key: the header [`headers`] would put it in.
#[cfg(test)]
pub(super) fn mock_auth(e: &Endpoint) -> Option<(String, String)> {
    if e.key.is_empty() {
        None
    } else if e.protocol == Protocol::Anthropic && e.base_url != super::endpoint::GLM_BASE {
        Some(("x-api-key".into(), e.key.as_str().to_string()))
    } else {
        Some(("authorization".into(), format!("Bearer {}", e.key.as_str())))
    }
}

async fn serve(g: Arc<Inner>, mut s: TcpStream) {
    let _ = s.set_nodelay(true);
    if !s
        .peer_addr()
        .is_ok_and(|p| p.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST))
    {
        return reply(&mut s, 404, "").await;
    }
    let Some(r) = timeout(IO, read_req(&mut s)).await.ok().flatten() else {
        return reply(&mut s, 400, "").await;
    };
    let want = format!("{}/{}", g.path, completion_path(g.model.protocol));
    if r.method != "POST"
        || r.path != want
        || single_header(&r, "host") != Some(g.addr.as_str())
        || has_header(&r, "origin")
        || has_header(&r, "cookie")
    {
        return reply(&mut s, 404, "").await;
    }
    let token = single_header(&r, "authorization")
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|v| !v.is_empty())
        .or_else(|| single_header(&r, "x-api-key"))
        .unwrap_or("");
    if g.revoked.load(SeqCst) || !ct_eq(token.as_bytes(), g.token.as_str().as_bytes()) {
        return reply(&mut s, 403, "").await;
    }
    // F65 G1: the endpoint read anew; another revision or model, none, or unreadable: revoked for good.
    if let Some(current) = g.current.clone() {
        let same = tokio::task::spawn_blocking(move || current())
            .await
            .unwrap_or(false);
        if !same {
            g.revoked.store(true, SeqCst);
            return reply(&mut s, 403, "").await;
        }
    }
    let Some(mut fields) = bounded_fields(&r.body) else {
        return reply(&mut s, 400, "").await;
    };
    let model_ok = fields.get("model").and_then(|m| m.as_str()) == Some(g.model.model.as_str())
        && !fields
            .keys()
            .any(|k| k != "model" && k.eq_ignore_ascii_case("model"));
    if !model_ok {
        return reply(&mut s, 400, "").await;
    }
    let turn = {
        let mut slot = g.slot.lock().unwrap_or_else(|e| e.into_inner());
        let turn = slot.get_or_insert_with(|| Arc::new(Turn::typed()));
        turn.asked.fetch_add(1, SeqCst);
        turn.clone()
    };
    // In a pause nothing goes, whoever asks.
    let Some(turn) = Some(turn).filter(|t| !pause::is_paused() && !*t.cancel.borrow()) else {
        return reply(&mut s, 403, "").await;
    };
    // The one place the person's model becomes the name the provider is called by.
    let renamed = !g.model.served.is_empty();
    if renamed {
        fields.insert("model".into(), Value::String(g.model.served.clone()));
    }
    let body = match (&turn.schema, g.model.protocol) {
        (Some(schema), Protocol::OpenAi) => {
            let Some(rewritten) = structured_body(fields, schema) else {
                return reply(&mut s, 400, "").await;
            };
            rewritten
        }
        _ if renamed => Value::Object(fields).to_string().into_bytes(),
        _ => r.body,
    };
    if let Some(charge) = g.charge.get()
        && !within_limit(charge, &turn.first).await
    {
        turn.record(429);
        // Not 429: OpenCode would wait and ask again.
        let error = json!({"type": "error", "error": {"type": "insufficient_quota", "message": LIMIT_WORDS}});
        return reply(&mut s, 402, &error.to_string()).await;
    }
    let mut cancel = turn.cancel.clone();
    let url = format!("{}/{}", g.model.base_url, completion_path(g.model.protocol));
    match &g.upstream {
        Upstream::Http(client) => {
            let req = headers(&g.model, client.post(url).body(body));
            let sent = tokio::select! {
                x = req.send() => x.ok(),
                _ = fired(&mut cancel) => return,
            };
            turn.record(sent.as_ref().map_or(502, |x| x.status().as_u16()));
            // Upstream diagnostics may echo credentials or inputs, so they are never forwarded.
            let Some(mut up) = sent.filter(|x| x.status().is_success()) else {
                return reply(&mut s, 400, REJECTED).await;
            };
            let ct = sanitize_content_type(
                up.headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok()),
            )
            .to_string();
            if !write_chunked_head(&mut s, up.status().as_u16(), &ct).await {
                return;
            }
            let mut meter = super::super::tokens::Meter::new(g.spent.get().map(|p| p.as_path()));
            loop {
                let next = tokio::select! {
                    n = up.chunk() => n,
                    _ = fired(&mut cancel) => return,
                };
                match next {
                    Ok(Some(bytes)) => {
                        meter.push(&bytes);
                        if !write_chunks(&mut s, &bytes).await {
                            return;
                        }
                    }
                    Ok(None) => break,
                    // Truncated upstream: close without the final chunk so the client sees an error.
                    Err(_) => return,
                }
            }
            let _ = put(&mut s, b"0\r\n\r\n").await;
            let _ = s.shutdown().await;
        }
        #[cfg(test)]
        Upstream::Mock(handler) => {
            let auth_header = mock_auth(&g.model);
            let fut = handler(MockReq {
                url,
                auth_header,
                body,
            });
            let sent = tokio::select! {
                res = fut => res,
                _ = fired(&mut cancel) => return,
            };
            turn.record(sent.as_ref().map_or(502, |x| x.status));
            let Some(up) = sent.filter(|x| (200..300).contains(&x.status)) else {
                return reply(&mut s, 400, REJECTED).await;
            };
            let ct = sanitize_content_type(Some(&up.content_type)).to_string();
            if !write_chunked_head(&mut s, up.status, &ct).await {
                return;
            }
            let mut meter = super::super::tokens::Meter::new(g.spent.get().map(|p| p.as_path()));
            for chunk in up.chunks {
                meter.push(&chunk);
                if *cancel.borrow() || !write_chunks(&mut s, &chunk).await {
                    return;
                }
            }
            let _ = put(&mut s, b"0\r\n\r\n").await;
            let _ = s.shutdown().await;
        }
    }
}
