use super::{
    limits::{MAX_WEB_REQUESTS, MAX_WEB_RESPONSE_BYTES, MAX_WEB_TOTAL_BYTES, WEB_TIMEOUT_MESSAGE},
    net_policy::ValidatedTarget,
    web::{
        BodyChunks, ChunkFuture, DnsLookup, HttpHopResponse, HttpTransport, WebBudget, fetch_with,
    },
};
use reqwest::StatusCode;
use std::collections::VecDeque;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

struct MockDns(Vec<(String, Result<Vec<SocketAddr>, String>)>);
impl MockDns {
    fn new(entries: Vec<(&str, Result<Vec<SocketAddr>, String>)>) -> Self {
        Self(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        )
    }
}
impl DnsLookup for MockDns {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        _port: u16,
        _timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<SocketAddr>, String>> + Send + 'a>> {
        let out = self
            .0
            .iter()
            .find(|(k, _)| k == host)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| Ok(vec![]));
        Box::pin(async move { out })
    }
}

struct MockBody {
    chunks: VecDeque<Result<Vec<u8>, String>>,
    pulled: Arc<AtomicUsize>,
    delay: Duration,
}
impl BodyChunks for MockBody {
    fn next_chunk<'a>(&'a mut self) -> ChunkFuture<'a> {
        let item = self.chunks.pop_front();
        let delay = self.delay;
        if item.is_some() {
            self.pulled.fetch_add(1, Ordering::SeqCst);
        }
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            item.transpose()
        })
    }
}

type HopFn = Box<dyn FnMut() -> Result<HttpHopResponse, String> + Send>;
struct Call {
    url: String,
    addrs: Vec<SocketAddr>,
    accept: String,
    body: Option<String>,
}
struct MockTr {
    queue: Mutex<VecDeque<HopFn>>,
    calls: Mutex<Vec<Call>>,
}
impl MockTr {
    fn new(items: Vec<HopFn>) -> Self {
        Self {
            queue: Mutex::new(items.into()),
            calls: Mutex::new(vec![]),
        }
    }
    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}
impl HttpTransport for MockTr {
    fn send<'a>(
        &'a self,
        t: &'a ValidatedTarget,
        addrs: &'a [SocketAddr],
        body: Option<&'a str>,
        accept: &'a str,
        _to: Duration,
    ) -> Pin<Box<dyn Future<Output = Result<HttpHopResponse, String>> + Send + 'a>> {
        self.calls.lock().unwrap().push(Call {
            url: t.url.to_string(),
            addrs: addrs.to_vec(),
            accept: accept.to_owned(),
            body: body.map(str::to_owned),
        });
        let next = self
            .queue
            .lock()
            .unwrap()
            .pop_front()
            .map(|mut f| f())
            .unwrap_or_else(|| Err("unexpected".into()));
        Box::pin(async move { next })
    }
}

fn hop_ok(body: Vec<u8>, cl: Option<u64>) -> HopFn {
    Box::new(move || {
        Ok(HttpHopResponse {
            status: StatusCode::OK,
            location: None,
            content_length: cl,
            body: Box::new(MockBody {
                chunks: VecDeque::from([Ok(body.clone())]),
                pulled: Arc::new(AtomicUsize::new(0)),
                delay: Duration::ZERO,
            }),
        })
    })
}
fn hop_st(status: StatusCode, loc: Option<&'static str>) -> HopFn {
    Box::new(move || {
        Ok(HttpHopResponse {
            status,
            location: loc.map(str::to_owned),
            content_length: Some(0),
            body: Box::new(MockBody {
                chunks: VecDeque::new(),
                pulled: Arc::new(AtomicUsize::new(0)),
                delay: Duration::ZERO,
            }),
        })
    })
}
fn v4(a: u8, b: u8, c: u8, d: u8, port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(a, b, c, d)), port)
}
fn budget() -> WebBudget {
    WebBudget::new(Instant::now() + Duration::from_secs(5))
}
async fn get(
    url: &str,
    accept: &str,
    b: &mut WebBudget,
    dns: &MockDns,
    tr: &MockTr,
) -> Result<String, String> {
    let deadline = b.new_call_deadline();
    fetch_with(url, None, accept, b, dns, tr, deadline).await
}

