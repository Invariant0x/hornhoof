//! The Responses gateway of a Codex task line, against agents/codex-responses-contract-v2.md §8 (1–13,
//! 17, 18) and §10 (E1–E7). Only stand-in providers in this process; nothing leaves 127.0.0.1.
use super::super::endpoint::Protocol;
use super::*;
use app_platform::storage::Store;
use std::{path::Path, sync::atomic::AtomicUsize};
use tokio::{io::AsyncWriteExt, net::TcpStream, sync::mpsc};

/// The gateway's refusal codes (READY, «Контракт имён и типов», the v2 additions and `model_mismatch`).
const CODES: [&str; 13] = [
    "lane_token",
    "lane_revoked",
    "endpoint_changed",
    "turn_limit",
    "outside_turn",
    "not_found",
    "field_refused",
    "body_too_large",
    "encoding_refused",
    "limit",
    "request_in_flight",
    "upstream_rejected",
    "model_mismatch",
];
/// Whether `code` is one of the gateway's refusal codes.
fn valid_refusal_code(code: &str) -> bool {
    CODES.contains(&code)
}

const KEY: &str = "sk-test-codex-responses-0123456789";
const MODEL: &str = "gpt-5.5";
const THREAD: &str = "019b4c1e-codex-thread";
const SALT: &[u8] = b"a salt of the tests, thirty-two.";

fn endpoint() -> Endpoint {
    Endpoint {
        model: MODEL.into(),
        protocol: Protocol::OpenAi,
        base_url: "https://api.openai.com/v1".into(),
        key: Secret::new(KEY.into()),
        revision: String::new(),
    }
}

fn line(agent: &str) -> Line {
    Line {
        profile: "codex-api-1".into(),
        agent: agent.into(),
        task: "t1".into(),
    }
}

fn tool(name: &str) -> Value {
    json!({
        "type": "function",
        "name": name,
        "description": "d",
        "strict": false,
        "parameters": {"type": "object", "properties": {}},
    })
}

/// A body as Codex 0.175.0 sends it (the captain's measure: 11 keys).
fn body() -> Value {
    json!({
        "model": MODEL,
        "input": [
            {"type": "message", "role": "developer", "content": [{"type": "input_text", "text": "rules"}]},
            {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "hi"}]},
        ],
        "tools": [tool("request_user_input"), tool("view_image")],
        "tool_choice": "auto",
        "parallel_tool_calls": false,
        "reasoning": {"effort": "medium", "summary": "auto"},
        "store": false,
        "stream": true,
        "include": ["reasoning.encrypted_content"],
        "prompt_cache_key": THREAD,
        "client_metadata": {"x-codex-installation-id": "install-42"},
    })
}

fn event(v: &Value) -> Vec<u8> {
    format!("event: {}\ndata: {v}\n\n", v["type"].as_str().unwrap()).into_bytes()
}

fn completed(model: &str) -> Vec<u8> {
    event(&json!({
        "type": "response.completed",
        "response": {"id": "resp_1", "model": model, "output": []},
    }))
}

fn reply(status: u16, chunks: Vec<Vec<u8>>) -> MockRes {
    let (tx, rx) = mpsc::channel(chunks.len().max(1));
    for c in chunks {
        tx.try_send(c).unwrap();
    }
    MockRes {
        status,
        content_type: "text/event-stream".into(),
        chunks: rx,
    }
}

/// A reply the test keeps open: what it sends through the sender reaches Codex while the turn lasts.
fn held() -> (mpsc::Sender<Vec<u8>>, MockRes) {
    let (tx, rx) = mpsc::channel(8);
    let res = MockRes {
        status: 200,
        content_type: "text/event-stream".into(),
        chunks: rx,
    };
    (tx, res)
}

struct Stage {
    gw: Responses,
    seen: Arc<Mutex<Vec<MockReq>>>,
    replies: Arc<Mutex<VecDeque<MockRes>>>,
    charged: Arc<AtomicUsize>,
    budget: Arc<AtomicUsize>,
    current: Arc<AtomicBool>,
}

impl Stage {
    fn seen(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    fn charged(&self) -> usize {
        self.charged.load(SeqCst)
    }

    /// Waits until a request reached the provider; after 5 s the test fails, it never waits for ever.
    async fn wait_for_request(&self) {
        let reached = timeout(Duration::from_secs(5), async {
            while self.seen() == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        assert!(reached.is_ok(), "no request reached the provider in 5 s");
    }

    fn queue(&self, res: MockRes) {
        self.replies.lock().unwrap().push_back(res);
    }

    fn addr(&self) -> String {
        self.gw.base_url()["http://".len()..]
            .split('/')
            .next()
            .unwrap()
            .to_owned()
    }

    fn route(&self) -> String {
        let base = self.gw.base_url();
        let path = &base["http://".len() + self.addr().len()..];
        format!("{path}/responses")
    }

    fn head(&self, token: &str, len: usize, extra: &str) -> String {
        format!(
            "POST {} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\n{extra}\r\n",
            self.route(),
            self.addr()
        )
    }

    fn request(&self, token: &str, body: &[u8], extra: &str) -> Vec<u8> {
        let mut r = self.head(token, body.len(), extra).into_bytes();
        r.extend_from_slice(body);
        r
    }

    async fn post(&self, body: &Value) -> Answer {
        let bytes = body.to_string().into_bytes();
        let req = self.request(self.gw.token(), &bytes, "");
        ask(&self.addr(), &req).await
    }
}

async fn stage_with(agent: &str, budget: usize) -> Stage {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let replies: Arc<Mutex<VecDeque<MockRes>>> = Arc::new(Mutex::new(VecDeque::new()));
    let (seen_c, replies_c) = (seen.clone(), replies.clone());
    let mock: MockHandler = Arc::new(move |req| {
        seen_c.lock().unwrap().push(req);
        let next = replies_c.lock().unwrap().pop_front();
        Box::pin(async move { Some(next.unwrap_or_else(|| reply(200, vec![completed(MODEL)]))) })
    });
    let charged = Arc::new(AtomicUsize::new(0));
    let budget = Arc::new(AtomicUsize::new(budget));
    let (charged_c, budget_c) = (charged.clone(), budget.clone());
    let charge: Charge = Arc::new(move || {
        budget_c
            .fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1))
            .map_err(|_| ())?;
        charged_c.fetch_add(1, SeqCst);
        Ok(())
    });
    let current = Arc::new(AtomicBool::new(true));
    let current_c = current.clone();
    let gw = Responses::start(
        Upstream::Mock(mock),
        endpoint(),
        line(agent),
        Arc::new(move || current_c.load(SeqCst)),
        charge,
        SALT,
    )
    .await
    .unwrap();
    Stage {
        gw,
        seen,
        replies,
        charged,
        budget,
        current,
    }
}

async fn stage() -> Stage {
    stage_with("mira", 1000).await
}

/// What came back on one connection: the status, the head, the body (de-chunked), and whether the stream
/// ended with its final chunk.
#[derive(Debug)]
struct Answer {
    status: u16,
    head: String,
    body: String,
    finished: bool,
}

impl Answer {
    fn code(&self) -> Option<String> {
        let v: Value = serde_json::from_str(&self.body).ok()?;
        v["error"]["code"].as_str().map(str::to_owned)
    }

