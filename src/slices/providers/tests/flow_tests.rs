//! End-to-end provider handlers against process fixtures in an isolated
//! environment. No credentials, network access, Docker or live models.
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

const KIMI: &str = r#"
test "$KIMI_CODE_HOME" = "$HOME"
case "$1" in
  --input-type=module)
    test "$2" = -e
    test "$5" = --agent-file
    grep -Fq 'tools: []' "$6"
    grep -Fq 'subagents: []' "$6"
    test "$7" = --skills-dir
    test "$9" = --output-format
    test "${10}" = stream-json
    test "$#" = 10
    case "$*" in
      *"First question"*) exit 81;;
    esac
    env | grep -Fq 'First question' && exit 82 || true
    grep -q 'First question'
    echo '{"role":"meta","content":"omit"}'
    echo '{"role":"assistant","content":"Kimi answered"}'
    echo '{"role":"meta","content":"omit"}';;
  *)
    test "$2 $3 $4" = "login --region global"
    echo 'Opening browser for Kimi device login: https://www.kimi.ai/login?user_code=TEST-0001' >&2
    echo 'If the browser did not open, paste the URL above and enter code: TEST-0001' >&2
    mkdir "$HOME/credentials"
    printf 'saved' > "$HOME/credentials/mock";;
esac
"#;
const GOOGLE: &str = r#"
test "$AGY_CLI_DISABLE_AUTO_UPDATE" = true
case "$1 $2" in
  'login --no-browser')
    echo 'https://accounts.google.com/o/oauth2/auth?state=fixture'
    IFS= read -r reply
    test "$reply" = "test-code"
    echo ok > "$HOME/logged-in";;
  'login --status') test -s "$HOME/logged-in";;
  '--mode plan')
    test "$3" = --sandbox
    test "$4" = --disable-slash-commands
    test "${11}" = --print=
    grep -q 'First question'
    echo '{"event":"result","result":{"status":"success","response":"Antigravity answered","error":""}}';;
  *) exit 2;;
