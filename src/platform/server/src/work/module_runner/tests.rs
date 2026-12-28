use super::{
    execute, execute_with_timeout,
    js::run_script,
    limits::{
        MAX_CONCURRENT_RUNS, MAX_INPUT_BYTES, MAX_OUTPUT_BYTES, MAX_SOURCE_BYTES, PAUSED_MESSAGE,
        TIMEOUT_MESSAGE,
    },
};
use crate::work::pause_test_guard;
use app_core::pause;
use serde_json::{Value, json};
use std::{fs, time::Duration};

#[test]
fn js_runs_arbitrary_calculation_and_returns_rich_or_primitive_json() {
    let snapshot = json!({
        "orders": [
            { "symbol": "ALPHA", "qty": 3, "price": 12.5 },
            { "symbol": "BETA", "qty": 2, "price": 5.0 }
        ],
        "feeBps": 10
    });
    let rich = run_script(
        r#"
        const rows = input.orders.map((o) => ({
            symbol: o.symbol,
            notional: o.qty * o.price,
        }));
        const total = rows.reduce((acc, r) => acc + r.notional, 0);
        return { summary: `Total ${total.toFixed(2)}`, rows };
        "#,
        &snapshot,
        Duration::from_secs(2),
    )
    .unwrap();
    assert_eq!(rich["summary"], "Total 47.50");
    assert_eq!(rich["rows"][0]["symbol"], "ALPHA");
    assert_eq!(rich["rows"][0]["notional"], 37.5);
    assert_eq!(rich["rows"][1]["notional"], 10.0);

    for (code, expected) in [
        ("return [1, 2, 3];", json!([1, 2, 3])),
        ("return 42;", json!(42)),
        ("return 'ok';", json!("ok")),
        ("return true;", json!(true)),
        ("return null;", Value::Null),
    ] {
        assert_eq!(
            run_script(code, &json!({}), Duration::from_secs(2)).unwrap(),
            expected
        );
    }
}

#[test]
fn js_reports_syntax_and_runtime_errors_safely() {
    let syntax = run_script("return (;", &json!({}), Duration::from_secs(2)).unwrap_err();
    assert!(syntax.contains("SyntaxError"), "{syntax}");

    let thrown = run_script(
        "throw new RangeError('bad value');",
        &json!({}),
        Duration::from_secs(2),
    )
    .unwrap_err();
    assert!(thrown.contains("RangeError"), "{thrown}");
    assert!(thrown.contains("bad value"), "{thrown}");

    let str_throw = run_script("throw 'boom';", &json!({}), Duration::from_secs(2)).unwrap_err();
    assert_eq!(str_throw, "boom");
}

#[test]
fn js_rejects_unserializable_return_values() {
    for code in [
        "return undefined;",
        "return () => 1;",
        "return Symbol('x');",
        "const a = {}; a.self = a; return a;",
        "return 123n;",
    ] {
        let err = run_script(code, &json!({}), Duration::from_secs(2)).unwrap_err();
        assert!(!err.is_empty(), "expected error for: {code}");
    }
}

fn assert_script_err_within(code: &str, timeout: Duration, max_elapsed: Duration) -> String {
    let start = std::time::Instant::now();
    let err = run_script(code, &json!({}), timeout).unwrap_err();
    assert!(start.elapsed() < max_elapsed, "took {:?}", start.elapsed());
    err
}

#[test]
fn js_interrupts_infinite_loop_stack_overflow_and_oom() {
    let loop_err = assert_script_err_within(
        "while (true) {}",
        Duration::from_millis(200),
        Duration::from_secs(2),
    );
    assert_eq!(loop_err, TIMEOUT_MESSAGE);

    let stack_err = run_script(
        "function f() { return f(); } return f();",
        &json!({}),
        Duration::from_secs(2),
    )
    .unwrap_err();
    assert!(
        stack_err.to_lowercase().contains("stack"),
        "unexpected stack error: {stack_err}"
    );

    let oom_err = run_script(
        "let a = []; while (true) { a.push('x'.repeat(1024 * 64)); }",
        &json!({}),
        Duration::from_secs(3),
    )
    .unwrap_err();
    assert!(!oom_err.is_empty());
}