    fn field(&self) -> Option<String> {
        let v: Value = serde_json::from_str(&self.body).ok()?;
        v["error"]["field"].as_str().map(str::to_owned)
    }

    fn refused(&self, status: u16, code: &str) {
        assert_eq!(
            (self.status, self.code().as_deref()),
            (status, Some(code)),
            "{self:?}"
        );
    }
}

fn dechunk(mut b: &[u8]) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    loop {
        let Some(p) = b.windows(2).position(|w| w == b"\r\n") else {
            return (out, false);
        };
        let Ok(n) = usize::from_str_radix(std::str::from_utf8(&b[..p]).unwrap_or("x"), 16) else {
            return (out, false);
        };
        if n == 0 {
            return (out, true);
        }
        let start = p + 2;
        if b.len() < start + n + 2 {
            out.extend_from_slice(&b[start.min(b.len())..b.len().min(start + n)]);
            return (out, false);
        }
        out.extend_from_slice(&b[start..start + n]);
        b = &b[start + n + 2..];
    }
}

async fn read_all(s: &mut TcpStream) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match timeout(Duration::from_secs(5), s.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => out.extend_from_slice(&buf[..n]),
            _ => return out,
        }
    }
}

fn answer(raw: &[u8]) -> Answer {
    let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Answer {
            status: 0,
            head: String::from_utf8_lossy(raw).into_owned(),
            body: String::new(),
            finished: false,
        };
    };
    let head = String::from_utf8_lossy(&raw[..p]).into_owned();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let rest = &raw[p + 4..];
    let (body, finished) = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        dechunk(rest)
    } else {
        (rest.to_vec(), true)
    };
    let a = Answer {
        status,
        head,
        body: String::from_utf8_lossy(&body).into_owned(),
        finished,
    };
    if let Some(code) = a.code() {
        assert!(valid_refusal_code(&code), "{code} is not a gateway code");
    }
    a
}

async fn ask(addr: &str, req: &[u8]) -> Answer {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(req).await.unwrap();
    answer(&read_all(&mut s).await)
}

fn upstream_body(st: &Stage, i: usize) -> Value {
    serde_json::from_slice(&st.seen.lock().unwrap()[i].body).unwrap()
}

/// §8.1, E3: a turn admits 8 requests, the first on the turn's own charge and every other charged; the
/// ninth is `turn_limit` and reaches no provider. A new turn has 8 again. A turn of refused bodies only is
/// charged for nothing beyond itself.
#[tokio::test]
async fn a_turn_takes_eight_requests_and_charges_all_but_its_first() {
    let st = stage().await;
    st.gw.begin_turn();
    for i in 0..RESPONSES_PER_TURN {
        let a = st.post(&body()).await;
        assert_eq!(a.status, 200, "request {i}: {a:?}");
        assert!(a.finished);
    }
    st.post(&body()).await.refused(403, "turn_limit");
    assert_eq!((st.seen(), st.charged()), (8, 7));

    st.gw.begin_turn();
    for _ in 0..RESPONSES_PER_TURN {
        assert_eq!(st.post(&body()).await.status, 200);
    }
    assert_eq!((st.seen(), st.charged()), (16, 14));

    st.gw.begin_turn();
    let mut bad = body();
    bad["store"] = json!(true);
    for _ in 0..3 {
        st.post(&bad).await.refused(400, "field_refused");
    }
    assert_eq!((st.seen(), st.charged()), (16, 14));
    assert_eq!(st.post(&body()).await.status, 200);
    assert_eq!(
        st.charged(),
        14,
        "the first accepted request is the turn's own"
    );
}

