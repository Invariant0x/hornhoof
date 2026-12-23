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
    let data = decoded(
        profiles_change(
            State(state.clone()),
            None,
            None,
            Body::from(body.to_string()),
        )
        .await,
    )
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
    let challenge =
        decoded(operate(state.clone(), ticket.clone(), Operation::Start, false).await).await;
    assert_eq!(challenge["status"], "waiting");
    if kind == "kimi" {
        assert_eq!(challenge["code"], "TEST-0001");
    } else {
        assert_eq!(challenge["method"], "antigravity");
        let mut body = ticket.clone();
        body["code"] = json!("test-code");
        decoded(
            operate(
                state.clone(),
                body,
                Operation::Confirm(String::new()),
                false,
            )
            .await,
        )
        .await;
    }
    timeout(Duration::from_secs(5), async {
        loop {
            let result =
                decoded(operate(state.clone(), ticket.clone(), Operation::Check, false).await)
                    .await;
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

/// The calls charged to the profile `id`.
async fn charged_to(app: &Shared, id: &str) -> Value {
    profiles::list(&app.runtime).await.unwrap()["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == json!(id))
        .unwrap()["calls"]
        .clone()
}

/// Runs the calling test again in a process of its own with the runtime's stand-ins (the stub OpenCode
/// launcher and the stub tmux) and every other CLI unusable: `None` in the parent, once the child passed
/// and said so (`passed` in its folder); in the child, the child's folder.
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
    let output = std::process::Command::new(env::current_exe().unwrap())
        .arg("--exact")
        .arg(&current)
        .env_clear()
        .env(marker, temp)
        .env("HOME", temp)
        .env("TMPDIR", temp)
        .env("APP_DATA_DIR", temp.join("data"))
        .env("HORNHOOF_PRIVATE_DIR", temp.join("private"))
        .env("HORNHOOF_NODE_BIN", temp.join("unused"))
        .env("HORNHOOF_KIMI_JS", temp.join("unused"))
        .env("HORNHOOF_ANTIGRAVITY_BIN", temp.join("unused"))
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
    None
}

#[tokio::test]
async fn isolated_clients_and_attached_sessions() {
    const MARKER: &str = "HORNHOOF_MOCK_PROVIDERS_FLOW";
    let Some(root) = env::var_os(MARKER).map(PathBuf::from) else {
        let dir = staging::Scratch::temporary().unwrap();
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
    // This child process has its own start and does not pass through `own_process`.
    super::super::ensure_catalog();
    assert!(
        root.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".hh-claude-")
    );
    let granted = super::super::resources();
    assert_eq!(
        granted.dir("data").unwrap().path(),
        root.join("data").join("provider")
    );
    assert_eq!(
        granted.dir("private").unwrap().path(),
        root.join("private").join("provider")
    );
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
        profiles_change(
            State(app.clone()),
            None,
            None,
            Body::from(denied.to_string())
        )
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
        while app.removal.try_write().is_err() {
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
    let lent = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Lent"}),
    )
    .await;
    let extra = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Extra"}),
    )
    .await;
    assert_eq!(profiles::target(None).unwrap().id, extra);
    // A delegated sign-in goes into the profile it names and leaves the selection; the screen's own, into the selected one.
    for (delegated, expected) in [(true, StatusCode::OK), (false, StatusCode::CONFLICT)] {
        let body = json!({"expectedProfile":lent,"attempt":"a".repeat(32)});
        let answered = start_login(
            State(app.clone()),
            delegated.then_some(axum::Extension(app_core::access::Delegated)),
            Body::from(body.to_string()),
        )
        .await;
        assert_eq!(answered.status(), expected);
        assert_eq!(profiles::target(None).unwrap().id, extra);
    }
    // F98: the sign-in of a profile goes out and comes in by the signed order alone, and the selection stays.
    let order = |body: Value, delegated: bool| {
        profiles_change(
            State(app.clone()),
            delegated.then_some(axum::Extension(app_core::access::Delegated)),
            None,
            Body::from(body.to_string()),
        )
    };
    let take = json!({"action":"take","id":lent});
    assert_eq!(
        order(take.clone(), false).await.status(),
        StatusCode::FORBIDDEN
    );
    let mut taken = decoded(order(take, true).await).await;
    assert_eq!(taken["settings"]["key"], "test");
    (taken["action"], taken["id"]) = (json!("put"), json!("pab1"));
    assert_eq!(
        order(taken.clone(), false).await.status(),
        StatusCode::FORBIDDEN
    );
    for _ in 0..2 {
        assert_eq!(order(taken.clone(), true).await.status(), StatusCode::OK);
    }
    let listed = profiles::list(&app.runtime).await.unwrap();
    let copies = listed["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["id"] == "pab1");
    assert_eq!(copies.count(), 1, "a repeat writes the same profile");
    assert_eq!(profiles::target(None).unwrap().id, extra);
    // A key is asked of its provider from the new computer: one it refuses does not stay there.
    let refused = json!({"action":"put","id":"pab4","kind":"glm","name":"Refused",
        "settings":{"protocol":"anthropic","baseUrl":"","model":"","key":"reject"}});
    let answered = order(refused, true).await;
    assert_eq!(answered.status(), StatusCode::CONFLICT);
    let told = to_bytes(answered.into_body(), MAX_BODY).await.unwrap();
    assert!(String::from_utf8_lossy(&told).contains("key-refused"));
    assert!(!root.join("private/provider/glm/pab4").exists());
    let dropped = order(json!({"action":"drop","id":"pab1"}), true).await;
    assert_eq!(dropped.status(), StatusCode::OK);
    assert!(!root.join("private/provider/api/pab1").exists());
    // The server of the fleet releases a profile of this machine too; further on the profiles are counted.
    let removed = json!({"action":"delete","id":lent});
    let answered = profiles_change(
        State(app.clone()),
        Some(axum::Extension(app_core::access::Delegated)),
        None,
        Body::from(removed.to_string()),
    )
    .await;
    assert_eq!(answered.status(), StatusCode::OK);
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
            None,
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
            None,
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

/// The captain (R6) with F65 (T1): a reviewer's turn without its packet, end to end through chat_reply on a
/// real profile (the fixture above: an `api` profile, the stub launcher, the model's answer through the
/// runtime's test upstream, which counts every call): with a packet too
/// large, 409 review_refused with the reason; the model is never called and no CLI session is opened for
/// the agent; the profile's calls are not charged and nothing ran is recorded; a repeat of the same
/// requestId is refused again (no reply was kept); the record of the reviewer's earlier turn with its
/// packet stays the fact; the agent is not left working. F65 K0: the order is refusal, charge, record
/// (F1), model. A turn with its packet whose record cannot be written is 503 and, charged before its record,
/// counted; one over the profile's limit is 429 and leaves no record; a second one while the first holds the
/// reservation is 409 and leaves nothing (a pin, F65). The next plain turn of that agent
/// on that profile runs (the turn's reservation was freed) and is charged.
#[tokio::test]
async fn a_refused_reviewers_turn_reaches_no_model_and_is_not_charged() {
    let Some(root) = own_process("HORNHOOF_MOCK_REVIEW_REFUSED") else {
        return;
    };
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    // Every call of the model (not the profile's own check when it is added).
    let model_calls = Arc::new(AtomicUsize::new(0));
    let counted = model_calls.clone();
    let crew = Arc::new(std::sync::Mutex::new(Value::Null));
    let crew_now = crew.clone();
    /// task-copies: t-built has its packet, any other task's is too large.
    fn too_large(
        _: &app_core::access::Principal,
        op: &str,
        input: Value,
    ) -> Result<Value, app_platform::operations::OperationError> {
        assert_eq!(op, "review_packet");
        if input["taskId"] == "t-built" {
            return Ok(json!({
                "outcome": "built",
                "commit": "c".repeat(40),
                "mergeBase": "b".repeat(40),
                "packet": "Review packet\ntask: t-built\n+x\n",
                "packetSha256": "d".repeat(64),
            }));
        }
        Ok(json!({ "outcome": "too_large" }))
    }
    let app: Shared = Arc::new(Bridge {
        crew: mirror::Crew(Arc::new(move || Some(crew_now.lock().unwrap().clone()))),
        copies: task_copy::Copies {
            call: too_large,
            ..task_copy::Copies::default()
        },
        ..Bridge::with_runtime(runtime::Runtime::with_test_mock(Arc::new(move |req| {
            let counted = counted.clone();
            Box::pin(async move {
                if !String::from_utf8_lossy(&req.body).contains("Reply OK.") {
                    counted.fetch_add(1, SeqCst);
                }
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OpenCode answered"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        })))
    });
    let id = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Fixture"}),
    )
    .await;
    *crew.lock().unwrap() = json!({
        "members": [{"id": "rev", "kind": "agent", "subscriptionId": "s1"}],
        "subscriptions": [
            {"id": "s1", "provider": "OpenAI", "machineId": "local", "profileId": id, "enabled": true}
        ]
    });
    // The reviewer's earlier turn of t1 carried its packet: its record is the fact.
    let providers = app_platform::storage::Store::current()
        .for_slice("shared/providers")
        .unwrap();
    let earlier = reviewed::ForTurn {
        agent: "rev".into(),
        task: "t1".into(),
        status: "carried",
        carried: Some(reviewed::Carried {
            commit: "c".repeat(40),
            merge_base: "b".repeat(40),
            sha256: "a".repeat(64),
            redacted: 0,
        }),
    };
    let crew_value = crew.lock().unwrap().clone();
    reviewed::keep(
        &providers,
        reviewed::of_turn(&crew_value, &id, &earlier, 7).unwrap(),
    )
    .unwrap();
    let fact = || {
        reviewed::read(
            &providers,
            &app_platform::facts::PacketQuery {
                agent_id: "rev".into(),
                subscription_id: "s1".into(),
                task_id: "t1".into(),
                since: 0,
            },
        )
        .map(|p| (p.packet_sha256, p.at))
    };
    assert_eq!(fact(), Some(("a".repeat(64), 7)));

    let ran = || {
        providers
            .read_json::<Value>("state/providers.ran.json")
            .ok()
            .flatten()
    };
    let (calls_before, charged_before, ran_before) =
        (model_calls.load(SeqCst), charged_to(&app, &id).await, ran());
    let review = |request_id: &str| {
        json!({
            "expectedProfile": id, "agentId": "rev", "message": "Review the task",
            "taskId": "t1", "taskTurn": "review", "requestId": request_id,
        })
    };
    let refused = |request: Value| {
        let app = app.clone();
        async move {
            let res = chat_reply(State(app), Body::from(request.to_string())).await;
            let status = res.status();
            let bytes = to_bytes(res.into_body(), MAX_BODY).await.unwrap();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap())
        }
    };
    {
        let (request_id, reason, settings) = ("rv-too-large", "too_large", Value::Null);
        for attempt in ["first", "repeat"] {
            let (status, body) = refused(review(request_id)).await;
            assert_eq!(status, StatusCode::CONFLICT, "{reason} {attempt}: {body}");
            assert_eq!(
                (&body["code"], &body["reason"], &body["settings"]),
                (&json!("review_refused"), &json!(reason), &settings),
                "{reason} {attempt}: {body}"
            );
            assert!(body.get("reply").is_none(), "{body}");
        }
    }
    // Liza (R6, 1): a turn with its packet whose record (F1) cannot be written does not start: 503, no
    // model. The fixture's platform holds no crew document, so the record of this reviewer's turn cannot
    // be written.
    assert!(
        reviewed::record(&id, &earlier).is_err(),
        "the record could be written here"
    );
    let mut unrecorded = review("rv-unrecorded");
    unrecorded["taskId"] = json!("t-built");
    let (status, body) = refused(unrecorded).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(
        (&body["code"], &body["reason"]),
        (
            &json!("review_unavailable"),
            &json!("packet_facts_unavailable")
        ),
        "{body}"
    );
    assert_eq!(
        model_calls.load(SeqCst),
        calls_before,
        "the model was called"
    );
    let target = profiles::target(Some(id.as_str())).unwrap();
    assert!(
        !app.runtime.has_room_for_test(&target, "rev").await,
        "a CLI session was opened for the refused reviewer"
    );
    // K0: charged before its record (the lesser harm); the refused ones (409) were not.
    assert_eq!(
        charged_to(&app, &id).await,
        json!(charged_before.as_u64().unwrap() + 1),
        "a refused turn was charged, or the unrecorded one was not"
    );
    assert_eq!(ran(), ran_before, "a refused turn recorded what ran");
    let limit = |n: Value| {
        let app = app.clone();
        let id = id.clone();
        async move {
            let body = json!({"action": "limit", "id": id, "limit": n});
            let res = profiles_change(State(app), None, None, Body::from(body.to_string())).await;
            assert_eq!(res.status(), StatusCode::OK);
        }
    };
    // F65 K0: the order is refusal, charge, record (F1), model. A turn refused by the profile's limit
    // (429) writes no record, so no packet stands recorded that no model saw.
    let charged_now = charged_to(&app, &id).await;
    limit(charged_now.clone()).await;
    let mut over = review("rv-over-limit");
    over["taskId"] = json!("t-built");
    let res = chat_reply(State(app.clone()), Body::from(over.to_string())).await;
    assert_eq!(
        res.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "the record was tried before the limit"
    );
    assert_eq!(charged_to(&app, &id).await, charged_now);
    assert_eq!(
        model_calls.load(SeqCst),
        calls_before,
        "the model was called"
    );
    assert_eq!(
        fact(),
        Some(("a".repeat(64), 7)),
        "a refused turn left a record"
    );
    limit(json!(0)).await;
    // F65 (a pin): a second turn of the same reviewer on the same profile while one is running (its
    // reservation held) is 409 before anything else: no packet built, no record, nothing ran, no model.
    // Were the reservation ever moved below the record, two turns at once could leave a turn on P0
    // answering after the other recorded P1; this fails first.
    let reviewed_file = || {
        providers
            .read_json::<Value>("state/providers.reviewed.json")
            .ok()
            .flatten()
    };
    let (reviewed_before, ran_held) = (reviewed_file(), ran());
    let Ok(running) = app.hub.reserve(&id, "rev") else {
        panic!("the reviewer's turn could not be held running");
    };
    let mut second = review("rv-second");
    second["taskId"] = json!("t-built");
    let res = chat_reply(State(app.clone()), Body::from(second.to_string())).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    drop(running);
    assert_eq!(
        reviewed_file(),
        reviewed_before,
        "the second turn wrote a record"
    );
    assert_eq!(ran(), ran_held, "the second turn recorded what ran");
    assert_eq!(
        model_calls.load(SeqCst),
        calls_before,
        "the model was called"
    );
    assert_eq!(charged_to(&app, &id).await, charged_now);
    assert_eq!(
        fact(),
        Some(("a".repeat(64), 7)),
        "the earlier turn's record was replaced"
    );
    let working = app_core::activity::snapshot().into_iter().any(|s| {
        s.source == app_core::activity::Source::Agent
            && s.subject == "rev"
            && s.state == app_core::activity::State::Working
    });
    assert!(!working, "the refused reviewer was left working");

    // The next plain turn of that agent on that profile runs, and is the one called and charged.
    assert_eq!(ask(&app, &id, "rev").await, "OpenCode answered");
    assert!(model_calls.load(SeqCst) > calls_before);
    assert_ne!(charged_to(&app, &id).await, charged_before);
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

/// F65 H1, H2 (pins of the hook-up): on a profile of an OpenCode runtime (`api`) only a task's work turn
/// with a repository goes to a task's lane. A task without a repository runs through the runtime as before
/// (its upstream once more) and makes no task's lane; so does a reviewer's turn with its packet (at
/// `chat::reply`: the route's record F1 needs a crew document this fixture cannot write). A reviewer's turn
/// refused (no packet) reaches no model and makes no lane either.
#[tokio::test]
async fn an_api_profiles_turn_without_a_repository_or_for_review_runs_through_the_runtime() {
    let Some(root) = own_process("HORNHOOF_MOCK_API_NO_LANE") else {
        return;
    };
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let model_calls = Arc::new(AtomicUsize::new(0));
    let counted = model_calls.clone();
    /// task-copies: no task has a repository, and no packet is built.
    fn plain(
        _: &app_core::access::Principal,
        op: &str,
        _: Value,
    ) -> Result<Value, app_platform::operations::OperationError> {
        match op {
            "path_of" => Ok(json!({ "outcome": "none" })),
            "review_packet" => Ok(json!({ "outcome": "too_large" })),
            other => panic!("task-copies was asked for {other}"),
        }
    }
    let crew = Arc::new(std::sync::Mutex::new(Value::Null));
    let crew_now = crew.clone();
    let app: Shared = Arc::new(Bridge {
        crew: mirror::Crew(Arc::new(move || Some(crew_now.lock().unwrap().clone()))),
        copies: task_copy::Copies {
            path_of: plain,
            call: plain,
            ..task_copy::Copies::default()
        },
        ..Bridge::with_runtime(runtime::Runtime::with_test_mock(Arc::new(move |req| {
            let counted = counted.clone();
            Box::pin(async move {
                if !String::from_utf8_lossy(&req.body).contains("Reply OK.") {
                    counted.fetch_add(1, SeqCst);
                }
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OpenCode answered"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        })))
    });
    let id = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Fixture"}),
    )
    .await;
    *crew.lock().unwrap() = json!({
        "members": [{"id": "rev", "kind": "agent", "subscriptionId": "s1"}],
        "subscriptions": [
            {"id": "s1", "provider": "OpenAI", "machineId": "local", "profileId": id, "enabled": true}
        ]
    });
    let no_lane = |task: &'static str| {
        let (app, id) = (app.clone(), id.clone());
        async move {
            app.lanes
                .get_task(&id, "rev", lane::Cli::OpenCode, task)
                .await
                .is_none()
        }
    };

    // H1: the executor's turn on a task without a repository: the runtime answers, no lane.
    let before = model_calls.load(SeqCst);
    let work = json!({
        "expectedProfile": id, "agentId": "rev", "message": "First question",
        "taskId": "t-plain", "taskTurn": "work",
    });
    let answer = decoded(chat_reply(State(app.clone()), Body::from(work.to_string())).await).await;
    assert_eq!(answer["reply"], "OpenCode answered", "{answer}");
    assert_eq!(model_calls.load(SeqCst), before + 1);
    assert!(
        no_lane("t-plain").await,
        "a task without a repository got a lane"
    );

    // H2: a reviewer's turn without a packet: refused, no model, no lane.
    let before = model_calls.load(SeqCst);
    let review = json!({
        "expectedProfile": id, "agentId": "rev", "message": "Review the task",
        "taskId": "t1", "taskTurn": "review", "requestId": "h2-refused",
    });
    let res = chat_reply(State(app.clone()), Body::from(review.to_string())).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let bytes = to_bytes(res.into_body(), MAX_BODY).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["code"], "review_refused", "{body}");
    assert_eq!(model_calls.load(SeqCst), before, "the model was called");
    assert!(no_lane("t1").await, "a refused reviewer got a lane");

    // H2: a reviewer's turn with its packet (as chat_turn hands it on): the runtime answers, no lane.
    let target = profiles::target(Some(id.as_str())).unwrap();
    let turn = app.hub.reserve(&id, "rev").ok().unwrap();
    let carried = json!({
        "agentId": "rev", "message": "Review the task\n\nReview packet\n+x\n",
        "taskId": "t1", "taskTurn": "review",
    });
    let reply = chat::reply(
        &target,
        carried,
        &app.runtime,
        &app.codex,
        &app.lanes,
        &turn,
        (None, &mut |_| Ok(())),
    )
    .await;
    drop(turn);
    assert_eq!(reply, Ok("OpenCode answered".to_owned()));
    assert_eq!(model_calls.load(SeqCst), before + 1);
    assert!(no_lane("t1").await, "a reviewer got a task's lane");
    fs::write(root.join("passed"), []).unwrap();
}

/// F65, the rest of H3 (Liza): a task's work turn on an OpenCode runtime's profile whose lane can have no
/// gateway is refused (409 `opencode_task_unavailable`) before it is held, charged or its copy opened: a
/// failure must not cost what is paid for. The profile's calls stay as they were and the upstream is not
/// reached. A refusal found only when the lane starts (a race) is the second layer, in `chat::reply`.
#[tokio::test]
async fn a_task_turn_whose_lane_has_no_gateway_is_refused_before_it_is_charged() {
    let Some(root) = own_process("HORNHOOF_MOCK_NO_GATEWAY_UNCHARGED") else {
        return;
    };
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let model_calls = Arc::new(AtomicUsize::new(0));
    let counted = model_calls.clone();
    /// task-copies: every task has its ready copy.
    fn ready(
        _: &app_core::access::Principal,
        op: &str,
        input: Value,
    ) -> Result<Value, app_platform::operations::OperationError> {
        assert_eq!(op, "path_of");
        let task = input["taskId"].as_str().unwrap_or_default();
        Ok(json!({ "outcome": "ready", "branch": format!("task-{task}") }))
    }
    /// task-copies' `open_copy`: a folder of this process, lent.
    fn lend(
        _: &app_core::access::Principal,
        op: &str,
        _: Value,
    ) -> Result<super::super::Lent, app_platform::operations::OperationError> {
        assert_eq!(op, "open_copy");
        static SCENE: std::sync::OnceLock<super::super::TempDir> = std::sync::OnceLock::new();
        let scene = SCENE.get_or_init(|| {
            let scene = super::super::resources().temp("h3-lent").unwrap();
            scene.sub_create("copy", 0o700).unwrap();
            scene
        });
        scene
            .lend("copy")
            .map_err(|_| app_platform::operations::OperationError::Internal)
    }
    let app: Shared = Arc::new(Bridge {
        copies: task_copy::Copies {
            path_of: ready,
            open: lend,
            call: ready,
        },
        // The lane of a task can have no gateway (its seam answers none).
        lanes: lane::Lanes::over_gateways(Arc::new(|_: &profiles::Target, _: &str| {
            Box::pin(async { None })
        })),
        ..Bridge::with_runtime(runtime::Runtime::with_test_mock(Arc::new(move |req| {
            let counted = counted.clone();
            Box::pin(async move {
                if !String::from_utf8_lossy(&req.body).contains("Reply OK.") {
                    counted.fetch_add(1, SeqCst);
                }
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OpenCode answered"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        })))
    });
    let id = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Fixture"}),
    )
    .await;
    let (charged_before, calls_before) = (charged_to(&app, &id).await, model_calls.load(SeqCst));
    let work = json!({
        "expectedProfile": id, "agentId": "mira", "message": "First question",
        "taskId": "t-repo", "taskTurn": "work",
    });
    let res = chat_reply(State(app.clone()), Body::from(work.to_string())).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let bytes = to_bytes(res.into_body(), MAX_BODY).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["reason"], "opencode_task_unavailable", "{body}");
    assert_eq!(
        charged_to(&app, &id).await,
        charged_before,
        "a refused turn was charged"
    );
    assert_eq!(
        model_calls.load(SeqCst),
        calls_before,
        "the model was called"
    );
    fs::write(root.join("passed"), []).unwrap();
}

/// P-1 (Liza): a task's turn on a Codex profile outside a container is refused by the route (409
/// `codex_task_unavailable`) before it is held, charged or its copy opened.
#[tokio::test]
async fn a_codex_task_turn_outside_a_container_is_refused_before_it_is_charged() {
    let Some(root) = own_process("HORNHOOF_MOCK_CODEX_NO_PIN_UNCHARGED") else {
        return;
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    static OPENED_COPY: AtomicBool = AtomicBool::new(false);
    let model_calls = Arc::new(AtomicUsize::new(0));
    let counted = model_calls.clone();
    /// task-copies: every task has its ready copy.
    fn ready(
        _: &app_core::access::Principal,
        op: &str,
        input: Value,
    ) -> Result<Value, app_platform::operations::OperationError> {
        assert_eq!(op, "path_of");
        let task = input["taskId"].as_str().unwrap_or_default();
        Ok(json!({ "outcome": "ready", "branch": format!("task-{task}") }))
    }
    /// task-copies' `open_copy`: never reached by a refused turn.
    fn lend(
        _: &app_core::access::Principal,
        _: &str,
        _: Value,
    ) -> Result<super::super::Lent, app_platform::operations::OperationError> {
        OPENED_COPY.store(true, SeqCst);
        Err(app_platform::operations::OperationError::Internal)
    }
    let app: Shared = Arc::new(Bridge {
        copies: task_copy::Copies {
            path_of: ready,
            open: lend,
            call: ready,
        },
        ..Bridge::with_runtime(runtime::Runtime::with_test_mock(Arc::new(move |_| {
            counted.fetch_add(1, SeqCst);
            Box::pin(async {
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "answered"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        })))
    });
    let id = add(
        &app,
        json!({"action":"add","kind":"codex_api","key":"test","name":"Codex"}),
    )
    .await;
    let (charged_before, calls_before) = (charged_to(&app, &id).await, model_calls.load(SeqCst));
    let work = json!({
        "expectedProfile": id, "agentId": "mira", "message": "First question",
        "taskId": "t-repo", "taskTurn": "work",
    });
    let res = chat_reply(State(app.clone()), Body::from(work.to_string())).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let bytes = to_bytes(res.into_body(), MAX_BODY).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["reason"], "codex_task_unavailable", "{body}");
    assert_eq!(
        charged_to(&app, &id).await,
        charged_before,
        "a refused turn was charged"
    );
    assert_eq!(
        model_calls.load(SeqCst),
        calls_before,
        "the model was called"
    );
    assert!(!OPENED_COPY.load(SeqCst), "the copy was opened");
    fs::write(root.join("passed"), []).unwrap();
}

/// Codex seam: a `codex_api` profile does tasks only. Its turn without one (an employee's chat, a reviewer's
/// turn, the owner's own chat) and its terminal are 409 `profile_not_supported` before anything is charged,
/// opened or asked. A `plan` task outside a container has no line (`codex_task_unavailable`), and its copy is
/// not opened. A card's `facts` is not refused that way. A `codex_api` profile is saved by the rules of `api`
/// without an OpenCode check (no request reaches its provider), and the runtime never runs OpenCode for it
/// (`call` refuses its chat and its lane, 400).
#[tokio::test]
async fn a_codex_turn_on_a_profile_not_made_for_it_is_refused_before_it_is_charged() {
    let Some(root) = own_process("HORNHOOF_MOCK_CODEX_PROFILE_NOT_SUPPORTED") else {
        return;
    };
    // "Main" is a confirmed profile here (a chat goes only to one): its sign-in was probed before the turn.
    profiles::set_connected("main", true).unwrap();
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    static OPENED: AtomicBool = AtomicBool::new(false);
    let upstream_calls = Arc::new(AtomicUsize::new(0));
    let counted = upstream_calls.clone();
    /// task-copies: every task has its ready copy.
    fn ready(
        _: &app_core::access::Principal,
        op: &str,
        input: Value,
    ) -> Result<Value, app_platform::operations::OperationError> {
        assert_eq!(op, "path_of");
        let task = input["taskId"].as_str().unwrap_or_default();
        Ok(json!({ "outcome": "ready", "branch": format!("task-{task}") }))
    }
    /// task-copies' `open_copy`: never reached by a refused turn.
    fn lend(
        _: &app_core::access::Principal,
        _: &str,
        _: Value,
    ) -> Result<super::super::Lent, app_platform::operations::OperationError> {
        OPENED.store(true, SeqCst);
        Err(app_platform::operations::OperationError::Internal)
    }
    let app: Shared = Arc::new(Bridge {
        copies: task_copy::Copies {
            path_of: ready,
            open: lend,
            call: ready,
        },
        ..Bridge::with_runtime(runtime::Runtime::with_test_mock(Arc::new(move |_| {
            counted.fetch_add(1, SeqCst);
            Box::pin(async {
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "answered"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        })))
    });
    let refused = |res: Response| async move {
        let status = res.status();
        let bytes = to_bytes(res.into_body(), MAX_BODY).await.unwrap();
        (status, serde_json::from_slice::<Value>(&bytes).unwrap())
    };
    // `plan` with a task outside a container: there is no line, and its copy is not opened.
    let plan_work = json!({
        "expectedProfile": "main", "agentId": "mira", "message": "First question",
        "taskId": "t-repo", "taskTurn": "work",
    });
    let (status, body) =
        refused(chat_reply(State(app.clone()), Body::from(plan_work.to_string())).await).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["reason"], "codex_task_unavailable", "{body}");
    assert!(!OPENED.load(SeqCst), "the copy was opened");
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
    let charged = charged_to(&app, &id).await;
    for (case, asked) in [
        (
            "an employee's chat",
            json!({"expectedProfile": id, "agentId": "mira", "message": "First question"}),
        ),
        (
            "a reviewer's turn",
            json!({
                "expectedProfile": id, "agentId": "mira", "message": "First question",
                "taskId": "t-repo", "taskTurn": "review",
            }),
        ),
        (
            "the owner's own chat",
            json!({"expectedProfile": id, "message": "First question"}),
        ),
    ] {
        let (status, body) =
            refused(chat_reply(State(app.clone()), Body::from(asked.to_string())).await).await;
        assert_eq!(status, StatusCode::CONFLICT, "{case}: {body}");
        assert_eq!(body["reason"], "profile_not_supported", "{case}: {body}");
    }
    assert_eq!(
        charged_to(&app, &id).await,
        charged,
        "a refused turn was charged"
    );
    assert_eq!(upstream_calls.load(SeqCst), 0, "the model was called");
    assert!(!OPENED.load(SeqCst), "the copy was opened");
    // Its terminal: refused for every caller's view and keystrokes; a card's facts is not refused so.
    let owner = || {
        Some(axum::Extension(app_core::access::Access {
            user: Some(app_core::access::Principal {
                id: "cap".into(),
                name: "Captain".into(),
                email: "cap@example.test".into(),
                owner: true,
            }),
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }))
    };
    for asked in [
        json!({"expectedProfile": id, "agentId": "mira", "action": "attach", "start": true}),
        json!({"expectedProfile": id, "agentId": "mira", "action": "input", "connection": "c1", "seq": 1, "data": "x"}),
    ] {
        let (status, body) = refused(
            session_info(
                State(app.clone()),
                None,
                owner(),
                Body::from(asked.to_string()),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{asked}: {body}");
        assert_eq!(body["reason"], "profile_not_supported", "{asked}: {body}");
    }
    let facts = json!({"expectedProfile": id, "agentId": "mira", "action": "facts"});
    let (_, body) = refused(
        session_info(
            State(app.clone()),
            None,
            owner(),
            Body::from(facts.to_string()),
        )
        .await,
    )
    .await;
    assert_ne!(body["reason"], "profile_not_supported", "{body}");
    assert_eq!(upstream_calls.load(SeqCst), 0, "the model was called");
    fs::write(root.join("passed"), []).unwrap();
}

/// Codex seam (Liza 3, (a)): the owner's `test` of a `codex_api` profile (`{action: "test", id}` on the
/// profiles route) is one request to its provider (`responses::probe`). Only the owner asks it: a paired
/// machine, a member, an agent, a caller from outside and one unknown are 403, with nothing charged and
/// nothing asked; so is any other field. Of another kind it is 409 `profile_not_supported` (api is as it
/// was). One call is charged before the request; past the limit 429, and in a pause 503, with nothing
/// asked. The profile's model, or its dated snapshot, answers `{model}` with the actual name, written
/// nowhere; another is the probe's refusal (409 `model_mismatch`, 400 `upstream_rejected`), and nothing is
/// written either: the profile's endpoint and model stay what they were and it stays listed.
#[tokio::test]
async fn the_owners_test_of_a_codex_api_profile_asks_its_provider_once() {
    let Some(root) = own_process("HORNHOOF_MOCK_CODEX_API_TEST") else {
        return;
    };
    use std::sync::{
        Mutex as StdMutex,
        atomic::{AtomicUsize, Ordering::SeqCst},
    };
    let asked = Arc::new(AtomicUsize::new(0));
    let urls = Arc::new(StdMutex::new(Vec::<String>::new()));
    // What the stand-in provider answers next: its status and the model it names.
    let answer = Arc::new(StdMutex::new((200u16, String::from("gpt-5-2026-01-01"))));
    let (counted, seen, next) = (asked.clone(), urls.clone(), answer.clone());
    let app: Shared = Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(
        Arc::new(move |req| {
            // The api profile's OpenCode check (its chat completions) is not the test's request.
            let res = if req.url.ends_with("/responses") {
                counted.fetch_add(1, SeqCst);
                seen.lock().unwrap().push(req.url.clone());
                let (status, model) = next.lock().unwrap().clone();
                let completed = json!({
                    "type": "response.completed",
                    "response": {"id": "resp_1", "model": model, "output": []},
                });
                runtime::gateway::MockRes {
                    status,
                    content_type: "text/event-stream".into(),
                    chunks: vec![
                        format!("event: response.completed\ndata: {completed}\n\n").into_bytes(),
                    ],
                }
            } else {
                runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OK"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                }
            };
            Box::pin(async move { Some(res) })
        }),
    )));
    let id = add(
        &app,
        json!({"action":"add","kind":"codex_api","key":"test","name":"Codex"}),
    )
    .await;
    let api = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Api"}),
    )
    .await;
    let target = profiles::target(Some(&id)).unwrap();
    let model = || app.runtime.profile_model(&target, "standalone");
    assert_eq!(model().as_deref(), Some("gpt-5"));
    let principal = |id: &str, owner: bool| app_core::access::Principal {
        id: id.into(),
        name: "Someone".into(),
        email: format!("{id}@example.test"),
        owner,
    };
    let access = |user: Option<app_core::access::Principal>, external: bool| {
        Some(axum::Extension(app_core::access::Access {
            user,
            external,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }))
    };
    let owner = || access(Some(principal("cap", true)), false);
    let test =
        |delegated: bool, who: Option<axum::Extension<app_core::access::Access>>, body: Value| {
            let app = app.clone();
            async move {
                let delegated = delegated.then_some(axum::Extension(app_core::access::Delegated));
                let res =
                    profiles_change(State(app), delegated, who, Body::from(body.to_string())).await;
                let status = res.status();
                let bytes = to_bytes(res.into_body(), MAX_BODY).await.unwrap();
                (status, serde_json::from_slice::<Value>(&bytes).unwrap())
            }
        };
    let asked_of = |profile: &str| json!({"action": "test", "id": profile});
    let before = asked.load(SeqCst);
    assert_eq!(before, 0, "saving a codex_api profile asked its provider");
    let calls = charged_to(&app, &id).await;
    // Anyone but the owner: 403, nothing charged, nothing asked.
    for (case, delegated, who) in [
        ("a paired machine", true, owner()),
        (
            "a member",
            false,
            access(Some(principal("lee", false)), false),
        ),
        (
            "an agent",
            false,
            access(
                Some(app_platform::documents::crew_principal("mira", "Mira")),
                false,
            ),
        ),
        (
            "from outside",
            false,
            access(Some(principal("cap", true)), true),
        ),
        ("unknown", false, access(None, false)),
        ("no access", false, None),
    ] {
        let (status, body) = test(delegated, who, asked_of(&id)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{case}: {body}");
    }
    let (status, _) = test(
        false,
        owner(),
        json!({"action": "test", "id": id, "model": "x"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "another field");
    assert_eq!(
        charged_to(&app, &id).await,
        calls,
        "a refused test was charged"
    );
    assert_eq!(
        asked.load(SeqCst),
        before,
        "a refused test asked the provider"
    );
    // Another kind: not this test.
    let api_calls = charged_to(&app, &api).await;
    let (status, body) = test(false, owner(), asked_of(&api)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["reason"], "profile_not_supported", "{body}");
    assert_eq!(charged_to(&app, &api).await, api_calls);
    assert_eq!(asked.load(SeqCst), before);
    // The profile's model, as a dated snapshot: `{model}`, charged once, one request, nothing written.
    let (status, body) = test(false, owner(), asked_of(&id)).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({"model": "gpt-5-2026-01-01"}))
    );
    assert_eq!(
        charged_to(&app, &id).await,
        json!(calls.as_u64().unwrap() + 1)
    );
    assert_eq!(asked.load(SeqCst), before + 1);
    assert!(
        urls.lock()
            .unwrap()
            .last()
            .unwrap()
            .ends_with("/v1/responses"),
        "{:?}",
        urls.lock().unwrap()
    );
    assert_eq!(model().as_deref(), Some("gpt-5"), "the profile was changed");
    // Another model, then a refusal: charged before the request, and nothing written.
    *answer.lock().unwrap() = (200, "gpt-4o".into());
    let (status, body) = test(false, owner(), asked_of(&id)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "model_mismatch", "{body}");
    assert_eq!(
        (&body["expected"], &body["actual"]),
        (&json!("gpt-5"), &json!("gpt-4o"))
    );
    *answer.lock().unwrap() = (401, "gpt-5".into());
    let (status, body) = test(false, owner(), asked_of(&id)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "upstream_rejected", "{body}");
    assert_eq!(
        charged_to(&app, &id).await,
        json!(calls.as_u64().unwrap() + 3)
    );
    assert_eq!(asked.load(SeqCst), before + 3);
    assert_eq!(
        model().as_deref(),
        Some("gpt-5"),
        "a refused test changed the profile"
    );
    assert!(
        profiles::confirmed(&id).is_ok(),
        "a refused test unlisted the profile"
    );
    // In a pause, and past the limit: nothing charged, nothing asked.
    pause::set(true);
    let (status, _) = test(false, owner(), asked_of(&id)).await;
    pause::set(false);
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let limit = json!({"action": "limit", "id": id, "limit": calls.as_u64().unwrap() + 3});
    let (status, _) = test(false, None, limit).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = test(false, owner(), asked_of(&id)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        charged_to(&app, &id).await,
        json!(calls.as_u64().unwrap() + 3)
    );
    assert_eq!(asked.load(SeqCst), before + 3);
    fs::write(root.join("passed"), []).unwrap();
}

/// One request of a task's Codex line to its gateway (`base` and the line's own `key`): the gateway's
/// status and its refusal's code.
async fn to_gateway(base: &str, key: &str, body: &Value) -> (u16, Option<String>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rest = &base["http://".len()..];
    let (addr, path) = rest.split_at(rest.find('/').unwrap());
    let body = body.to_string();
    let request = format!(
        "POST {path}/responses HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    let _ = timeout(Duration::from_secs(10), s.read_to_end(&mut raw)).await;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status = text
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let code = text
        .split_once("\r\n\r\n")
        .and_then(|(_, b)| serde_json::from_str::<Value>(b).ok())
        .and_then(|v| v["error"]["code"].as_str().map(str::to_owned));
    (status, code)
}

/// Codex seam (Liza 1–3, option a): the real access of a `codex_api` task's line. Its gateway relays to the
/// profile's sealed endpoint with the profile's key (the line has its own), keys the prompt cache by the
/// server's salt over the line (another task, another key; never Codex's own), charges the profile for
/// every request of a turn but its first, and tells the model a turn ran. It holds only while the endpoint
/// is the one it started on (G1: `endpoint_changed`), and it ends with the agent's assignment
/// (`forget_agent_outside`: `lane_revoked`), with nothing reaching the provider after either. A profile of
/// another kind has none.
#[tokio::test]
async fn a_codex_api_tasks_gateway_is_its_profiles_and_ends_with_its_access() {
    let Some(root) = own_process("HORNHOOF_MOCK_CODEX_ACCESS") else {
        return;
    };
    use std::sync::Mutex as StdMutex;
    let seen = Arc::new(StdMutex::new(
        Vec::<(Option<(String, String)>, Value)>::new(),
    ));
    let kept = seen.clone();
    let app: Shared = Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(
        Arc::new(move |req| {
            let body = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            kept.lock().unwrap().push((req.auth_header.clone(), body));
            let completed = json!({
                "type": "response.completed",
                "response": {"id": "resp_1", "model": "gpt-5-2026-01-01", "output": []},
            });
            let res = runtime::gateway::MockRes {
                status: 200,
                content_type: "text/event-stream".into(),
                chunks: vec![
                    format!("event: response.completed\ndata: {completed}\n\n").into_bytes(),
                ],
            };
            Box::pin(async move { Some(res) })
        }),
    )));
    let id = add(
        &app,
        json!({"action":"add","kind":"codex_api","key":"profile-key","name":"Codex"}),
    )
    .await;
    let target = profiles::target(Some(&id)).unwrap();
    // Of another kind: no access.
    let main = profiles::target(Some("main")).unwrap();
    assert_eq!(
        app.runtime.codex_access(&main, "mira", "t1").await.err(),
        Some(codex::TASK_UNAVAILABLE)
    );
    let line = app
        .runtime
        .codex_access(&target, "mira", "t1")
        .await
        .expect("the line's access");
    let (base, key) = line.gateway();
    assert!(
        base.starts_with("http://127.0.0.1:") && base.ends_with("/v1"),
        "{base}"
    );
    assert!(!key.is_empty() && key != "profile-key");
    let asked = json!({
        "model": "gpt-5",
        "input": [{"type": "message", "role": "user", "content": [{"type": "input_text", "text": "hi"}]}],
        "store": false,
        "stream": true,
        "include": ["reasoning.encrypted_content"],
        "prompt_cache_key": "codex-thread-1",
    });
    let calls = charged_to(&app, &id).await.as_u64().unwrap();
    let mark = line.begin_turn();
    for _ in 0..2 {
        assert_eq!(to_gateway(&base, &key, &asked).await, (200, None));
    }
    assert_eq!(line.ran_model(mark).as_deref(), Some("gpt-5-2026-01-01"));
    line.end_turn();
    assert_eq!(
        charged_to(&app, &id).await,
        json!(calls + 1),
        "a turn is charged for every request but its first"
    );
    let cache_key = {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        for (auth, _) in seen.iter() {
            assert_eq!(
                auth.as_ref().map(|(_, v)| v.as_str()),
                Some("Bearer profile-key")
            );
        }
        let key = seen[0].1["prompt_cache_key"].clone();
        assert_eq!(seen[1].1["prompt_cache_key"], key);
        assert!(key.is_string() && key != json!("codex-thread-1"), "{key}");
        key
    };
    // Another task's line: a key of its own, and the same salt keys the same line again.
    let other = app
        .runtime
        .codex_access(&target, "mira", "t2")
        .await
        .expect("another line's access");
    let (other_base, other_key) = other.gateway();
    other.begin_turn();
    assert_eq!(
        to_gateway(&other_base, &other_key, &asked).await,
        (200, None)
    );
    other.end_turn();
    let again = app
        .runtime
        .codex_access(&target, "mira", "t1")
        .await
        .expect("the line's access again");
    let (again_base, again_key) = again.gateway();
    again.begin_turn();
    assert_eq!(
        to_gateway(&again_base, &again_key, &asked).await,
        (200, None)
    );
    again.end_turn();
    {
        let seen = seen.lock().unwrap();
        assert_ne!(seen[2].1["prompt_cache_key"], cache_key);
        assert_eq!(seen[3].1["prompt_cache_key"], cache_key);
    }
    drop(again);
    // The agent's assignment moved: its lines' gateways end.
    app.runtime.forget_agent_outside("mira", None).await;
    other.begin_turn();
    assert_eq!(
        to_gateway(&other_base, &other_key, &asked).await,
        (403, Some("lane_revoked".into()))
    );
    // A line of another agent, then the profile's endpoint changes: its gateway no longer holds.
    let lev = app
        .runtime
        .codex_access(&target, "lev", "t1")
        .await
        .expect("lev's line");
    let (lev_base, lev_key) = lev.gateway();
    app.runtime
        .call(&target, "setup", "configure", json!({"key": "another-key"}))
        .await
        .expect("the profile's endpoint changed");
    lev.begin_turn();
    assert_eq!(
        to_gateway(&lev_base, &lev_key, &asked).await,
        (403, Some("endpoint_changed".into()))
    );
    assert_eq!(
        seen.lock().unwrap().len(),
        4,
        "a request reached the provider"
    );
    fs::write(root.join("passed"), []).unwrap();
}

#[path = "opencode_new_session_tests.rs"]
mod opencode_new_session_tests;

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

#[path = "failure_reason_tests.rs"]
mod failure_reason_tests;

#[path = "turn_ring_tests.rs"]
mod turn_ring_tests;

/// F54: the turn is the server's own, not the request's. Whoever asked goes away (a closed tab, a cut
/// connection) and the turn goes on; the same letter asked again gets that one paid answer.
#[tokio::test]
async fn f54_a_turn_outlives_its_request_and_is_paid_once() {
    let Some(root) = own_process("HORNHOOF_MOCK_TURN_OUTLIVES") else {
        return;
    };
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let model_calls = Arc::new(AtomicUsize::new(0));
    let asked = Arc::new(tokio::sync::Notify::new());
    let answer = Arc::new(tokio::sync::Notify::new());
    let (counted, heard, go) = (model_calls.clone(), asked.clone(), answer.clone());
    let app: Shared = Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(
        Arc::new(move |req| {
            let (counted, heard, go) = (counted.clone(), heard.clone(), go.clone());
            Box::pin(async move {
                if !String::from_utf8_lossy(&req.body).contains("Reply OK.") {
                    counted.fetch_add(1, SeqCst);
                    heard.notify_one();
                    go.notified().await;
                }
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "Thought long"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        }),
    )));
    let id = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Fixture"}),
    )
    .await;
    let before = charged_to(&app, &id).await.as_u64().unwrap();
    let send = |app: Shared| {
        let letter = json!({
            "expectedProfile": id, "agentId": "rev", "message": "Think long",
            "requestId": "f54-closed-tab",
        });
        chat_reply(State(app), Body::from(letter.to_string()))
    };

    let first = tokio::spawn(send(app.clone()));
    timeout(Duration::from_secs(30), asked.notified())
        .await
        .expect("the model was not asked");
    first.abort();
    assert!(first.await.is_err());
    // Asked again while the model thinks: busy, and no second turn.
    assert_eq!(send(app.clone()).await.status(), StatusCode::CONFLICT);
    answer.notify_one();
    let done = timeout(Duration::from_secs(30), async {
        loop {
            let response = send(app.clone()).await;
            if response.status() != StatusCode::CONFLICT {
                break decoded(response).await;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the turn did not end");
    assert_eq!(done["reply"], "Thought long", "{done}");
    assert_eq!(model_calls.load(SeqCst), 1);
    assert_eq!(charged_to(&app, &id).await.as_u64().unwrap(), before + 1);

    // The turn a machine runs for its server is its order's: broken off with the request, it is not running any more.
    let order = |app: Shared| {
        let letter = json!({
            "expectedProfile": id, "agentId": "rev", "message": "Think long",
            "requestId": "f54-broken-off",
        });
        let delegated = Some(axum::Extension(app_core::access::Delegated));
        chat_route(State(app), delegated, Body::from(letter.to_string()))
    };
    let broken = tokio::spawn(order(app.clone()));
    timeout(Duration::from_secs(30), asked.notified())
        .await
        .expect("the model was not asked");
    broken.abort();
    assert!(broken.await.is_err());
    let again = order(app.clone()).await.into_body();
    let again: Value = serde_json::from_slice(&to_bytes(again, MAX_BODY).await.unwrap()).unwrap();
    assert_eq!(again["code"], "outcome_unknown", "{again}");
    fs::write(root.join("passed"), []).unwrap();
}

/// Whether the hanging opening was reached, and whether it may end.
static OPENING: std::sync::Mutex<(bool, bool)> = std::sync::Mutex::new((false, false));
static OPENED: std::sync::Condvar = std::sync::Condvar::new();

/// An agent whose copy takes long to open holds only itself: another agent's turn starts and is answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hanging_opening_of_one_agents_copy_holds_no_other_turn() {
    const MARKER: &str = "HORNHOOF_HANGING_OPENING";
    let Some(_root) = own_process(MARKER) else {
        return;
    };
    fn ready(
        _: &app_core::access::Principal,
        _: &str,
        input: Value,
    ) -> Result<Value, app_platform::operations::OperationError> {
        Ok(
            json!({ "outcome": "ready", "branch": format!("task-{}", input["taskId"].as_str().unwrap()) }),
        )
    }
    fn hangs(
        _: &app_core::access::Principal,
        _: &str,
        _: Value,
    ) -> Result<super::super::Lent, app_platform::operations::OperationError> {
        let mut at = OPENING.lock().unwrap();
        at.0 = true;
        OPENED.notify_all();
        while !at.1 {
            at = OPENED.wait(at).unwrap();
        }
        Err(app_platform::operations::OperationError::Forbidden)
    }
    let app: Shared = Arc::new(Bridge {
        copies: task_copy::Copies {
            path_of: ready,
            open: hangs,
            ..task_copy::Copies::default()
        },
        ..Bridge::with_runtime(runtime::Runtime::with_test_mock(Arc::new(|_| {
            Box::pin(async {
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OpenCode answered"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        })))
    });
    let profile = |name: &str| json!({"action":"add","kind":"api","key":"test","name":name});
    let first = add(&app, profile("First")).await;
    let second = add(&app, profile("Second")).await;
    let slow = json!({"expectedProfile":first,"agentId":"mira","message":"Work","taskId":"t1","taskTurn":"work"});
    let waiting = tokio::spawn(chat_reply(State(app.clone()), Body::from(slow.to_string())));
    tokio::task::spawn_blocking(|| {
        let mut at = OPENING.lock().unwrap();
        while !at.0 {
            at = OPENED.wait(at).unwrap();
        }
    })
    .await
    .unwrap();
    // Spawned, so that a refused turn still lets the opening end before the test fails.
    let shared = app.clone();
    let other = tokio::spawn(async move { ask(&shared, &second, "liza").await });
    let other = timeout(Duration::from_secs(30), other).await;
    OPENING.lock().unwrap().1 = true;
    OPENED.notify_all();
    waiting.await.unwrap();
    assert!(other.unwrap().unwrap().contains("answered"));
    fs::write(_root.join("passed"), "").unwrap();
}

/// A check that was killed is no «not signed in»: the profile stays connected.
#[tokio::test]
async fn a_killed_sign_in_check_leaves_the_profile_connected() {
    const MARKER: &str = "HORNHOOF_KILLED_CHECK";
    let Some(root) = env::var_os(MARKER).map(PathBuf::from) else {
        let dir = staging::Scratch::temporary().unwrap();
        let temp = &dir.0;
        let current = std::thread::current().name().unwrap().to_string();
        let output = std::process::Command::new(env::current_exe().unwrap())
            .arg("--exact")
            .arg(&current)
            .env_clear()
            .env(MARKER, temp)
            .env("HOME", temp)
            .env("TMPDIR", temp)
            .env("APP_DATA_DIR", temp.join("data"))
            .env("HORNHOOF_PRIVATE_DIR", temp.join("private"))
            .env("HORNHOOF_CODEX_BIN", script(temp, "codex", "kill -9 $$"))
            .output()
            .unwrap();
        assert!(
            output.status.success() && temp.join("passed").exists(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    profiles::set_connected("main", true).unwrap();
    let app: Shared = Arc::new(Bridge::default());
    let asked = json!({"expectedProfile":"main","message":"First question"});
    let refused = chat_reply(State(app), Body::from(asked.to_string())).await;
    assert_eq!(refused.status(), StatusCode::BAD_GATEWAY);
    assert!(profiles::confirmed("main").is_ok());
    fs::write(root.join("passed"), "").unwrap();
}
