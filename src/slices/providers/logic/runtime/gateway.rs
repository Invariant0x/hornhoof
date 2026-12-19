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
const REJECTED: &str = r#"{"error":{"message":"The provider rejected the request."}}"#;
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
    used: AtomicBool,
    status: AtomicU16,
    schema: Option<Arc<Value>>,
}

struct Inner {
    upstream: Upstream,
    model: Endpoint,
    addr: String,
    path: String,
    token: Secret,
    slot: Mutex<Option<Arc<Turn>>>,
}

pub(super) struct Gateway {
    inner: Arc<Inner>,
    down: watch::Sender<bool>,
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
            slot: Mutex::new(None),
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
        let turn = Turn {
            cancel,
            used: AtomicBool::new(false),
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
        self.end();
        self.down.send_replace(true);
    }

    pub(super) fn token(&self) -> &str {
        self.inner.token.as_str()
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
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

fn sanitize_content_type(raw: Option<&str>) -> &str {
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
    if !ct_eq(token.as_bytes(), g.token.as_str().as_bytes()) {
        return reply(&mut s, 403, "").await;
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
    let Some(turn) = turn.filter(|t| !*t.cancel.borrow() && !t.used.swap(true, SeqCst)) else {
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
            turn.status
                .store(sent.as_ref().map_or(502, |x| x.status().as_u16()), SeqCst);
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
            loop {
                let next = tokio::select! {
                    n = up.chunk() => n,
                    _ = fired(&mut cancel) => return,
                };
                match next {
                    Ok(Some(bytes)) => {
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
            let auth_header = if g.model.key.is_empty() {
                None
            } else if g.model.protocol == Protocol::Anthropic
                && g.model.base_url != super::endpoint::GLM_BASE
            {
                Some(("x-api-key".into(), g.model.key.as_str().to_string()))
            } else {
                Some((
                    "authorization".into(),
                    format!("Bearer {}", g.model.key.as_str()),
                ))
            };
            let fut = handler(MockReq {
                url,
                auth_header,
                body,
            });
            let sent = tokio::select! {
                res = fut => res,
                _ = fired(&mut cancel) => return,
            };
            turn.status
                .store(sent.as_ref().map_or(502, |x| x.status), SeqCst);
            let Some(up) = sent.filter(|x| (200..300).contains(&x.status)) else {
                return reply(&mut s, 400, REJECTED).await;
            };
            let ct = sanitize_content_type(Some(&up.content_type)).to_string();
            if !write_chunked_head(&mut s, up.status, &ct).await {
                return;
            }
            for chunk in up.chunks {
                if *cancel.borrow() || !write_chunks(&mut s, &chunk).await {
                    return;
                }
            }
            let _ = put(&mut s, b"0\r\n\r\n").await;
            let _ = s.shutdown().await;
        }
    }
}