/// §8.2, B1, E2, E5: every key and kind outside the measured shape is `field_refused` with where it is;
/// the provider sees none of them.
#[tokio::test]
async fn a_body_outside_the_measured_shape_is_refused_with_its_field() {
    let st = stage().await;
    st.gw.begin_turn();
    let text = |t: &str| json!({"type": t, "text": "x"});
    let with_part =
        |role: &str, p: Value| json!([{"type": "message", "role": role, "content": [p]}]);
    type Change = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, Change)> = vec![
        (
            "metadata",
            Box::new(|b: &mut Value| b["metadata"] = json!({})),
        ),
        (
            "previous_response_id",
            Box::new(|b: &mut Value| b["previous_response_id"] = json!("r")),
        ),
        (
            "conversation",
            Box::new(|b: &mut Value| b["conversation"] = json!("c")),
        ),
        ("store", Box::new(|b: &mut Value| b["store"] = json!(true))),
        (
            "stream",
            Box::new(|b: &mut Value| b["stream"] = json!(false)),
        ),
        (
            "include",
            Box::new(|b: &mut Value| b["include"] = json!(["file_search_call.results"])),
        ),
        (
            "include",
            Box::new(|b: &mut Value| {
                b.as_object_mut().unwrap().remove("include");
            }),
        ),
        (
            "model",
            Box::new(|b: &mut Value| b["model"] = json!("gpt-5.5-pro")),
        ),
        (
            "tool_choice",
            Box::new(|b: &mut Value| b["tool_choice"] = json!("required")),
        ),
        (
            "reasoning.extra",
            Box::new(|b: &mut Value| b["reasoning"]["extra"] = json!(1)),
        ),
        (
            "reasoning.effort",
            Box::new(|b: &mut Value| b["reasoning"]["effort"] = json!("max")),
        ),
        (
            "tools[2].name",
            Box::new(|b: &mut Value| b["tools"].as_array_mut().unwrap().push(tool("shell"))),
        ),
        (
            "tools[0].type",
            Box::new(|b: &mut Value| b["tools"][0]["type"] = json!("web_search")),
        ),
        (
            "tools[1].namespace",
            Box::new(|b: &mut Value| b["tools"][1]["namespace"] = json!("multi_agent_v1")),
        ),
        (
            "input[0].content[0].file_id",
            Box::new(move |b: &mut Value| {
                b["input"] = with_part(
                    "user",
                    json!({"type": "input_text", "text": "x", "file_id": "f"}),
                );
            }),
        ),
        (
            "input[0].content[0].type",
            Box::new(move |b: &mut Value| {
                b["input"] = with_part("user", json!({"type": "input_file", "file_data": "x"}));
            }),
        ),
        (
            "input[0].type",
            Box::new(|b: &mut Value| {
                b["input"] = json!([{"type": "item_reference", "id": "msg_1"}]);
            }),
        ),
        (
            "input[0].content[0].image_url",
            Box::new(move |b: &mut Value| {
                b["input"] = with_part(
                    "user",
                    json!({"type": "input_image", "image_url": "https://example.com/a.png"}),
                );
            }),
        ),
        (
            "input[0].content[0].image_url",
            Box::new(move |b: &mut Value| {
                b["input"] = with_part(
                    "user",
                    json!({"type": "input_image", "image_url": "data:image/svg+xml;base64,PHN2Zz4="}),
                );
            }),
        ),
        (
            "input[0].content[0].type",
            Box::new(move |b: &mut Value| b["input"] = with_part("assistant", text("input_text"))),
        ),
        (
            "input[0].content[0].type",
            Box::new(move |b: &mut Value| b["input"] = with_part("user", text("output_text"))),
        ),
        (
            "input[0].role",
            Box::new(move |b: &mut Value| b["input"] = with_part("system", text("input_text"))),
        ),
        (
            "input[0].content[0].type",
            Box::new(move |b: &mut Value| {
                b["input"] = json!([{"type": "reasoning", "summary": [], "encrypted_content": "e",
                "content": [{"type": "input_text", "text": "x"}]}]);
            }),
        ),
        (
            "input[0].summary[0].type",
            Box::new(move |b: &mut Value| {
                b["input"] = json!([{"type": "reasoning", "summary": [{"type": "output_text", "text": "x"}],
                "encrypted_content": "e"}]);
            }),
        ),
        (
            "input[0].encrypted_content",
            Box::new(|b: &mut Value| {
                b["input"] = json!([{"type": "reasoning", "summary": []}]);
            }),
        ),
        (
            "input[0].name",
            Box::new(|b: &mut Value| {
                b["input"] = json!([{"type": "function_call", "call_id": "c", "name": "shell", "arguments": "{}"}]);
            }),
        ),
        (
            "input[0].type",
            Box::new(|b: &mut Value| {
                b["input"] = json!([{"type": "local_shell_call", "call_id": "c"}]);
            }),
        ),
    ];
    for (field, mutate) in &cases {
        let mut b = body();
        mutate(&mut b);
        let a = st.post(&b).await;
        a.refused(400, "field_refused");
        assert_eq!(a.field().as_deref(), Some(*field), "{b}");
    }
    let dup = body().to_string().replacen(
        "\"store\":false",
        "\"store\":false,\"st\\u006fre\":false",
        1,
    );
    let req = st.request(st.gw.token(), dup.as_bytes(), "");
    let a = ask(&st.addr(), &req).await;
    a.refused(400, "field_refused");
    assert_eq!(st.seen(), 0);
    // The kinds Codex does send pass: an image as data, a tool call and its output, reasoning.
    let mut b = body();
    b["input"] = json!([
        {"type": "message", "role": "user", "content": [
            {"type": "input_image", "image_url": "data:image/png;base64,iVBORw0KGgo=", "detail": "high"}]},
        {"type": "reasoning", "id": "rs_1", "summary": [{"type": "summary_text", "text": "s"}],
            "content": [{"type": "reasoning_text", "text": "t"}], "encrypted_content": "enc"},
        {"type": "function_call", "id": "fc_1", "call_id": "c1", "name": "view_image", "arguments": "{}"},
        {"type": "function_call_output", "call_id": "c1", "output": [
            {"type": "input_image", "image_url": "data:image/webp;base64,UklGRg=="}]},
        {"type": "message", "role": "assistant", "content": [
            {"type": "output_text", "text": "done", "annotations": []}]},
    ]);
    assert_eq!(st.post(&b).await.status, 200);
    assert_eq!(st.seen(), 1);
}

/// §8.3: a wrong or absent token is `lane_token` at once; the body (8 MiB announced, not sent) is not
/// waited for and nothing reaches the provider.
#[tokio::test]
async fn a_wrong_token_is_refused_before_the_body_is_read() {
    let st = stage().await;
    st.gw.begin_turn();
    let mut s = TcpStream::connect(st.addr()).await.unwrap();
    s.write_all(st.head("not-the-token", CODEX_BODY, "").as_bytes())
        .await
        .unwrap();
    let a = answer(&read_all(&mut s).await);
    a.refused(401, "lane_token");
    assert!(a.head.to_ascii_lowercase().contains("connection: close"));
    let bytes = body().to_string().into_bytes();
    let mut no_token = st
        .head("", bytes.len(), "")
        .replace("Authorization: Bearer \r\n", "");
    no_token.push_str(&body().to_string());
    ask(&st.addr(), no_token.as_bytes())
        .await
        .refused(401, "lane_token");
    let key = st.request(KEY, &bytes, "");
    ask(&st.addr(), &key).await.refused(401, "lane_token");
    assert_eq!(st.seen(), 0);
}