#[tokio::test]
async fn fetch_rejects_mixed_or_empty_dns_and_pins_public_addrs() {
    let mut b = budget();
    let mixed = MockDns::new(vec![(
        "m.example",
        Ok(vec![v4(93, 184, 216, 34, 443), v4(127, 0, 0, 1, 443)]),
    )]);
    let empty = MockDns::new(vec![("e.example", Ok(vec![]))]);
    let none = MockTr::new(vec![]);
    assert!(
        get("https://m.example/x", "*/*", &mut b, &mixed, &none)
            .await
            .is_err()
    );
    assert!(
        get("https://e.example/x", "*/*", &mut b, &empty, &none)
            .await
            .is_err()
    );
    assert_eq!(none.count(), 0);

    let dns = MockDns::new(vec![(
        "p.example",
        Ok(vec![v4(93, 184, 216, 34, 80), v4(93, 184, 216, 34, 443)]),
    )]);
    let tr = MockTr::new(vec![hop_ok(br#"{"ok":true}"#.to_vec(), None)]);
    assert_eq!(
        get(
            "https://p.example/api",
            "application/json",
            &mut b,
            &dns,
            &tr
        )
        .await
        .unwrap(),
        r#"{"ok":true}"#
    );
    let calls = tr.calls.lock().unwrap();
    assert_eq!(calls[0].addrs, vec![v4(93, 184, 216, 34, 443)]);
    assert_eq!(calls[0].accept, "application/json");
}

#[tokio::test]
async fn fetch_revalidates_redirects_and_limits_hops() {
    let dns = MockDns::new(vec![
        ("a.example", Ok(vec![v4(1, 1, 1, 1, 443)])),
        ("b.example", Ok(vec![v4(8, 8, 8, 8, 443)])),
    ]);
    for bad in [
        "http://127.0.0.1/secret",
        "http://169.254.169.254/latest/meta-data/",
        "http://localhost/admin",
        "file:///etc/passwd",
    ] {
        let tr = MockTr::new(vec![hop_st(StatusCode::FOUND, Some(bad))]);
        assert!(
            get("https://a.example/", "text/plain", &mut budget(), &dns, &tr)
                .await
                .is_err()
        );
        assert_eq!(tr.count(), 1);
    }
    let tr = MockTr::new(vec![
        hop_st(
            StatusCode::TEMPORARY_REDIRECT,
            Some("https://b.example/final"),
        ),
        hop_ok(b"done".to_vec(), Some(4)),
    ]);
    assert_eq!(
        get(
            "https://a.example/start",
            "text/plain",
            &mut budget(),
            &dns,
            &tr
        )
        .await
        .unwrap(),
        "done"
    );
    {
        let calls = tr.calls.lock().unwrap();
        assert_eq!(calls[0].addrs, vec![v4(1, 1, 1, 1, 443)]);
        assert_eq!(calls[1].addrs, vec![v4(8, 8, 8, 8, 443)]);
        assert_eq!(calls[1].url, "https://b.example/final");
    }
    let loops = MockTr::new(
        (0..7)
            .map(|_| hop_st(StatusCode::FOUND, Some("https://a.example/hop")))
            .collect(),
    );
    assert!(
        get(
            "https://a.example/",
            "text/plain",
            &mut budget(),
            &dns,
            &loops
        )
        .await
        .is_err()
    );
    assert_eq!(loops.count(), 6);
}

#[tokio::test]
async fn fetch_enforces_streaming_size_slow_call_deadline_and_http_error() {
    let dns = MockDns::new(vec![("s.example", Ok(vec![v4(1, 1, 1, 1, 443)]))]);
    let pulled = Arc::new(AtomicUsize::new(0));
    let pc = pulled.clone();
    let stream_tr = MockTr::new(vec![Box::new(move || {
        Ok(HttpHopResponse {
            status: StatusCode::OK,
            location: None,
            content_length: None,
            body: Box::new(MockBody {
                chunks: VecDeque::from([
                    Ok(vec![b'a'; 160 * 1024]),
                    Ok(vec![b'b'; 120 * 1024]),
                    Ok(vec![b'c'; 1024]),
                ]),
                pulled: pc.clone(),
                delay: Duration::ZERO,
            }),
        })
    })]);
    assert!(
        get("https://s.example/", "*/*", &mut budget(), &dns, &stream_tr)
            .await
            .is_err()
    );
    assert_eq!(pulled.load(Ordering::SeqCst), 2);

    let cl_tr = MockTr::new(vec![hop_ok(
        vec![],
        Some((MAX_WEB_RESPONSE_BYTES + 1) as u64),
    )]);
    assert!(
        get("https://s.example/", "*/*", &mut budget(), &dns, &cl_tr)
            .await
            .is_err()
    );

    let err_tr = MockTr::new(vec![hop_st(StatusCode::BAD_GATEWAY, None)]);
    assert!(
        get("https://s.example/", "*/*", &mut budget(), &dns, &err_tr)
            .await
            .unwrap_err()
            .contains("502")
    );

    let slow_tr = MockTr::new(vec![Box::new(|| {
        Ok(HttpHopResponse {
            status: StatusCode::OK,
            location: None,
            content_length: None,
            body: Box::new(MockBody {
                chunks: VecDeque::from([Ok(b"a".to_vec()), Ok(b"b".to_vec()), Ok(b"c".to_vec())]),
                pulled: Arc::new(AtomicUsize::new(0)),
                delay: Duration::from_millis(80),
            }),
        })
    })]);
    let mut b = WebBudget::new(Instant::now() + Duration::from_secs(5));
    let err = fetch_with(
        "https://s.example/",
        None,
        "*/*",
        &mut b,
        &dns,
        &slow_tr,
        Instant::now() + Duration::from_millis(130),
    )
    .await
    .unwrap_err();
    assert_eq!(err, WEB_TIMEOUT_MESSAGE);
}

#[tokio::test]
async fn fetch_enforces_request_and_total_byte_budgets() {
    let dns = MockDns::new(vec![("s.example", Ok(vec![v4(1, 1, 1, 1, 443)]))]);
    let mut req_b = budget();
    let req_tr = MockTr::new(
        (0..=MAX_WEB_REQUESTS)
            .map(|_| hop_ok(b"ok".to_vec(), None))
            .collect(),
    );
    for _ in 0..MAX_WEB_REQUESTS {
        get("https://s.example/", "*/*", &mut req_b, &dns, &req_tr)
            .await
            .unwrap();
    }
    assert!(
        get("https://s.example/", "*/*", &mut req_b, &dns, &req_tr)
            .await
            .is_err()
    );

    let mut total_b = budget();
    let full = vec![b'x'; 256 * 1024];
    let total_tr = MockTr::new(
        (0..5)
            .map(|_| hop_ok(full.clone(), Some(full.len() as u64)))
            .collect(),
    );
    for _ in 0..(MAX_WEB_TOTAL_BYTES / (256 * 1024)) {
        get("https://s.example/", "*/*", &mut total_b, &dns, &total_tr)
            .await
            .unwrap();
    }
    assert!(
        get("https://s.example/", "*/*", &mut total_b, &dns, &total_tr)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_body_is_posted_by_the_same_rules_and_follows_no_redirect() {
    let dns = MockDns::new(vec![("p.example", Ok(vec![v4(1, 1, 1, 1, 443)]))]);
    let body = Some(r#"{"type":"allMids"}"#);
    let tr = MockTr::new(vec![hop_ok(b"{}".to_vec(), None)]);
    let mut b = budget();
    let dl = b.new_call_deadline();
    fetch_with("https://p.example/info", body, "*/*", &mut b, &dns, &tr, dl)
        .await
        .unwrap();
    assert_eq!(tr.calls.lock().unwrap()[0].body.as_deref(), body);
    for private in ["http://127.0.0.1/", "http://10.0.0.1/", "http://localhost/"] {
        let refused = fetch_with(private, body, "*/*", &mut b, &dns, &tr, dl).await;
        assert!(refused.is_err(), "{private}");
    }
    assert_eq!(tr.count(), 1);
    let moved = MockTr::new(vec![hop_st(
        StatusCode::TEMPORARY_REDIRECT,
        Some("https://p.example/b"),
    )]);
    let err = fetch_with("https://p.example/a", body, "*/*", &mut b, &dns, &moved, dl).await;
    assert_eq!(err.unwrap_err(), "A redirect after a POST is refused");
    assert_eq!(moved.count(), 1);
}