#[test]
fn js_hides_host_and_network_globals_and_rejects_imports() {
    let globals = run_script(
        r#"
        return {
            std: typeof std,
            os: typeof os,
            process: typeof process,
            require: typeof require,
            fetch: typeof fetch,
            xhr: typeof XMLHttpRequest,
            ws: typeof WebSocket,
            fs: typeof fs,
            console: typeof console,
            print: typeof print,
            setTimeout: typeof setTimeout,
            setInterval: typeof setInterval,
        };
        "#,
        &json!({}),
        Duration::from_secs(2),
    )
    .unwrap();
    for key in [
        "std",
        "os",
        "process",
        "require",
        "fetch",
        "xhr",
        "ws",
        "fs",
        "console",
        "print",
        "setTimeout",
        "setInterval",
    ] {
        assert_eq!(globals[key], "undefined", "global leaked: {key}");
    }

    assert!(
        run_script(
            "import fs from 'fs'; return fs;",
            &json!({}),
            Duration::from_secs(2)
        )
        .is_err()
    );
}

#[test]
fn js_enforces_source_input_and_output_size_limits() {
    assert!(run_script("   \n\t ", &json!({}), Duration::from_secs(1)).is_err());

    let big_src = format!("return '{}';", "a".repeat(MAX_SOURCE_BYTES));
    assert!(run_script(&big_src, &json!({}), Duration::from_secs(1)).is_err());

    let big_input = json!({ "data": "b".repeat(MAX_INPUT_BYTES) });
    assert!(run_script("return 1;", &big_input, Duration::from_secs(1)).is_err());

    let big_out_script = format!("return 'x'.repeat({});", MAX_OUTPUT_BYTES + 10);
    assert!(run_script(&big_out_script, &json!({}), Duration::from_secs(2)).is_err());
}

#[tokio::test]
async fn subprocess_executes_script_and_recovers_after_killed_infinite_loop() {
    let _guard = pause_test_guard().await;
    let out = execute(
        "return { doubled: input.items.map(x => x * 2), tag: 'ok' };",
        &json!({ "items": [2, 5, 9] }),
    )
    .await
    .unwrap();
    assert_eq!(out, json!({ "doubled": [4, 10, 18], "tag": "ok" }));

    let start = std::time::Instant::now();
    let timeout_err =
        execute_with_timeout("while (true) {}", &json!({}), Duration::from_millis(250))
            .await
            .unwrap_err();
    assert_eq!(timeout_err, TIMEOUT_MESSAGE);
    assert!(start.elapsed() < Duration::from_secs(3));

    // Parent server process remains healthy immediately after killing a runaway worker.
    let recovery = execute("return input.n + 1;", &json!({ "n": 41 }))
        .await
        .unwrap();
    assert_eq!(recovery, json!(42));
}