/// §8.4, B2: while one request of the line streams, another is `request_in_flight`; once it ends, the
/// next goes.
#[tokio::test]
async fn one_request_of_a_line_is_in_flight_at_a_time() {
    let st = stage().await;
    st.gw.begin_turn();
    let (tx, res) = held();
    st.queue(res);
    let bytes = body().to_string().into_bytes();
    let mut first = TcpStream::connect(st.addr()).await.unwrap();
    first
        .write_all(&st.request(st.gw.token(), &bytes, ""))
        .await
        .unwrap();
    st.wait_for_request().await;
    st.post(&body()).await.refused(409, "request_in_flight");
    tx.send(completed(MODEL)).await.unwrap();
    drop(tx);
    let a = answer(&read_all(&mut first).await);
    assert!(a.status == 200 && a.finished, "{a:?}");
    assert_eq!(st.post(&body()).await.status, 200);
    assert_eq!(st.seen(), 2);
}

/// §8.5: revoking the line cuts the stream it is on (no final chunk) and refuses it from then on.
#[tokio::test]
async fn a_revoked_line_is_cut_mid_stream_and_refused() {
    let st = stage().await;
    st.gw.begin_turn();
    let (tx, res) = held();
    st.queue(res);
    let mut s = TcpStream::connect(st.addr()).await.unwrap();
    let bytes = body().to_string().into_bytes();
    s.write_all(&st.request(st.gw.token(), &bytes, ""))
        .await
        .unwrap();
    tx.send(event(
        &json!({"type": "response.created", "response": {"id": "r"}}),
    ))
    .await
    .unwrap();
    st.wait_for_request().await;
    st.gw.revoke();
    let a = answer(&read_all(&mut s).await);
    assert_eq!(a.status, 200);
    assert!(!a.finished, "a cut stream has no final chunk");
    st.post(&body()).await.refused(403, "lane_revoked");
    drop(tx);
}

/// §8.6, G1: an endpoint that is no longer the consented one is `endpoint_changed`; the line is revoked
/// and stays so.
#[tokio::test]
async fn a_changed_endpoint_revokes_the_line() {
    let st = stage().await;
    st.gw.begin_turn();
    st.current.store(false, SeqCst);
    st.post(&body()).await.refused(403, "endpoint_changed");
    st.current.store(true, SeqCst);
    st.post(&body()).await.refused(403, "lane_revoked");
    assert_eq!(st.seen(), 0);
}

/// §8.7, §3: the provider gets the gateway's own headers only, the profile's key among them, at
/// `<base>/responses`; nothing of Codex's headers.
#[tokio::test]
async fn the_provider_gets_the_gateways_own_headers_only() {
    let st = stage().await;
    st.gw.begin_turn();
    let bytes = body().to_string().into_bytes();
    let extra = "OpenAI-Organization: org-x\r\nsession_id: s1\r\nx-codex-turn-metadata: {}\r\nchatgpt-account-id: acc\r\nOpenAI-Beta: responses=experimental\r\nUser-Agent: codex_cli_rs/0.175.0\r\n";
    let a = ask(&st.addr(), &st.request(st.gw.token(), &bytes, extra)).await;
    assert_eq!(a.status, 200);
    let seen = st.seen.lock().unwrap();
    assert_eq!(seen[0].url, "https://api.openai.com/v1/responses");
    let mut names: Vec<&str> = seen[0].headers.iter().map(|(k, _)| k.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["accept", "authorization", "content-type", "user-agent"]
    );
    let value = |k: &str| {
        seen[0]
            .headers
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(value("authorization"), Some(format!("Bearer {KEY}")));
    assert_eq!(value("user-agent").as_deref(), Some("hornhoof-gateway"));
    assert!(!a.body.contains(KEY) && !a.head.contains(KEY));
}

/// §8.8, E1: `client_metadata` never goes up; `prompt_cache_key` is the line's own (16 bytes of HMAC in
/// hex), the same for the line, another for another employee; none is added when Codex sent none.
#[tokio::test]
async fn codexs_metadata_and_cache_key_do_not_reach_the_provider() {
    let st = stage().await;
    st.gw.begin_turn();
    assert_eq!(st.post(&body()).await.status, 200);
    assert_eq!(st.post(&body()).await.status, 200);
    let up = upstream_body(&st, 0);
    assert!(up.get("client_metadata").is_none());
    let key = up["prompt_cache_key"].as_str().unwrap().to_owned();
    assert_ne!(key, THREAD);
    assert!(key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(upstream_body(&st, 1)["prompt_cache_key"], json!(key));
    let raw = String::from_utf8_lossy(&st.seen.lock().unwrap()[0].body).into_owned();
    assert!(!raw.contains("install-42") && !raw.contains(THREAD));

    let other = stage_with("lev", 1000).await;
    other.gw.begin_turn();
    assert_eq!(other.post(&body()).await.status, 200);
    assert_ne!(upstream_body(&other, 0)["prompt_cache_key"], json!(key));

    let mut bare = body();
    bare.as_object_mut().unwrap().remove("prompt_cache_key");
    assert_eq!(st.post(&bare).await.status, 200);
    assert!(upstream_body(&st, 2).get("prompt_cache_key").is_none());
}

/// Where the salt is kept: the slice's canonical state file, as ran, reviewed and review-consent.
const SALT_PATH: &str = "state/providers.codex-cache-salt.json";

/// A slice store of the tests' own, and its folder.
fn salt_store(name: &str) -> (super::super::super::super::TempDir, SliceStore) {
    super::super::super::super::ensure_catalog();
    let dir = super::super::super::super::resources()
        .temp(&format!("salt-{name}"))
        .unwrap();
    let store = Store::new(dir.path().to_path_buf(), 1 << 20)
        .for_slice("shared/providers")
        .unwrap();
    (dir, store)
}

/// E1: the salt is made once and kept in the slice's store, at its canonical path.
#[test]
fn the_cache_salt_is_kept_in_the_slices_store() {
    let (dir, store) = salt_store("kept");
    let salt = cache_salt(&store).unwrap();
    assert_eq!(salt.len(), 32);
    assert_eq!(cache_salt(&store), Some(salt.clone()));
    let kept: Value = store.read_json(SALT_PATH).unwrap().unwrap();
    let hex: String = salt.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(kept["salt"], json!(hex));
    assert!(dir.path().join(SALT_PATH).is_file());
}

/// How a test plants a kept salt: through the store, or on the disk as it is.
type Plant = Box<dyn Fn(&SliceStore, &Path)>;

/// A kept salt that cannot be read (broken JSON, another shape, not hex, not ASCII, not a file) is no
/// salt: the line is refused, nothing is made over it and the record stays byte for byte; nothing panics.
#[test]
fn a_salt_that_cannot_be_read_is_never_made_again() {
    let planted: Vec<(&str, Plant)> = vec![
        (
            "broken",
            Box::new(|_: &SliceStore, file: &Path| std::fs::write(file, b"{\"salt\": ").unwrap()),
        ),
        (
            "shape",
            Box::new(|store: &SliceStore, _: &Path| {
                store
                    .write_json(SALT_PATH, &json!({"not": "a salt"}))
                    .unwrap()
            }),
        ),
        (
            "number",
            Box::new(|store: &SliceStore, _: &Path| {
                store.write_json(SALT_PATH, &json!({"salt": 7})).unwrap()
            }),
        ),
        (
            "short",
            Box::new(|store: &SliceStore, _: &Path| {
                store.write_json(SALT_PATH, &json!({"salt": "ab"})).unwrap()
            }),
        ),
        (
            "not-hex",
            Box::new(|store: &SliceStore, _: &Path| {
                store
                    .write_json(SALT_PATH, &json!({"salt": "zz".repeat(32)}))
                    .unwrap()
            }),
        ),
        (
            "signed",
            Box::new(|store: &SliceStore, _: &Path| {
                store
                    .write_json(SALT_PATH, &json!({"salt": "+f".repeat(32)}))
                    .unwrap()
            }),
        ),
        (
            "non-ascii",
            Box::new(|store: &SliceStore, _: &Path| {
                store
                    .write_json(SALT_PATH, &json!({"salt": "é".repeat(32)}))
                    .unwrap()
            }),
        ),
        (
            "mixed",
            Box::new(|store: &SliceStore, _: &Path| {
                store
                    .write_json(
                        SALT_PATH,
                        &json!({"salt": format!("a{}", "é".repeat(31)) + "b"}),
                    )
                    .unwrap()
            }),
        ),
        (
            "folder",
            Box::new(|_: &SliceStore, file: &Path| std::fs::create_dir_all(file).unwrap()),
        ),
    ];
    for (name, plant) in &planted {
        let (dir, store) = salt_store(name);
        let file = dir.path().join(SALT_PATH);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        plant(&store, &file);
        let before = std::fs::read(&file).ok();
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cache_salt(&store)));
        assert_eq!(got.ok(), Some(None), "{name}: a salt, or a panic");
        assert_eq!(
            std::fs::read(&file).ok(),
            before,
            "{name}: the record changed"
        );
        assert_eq!(file.is_dir(), *name == "folder", "{name}");
    }
}

