use super::{
    js::run_script_with_web,
    limits::{MAX_WEB_URL_BYTES, TIMEOUT_MESSAGE, WEB_TIMEOUT_MESSAGE},
    net_policy::{TargetHost, is_public_ipv6, validate_url},
    web::WebFetcher,
};
use serde_json::json;
use std::{cell::Cell, net::Ipv6Addr, rc::Rc, time::Duration};

struct StubWeb {
    routes: Vec<(&'static str, Result<&'static str, &'static str>)>,
    calls: Rc<Cell<usize>>,
}

impl StubWeb {
    fn new(
        routes: Vec<(&'static str, Result<&'static str, &'static str>)>,
    ) -> (Self, Rc<Cell<usize>>) {
        let calls = Rc::new(Cell::new(0));
        (
            Self {
                routes,
                calls: calls.clone(),
            },
            calls,
        )
    }
}

impl WebFetcher for StubWeb {
    fn fetch_text(
        &mut self,
        url: &str,
        body: Option<&str>,
        _accept: &str,
    ) -> Result<String, String> {
        self.calls.set(self.calls.get() + 1);
        if let Some(body) = body {
            return Ok(body.to_owned());
        }
        self.routes
            .iter()
            .find(|(k, _)| *k == url)
            .map(|(_, v)| v.map(str::to_owned).map_err(str::to_owned))
            .unwrap_or_else(|| Err("blocked".into()))
    }
}

#[test]
fn js_web_api_handles_sync_and_async_await_without_double_execution() {
    let (qwen_stub, qwen_calls) = StubWeb::new(vec![(
        "https://www.rfc-editor.org/rfc/rfc8259.json",
        Ok(r#"{"page_count":16}"#),
    )]);
    let qwen_out = run_script_with_web(
        r#"
        const response = await web.json('https://www.rfc-editor.org/rfc/rfc8259.json');
        const pages = response.page_count || 0;
        return { summary: 'ok', rows: [{ label: 'Reading time', value: pages * 5 }] };
        "#,
        &json!({}),
        Duration::from_secs(2),
        Box::new(qwen_stub),
    )
    .unwrap();
    assert_eq!(qwen_calls.get(), 1, "web.json must be called exactly once");
    assert_eq!(qwen_out["summary"], "ok");
    assert_eq!(qwen_out["rows"][0]["value"], 80);

    let (text_stub, text_calls) = StubWeb::new(vec![("https://a.example/note.txt", Ok("hello"))]);
    assert_eq!(
        run_script_with_web(
            "return await web.text('https://a.example/note.txt');",
            &json!({}),
            Duration::from_secs(2),
            Box::new(text_stub),
        )
        .unwrap(),
        json!("hello")
    );
    assert_eq!(text_calls.get(), 1);
}

#[test]
fn js_web_api_handles_json_text_freeze_and_distinguishes_timeouts() {
    let (fetcher, _) = StubWeb::new(vec![
        ("https://a.example/data.json", Ok(r#"{"price":12.5}"#)),
        ("https://a.example/note.txt", Ok("hello")),
        ("https://a.example/bad.json", Ok("{broken")),
        ("https://a.example/fail", Err("HTTP error 500")),
        ("https://a.example/slow", Err(WEB_TIMEOUT_MESSAGE)),
    ]);
    let out = run_script_with_web(
        r#"
        const data = web.json('https://a.example/data.json');
        const note = web.text('https://a.example/note.txt');
        let caught = '', badJson = '', badArg = '', webTimeout = '', asyncFail = '', asyncSlow = '', frozen = false;
        try { web.text('https://a.example/fail'); } catch (e) { caught = e.message; }
        try { await web.json('https://a.example/fail'); } catch (e) { asyncFail = e.message; }
        try { web.json('https://a.example/bad.json'); } catch (e) { badJson = e.message; }
        try { web.text(123); } catch (e) { badArg = e.message; }
        try { web.text('https://a.example/slow'); } catch (e) { webTimeout = e.message; }
        try { await web.json('https://a.example/slow'); } catch (e) { asyncSlow = e.message; }
        try { web.text = () => 'hack'; } catch (e) { frozen = true; }
        return { doubled: data.price * 2, note, caught, asyncFail, badJson, badArg, webTimeout, asyncSlow, frozen };
        "#,
        &json!({}),
        Duration::from_secs(2),
        Box::new(fetcher),
    )
    .unwrap();
    assert_eq!(out["doubled"], 25.0);
    assert_eq!(out["note"], "hello");
    assert!(out["caught"].as_str().unwrap().contains("500"));
    assert!(out["asyncFail"].as_str().unwrap().contains("500"));
    assert!(out["badJson"].as_str().unwrap().contains("JSON"));
    assert!(out["badArg"].as_str().unwrap().contains("URL"));
    assert_eq!(out["webTimeout"], WEB_TIMEOUT_MESSAGE);
    assert_eq!(out["asyncSlow"], WEB_TIMEOUT_MESSAGE);
    assert_eq!(out["frozen"], true);

    let (hard_timeout, _) = StubWeb::new(vec![("https://slow.example/", Err(TIMEOUT_MESSAGE))]);
    let err = run_script_with_web(
        "try { await web.json('https://slow.example/'); } catch (e) { return 'swallowed'; }",
        &json!({}),
        Duration::from_secs(2),
        Box::new(hard_timeout),
    )
    .unwrap_err();
    assert_eq!(err, TIMEOUT_MESSAGE);
}

#[test]
fn net_policy_allows_public_and_blocks_private_obfuscated_and_non_http_urls() {
    for allowed in [
        "https://example.com/data.json",
        "http://93.184.216.34/info",
        "https://[2606:2800:220:1:248:1893:25c8:1946]/",
        "https://[64:ff9b::101:101]/dns-query",
    ] {
        assert!(validate_url(allowed).is_ok(), "should allow {allowed}");
    }
    assert!(is_public_ipv6(
        "64:ff9b::101:101".parse::<Ipv6Addr>().unwrap()
    ));

    for url in [
        "http://0.0.0.0/",
        "http://10.0.0.1/",
        "http://100.64.0.1/",
        "http://127.0.0.1/",
        "http://169.254.169.254/latest/meta-data/",
        "http://172.16.0.1/",
        "http://192.168.1.1/",
        "http://192.0.2.1/",
        "http://198.18.0.1/",
        "http://224.0.0.1/",
        "http://255.255.255.255/",
        "http://2130706433/",
        "http://0x7f000001/",
        "http://0177.0.0.1/",
        "http://127.1/",
        "http://[::]/",
        "http://[::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://[::ffff:169.254.169.254]/",
        "http://[64:ff9b::127.0.0.1]/",
        "http://[64:ff9b::169.254.169.254]/",
        "http://[64:ff9b:1::1]/",
        "http://[fc00::1]/",
        "http://[fd12::1]/",
        "http://[fe80::1]/",
        "http://[ff02::1]/",
        "http://[2001:db8::1]/",
        "http://[2002:7f00:1::1]/",
        "http://1.1.1.1./",
        "http://127.0.0.1./",
        "http://localhost/",
        "http://localhost./",
        "http://sub.localhost/",
        "http://box.local/",
        "http://svc.internal/",
        "http://metadata.google.internal/",
        "file:///etc/passwd",
        "ftp://example.com/",
        "https://user:pass@example.com/",
        "https://example.com:0/",
        "https://example.com/\r\nX-Injected: 1",
    ] {
        assert!(validate_url(url).is_err(), "should block {url}");
    }
    let too_long = format!("https://example.com/{}", "a".repeat(MAX_WEB_URL_BYTES));
    assert!(validate_url(&too_long).is_err());
    assert_eq!(
        validate_url("https://EXAMPLE.COM./path").unwrap().host,
        TargetHost::Domain("example.com".into())
    );
}

#[test]
fn a_second_argument_is_the_body_of_a_post() {
    let (stub, _) = StubWeb::new(vec![]);
    // The stub answers a POST with its own body.
    let out = run_script_with_web(
        r#"
        const made = await web.json('https://p.example/info', { type: 'allMids' });
        const said = await web.text('https://p.example/info', '{"a":1}');
        return { summary: made.type, rows: [{ label: 'said', value: said }] };
        "#,
        &json!({}),
        Duration::from_secs(2),
        Box::new(stub),
    )
    .unwrap();
    assert_eq!(out["summary"], "allMids");
    assert_eq!(out["rows"][0]["value"], r#"{"a":1}"#);
}
