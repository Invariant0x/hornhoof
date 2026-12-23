//! Localhost gateway between OpenCode and the real provider. The upstream key
//! never leaves this module: the child only sees a per-session token. HTTP/1.1
//! is parsed by hand (Content-Length only, Connection: close) so the stream
//! needs no extra features. SSE is relayed chunk by chunk in bounded frames.
use super::endpoint::{Endpoint, Protocol, bounded_fields, completion_path, headers};
use super::filters::{BODY, FRAME, Secret, ct_eq, wipe};
use rand_core::{OsRng, RngCore};
use reqwest::Client;
use serde_json::{Map, Value, json};
use std::{
    io,
    net::{IpAddr, Ipv4Addr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU16, Ordering::SeqCst},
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
const STRUCTURED_MAX_TOKENS: u64 = 2048;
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
}

struct Turn {
    cancel: watch::Receiver<bool>,
    /// How many more upstream requests the turn admits.
    left: AtomicU16,
    tool_results: bool,
    status: AtomicU16,
    schema: Option<Arc<Value>>,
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
}

impl Turn {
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

    pub(super) fn count_for(&self, home: &std::path::Path) {
        let _ = self.inner.spent.set(home.to_owned());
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
        }
    }

    /// Opens a one-shot admission for the next upstream request; cancel (or a dropped sender) aborts it.
    pub(super) fn begin(&self, cancel: watch::Receiver<bool>, schema: Option<Arc<Value>>) {
        self.begin_calls(cancel, schema, 1, false);
    }

    /// Like [`Gateway::begin`], for up to `calls` upstream requests of one turn (an OpenCode lane's TUI:
    /// its answer, and the title of a new session's first message). The turn's status is the first
    /// failure, else the last success.
    pub(super) fn begin_calls(
        &self,
        cancel: watch::Receiver<bool>,
        schema: Option<Arc<Value>>,
        calls: u16,
        tool_results: bool,
    ) {
        let turn = Turn {
            cancel,
            left: AtomicU16::new(calls),
            tool_results,
            status: AtomicU16::new(0),
            schema,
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
    let cap = fields
        .remove("max_tokens")
        .and_then(|v| v.as_u64())
        .or_else(|| fields.get("max_completion_tokens").and_then(Value::as_u64))
        .filter(|&n| n > 0)
        .map_or(STRUCTURED_MAX_TOKENS, |n| n.min(STRUCTURED_MAX_TOKENS));
    fields.remove("max_completion_tokens");
    fields.insert("max_tokens".into(), json!(cap));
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

/// A tool result is part of the current OpenCode turn. Ordinary extra requests
/// still consume the existing admission, as do all requests from a native host.
fn tool_result(fields: &Map<String, Value>) -> bool {
    let Some(last) = fields
        .get("messages")
        .and_then(Value::as_array)
        .and_then(|a| a.last())
    else {
        return false;
    };
    last["role"] == "tool"
        || (last["role"] == "user"
            && last["content"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(|part| part["type"] == "tool_result")))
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
    let Some(fields) = bounded_fields(&r.body) else {
        return reply(&mut s, 400, "").await;
    };
    let model_ok = fields.get("model").and_then(|m| m.as_str()) == Some(g.model.model.as_str())
        && !fields
            .keys()
            .any(|k| k != "model" && k.eq_ignore_ascii_case("model"));
    if !model_ok {
        return reply(&mut s, 400, "").await;
    }
    let turn = g.slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Some(turn) = turn.filter(|t| {
        !*t.cancel.borrow()
            && ((t.tool_results && tool_result(&fields))
                || t.left
                    .fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1))
                    .is_ok())
    }) else {
        return reply(&mut s, 403, "").await;
    };
    let body = match (&turn.schema, g.model.protocol) {
        (Some(schema), Protocol::OpenAi) => {
            let Some(rewritten) = structured_body(fields, schema) else {
                return reply(&mut s, 400, "").await;
            };
            rewritten
        }
        _ => r.body,
    };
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