/// Eight first calls at once on an empty store get one salt, written once.
#[test]
fn first_calls_at_once_get_one_salt() {
    let (_dir, store) = salt_store("race");
    let salts: Vec<Option<Vec<u8>>> = std::thread::scope(|s| {
        let calls: Vec<_> = (0..8).map(|_| s.spawn(|| cache_salt(&store))).collect();
        calls.into_iter().map(|c| c.join().unwrap()).collect()
    });
    let first = salts[0].clone().expect("a salt");
    assert!(
        salts.iter().all(|s| s.as_ref() == Some(&first)),
        "{salts:?}"
    );
    assert_eq!(cache_salt(&store), Some(first));
}

/// §8.9, V3, E4: an error of the provider reaches Codex with the constant message, even split across
/// chunks; a refused request upstream is `upstream_rejected` with none of its words.
#[tokio::test]
async fn the_providers_error_words_never_reach_codex() {
    let st = stage().await;
    st.gw.begin_turn();
    let failed = event(&json!({
        "type": "response.failed",
        "response": {"id": "r", "error": {"code": "server_error", "message": format!("boom {KEY} internal")}},
    }));
    let third = failed.len() / 3;
    st.queue(reply(
        200,
        vec![
            failed[..third].to_vec(),
            failed[third..2 * third].to_vec(),
            failed[2 * third..].to_vec(),
        ],
    ));
    let a = st.post(&body()).await;
    assert_eq!(a.status, 200);
    assert!(a.body.contains(PROVIDER_ERROR), "{a:?}");
    assert!(!a.body.contains("boom") && !a.body.contains(KEY));

    st.queue(reply(
        200,
        vec![event(
            &json!({"type": "error", "code": "x", "message": "quota of org-secret"}),
        )],
    ));
    let a = st.post(&body()).await;
    assert!(a.body.contains(PROVIDER_ERROR) && !a.body.contains("org-secret"));

    st.queue(reply(
        401,
        vec![b"{\"error\":{\"message\":\"bad key sk-...\"}}".to_vec()],
    ));
    let a = st.post(&body()).await;
    a.refused(400, "upstream_rejected");
    assert!(!a.body.contains("bad key"));
}

/// E4: an event that outgrows `SSE_EVENT_MAX` ends the stream with the constant error.
#[tokio::test]
async fn an_event_too_large_cuts_the_stream() {
    let st = stage().await;
    st.gw.begin_turn();
    let big = vec![b'a'; SSE_EVENT_MAX + 1];
    st.queue(reply(200, vec![b"data: ".to_vec(), big]));
    let a = st.post(&body()).await;
    assert_eq!(a.status, 200);
    assert!(a.body.contains(PROVIDER_ERROR) && !a.body.contains("aaaa"));
    assert!(!a.finished);
}

/// §8.10, §4: the model of a turn is the one every completed request named; two names, none completed,
/// or a turn never begun: none.
#[tokio::test]
async fn the_model_of_a_turn_is_what_the_provider_named() {
    let st = stage().await;
    let one = st.gw.begin_turn();
    st.queue(reply(200, vec![completed("gpt-5.5-2026-03-01")]));
    st.queue(reply(200, vec![completed("gpt-5.5-2026-03-01")]));
    st.post(&body()).await;
    st.post(&body()).await;
    let two = st.gw.begin_turn();
    st.queue(reply(200, vec![completed("gpt-5.5")]));
    st.queue(reply(200, vec![completed("gpt-5.5-mini")]));
    st.post(&body()).await;
    st.post(&body()).await;
    let three = st.gw.begin_turn();
    st.queue(reply(
        200,
        vec![event(&json!({"type": "response.created"}))],
    ));
    st.post(&body()).await;
    assert_eq!(st.gw.ran_model(one).as_deref(), Some("gpt-5.5-2026-03-01"));
    assert_eq!(st.gw.ran_model(two), None);
    assert_eq!(st.gw.ran_model(three), None);
    assert_eq!(st.gw.ran_model(three + 1), None);
}

