//! End-to-end provider handlers against process fixtures in an isolated
//! environment. No credentials, network access, Docker or live models.
use super::alone::clean_child;
use super::*;
use axum::body::to_bytes;
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::timeout;

fn script(root: &Path, name: &str, text: &str) -> PathBuf {
    let path = root.join(name);
    fs::write(&path, format!("#!/bin/sh\nset -eu\n{text}")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

async fn decoded(res: Response) -> Value {
    let status = res.status();
    let bytes = to_bytes(res.into_body(), MAX_BODY).await.unwrap();
    let result: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(status.is_success(), "status={status} response={result}");
    assert!(!result.to_string().contains("omit"));
    result
}
async fn add(state: &Shared, body: Value) -> String {
    let data =
        decoded(profiles_change(State(state.clone()), None, Body::from(body.to_string())).await)
            .await;
    data["active"].as_str().unwrap().into()
}
/// Runs the calling test again in a process of its own with the runtime's stand-ins (the stub OpenCode
/// launcher and the stub tmux) and every other CLI unusable: `None` in the parent, once the child passed;
/// in the child, the child's folder.
fn own_process(marker: &str) -> Option<PathBuf> {
    if let Some(root) = env::var_os(marker) {
        // A turn asks the stored crew who the officer is, and this child process has no catalog yet.
        super::super::ensure_catalog();
        return Some(PathBuf::from(root));
    }
    let dir = staging::Scratch::temporary().unwrap();
    let temp = &dir.0;
    let current = std::thread::current().name().unwrap().to_string();
    let oc = runtime::tests::stub_launcher(temp, &runtime::tests::stub_filter_name(&current));
    let tm = runtime::tests::tmux_stub(temp);
    clean_child(
        marker,
        temp,
        &[
            ("APP_DATA_DIR", temp.join("data")),
            ("HORNHOOF_PRIVATE_DIR", temp.join("private")),
            ("HORNHOOF_NODE_BIN", temp.join("unused")),
            ("HORNHOOF_KIMI_JS", temp.join("unused")),
            ("HORNHOOF_ANTIGRAVITY_BIN", temp.join("unused")),
            ("HORNHOOF_OPENCODE_BIN", oc),
            ("HORNHOOF_TMUX_BIN", tm),
            ("HORNHOOF_CLAUDE_BIN", temp.join("unused")),
            ("HORNHOOF_CODEX_BIN", temp.join("unused")),
        ],
    );
    None
}

#[test]
fn model_settings_are_scoped_and_do_not_overwrite_fixed_profiles() {
    let local = json!({"action":"add","name":"Own","kind":"local_model","protocol":"openai","model":"llm-25","baseUrl":"http://localhost:11434/v1"});
    assert!(validate_profile(&local).is_ok());
    let mut remote = local;
    remote["kind"] = json!("custom_api");
    remote["key"] = json!("test");
    assert!(validate_profile(&remote).is_err());
    for url in [
        "https://user:pass@example.test/",
        "https://example.test#other",
        "https://example.test/?other",
    ] {
        remote["baseUrl"] = json!(url);
        assert!(validate_profile(&remote).is_err());
    }
    remote["baseUrl"] = json!("https://example.test/api");
    assert!(validate_profile(&remote).is_ok());
    remote["kind"] = json!("glm");
    assert!(validate_profile(&remote).is_err());
}

async fn body_of(res: Response) -> Value {
    serde_json::from_slice(&to_bytes(res.into_body(), MAX_BODY).await.unwrap()).unwrap()
}

#[tokio::test]
async fn a_call_the_pause_cut_in_flight_is_marked_started_with_its_own_text() {
    let cut = paused_started_response();
    assert_eq!(cut.status(), StatusCode::SERVICE_UNAVAILABLE);
    let cut = body_of(cut).await;
    assert_eq!(cut["code"], pause::REFUSED_CODE);
    assert_eq!(cut["started"], true);
    assert_eq!(cut["error"], pause::REFUSED_STARTED_MESSAGE);
    let before = body_of(paused_response()).await;
    assert!(before.get("started").is_none());
}

/// A `codex_api` profile is saved by the rules of `api` without an OpenCode check (no request reaches its
/// provider), and the runtime never runs OpenCode for it (`call` refuses its chat and its lane, 400): Codex
/// runs its turns.
#[tokio::test]
async fn the_runtime_runs_no_opencode_for_a_codex_api_profile() {
    if own_process("HORNHOOF_MOCK_CODEX_PROFILE_NOT_SUPPORTED").is_none() {
        return;
    }
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let upstream_calls = Arc::new(AtomicUsize::new(0));
    let counted = upstream_calls.clone();
    let app: Shared = Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(
        Arc::new(move |_| {
            counted.fetch_add(1, SeqCst);
            Box::pin(async { None })
        }),
    )));
    // `codex_api`: saved by the rules of `api`, with no request to its provider (no OpenCode check).
    let id = add(
        &app,
        json!({"action":"add","kind":"codex_api","key":"test","name":"Codex"}),
    )
    .await;
    assert_eq!(upstream_calls.load(SeqCst), 0, "saving asked the provider");
    let target = profiles::target(Some(&id)).unwrap();
    assert_eq!(target.kind, "codex_api");
    for op in ["chat", "open"] {
        assert_eq!(
            app.runtime
                .call(&target, "mira", op, json!({ "prompt": "First question" }))
                .await
                .err(),
            Some(StatusCode::BAD_REQUEST),
            "{op}"
        );
    }
}

#[path = "other_machine_tests.rs"]
mod other_machine_tests;

#[path = "threshold_turn_tests.rs"]
mod threshold_turn_tests;

#[path = "fleet_lane_tests.rs"]
mod fleet_lane_tests;

#[path = "fleet_relay_tests.rs"]
mod fleet_relay_tests;

#[path = "fleet_chat_tests.rs"]
mod fleet_chat_tests;

/// No sign-in is asked about before a turn: a client whose check never answers holds none, and the profile
/// stays connected.
#[tokio::test]
async fn a_sign_in_check_that_never_answers_holds_no_turn() {
    const MARKER: &str = "HORNHOOF_SILENT_CHECK";
    if env::var_os(MARKER).is_none() {
        let dir = staging::Scratch::temporary().unwrap();
        let temp = &dir.0;
        let codex = script(
            temp,
            "codex",
            r#"case "$*" in *"login status"*) exec sleep 600;; *) kill -9 $$;; esac"#,
        );
        clean_child(
            MARKER,
            temp,
            &[
                ("APP_DATA_DIR", temp.join("data")),
                ("HORNHOOF_PRIVATE_DIR", temp.join("private")),
                ("HORNHOOF_CODEX_BIN", codex),
            ],
        );
        return;
    }
    super::super::ensure_catalog();
    profiles::set_connected("main", true).unwrap();
    let app: Shared = Arc::new(Bridge::default());
    let asked = json!({"expectedProfile":"main","message":"First question"});
    let turn = chat_reply(State(app), Body::from(asked.to_string()));
    let refused = timeout(Duration::from_secs(8), turn)
        .await
        .expect("the turn waited for the check");
    assert_eq!(refused.status(), StatusCode::BAD_GATEWAY);
    assert!(profiles::confirmed("main").is_ok());
}