#[tokio::test]
async fn subprocess_has_no_parent_env_and_does_not_touch_app_data_dir() {
    let _guard = pause_test_guard().await;
    let probe_dir = std::env::temp_dir().join(format!(
        "hornhoof-mr-probe-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&probe_dir);

    let prev_data_dir = std::env::var_os("APP_DATA_DIR");
    let prev_secret = std::env::var_os("HORNHOOF_SECRET_PROBE");
    // Serialized by pause_test_guard() across module_runner async tests.
    unsafe {
        std::env::set_var("APP_DATA_DIR", &probe_dir);
        std::env::set_var("HORNHOOF_SECRET_PROBE", "top-secret-value");
    }

    let result = execute(
        r#"
        return {
            hasProcess: typeof process !== 'undefined',
            hasOs: typeof os !== 'undefined',
            hasStd: typeof std !== 'undefined',
            hasRequire: typeof require !== 'undefined',
            ok: true,
        };
        "#,
        &json!({}),
    )
    .await;

    unsafe {
        match prev_data_dir {
            Some(v) => std::env::set_var("APP_DATA_DIR", v),
            None => std::env::remove_var("APP_DATA_DIR"),
        }
        match prev_secret {
            Some(v) => std::env::set_var("HORNHOOF_SECRET_PROBE", v),
            None => std::env::remove_var("HORNHOOF_SECRET_PROBE"),
        }
    }

    let value = result.unwrap();
    assert_eq!(
        value,
        json!({
            "hasProcess": false,
            "hasOs": false,
            "hasStd": false,
            "hasRequire": false,
            "ok": true,
        })
    );
    assert!(
        !probe_dir.exists(),
        "worker must not create APP_DATA_DIR or state/project.json"
    );
}

#[tokio::test]
async fn subprocess_refuses_when_paused_and_cancels_inflight_worker() {
    let _guard = pause_test_guard().await;

    pause::set(true);
    let refused = execute("return 1;", &json!({})).await.unwrap_err();
    assert_eq!(refused, PAUSED_MESSAGE);

    pause::set(false);
    let handle = tokio::spawn(async move {
        execute_with_timeout("while (true) {}", &json!({}), Duration::from_secs(10)).await
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    pause::set(true);

    let cancelled = handle.await.unwrap().unwrap_err();
    assert_eq!(cancelled, PAUSED_MESSAGE);
}

#[tokio::test]
async fn subprocess_blocks_local_and_metadata_urls_and_recovers() {
    let _guard = pause_test_guard().await;
    for target in [
        "http://127.0.0.1:80/",
        "http://1.1.1.1./",
        "http://127.0.0.1./",
        "http://[::1]/",
        "http://localhost/",
        "http://169.254.169.254/latest/meta-data/",
        "http://10.0.0.1/",
        "file:///etc/passwd",
    ] {
        for method in ["web.text", "web.json"] {
            let script = format!("return {method}({target:?});");
            let err = execute(&script, &json!({})).await.unwrap_err();
            assert!(
                err.contains("forbidden")
                    || err.contains("Only HTTP and HTTPS")
                    || err.contains("Invalid IP address format"),
                "expected policy refusal for {method}({target}), got: {err}"
            );
        }
        let ok = execute("return input.ok;", &json!({ "ok": true }))
            .await
            .unwrap();
        assert_eq!(ok, json!(true), "server must recover after {target}");
    }
}

#[tokio::test]
async fn subprocess_concurrency_limit_completes_and_releases_slots() {
    let _guard = pause_test_guard().await;
    let total = MAX_CONCURRENT_RUNS + 2;
    let mut handles = Vec::with_capacity(total);
    for i in 0..total {
        handles.push(tokio::spawn(async move {
            execute("return input.i * 10;", &json!({ "i": i })).await
        }));
    }
    for (i, handle) in handles.into_iter().enumerate() {
        let val = handle.await.unwrap().unwrap();
        assert_eq!(val, json!(i * 10));
    }
}

#[test]
fn js_handles_pending_and_infinite_async_promises_cleanly() {
    let pending_err = assert_script_err_within(
        "await new Promise(() => {}); return 1;",
        Duration::from_secs(2),
        Duration::from_secs(1),
    );
    assert!(pending_err.contains("Promise"), "{pending_err}");

    let loop_err = assert_script_err_within(
        "while (true) { await Promise.resolve(); }",
        Duration::from_millis(200),
        Duration::from_secs(2),
    );
    assert_eq!(loop_err, TIMEOUT_MESSAGE);
}

#[tokio::test]
async fn subprocess_executes_await_and_blocks_await_web_policy_urls() {
    let _guard = pause_test_guard().await;
    let out = execute(
        "const v = await Promise.resolve(input.n + 2); return { v };",
        &json!({ "n": 40 }),
    )
    .await
    .unwrap();
    assert_eq!(out, json!({ "v": 42 }));

    let err = execute(
        "return await web.json('http://169.254.169.254/latest/meta-data/');",
        &json!({}),
    )
    .await
    .unwrap_err();
    assert!(err.contains("forbidden"), "{err}");
}

#[test]
fn what_the_input_holds_is_there_under_its_own_name_too() {
    let input = serde_json::json!({ "tasks": [1, 2], "goals": "g" });
    let run =
        |source| super::js::run_script(source, &input, std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(
        run("return [tasks.length, goals];"),
        serde_json::json!([2, "g"])
    );
    // A module that names its own stays valid.
    assert_eq!(
        run("const tasks = input.tasks; return tasks;"),
        serde_json::json!([1, 2])
    );
}