/// §8.11, V2: outside a turn (none begun, or ended) every request is `outside_turn`; ending the turn
/// cuts what of it still streams.
#[tokio::test]
async fn outside_a_turn_nothing_goes_and_its_end_cuts_the_stream() {
    let st = stage().await;
    st.post(&body()).await.refused(403, "outside_turn");
    st.gw.begin_turn();
    let (tx, res) = held();
    st.queue(res);
    let mut s = TcpStream::connect(st.addr()).await.unwrap();
    let bytes = body().to_string().into_bytes();
    s.write_all(&st.request(st.gw.token(), &bytes, ""))
        .await
        .unwrap();
    st.wait_for_request().await;
    st.gw.end_turn();
    let a = answer(&read_all(&mut s).await);
    assert!(!a.finished);
    st.post(&body()).await.refused(403, "outside_turn");
    assert_eq!(st.seen(), 1);
    drop(tx);
}

/// §8.12: too large a body is `body_too_large` unread; an encoded or chunked one is `encoding_refused`.
#[tokio::test]
async fn too_large_encoded_or_chunked_bodies_are_refused() {
    let st = stage().await;
    st.gw.begin_turn();
    let mut s = TcpStream::connect(st.addr()).await.unwrap();
    s.write_all(st.head(st.gw.token(), CODEX_BODY + 1, "").as_bytes())
        .await
        .unwrap();
    answer(&read_all(&mut s).await).refused(413, "body_too_large");
    let bytes = body().to_string().into_bytes();
    for extra in [
        "Content-Encoding: gzip\r\n",
        "Content-Encoding: zstd\r\n",
        "Transfer-Encoding: chunked\r\n",
    ] {
        ask(&st.addr(), &st.request(st.gw.token(), &bytes, extra))
            .await
            .refused(415, "encoding_refused");
    }
    let chunked = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
        st.route(),
        st.addr(),
        st.gw.token()
    );
    ask(&st.addr(), chunked.as_bytes())
        .await
        .refused(415, "encoding_refused");
    assert_eq!(st.seen(), 0);
}

/// §8.13: when the profile's limit is reached, a charged request is `limit` and does not go up.
#[tokio::test]
async fn a_spent_limit_is_refused_before_the_provider() {
    let st = stage_with("mira", 2).await;
    st.gw.begin_turn();
    for _ in 0..3 {
        assert_eq!(st.post(&body()).await.status, 200);
    }
    st.post(&body()).await.refused(429, "limit");
    assert_eq!((st.seen(), st.charged(), st.budget.load(SeqCst)), (3, 2, 0));
}

/// §8.17, V6: a second request pipelined on the connection is never read: one answer, one request up.
#[tokio::test]
async fn a_pipelined_request_is_never_served() {
    let st = stage().await;
    st.gw.begin_turn();
    let bytes = body().to_string().into_bytes();
    let mut both = st.request(st.gw.token(), &bytes, "");
    both.extend(st.request(st.gw.token(), &bytes, ""));
    let a = ask(&st.addr(), &both).await;
    assert_eq!(a.status, 200);
    assert!(a.head.to_ascii_lowercase().contains("connection: close"));
    assert_eq!(a.body.matches("HTTP/1.1").count(), 0);
    assert_eq!(st.seen(), 1);
}

/// §8.18, §1: one route only. `/models`, `/responses/compact`, other methods, another host, browsers'
/// headers: `not_found`, before the token is looked at.
#[tokio::test]
async fn only_post_responses_is_served() {
    let st = stage().await;
    st.gw.begin_turn();
    let base = st.route();
    let prefix = &base[..base.len() - "/responses".len()];
    let bytes = body().to_string().into_bytes();
    let on = |method: &str, path: &str, extra: &str, token: &str| {
        let mut r = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n{extra}\r\n",
            st.addr(),
            bytes.len()
        )
        .into_bytes();
        r.extend_from_slice(&bytes);
        r
    };
    let token = st.gw.token().to_owned();
    let cases = [
        on("GET", &base, "", &token),
        on("POST", &format!("{prefix}/models"), "", &token),
        on("GET", &format!("{prefix}/models"), "", "wrong"),
        on("POST", &format!("{prefix}/responses/compact"), "", &token),
        on("POST", "/v1/responses", "", &token),
        on("POST", &format!("{base}?x=1"), "", &token),
        on("POST", &base, "Origin: http://evil.test\r\n", &token),
        on("POST", &base, "Cookie: a=b\r\n", &token),
        on("POST", &base, "Upgrade: websocket\r\n", &token),
        on("POST", &base, "Expect: 100-continue\r\n", &token),
        on("POST", &base, "Host: localhost\r\n", &token),
    ];
    for req in &cases {
        let a = ask(&st.addr(), req).await;
        a.refused(404, "not_found");
    }
    assert_eq!(st.seen(), 0);
}

/// E6: a head that does not parse closes the connection with no answer.
#[tokio::test]
async fn an_unparsable_head_gets_no_answer() {
    let st = stage().await;
    st.gw.begin_turn();
    for raw in [
        &b"\x16\x03\x01\x02\x00\x01\x00\x01\xfc\x03\x03\r\n\r\n"[..],
        b"POST / HTTP/1.0\r\n\r\n",
        b"POST /x HTTP/1.1\r\nno colon here\r\n\r\n",
    ] {
        let mut s = TcpStream::connect(st.addr()).await.unwrap();
        s.write_all(raw).await.unwrap();
        assert!(read_all(&mut s).await.is_empty());
    }
    assert_eq!(st.seen(), 0);
}