esac
"#;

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
async fn ask(state: &Shared, id: &str, agent: &str) -> String {
    let request = json!({"expectedProfile":id,"agentId":agent,"message":"First question"});
    let result =
        decoded(chat_reply(State(state.clone()), Body::from(request.to_string())).await).await;
    result["reply"].as_str().unwrap().into()
}
async fn linked(state: &Shared, kind: &str) -> String {
    let id = add(state, json!({"action":"add","kind":kind,"name":"Fixture"})).await;
    let ticket = json!({"expectedProfile":id,"attempt":"owner-0123456789"});
    let challenge = decoded(operate(state.clone(), ticket.clone(), Operation::Start).await).await;
    assert_eq!(challenge["status"], "waiting");
    if kind == "kimi" {
        assert_eq!(challenge["code"], "TEST-0001");
    } else {
        assert_eq!(challenge["method"], "antigravity");
        let mut body = ticket.clone();
        body["code"] = json!("test-code");
        decoded(operate(state.clone(), body, Operation::Confirm(String::new())).await).await;
    }
    timeout(Duration::from_secs(5), async {
        loop {
            let result =
                decoded(operate(state.clone(), ticket.clone(), Operation::Check).await).await;
            if result["status"] != "waiting" {
                assert_eq!(result["status"], "connected");
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    id
}

#[tokio::test]
async fn isolated_clients_and_attached_sessions() {
    const MARKER: &str = "HORNHOOF_MOCK_PROVIDERS_FLOW";
    let Some(root) = env::var_os(MARKER).map(PathBuf::from) else {
        let dir = staging::Scratch::create(&env::temp_dir()).unwrap();
        let temp = &dir.0;
        let current = std::thread::current().name().unwrap().to_string();
        let oc = runtime::tests::stub_launcher(temp, &runtime::tests::stub_filter_name(&current));
        let tm = runtime::tests::tmux_stub(temp);
        let output = std::process::Command::new(env::current_exe().unwrap())
            .arg("--exact")
            .arg(&current)
            .env_clear()
            .env(MARKER, temp)
            .env("HOME", temp)
            .env("TMPDIR", temp)
            .env("APP_DATA_DIR", temp.join("data"))
            .env("HORNHOOF_PRIVATE_DIR", temp.join("private"))
            .env("HORNHOOF_NODE_BIN", script(temp, "node", KIMI))
            .env("HORNHOOF_KIMI_JS", script(temp, "client.mjs", "exit 90"))
            .env("HORNHOOF_ANTIGRAVITY_BIN", script(temp, "google", GOOGLE))
            .env("HORNHOOF_OPENCODE_BIN", &oc)
            .env("HORNHOOF_TMUX_BIN", &tm)
            .env("HORNHOOF_CLAUDE_BIN", temp.join("unused"))
            .env("HORNHOOF_CODEX_BIN", temp.join("unused"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(temp.join("passed").exists());
        assert!(
            temp.join("paused-503").exists(),
            "the pause check never reached its 503"
        );
        return;
    };
    assert!(
        root.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".hh-claude-")
    );
    assert_eq!(profiles::data_root().unwrap(), root.join("data"));
    assert_eq!(profiles::private_root().unwrap(), root.join("private"));
    for (name, file) in [
        ("HORNHOOF_NODE_BIN", "node"),
        ("HORNHOOF_ANTIGRAVITY_BIN", "google"),
        ("HORNHOOF_OPENCODE_BIN", "opencode"),
        ("HORNHOOF_TMUX_BIN", "tmux"),
    ] {
        assert_eq!(env::var_os(name).unwrap(), root.join(file));
    }
    let release_wait = Arc::new(tokio::sync::Notify::new());
    let release_c = release_wait.clone();
    let delay_next = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let delay_c = delay_next.clone();
    let last_body = Arc::new(std::sync::Mutex::new(String::new()));
    let last_body_c = last_body.clone();
    let app: Shared = Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(
        Arc::new(move |req| {
            let release = release_c.clone();
            let delay = delay_c.clone();
            let last_body = last_body_c.clone();
            Box::pin(async move {
                if req
                    .auth_header
                    .as_ref()
                    .is_some_and(|(_, v)| v.contains("reject"))
                {
                    return Some(runtime::gateway::MockRes {
                        status: 401,
                        content_type: "application/json".into(),
                        chunks: vec![br#"{"error":"omit"}"#.to_vec()],
                    });
                }
                let text = if delay.swap(false, std::sync::atomic::Ordering::SeqCst) {
                    release.notified().await;
                    "same turn"
                } else {
                    let body = String::from_utf8_lossy(&req.body);
                    *last_body.lock().unwrap() = body.to_string();
                    if body.contains("Reply OK.") {
                        "OK"
                    } else {
                        "OpenCode answered"
                    }
                };
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": text}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        }),
    )));
    let kimi = linked(&app, "kimi").await;
    // Kimi and Antigravity work in their native TUIs now (see lane_tests.rs); here the profiles
    // only have to link.
    linked(&app, "antigravity").await;
    let denied = json!({"action":"add","kind":"glm","key":"reject","name":"No"});
    assert_eq!(
        profiles_change(State(app.clone()), None, Body::from(denied.to_string()))
            .await
            .status(),
        401
    );
    assert_eq!(
        profiles::list(&app.runtime).await.unwrap()["profiles"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let mut last = String::new();
    for mut body in [
        json!({"kind":"api","key":"test"}),
        json!({"kind":"glm","key":"test"}),
        json!({"kind":"custom_api","protocol":"anthropic","baseUrl":"https://example.test/api","model":"m","key":"test"}),
        json!({"kind":"local_model","protocol":"openai","baseUrl":"http://localhost:11434/v1","model":"m"}),
    ] {
        body["action"] = json!("add");
        body["name"] = json!("Fixture");
        last = add(&app, body).await;
        assert_eq!(ask(&app, &last, "mira").await, "OpenCode answered");
    }
    delay_next.store(true, std::sync::atomic::Ordering::SeqCst);
    let who = last.clone();
    let app2 = app.clone();
    let pending = tokio::spawn(async move { ask(&app2, &who, "waiting").await });
    timeout(Duration::from_secs(4), async {
        while !app.hub.busy(&last) {
            tokio::task::yield_now().await
        }
        while app.auth.try_lock().is_err() {
            tokio::task::yield_now().await
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    })
    .await
    .unwrap();
    release_wait.notify_one();
    assert_eq!(
        timeout(Duration::from_secs(5), pending)
            .await
            .unwrap()
            .unwrap(),
        "same turn"
    );
    let public = profiles::list(&app.runtime).await.unwrap();
    assert_eq!(public["profiles"].as_array().unwrap().len(), 6);
    assert!(!public.to_string().contains("example.test"));
    assert_eq!(
        public["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == last)
            .unwrap()["calls"],
        2
    );
    // Deleting a confirmed runtime profile erases it without touching siblings; main is protected.
    assert!(
        profiles_change(
            State(app.clone()),
            None,
            Body::from(json!({"action":"delete","id":"main"}).to_string())
        )
        .await
        .status()
        .is_server_error()
    );
    let after_del = decoded(
        profiles_change(
            State(app.clone()),
            None,
            Body::from(json!({"action":"delete","id":last}).to_string()),
        )
        .await,
    )
    .await;
    assert_eq!(after_del["profiles"].as_array().unwrap().len(), 5);
    assert!(
        !root
            .join("private/provider/local_model")
            .join(&last)
            .exists()
    );
    // Delegated select and add return the new view but never move the owner's saved active profile.
    let extra = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Extra"}),
    )
    .await;
    assert_eq!(profiles::target(None).unwrap().id, extra);
    // A chat asked during a company pause is answered with 503 `paused`; the model is not called and the
    // profile's counter does not move. (This process is the isolated one: the pause is only ours.)
    let calls_of = |list: &Value| {
        list["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == extra)
            .unwrap()["calls"]
            .clone()
    };
    let calls_before = calls_of(&profiles::list(&app.runtime).await.unwrap());
    let body_before = last_body.lock().unwrap().clone();
    pause::set(true);
    let asked = json!({"expectedProfile":extra,"agentId":"mira","message":"Second question","requestId":"paused-1"});
    let refused = chat_reply(State(app.clone()), Body::from(asked.to_string())).await;
    pause::set(false);
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    let refused: Value =
        serde_json::from_slice(&to_bytes(refused.into_body(), MAX_BODY).await.unwrap()).unwrap();
    assert_eq!(refused["code"], "paused");
    // Refused before the call: nothing began, so no `started` mark and the plain text.
    assert!(refused.get("started").is_none());
    assert_eq!(refused["error"], pause::REFUSED_MESSAGE);
    std::fs::write(root.join("paused-503"), []).unwrap();
    assert_eq!(
        *last_body.lock().unwrap(),
        body_before,
        "the model was called during the pause"
    );
    assert_eq!(
        calls_of(&profiles::list(&app.runtime).await.unwrap()),
        calls_before
    );
    let remote = || Some(axum::Extension(app_core::access::Delegated));
    let picked = decoded(
        profiles_change(
            State(app.clone()),
            remote(),
            Body::from(json!({"action":"select","id":kimi}).to_string()),
        )
        .await,
    )
    .await;
    assert_eq!(picked["active"], kimi);
    assert_eq!(profiles::target(None).unwrap().id, extra);
    let staged = decoded(
        profiles_change(
            State(app.clone()),
            remote(),
            Body::from(
                json!({"action":"add","kind":"api","key":"test","name":"Remote"}).to_string(),
            ),
        )
        .await,
    )
    .await;
    let fresh = staged["active"].as_str().unwrap().to_owned();
    assert!(fresh != kimi && fresh != extra);
    assert_eq!(profiles::target(None).unwrap().id, extra);
    let listed = profiles::list(&app.runtime).await.unwrap();
    assert_eq!(listed["active"], extra);
    assert!(
        listed["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == fresh)
    );
    // Scoped transcript hand-off across OpenCode profiles without duplicating same-lane history.
    let send_chat = |profile: &str, message: &str, history: Value| {
        let app = app.clone();
        let req = json!({
            "expectedProfile": profile,
            "agentId": "hugo",
            "message": message,
            "history": history,
        });
        async move {
            decoded(chat_reply(State(app), Body::from(req.to_string())).await).await["reply"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    let r1 = send_chat(&extra, "Control word ALBATROSS-42", json!([])).await;
    assert_eq!(r1, "OpenCode answered");
    let h1 = json!([
        {"role": "user", "text": "Control word ALBATROSS-42"},
        {"role": "assistant", "text": r1},
    ]);
    let r2 = send_chat(&extra, "Followup on extra", h1).await;
    assert_eq!(r2, "OpenCode answered");
    {
        let body = last_body.lock().unwrap().clone();
        assert!(body.contains("Followup on extra"));
        assert!(!body.contains("ALBATROSS-42"));
    }
    let h2 = json!([
        {"role": "user", "text": "Control word ALBATROSS-42"},
        {"role": "assistant", "text": "OpenCode answered"},
        {"role": "user", "text": "Followup on extra"},
        {"role": "assistant", "text": r2},
    ]);
    let r3 = send_chat(&fresh, "Recall word", h2).await;
    assert_eq!(r3, "OpenCode answered");
    {
        let body = last_body.lock().unwrap().clone();
        assert!(body.contains("ALBATROSS-42"));
        assert!(body.contains("Followup on extra"));
        assert!(body.contains("Recall word"));
    }
    let h3 = json!([
        {"role": "user", "text": "Control word ALBATROSS-42"},
        {"role": "assistant", "text": "OpenCode answered"},
        {"role": "user", "text": "Followup on extra"},
        {"role": "assistant", "text": "OpenCode answered"},
        {"role": "user", "text": "Recall word"},
        {"role": "assistant", "text": r3},
    ]);
    assert_eq!(
        send_chat(&extra, "Back on extra", h3).await,
        "OpenCode answered"
    );
    {
        let body = last_body.lock().unwrap().clone();
        assert!(body.contains("Recall word"));
        assert!(!body.contains("ALBATROSS-42"));
        assert!(body.contains("Back on extra"));
    }
    // F54: one-shot structured responseSchema only on local_model OpenAI; invalid rejected before charge.
    let local_oai = add(
        &app,
        json!({"action":"add","name":"LocalOai","kind":"local_model","protocol":"openai","baseUrl":"http://localhost:11434/v1","model":"qwen"}),
    )
    .await;
    let local_anth = add(
        &app,
        json!({"action":"add","name":"LocalAnth","kind":"local_model","protocol":"anthropic","baseUrl":"http://localhost:11434","model":"anth"}),
    )
    .await;
    let schema = json!({
        "type": "object",
        "properties": { "goal": { "type": "string", "minLength": 1, "maxLength": 60 } },
        "required": ["goal"],
        "additionalProperties": false
    });
    let bad_res = chat_reply(
        State(app.clone()),
        Body::from(
            json!({
                "expectedProfile": local_oai,
                "agentId": "hugo",
                "message": "Plan",
                "responseSchema": { "type": "object", "properties": { "x": { "$ref": "#" } }, "required": ["x"], "additionalProperties": false }
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(bad_res.status(), StatusCode::BAD_REQUEST);
    let calls_of = |list: &Value, id: &str| {
        list["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()["calls"]
            .as_u64()
            .unwrap()
    };
    assert_eq!(
        calls_of(&profiles::list(&app.runtime).await.unwrap(), &local_oai),
        0
    );
    // Valid schema on local_model/OpenAI injects response_format once; next plain turn has none.
    let structured_req = json!({"expectedProfile":local_oai,"agentId":"hugo","message":"Plan","responseSchema":schema});
    decoded(chat_reply(State(app.clone()), Body::from(structured_req.to_string())).await).await;
    let up1: Value = serde_json::from_str(&last_body.lock().unwrap()).unwrap();
    assert_eq!(up1["response_format"]["type"], "json_schema");
    assert_eq!(up1["response_format"]["json_schema"]["name"], "result");
    assert_eq!(up1["response_format"]["json_schema"]["strict"], true);
    assert_eq!(up1["response_format"]["json_schema"]["schema"], schema);
    assert_eq!(up1["temperature"], json!(0.1));
    assert!(
        up1["max_tokens"]
            .as_u64()
            .is_some_and(|n| (1..=2048).contains(&n))
    );
    assert!(up1.get("max_completion_tokens").is_none());
    assert_eq!(up1["stream"], true);

    assert_eq!(ask(&app, &local_oai, "hugo").await, "OpenCode answered");
    let up2: Value = serde_json::from_str(&last_body.lock().unwrap()).unwrap();
    assert!(up2.get("response_format").is_none());

    // Non-local_model (api) and Anthropic local_model never get response_format.
    for other_id in [&extra, &local_anth] {
        let req = json!({"expectedProfile":other_id,"agentId":"hugo","message":"Plan","responseSchema":schema});
        decoded(chat_reply(State(app.clone()), Body::from(req.to_string())).await).await;
        let up: Value = serde_json::from_str(&last_body.lock().unwrap()).unwrap();
        assert!(
            up.get("response_format").is_none(),
            "profile {other_id} must stay plain"
        );
    }
    fs::write(root.join("passed"), []).unwrap();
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

#[test]
fn native_turns_are_reserved_per_agent_and_provider() {
    let hub = console::Hub::default();
    let first = hub.reserve("p1", "anna").unwrap();
    assert!(hub.reserve("p1", "anna").is_err());
    assert!(hub.reserve("p1", "mira").is_ok());
    assert!(hub.reserve("p2", "anna").is_ok());
    first.begin("Visible");
    assert!(hub.busy("p1"));
    drop(first);
    assert!(!hub.busy("p1"));
}

#[test]
fn visible_text_redacts_secrets_and_tokens() {
    let secrets = [
        "secret-bearer-token-999",
        "sk-live-secret-123456",
        "tok-access-secret-777",
        "tok-refresh-secret-888",
        "auth-code-secret-555",
        "ABCD-9876",
        "secret-api-key-444",
    ];
    let redacted = console::visible(&format!(
        "Safe line\nBearer {}\n{}\naccess_token={}\nrefresh_token={}\noauth/authorize?{}\nuser_code={}\nx-api-key: {}\napi_key={}",
        secrets[0],
        secrets[1],
        secrets[2],
        secrets[3],
        secrets[4],
        secrets[5],
        secrets[6],
        secrets[6]
    ));
    assert!(redacted.contains("Safe line"));
    assert!(redacted.contains("[…]"));
    for secret in secrets {
        assert!(!redacted.contains(secret), "secret leaked: {secret}");
    }
}

#[tokio::test]
async fn a_running_call_beats_for_its_agent_and_returns_its_own_result() {
    let agent = "beat-agent-providers";
    let result = with_beat(Some(agent), Duration::from_millis(5), async {
        tokio::time::sleep(Duration::from_millis(80)).await;
        7
    })
    .await;
    assert_eq!(result, 7);
    let seen = app_core::activity::snapshot()
        .into_iter()
        .find(|s| s.source == app_core::activity::Source::Agent && s.subject == agent)
        .expect("a signal");
    assert_eq!(seen.state, app_core::activity::State::Progress);
    assert_eq!(with_beat(None, BEAT, async { 8 }).await, 8);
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
    // The text the inbox client tells it by (`CUT_IN_FLIGHT` in inbox/delivery.ts).
    assert!(pause::REFUSED_STARTED_MESSAGE.contains("Ход прерван"));
    let before = body_of(paused_response()).await;
    assert!(before.get("started").is_none());
}