/// The captain's rule of `test` for `codex_api`: the provider's model is the profile's, or its dated
/// snapshot `<model>-YYYY-MM-DD` with the name exact up to the date; prefixes, case and other suffixes are
/// not.
#[test]
fn the_model_matches_only_itself_or_its_dated_snapshot() {
    for actual in ["gpt-5.5", "gpt-5.5-2026-03-01", "gpt-5.5-2025-12-31"] {
        assert!(model_matches("gpt-5.5", actual), "{actual}");
    }
    for actual in [
        "",
        "gpt-5",
        "GPT-5.5",
        "gpt-5.5-mini",
        "gpt-5.5-pro-2026-03-01",
        "gpt-5.5-2026-3-01",
        "gpt-5.5-2026-13-01",
        "gpt-5.5-2026-03-32",
        "gpt-5.5-2026-03-01-x",
        "gpt-5.5-20260301",
        "gpt-5.5 ",
        "xgpt-5.5",
    ] {
        assert!(!model_matches("gpt-5.5", actual), "{actual}");
    }
    assert!(!model_matches("", ""));
}

/// What of the provider's name is shown: up to 64 of `[A-Za-z0-9._:-]`, else `unrecognized`.
#[test]
fn the_shown_model_is_a_plain_name_or_unrecognized() {
    assert_eq!(shown_model("gpt-5.5-2026-03-01"), "gpt-5.5-2026-03-01");
    assert_eq!(shown_model("ft:gpt-5.5:org_1"), "ft:gpt-5.5:org_1");
    let long = "a".repeat(64);
    assert_eq!(shown_model(&long), long);
    for odd in [
        "a".repeat(65),
        "gpt 5".into(),
        "gpt/5".into(),
        "<b>".into(),
        "gpt\u{202e}5".into(),
        String::new(),
    ] {
        assert_eq!(shown_model(&odd), "unrecognized", "{odd:?}");
    }
}

/// One stand-in provider for `probe`: what it was asked, and its one answer.
fn probe_upstream(res: MockRes) -> (Upstream, Arc<Mutex<Vec<MockReq>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_c = seen.clone();
    let res = Arc::new(Mutex::new(Some(res)));
    let mock: MockHandler = Arc::new(move |req| {
        seen_c.lock().unwrap().push(req);
        let next = res.lock().unwrap().take();
        Box::pin(async move { next })
    });
    (Upstream::Mock(mock), seen)
}

/// The owner's `test` of a `codex_api` profile: one request with the gateway's own headers; the profile's
/// model or its dated snapshot confirms it and the actual name is what is kept (the profile is not
/// changed); another name, or none, is `model_mismatch` (409) with the expected and the shown actual name,
/// never the provider's words.
#[tokio::test]
async fn the_owners_test_confirms_only_the_profiles_model() {
    let ep = endpoint();
    let (up, seen) = probe_upstream(reply(200, vec![completed("gpt-5.5-2026-03-01")]));
    assert_eq!(probe(&up, &ep).await, Ok("gpt-5.5-2026-03-01".to_owned()));
    assert_eq!(ep.model, MODEL);
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].url, "https://api.openai.com/v1/responses");
        let mut names: Vec<&str> = seen[0].headers.iter().map(|(k, _)| k.as_str()).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["accept", "authorization", "content-type", "user-agent"]
        );
        let body: Value = serde_json::from_slice(&seen[0].body).unwrap();
        assert_eq!(
            (body["model"].as_str(), &body["store"], &body["stream"]),
            (Some(MODEL), &json!(false), &json!(true))
        );
        assert!(body.get("client_metadata").is_none() && body.get("prompt_cache_key").is_none());
    }

    let (up, _) = probe_upstream(reply(200, vec![completed("gpt-5.5-mini")]));
    let mismatch = probe(&up, &ep).await.unwrap_err();
    assert_eq!(
        mismatch,
        Probe::Mismatch {
            expected: MODEL.into(),
            actual: Some("gpt-5.5-mini".into())
        }
    );
    assert_eq!(mismatch.status(), 409);
    assert_eq!(
        mismatch.body(),
        json!({
            "error": "Поставщик ответил моделью «gpt-5.5-mini», а в профиле «gpt-5.5». Подключение не подтверждено",
            "code": "model_mismatch",
            "expected": MODEL,
            "actual": "gpt-5.5-mini",
        })
    );
    assert!(valid_refusal_code("model_mismatch"));

    let (up, _) = probe_upstream(reply(200, vec![completed("<script>")]));
    assert_eq!(
        probe(&up, &ep).await.unwrap_err().body()["actual"],
        "unrecognized"
    );

    for chunks in [
        vec![event(
            &json!({"type": "response.created", "response": {"id": "r"}}),
        )],
        vec![completed("")],
        vec![event(
            &json!({"type": "response.failed", "response": {"model": MODEL, "error": {"message": "no"}}}),
        )],
    ] {
        let (up, _) = probe_upstream(reply(200, chunks));
        let unknown = probe(&up, &ep).await.unwrap_err();
        assert_eq!(
            unknown.body(),
            json!({
                "error": "Поставщик не назвал модель — подключение не подтверждено",
                "code": "model_mismatch",
                "expected": MODEL,
                "actual": null,
            })
        );
    }

    let (up, _) = probe_upstream(reply(
        401,
        vec![format!("{{\"error\":\"bad {KEY}\"}}").into_bytes()],
    ));
    let rejected = probe(&up, &ep).await.unwrap_err();
    assert_eq!(
        (rejected.status(), rejected.body()["code"].as_str()),
        (400, Some("upstream_rejected"))
    );
    assert!(!rejected.body().to_string().contains(KEY));
}

/// No request reaches the provider without the owner's action: a line's gateway started, a turn begun and
/// ended, asks nothing.
#[tokio::test]
async fn a_gateway_started_and_a_turn_begun_ask_the_provider_nothing() {
    let st = stage().await;
    let mark = st.gw.begin_turn();
    st.gw.end_turn();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(st.seen(), 0);
    assert_eq!(st.gw.ran_model(mark), None);
}

/// A stand-in provider on 127.0.0.1 that answers every request with `status`, diagnostic headers of its own
/// and `body`; the requests it got.
async fn provider_at(
    status: u16,
    content_type: &str,
    body: Vec<u8>,
) -> (String, Arc<Mutex<Vec<Vec<u8>>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let asked_c = asked.clone();
    let content_type = content_type.to_owned();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let got = read_request(&mut s).await;
            asked_c.lock().unwrap().push(got);
            let head = format!(
                "HTTP/1.1 {status} Provider MARK-reason\r\nContent-Type: {content_type}\r\nx-request-id: MARK-x-request-id\r\nopenai-organization: MARK-openai-org\r\nopenai-processing-ms: 7\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes()).await;
            let _ = s.write_all(&body).await;
        }
    });
    (addr, asked)
}

/// One HTTP/1.1 request as a stand-in provider reads it: the head and `Content-Length` of body.
async fn read_request(s: &mut TcpStream) -> Vec<u8> {
    let (mut got, mut buf) = (Vec::new(), [0u8; 8192]);
    loop {
        if let Some(p) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&got[..p]).to_ascii_lowercase();
            let len = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if got.len() >= p + 4 + len {
                return got;
            }
        }
        match timeout(Duration::from_secs(5), s.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => got.extend_from_slice(&buf[..n]),
            _ => return got,
        }
    }
}

/// A line's gateway over the real HTTP client, to a stand-in provider at `base` (127.0.0.1 only).
async fn stage_http(base: String) -> Stage {
    let client = Client::builder().no_proxy().build().unwrap();
    let mut ep = endpoint();
    ep.base_url = base;
    let current = Arc::new(AtomicBool::new(true));
    let current_c = current.clone();
    let gw = Responses::start(
        Upstream::Http(client),
        ep,
        line("mira"),
        Arc::new(move || current_c.load(SeqCst)),
        Arc::new(|| Ok(())),
        SALT,
    )
    .await
    .unwrap();
    Stage {
        gw,
        seen: Arc::new(Mutex::new(Vec::new())),
        replies: Arc::new(Mutex::new(VecDeque::new())),
        charged: Arc::new(AtomicUsize::new(0)),
        budget: Arc::new(AtomicUsize::new(0)),
        current,
    }
}

/// V3, Liza's point 4: whatever diagnostics the provider puts in an error (message, code, param, type,
/// request ids, its headers `x-request-id` and `openai-*`, its status line), in a stream or as a refusal,
/// none of it reaches Codex; nor the provider's address, the key or the request's body. Only the
/// gateway's own code and words go on.
#[tokio::test]
async fn nothing_of_the_providers_diagnostics_reaches_codex() {
    let diag = json!({
        "message": "MARK-message",
        "code": "MARK-code",
        "param": "MARK-param",
        "type": "MARK-type",
        "request_id": "MARK-request-id",
    });
    let error = event(&json!({
        "type": "error", "message": "MARK-message", "code": "MARK-code", "param": "MARK-param",
        "request_id": "MARK-request-id", "error": diag, "sequence_number": 1,
    }));
    let failed = event(&json!({
        "type": "response.failed",
        "response": {"id": "resp_MARK-id", "status": "failed", "model": MODEL, "error": diag},
        "request_id": "MARK-request-id",
    }));
    let named_only = b"event: error\ndata: MARK-not-json\n\n".to_vec();
    let cases: Vec<(u16, &str, Vec<u8>, u16)> = vec![
        (200, "text/event-stream", error, 200),
        (200, "text/event-stream", failed, 200),
        (200, "text/event-stream", named_only, 200),
        (
            429,
            "application/json",
            json!({ "error": diag }).to_string().into_bytes(),
            400,
        ),
        (500, "text/plain", b"MARK-plain".to_vec(), 400),
        (
            200,
            "application/json",
            json!({ "error": diag }).to_string().into_bytes(),
            400,
        ),
    ];
    let mut b = body();
    b["input"][1]["content"][0]["text"] = json!("MARK-prompt");
    for (status, content_type, reply, want) in cases {
        let (addr, asked) = provider_at(status, content_type, reply).await;
        let st = stage_http(format!("http://{addr}/v1")).await;
        st.gw.begin_turn();
        let a = st.post(&b).await;
        assert_eq!(a.status, want, "{status} {content_type}: {a:?}");
        assert_eq!(
            asked.lock().unwrap().len(),
            1,
            "the provider was asked once"
        );
        let seen = format!("{}\n{}", a.head, a.body);
        for leak in ["MARK", KEY, addr.as_str(), "/v1/responses"] {
            assert!(!seen.contains(leak), "{leak} reached Codex: {seen}");
        }
        if want == 200 {
            assert!(a.body.contains(PROVIDER_ERROR) && a.body.contains("upstream_rejected"));
        } else {
            a.refused(400, "upstream_rejected");
        }
    }
}

/// The gateway writes nothing to the server's journal (no tracing in the server; its journal is stderr):
/// no key, no body, no provider's words can be in it.
#[test]
fn the_gateway_writes_nothing_to_the_journal() {
    let source = include_str!("../../logic/runtime/responses.rs");
    for out in [
        "eprintln!",
        "println!",
        "eprint!(",
        "print!(",
        "dbg!",
        "tracing::",
        "log::",
    ] {
        assert!(!source.contains(out), "{out} in responses.rs");
    }
}

/// §7 M4: a provider's refusal reaches Codex as `upstream_rejected` with the gateway's own words: its 429
/// as «Поставщик ограничил запросы», any other as «Поставщик отклонил запрос»; never the provider's.
#[tokio::test]
async fn a_providers_refusal_has_the_gateways_words() {
    let st = stage().await;
    st.gw.begin_turn();
    let message = |a: &Answer| {
        let v: Value = serde_json::from_str(&a.body).unwrap();
        v["error"]["message"].as_str().map(str::to_owned)
    };
    for (status, words) in [
        (429, "Поставщик ограничил запросы"),
        (400, "Поставщик отклонил запрос"),
        (401, "Поставщик отклонил запрос"),
        (500, "Поставщик отклонил запрос"),
        (503, "Поставщик отклонил запрос"),
    ] {
        st.queue(reply(
            status,
            vec![b"{\"error\":{\"message\":\"MARK\"}}".to_vec()],
        ));
        let a = st.post(&body()).await;
        a.refused(400, "upstream_rejected");
        assert_eq!(message(&a).as_deref(), Some(words), "{status}");
        assert!(!a.body.contains("MARK"));
    }
}
