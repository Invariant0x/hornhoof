// Only the temporary fixture executable below is launched. No user home,
// real command, account or network is required.
use super::super::alone::clean_child;
use super::*;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::{env, fs};

use super::super::{
    Bridge, Operation, Shared, chat_reply, chat_route, operate, profiles_change, program, replay,
    screens,
};
use app_platform::aicore::Aicore;
use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    extract::State,
    http::{StatusCode, Uri},
    response::Response,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::timeout;

const TOKEN: &str = "sk-ant-oat01-fixture_token-0123456789abcdefghij";

fn fixture() -> (Scratch, Client, PathBuf) {
    // The slice's own temporary space; a folder outside the grants is refused (`NOT_GRANTED`).
    let root = Scratch::temporary().unwrap();
    let binary = root.0.join("client");
    let script = r#"#!/bin/sh
set -eu
test "$HOME" = "$CLAUDE_CONFIG_DIR"
test -d "$HOME"
test -d "$TMPDIR"
test "$PWD" != "$HOME"
test "$BROWSER" = "/usr/bin/false"
case "$1 ${2:-}" in
 "setup-token ")
   printf 'Sign in\n'
   printf '%s\n' 'https://claude.ai/oauth/authorize?@CHALLENGE@'
   IFS= read -r value
   test "$value" = "local-test-confirmation" || { echo 'OAuth error: Invalid code'; sleep 30; }
   printf '\n%s\n\nStore this token securely.\n' '@TOKEN@'
   ;;
 "auth status")
   test "$3" = --json
   if test "${CLAUDE_CODE_OAUTH_TOKEN:-}" = '@TOKEN@'; then
     echo '{"loggedIn":true,"authMethod":"oauth_token"}'
   elif test -s "$HOME/signed"; then
     echo '{"loggedIn":true,"authMethod":"claude.ai"}'
   else
     echo '{"loggedIn":false,"authMethod":"none"}'
     exit 1
   fi
   ;;
 "--print --output-format")
   test -s "$HOME/signed"
   test "$3" = stream-json
   test "$4" = --no-session-persistence
   test "$5" = --permission-mode && test "$6" = plan
   test "$7" = --permission-prompts && test "$8" = none
   test "$9" = --tools && test "${10}" = ""
   test "${11}" = --disallowedTools && test "${12}" = 'mcp__*'
   test "${13}" = --strict-mcp-config
   test "${14}" = --mcp-config && test "${15}" = '{"mcpServers":{}}'
   test "${16}" = --restricted && test "${17}" = --disable-slash-commands
   test "${18}" = --no-chrome
   test "${21}" = --model && test "${22}" = sonnet
   test "${23}" = --effort && test "${24}" = high
   test "${25}" = --verbose
   test "$#" = 25
   IFS= read -r text
   test "$text" = "test prompt"
   echo '{"type":"system","private":"discard"}'
   echo '{"type":"assistant","result":"discard"}'
   echo '{"type":"result","is_error":false,"result":"fixture reply","private":"omit"}'
   echo '{"type":"system","private":"discard"}'
   ;;
 *) exit 97;;
esac
"#
    .replace("@CHALLENGE@", &"Q".repeat(44))
    .replace("@TOKEN@", TOKEN);
    fs::write(&binary, script).unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let home = root.0.join("profiles").join("first");
    (root, Client { binary }, home)
}

#[tokio::test]
async fn private_login_can_be_cancelled_retried_and_used_without_tools() {
    // A sign-in stages beside the profile home, so the home lives in the data grant: a child process whose
    // grant is the fixture's own folder.
    const CHILD: &str = "HORNHOOF_CLAUDE_LOGIN_FIXTURE";
    if env::var_os(CHILD).is_none() {
        let (root, client, _) = fixture();
        clean_child(CHILD, &root.0, &[("HORNHOOF_CLAUDE_BIN", client.binary)]);
        return;
    };
    let client = Client::installed();
    let home = super::super::super::resources()
        .dir("data")
        .unwrap()
        .path()
        .join("profiles")
        .join("first");
    let (url, cancelled) = client.clone().login(&home).await.unwrap();
    assert!(verification_link(&url));
    let temporary = cancelled.stage.fresh.0.clone();
    drop(cancelled);
    assert!(!temporary.exists());
    assert!(!home.exists());

    let (_, started) = client.clone().login(&home).await.unwrap();
    let (tx, rx) = mpsc::channel(1);
    tx.send("local-test-confirmation".into()).await.unwrap();
    let verified = timeout(Duration::from_secs(3), started.finish(rx))
        .await
        .unwrap()
        .unwrap();
    assert!(!home.exists());
    // The working profile is an old sign-in until the new one is published.
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join(".credentials.json"), b"OLD").unwrap();
    verified.publish().unwrap();
    assert!(client.signed_in(&home).await.unwrap());
    let kept = home.join("claude-oauth-token");
    assert_eq!(fs::read_to_string(&kept).unwrap(), TOKEN);
    assert_eq!(
        fs::metadata(&kept).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!home.join(".credentials.json").exists());
    assert!(
        !client
            .signed_in(&home.with_file_name("second"))
            .await
            .unwrap()
    );
    let (_, bad) = client.clone().login(&home).await.unwrap();
    let (tx, rx) = mpsc::channel(1);
    tx.send("rejected-input".into()).await.unwrap();
    let Err(refused) = timeout(Duration::from_secs(5), bad.finish(rx))
        .await
        .unwrap()
    else {
        panic!("a wrong code signed in");
    };
    assert_eq!(refused, SIGNIN);
    assert_eq!(fs::read_to_string(&kept).unwrap(), TOKEN);
    let (link, cancelled) = client.clone().login(&home).await.unwrap();
    assert!(!link.contains(TOKEN));
    drop(cancelled);
    assert!(client.signed_in(&home).await.unwrap());
}

#[test]
fn accepts_only_the_official_form_and_safe_provider_choices() {
    let link = format!("{AUTH_PREFIX}{}", "x".repeat(45));
    for (length, shown) in [(43, false), (44, true), (45, true), (46, false)] {
        let link = format!("{AUTH_PREFIX}{}", "x".repeat(length));
        assert_eq!(verification_link(&link), shown, "{length}");
    }
    assert!(!verification_link(
        &link.replace("claude.ai", "claude.ai.example.test")
    ));
    assert!(!verification_link(&(link + "#other")));
    assert!(!confirmation("line\nbreak"));
    assert!(confirmation("test#state"));
    assert_eq!(
        options(&json!({"model":"claude-opus","effort":"xhigh"})).unwrap(),
        (Some("opus"), Some("xhigh"))
    );
    // F46 v2: every level `--effort` takes goes with every model; the CLI lowers one a model lacks.
    assert_eq!(
        options(&json!({"model":"claude-haiku","effort":"max"})).unwrap(),
        (Some("haiku"), Some("max"))
    );
    assert!(options(&json!({"model":"claude-haiku","effort":"ultra"})).is_err());
    // "Auto" or nothing chosen: no flag, Claude Code chooses (V1).
    assert_eq!(
        options(&json!({"model":"auto","effort":"auto"})).unwrap(),
        (None, None)
    );
    assert_eq!(
        options(&json!({"model":"","effort":""})).unwrap(),
        (None, None)
    );
    assert!(options(&json!({"model":"gpt-5"})).is_err());
    assert_eq!(options(&json!({"effort":"auto"})).unwrap(), (None, None));
}

#[tokio::test]
async fn profile_slots_are_committed_only_after_success() {
    use super::super::{Operation, Shared, operate, profiles, profiles_change};
    use axum::{
        body::{Body, to_bytes},
        extract::State,
        response::Response,
    };
    const CHILD: &str = "HORNHOOF_PROVIDERS_FIXTURE_ROOT";
    let Some(root) = env::var_os(CHILD).map(PathBuf::from) else {
        let (root, client, _) = fixture();
        let codex = root.0.join("stub");
        fs::write(
            &codex,
            r#"#!/bin/sh
set -eu
test "$HOME" = "$CODEX_HOME"
test "$1 $2" = "login status"
test -e "$HOME/ready"
printf checked >> "$HOME/checks"
echo 'Logged in using ChatGPT'
"#,
        )
        .unwrap();
        fs::set_permissions(&codex, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(root.0.join("codex-code-mode-host"), []).unwrap();
        clean_child(
            CHILD,
            &root.0,
            &[
                ("HORNHOOF_CLAUDE_BIN", client.binary),
                ("HORNHOOF_CODEX_BIN", codex),
            ],
        );
        return;
    };
    assert!(
        root.is_absolute()
            && root
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".hh-claude-")
    );
    assert_eq!(env::var_os("APP_DATA_DIR").unwrap(), root);
    assert_eq!(env::var_os("HORNHOOF_PRIVATE_DIR").unwrap(), root);
    assert_eq!(Client::installed().binary, root.join("client"));
    assert_eq!(
        env::var_os("HORNHOOF_CODEX_BIN").unwrap(),
        root.join("stub")
    );

    async fn read(response: Response) -> Value {
        assert!(response.status().is_success());
        let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    // The expiry of an earlier attempt (3 s in tests) may hold the state for a moment: then ask again.
    async fn asked<F: Future<Output = Response>>(ask: impl Fn() -> F) -> Value {
        let answer = timeout(Duration::from_secs(5), async {
            loop {
                let answer = ask().await;
                if answer.status() != 409 {
                    break answer;
                }
                tokio::time::sleep(Duration::from_millis(8)).await;
            }
        });
        read(answer.await.unwrap()).await
    }

    let state = Shared::default();
    let empty = json!({"profiles":[],"active":""});
    assert_eq!(profiles::list(&state.runtime).await.unwrap(), empty);
    assert_eq!(profiles::target(None).unwrap().id, "main");
    for attempt in 0..13 {
        let body = json!({"action":"add","kind":"claude","name":"Lee"});
        let added =
            asked(|| profiles_change(State(state.clone()), None, Body::from(body.to_string())))
                .await;
        let id = added["active"].as_str().unwrap();
        assert_eq!(profiles::list(&state.runtime).await.unwrap(), empty);
        let ticket = json!({"expectedProfile":id,"attempt":format!("local-attempt-{attempt:04}")});
        let waiting =
            asked(|| operate(state.clone(), ticket.clone(), Operation::Start, false)).await;
        assert_eq!(waiting["status"], "waiting");
        assert_eq!(profiles::list(&state.runtime).await.unwrap(), empty);
        if attempt < 11 {
            read(operate(state.clone(), ticket, Operation::Cancel, false).await).await;
            assert!(!root.join("provider/claude").join(id).exists());
            continue;
        }
        let mut code = ticket.clone();
        code["code"] = json!(if attempt == 11 {
            "invalid-input"
        } else {
            "local-test-confirmation"
        });
        asked(|| {
            let confirm = Operation::Confirm(String::new());
            operate(state.clone(), code.clone(), confirm, false)
        })
        .await;
        let final_status = timeout(Duration::from_secs(5), async {
            loop {
                let next =
                    asked(|| operate(state.clone(), ticket.clone(), Operation::Check, false)).await;
                if next["status"] != "waiting" {
                    break next["status"].clone();
                }
                tokio::time::sleep(Duration::from_millis(8)).await;
            }
        })
        .await
        .unwrap();
        if attempt == 11 {
            assert_eq!(final_status, "failed");
            assert!(!root.join("provider/claude").join(id).exists());
            continue;
        }
        assert_eq!(final_status, "connected");
        let linked = profiles::list(&state.runtime).await.unwrap();
        assert_eq!(linked["profiles"].as_array().unwrap().len(), 1);
        assert_eq!(linked["active"], id);
        // Re-open a legacy snapshot. The CLI checks the existing home and
        // the identity and counters survive migration without a new login.
        let path = root.join("provider/profiles.json");
        let mut legacy: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for p in legacy["profiles"].as_array_mut().unwrap() {
            p.as_object_mut().unwrap().remove("confirmed");
        }
        fs::write(path, legacy.to_string()).unwrap();
        assert_eq!(profiles::list(&state.runtime).await.unwrap(), linked);
    }
    // An installation from before profile selection may only have a
    // Codex home. Discover main through CLI status once and keep its ID.
    let primary = root.join("provider/codex");
    fs::create_dir_all(&primary).unwrap();
    fs::write(primary.join("ready"), []).unwrap();
    let path = root.join("provider/profiles.json");
    let mut catalog: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    catalog["active"] = json!("main");
    catalog["profiles"][0]
        .as_object_mut()
        .unwrap()
        .remove("confirmed");
    fs::write(path, catalog.to_string()).unwrap();
    let saved = profiles::list(&state.runtime).await.unwrap();
    assert_eq!(saved["active"], "main");
    assert_eq!(saved["profiles"].as_array().unwrap().len(), 2);
    assert_eq!(profiles::list(&state.runtime).await.unwrap(), saved);
    assert_eq!(
        fs::read_to_string(primary.join("checks")).unwrap(),
        "checked"
    );
    let body = json!({"action":"add","kind":"plan","name":"Unfinished"});
    asked(|| profiles_change(State(state.clone()), None, Body::from(body.to_string()))).await;
    let standalone = asked(|| operate(state.clone(), json!({}), Operation::Start, false)).await;
    assert_eq!(standalone["status"], "connected");
}

/// Runs the calling test again in a clean process with a client of its own; `true` in the first one.
fn in_parent() -> bool {
    const CHILD: &str = "HORNHOOF_PROGRAM_FIXTURE_ROOT";
    let parent = env::var_os(CHILD).is_none();
    if parent {
        let (root, client, _) = fixture();
        // A client that is not held is downloaded, and Codex is held only with its helper.
        fs::write(root.0.join("codex-code-mode-host"), []).unwrap();
        let clients = [
            ("HORNHOOF_CLAUDE_BIN", client.binary.clone()),
            ("HORNHOOF_CODEX_BIN", client.binary.clone()),
            ("HORNHOOF_KIMI_JS", client.binary.clone()),
            ("HORNHOOF_ANTIGRAVITY_BIN", client.binary),
        ];
        clean_child(CHILD, &root.0, &clients);
    }
    parent
}

/// The system text stays what the talk began with, so that no console is started anew for a letter; a part it
/// lacks goes with the letter, until the talk begins anew.
#[tokio::test]
async fn a_talk_keeps_the_text_it_began_with_until_it_begins_anew() {
    if in_parent() {
        return;
    }
    let (state, claude) = signed_in(None).await;
    let body = json!({"action":"add","kind":"codex_api","key":"test","name":"Codex"}).to_string();
    let added = read(profiles_change(State(state.clone()), None, Body::from(body)).await).await;
    let profiles = added["profiles"].as_array().unwrap();
    let codex = profiles.iter().find(|p| p["kind"] == "codex_api").unwrap();
    let mira = app_core::standing::mark("You are Mira");
    let lev = app_core::standing::mark("Lev is aboard");
    let claude = json!(claude);
    let declare = async |ask: &Value| program::operation(&state, "declare", ask).await;
    for (agent, opened, profile) in [("zoe", "ann", &claude), ("yan", "bob", &codex["id"])] {
        let mut ask = json!({
            "agent": agent, "turn": format!("{agent}-1"), "profile": profile,
            "member": { "id": agent, "kind": "agent" },
            "message": format!("{mira}\nGreeting"),
        });
        let greeting = declare(&ask).await;
        let system = greeting["declared"]["system"].to_string();
        assert!(system.contains("You are Mira"), "{greeting}");
        assert_eq!(greeting["message"], "Greeting");

        let letter = json!(format!("{mira}\n{lev}\nTo the captain"));
        ask["message"] = letter.clone();
        for _ in 0..2 {
            let next = declare(&ask).await;
            assert_eq!(next["declared"], greeting["declared"]);
            let said = next["message"].as_str().unwrap();
            assert!(said.contains("Lev is aboard"), "{said}");
            assert!(!said.contains("You are Mira"), "{said}");
        }

        // Answered, what the letter brought is in the talk: the next one does not bring it again.
        let ended =
            json!({ "agent": agent, "turn": format!("{agent}-1"), "n": 1, "state": "answered" });
        program::operation(&state, "turn_ended", &ended).await;
        let next = declare(&ask).await;
        assert_eq!(next["declared"], greeting["declared"]);
        assert_eq!(next["message"], "To the captain");

        app_core::exclusion::publish_resets([(agent.to_owned(), 5)].into());
        let anew = declare(&ask).await;
        let system = anew["declared"]["system"].to_string();
        assert!(system.contains("Lev is aboard"), "{system}");
        assert_eq!(anew["message"], "To the captain");

        // A console opened before the first letter is the talk's beginning: the letter brings what it lacks.
        let mut at_rest = json!({
            "agent": opened, "profile": profile, "member": { "id": opened, "kind": "agent" },
        });
        let open = declare(&at_rest).await;
        // The crew publishes the character after the console is opened: it is opened again as it was.
        at_rest["member"]["prompt"] = json!("Speak like a sailor");
        assert_eq!(declare(&at_rest).await["declared"], open["declared"]);
        at_rest["turn"] = json!(format!("{opened}-1"));
        at_rest["message"] = letter;
        let first = declare(&at_rest).await;
        assert_eq!(first["declared"], open["declared"]);
        let said = first["message"].as_str().unwrap();
        assert!(said.contains("You are Mira"), "{said}");
    }
}

/// Kimi and Antigravity have no system place: every letter carries the ship's text, not only the first.
#[tokio::test]
async fn a_client_with_no_system_place_has_the_instructions_in_every_letter() {
    if in_parent() {
        return;
    }
    let (state, _) = signed_in(None).await;
    let root = env::var_os("HORNHOOF_PROGRAM_FIXTURE_ROOT").unwrap();
    let path = Path::new(&root).join("provider/profiles.json");
    for (kind, id) in [
        ("kimi", "p18f3e24000000003"),
        ("antigravity", "p18f3e24000000005"),
    ] {
        // Written down as signed in: no client is here to sign in with.
        let mut kept: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        kept["profiles"].as_array_mut().unwrap().push(json!(
            { "id": id, "name": kind, "kind": kind, "calls": 0, "limit": 0, "week": 0, "confirmed": true }
        ));
        fs::write(&path, kept.to_string()).unwrap();
        // The second letter brings no part: the client still hears what its talk began with.
        let mira = app_core::standing::mark("You are Mira");
        for (turn, message) in [
            ("1", format!("{mira}\nThe letter")),
            ("2", "The letter".into()),
        ] {
            let ask = json!({
                "agent": kind, "turn": format!("{kind}-{turn}"), "profile": id,
                "member": { "id": kind, "kind": "agent", "prompt": "Speak like a sailor" },
                "message": message,
            });
            let said = program::operation(&state, "declare", &ask).await;
            let message = said["message"].as_str().unwrap_or_default();
            for part in ["You are Mira", "sailor"] {
                assert_eq!(message.matches(part).count(), 1, "{kind} {turn}: {said}");
            }
            let ended = json!({ "agent": kind, "turn": format!("{kind}-{turn}"), "n": 1, "state": "answered" });
            program::operation(&state, "turn_ended", &ended).await;
        }
    }
}

/// A look at a turn after a restart declares it without its letter: what that letter brought is still remembered.
#[tokio::test]
async fn a_turn_declared_again_without_its_letter_keeps_what_the_letter_brought() {
    if in_parent() {
        return;
    }
    let (state, profile) = signed_in(None).await;
    let lev = app_core::standing::mark("Lev is aboard");
    let mut ask = json!({
        "agent": "zoe", "turn": "z1", "profile": profile,
        "member": { "id": "zoe", "kind": "agent" }, "message": "Greeting",
    });
    program::operation(&state, "declare", &ask).await;
    let ended = |turn: &str| json!({ "agent": "zoe", "turn": turn, "n": 1, "state": "answered" });
    program::operation(&state, "turn_ended", &ended("z1")).await;
    ask["turn"] = json!("z2");
    ask["message"] = json!(format!("{lev}\nThe letter"));
    ask["member"]["prompt"] = json!("Speak like a sailor");
    let said = program::operation(&state, "declare", &ask).await;
    assert!(
        said["message"].as_str().unwrap().contains("sailor"),
        "{said}"
    );
    let mut bare = ask.clone();
    bare["message"] = Value::Null;
    bare["member"]["prompt"] = json!("Speak like a cook");
    program::operation(&state, "declare", &bare).await;
    program::operation(&state, "turn_ended", &ended("z2")).await;
    ask["turn"] = json!("z3");
    let next = program::operation(&state, "declare", &ask).await;
    assert_eq!(next["message"], "The letter", "{next}");
}

/// task-copies: every task has its ready copy, and takes what it is told of it.
fn every_task_ready(
    _: &app_core::access::Principal,
    _: &str,
    _: Value,
) -> Result<Value, app_platform::operations::OperationError> {
    Ok(json!({ "outcome": "ready", "branch": "task-t" }))
}

/// task-copies' `open_copy`: a folder of this process, lent.
fn lend_a_copy(
    _: &app_core::access::Principal,
    _: &str,
    _: Value,
) -> Result<super::super::super::Lent, app_platform::operations::OperationError> {
    static SCENE: std::sync::OnceLock<super::super::super::TempDir> = std::sync::OnceLock::new();
    let scene = SCENE.get_or_init(|| {
        let scene = super::super::super::resources()
            .temp("program-copy")
            .unwrap();
        scene.sub_create("copy", 0o700).unwrap();
        scene
    });
    scene
        .lend("copy")
        .map_err(|_| app_platform::operations::OperationError::Internal)
}

async fn read(response: Response) -> Value {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    assert!(
        status.is_success(),
        "{status} {}",
        String::from_utf8_lossy(&bytes)
    );
    serde_json::from_slice(&bytes).unwrap()
}

/// The owner signs `id` in, as at the screen: started, confirmed and checked until connected.
async fn sign_in(state: &Shared, id: &str, attempt: &str) {
    let ticket = json!({"expectedProfile":id,"attempt":attempt});
    read(operate(state.clone(), ticket.clone(), Operation::Start, false).await).await;
    let mut code = ticket.clone();
    code["code"] = json!("local-test-confirmation");
    let confirm = Operation::Confirm(String::new());
    read(operate(state.clone(), code, confirm, false).await).await;
    timeout(Duration::from_secs(30), async {
        loop {
            let check = operate(state.clone(), ticket.clone(), Operation::Check, false).await;
            if read(check).await["status"] == "connected" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(8)).await;
        }
    })
    .await
    .unwrap();
}

/// A server with a signed-in Claude profile and `mira` of the crew on it.
async fn signed_in(program: Option<Arc<Aicore>>) -> (Shared, String) {
    signed_in_with(program, lend_a_copy).await
}

/// [`signed_in`] with `open` as task-copies' `open_copy`.
async fn signed_in_with(
    program: Option<Arc<Aicore>>,
    open: super::super::task_copy::Open,
) -> (Shared, String) {
    let (state, id, _) = signed_in_crew(program, open).await;
    (state, id)
}

/// [`signed_in_with`], with the crew for a test to change.
async fn signed_in_crew(
    program: Option<Arc<Aicore>>,
    open: super::super::task_copy::Open,
) -> (Shared, String, Arc<Mutex<Value>>) {
    super::super::super::ensure_catalog();
    let crew = Arc::new(Mutex::new(json!({ "members": [] })));
    let now = crew.clone();
    let mut bridge = Bridge {
        crew: screens::Crew(Arc::new(move || Some(now.lock().unwrap().clone()))),
        ..Bridge::default()
    };
    bridge.views.program = program;
    bridge.copies = super::super::task_copy::Copies {
        path_of: every_task_ready,
        open,
        call: every_task_ready,
    };
    let state: Shared = Arc::new(bridge);

    let body = json!({"action":"add","kind":"claude","name":"Lee"}).to_string();
    let added = read(profiles_change(State(state.clone()), None, Body::from(body)).await).await;
    let id = added["active"].as_str().unwrap().to_owned();
    sign_in(&state, &id, "local-attempt-0001").await;
    crew.lock().unwrap()["members"] = json!([{
        "id": "mira", "kind": "agent", "subscriptionId": "s1", "model": "claude-opus", "effort": "high",
    }]);
    crew.lock().unwrap()["subscriptions"] =
        json!([{ "id": "s1", "profileId": id, "provider": "Claude" }]);

    (state, id, crew)
}

/// The core's program holds the console: providers says what the agent is, takes how its turn ended and tells
/// the program what may not be known any more.
#[tokio::test]
async fn the_program_is_told_what_an_agent_is_and_how_its_turn_ended() {
    if in_parent() {
        return;
    }
    let (state, id) = signed_in(None).await;

    let ask = json!({
        "agent": "mira", "task": null, "turn": "t1",
        "message": format!("{}\nThe letter", app_core::standing::mark("You are Mira")),
        "history": [{ "role": "user", "text": "Earlier words" }],
    });
    let said = program::operation(&state, "declare", &ask).await;
    let declared = &said["declared"];
    assert_eq!(declared["console"], "claude_code", "{said}");
    assert_eq!(declared["model"], "opus");
    assert_eq!(declared["env"]["CLAUDE_CODE_EFFORT_LEVEL"], "high");
    // The program sets these from `home` and refuses a request that names them.
    assert!(declared["env"]["HOME"].is_null() && declared["env"]["CLAUDE_CONFIG_DIR"].is_null());
    assert_eq!(declared["apart"], true);
    let token_file = declared["secrets"]["CLAUDE_CODE_OAUTH_TOKEN"]
        .as_str()
        .unwrap();
    assert!(fs::read_to_string(token_file).unwrap().contains(TOKEN));
    assert!(!said.to_string().contains(TOKEN));
    // The mark of the owner's sign-in. The same turn declared again below carries the same one.
    assert!(declared["env"]["HORNHOOF_SIGNED_IN"].is_string());
    assert!(said["opening"].as_str().unwrap().contains("Earlier words"));
    assert_eq!(said["life"], 1);
    assert_eq!(said["message"], "The letter");
    let system = declared["system"]["extend"].as_str().unwrap();
    assert_eq!(system.matches("You are Mira").count(), 1, "{system}");
    // The same turn declared again (a restart, a move) is the same agent, with the letter or without it.
    assert_eq!(program::operation(&state, "declare", &ask).await, said);
    let mut bare = ask.clone();
    bare["message"] = Value::Null;
    let again = program::operation(&state, "declare", &bare).await;
    assert_eq!(again["declared"], said["declared"]);
    // A console opened declares the same, with the ship's status line and nothing asked at rest.
    let open = program::operation(&state, "declare", &json!({ "agent": "mira" })).await;
    assert_eq!(open["declared"], said["declared"], "{open}");
    let line = declared["settings"]["statusLine"]["command"]
        .as_str()
        .unwrap();
    assert!(line.contains(declared["home"].as_str().unwrap()), "{line}");
    assert_eq!(declared["settings"]["promptSuggestionEnabled"], false);
    let told = (Some("opus".to_owned()), Some("high".to_owned()));
    assert_eq!(program::told("mira"), told);
    let stranger = json!({ "agent": "nobody", "turn": "t2" });
    let refused = program::operation(&state, "declare", &stranger).await;
    assert_eq!(refused["refused"]["status"], 409);
    assert_eq!(refused["refused"]["body"]["reason"], "excluded");

    // On a joined computer the agent is in no crew here: the ship says who it is and which sign-in it has.
    let joined = json!({
        "agent": "zoe", "turn": "j1", "leads": false, "profile": id,
        "member": { "id": "zoe", "kind": "agent", "model": "claude-sonnet", "effort": "low" },
    });
    let said_there = program::operation(&state, "declare", &joined).await;
    assert_eq!(said_there["declared"]["model"], "sonnet", "{said_there}");
    let env = &said_there["declared"]["env"];
    assert_eq!(env["CLAUDE_CODE_EFFORT_LEVEL"], "low");
    let gone = json!({ "agent": "zoe", "turn": "j1", "n": null, "state": "stopped" });
    program::operation(&state, "turn_ended", &gone).await;

    let end = json!({
        "agent": "mira", "task": null, "turn": "t1", "n": 1, "state": "answered", "again": false,
        "text": "Done.", "usage": { "input": 5, "output": 7, "cached": 3 },
    });
    let asking = Arc::new(Mutex::new(Vec::new()));
    let kept = asking.clone();
    let folder = PathBuf::from(format!("/tmp/hh-program-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let socket = tokio::net::UnixListener::bind(folder.join("socket")).unwrap();
    let app = Router::new().fallback(move |uri: Uri, sent: Bytes| {
        let sent: Value = serde_json::from_slice(&sent).unwrap_or_default();
        kept.lock().unwrap().push((uri.path().to_owned(), sent));
        async { r#"{"state":"asked","n":1}"# }
    });
    tokio::spawn(async move { axum::serve(socket, app).await });
    let ship = Aicore::new("/nonexistent".into(), folder.clone()).unwrap();
    // A console is at the turn: its subscription is not signed out under it.
    assert!(program::asked(&ship, &id, None).await);
    assert!(program::asked(&ship, &id, Some("mira")).await);
    assert!(!program::asked(&ship, &id, Some("lev")).await);
    // The computer is put out: what the program still holds of it is stopped.
    let before = asking.lock().unwrap().len();
    program::stop_turns(&ship, true).await;
    assert_eq!(asking.lock().unwrap().len(), before, "its own turn stays");
    program::stop_turns(&ship, false).await;
    let last = asking.lock().unwrap().last().map(|(path, _)| path.clone());
    assert_eq!(last.as_deref(), Some("/v1/turns/t1/stop"));
    let first = program::operation(&state, "turn_ended", &end).await;
    assert_eq!(first, json!({ "text": "Done." }));
    assert_eq!(program::operation(&state, "turn_ended", &end).await, first);
    assert!(!program::asked(&ship, &id, None).await);
    program::tell_floors(&ship, "mira", true).await;
    program::tell_floors(&ship, "mira", true).await;
    fs::remove_dir_all(&folder).unwrap();
    let floors: Vec<_> = asking.lock().unwrap().clone();
    let floors: Vec<_> = floors
        .iter()
        .filter(|(path, _)| path.ends_with("/floors"))
        .collect();
    assert_eq!(floors.len(), 1, "told once: {floors:?}");
    assert_eq!(floors[0].0, "/v1/agents/mira/floors");
    assert_eq!(floors[0].1["life"], 2);
    // Hired again: the life the floor stands at, which the program has not ended.
    assert_eq!(program::operation(&state, "declare", &ask).await["life"], 2);

    // A new sign-in moves the mark, so that the console begins anew. The mark is in seconds.
    tokio::time::sleep(Duration::from_secs(1)).await;
    // The screen begins a sign-in anew only for a profile written down as signed out.
    super::super::profiles::set_connected(&id, false).unwrap();
    sign_in(&state, &id, "local-attempt-0002").await;
    let anew = program::operation(&state, "declare", &ask).await;
    let mark = &anew["declared"]["env"]["HORNHOOF_SIGNED_IN"];
    assert!(mark.is_string(), "{anew}");
    assert_ne!(mark, &declared["env"]["HORNHOOF_SIGNED_IN"]);
}

#[test]
fn the_models_the_assignment_offers_are_the_models_the_chat_accepts_and_no_other() {
    let offered = super::super::assignment::claude_models();
    assert!(!offered.is_empty());
    for model in &offered {
        let id = model["id"].as_str().unwrap();
        let levels: Vec<&str> = model["efforts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap())
            .collect();
        assert!(!levels.is_empty(), "{id}");
        // The id as the list gives it, and as the profile names it (`claude-` before it): both pass,
        // with every level the list gives that model and with none.
        for name in [id.to_owned(), format!("claude-{id}")] {
            assert_eq!(
                options(&json!({"model": name})).unwrap().0,
                Some(id),
                "{name} is offered and the chat refuses it"
            );
            for level in &levels {
                assert_eq!(
                    options(&json!({"model": name, "effort": level})).unwrap(),
                    (Some(id), Some(*level)),
                    "{name} {level}"
                );
            }
        }
    }
    // A model the list does not hold is refused, and so is every spelling of it.
    for name in [
        "fable",
        "claude-fable",
        "gpt-5",
        "claude-",
        "claude-claude-opus",
        "OPUS",
        " opus",
    ] {
        assert!(options(&json!({"model": name})).is_err(), "{name}");
        assert!(
            offered
                .iter()
                .all(|m| m["id"] != name.strip_prefix("claude-").unwrap_or(name)),
            "{name} is offered"
        );
    }
}

/// A stand-in for the core's program: `told` is what it says of any turn (status and body), and `asked` is
/// what it was asked. A stop makes a turn stopped.
struct StandIn {
    program: Arc<Aicore>,
    told: Arc<Mutex<(StatusCode, String)>>,
    asked: Arc<Mutex<Vec<String>>>,
}

fn stand_in(tag: &str, status: StatusCode, told: &str) -> StandIn {
    let folder = PathBuf::from(format!("/tmp/hh-{tag}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let _ = fs::remove_file(folder.join("socket"));
    let socket = tokio::net::UnixListener::bind(folder.join("socket")).unwrap();
    let told = Arc::new(Mutex::new((status, told.to_owned())));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (says, log) = (told.clone(), asked.clone());
    let app = Router::new().fallback(move |method: axum::http::Method, uri: Uri| {
        let path = uri.path().to_owned();
        log.lock().unwrap().push(format!("{method} {path}"));
        if path.ends_with("/stop") {
            *says.lock().unwrap() = (StatusCode::OK, r#"{"state":"stopped","n":9}"#.into());
        }
        let said = if method == axum::http::Method::GET && path.starts_with("/v1/turns/") {
            says.lock().unwrap().clone()
        } else {
            (StatusCode::OK, r#"{"state":"asked","n":1}"#.into())
        };
        async move { said }
    });
    tokio::spawn(async move { axum::serve(socket, app).await });
    StandIn {
        program: Arc::new(Aicore::new("/nonexistent".into(), folder).unwrap()),
        told,
        asked,
    }
}

/// Whether no turn of `profile` is open: an open one is asked about.
async fn closed(stand: &StandIn, profile: &str) -> bool {
    stand.asked.lock().unwrap().clear();
    program::asked(&stand.program, profile, None).await;
    stand.asked.lock().unwrap().is_empty()
}

fn letter_of(profile: &str, request: &str) -> Value {
    json!({ "agentId": "mira", "message": "The letter", "requestId": request, "expectedProfile": profile })
}

#[tokio::test]
async fn an_answer_does_not_carry_the_token_of_its_line() {
    if in_parent() {
        return;
    }
    let (state, _) = signed_in(None).await;
    let lines = app_platform::access::lines::ship();
    lines.serve("files", Router::new());
    let line = lines.open("mira", None).unwrap();
    let token = line["token"].as_str().unwrap();
    let ended = json!({
        "agent": "mira", "turn": "t1", "n": 1, "state": "answered",
        "text": format!("My line is {token}."),
    });
    // Told once and told again.
    for _ in 0..2 {
        let said = program::operation(&state, "turn_ended", &ended).await;
        let text = said["text"].as_str().unwrap();
        assert!(
            text.starts_with("My line is ") && !text.contains(token),
            "{text}"
        );
    }
}

#[tokio::test]
async fn a_finished_task_lets_go_of_the_client_it_was_started_with() {
    if in_parent() {
        return;
    }
    let (state, _) = signed_in(None).await;
    let talks = || {
        let store = app_platform::storage::Store::current()
            .for_slice("shared/providers")
            .unwrap();
        let book = store.read_json::<Value>("state/providers.program.json");
        book.unwrap().unwrap()["agents"]["mira"]["talks"].clone()
    };
    let ask = json!({ "agent": "mira", "task": "t", "turn": "t1", "message": "Do it" });
    let said = program::operation(&state, "declare", &ask).await;
    assert!(talks()["t"].is_array(), "{said}");
    let file = PathBuf::from("/shelf/claude/1.0.0/claude");
    program::declared_with("mira:t", file.clone());
    let ended = json!({ "agent": "mira", "task": "t", "turn": "t1", "n": 1, "state": "stopped" });
    program::operation(&state, "turn_ended", &ended).await;
    assert!(!program::declared_files().contains(&file));
    assert!(talks()["t"].is_null(), "{}", talks());
}

#[tokio::test]
async fn a_turn_the_program_does_not_know_ends() {
    if in_parent() {
        return;
    }
    let gone = r#"{"refused":"unknown_turn","why":"none"}"#;
    let stand = stand_in("unknown", StatusCode::NOT_FOUND, gone);
    let (state, id) = signed_in(Some(stand.program.clone())).await;
    let chat = program::chat(&state, None, &id, letter_of(&id, "u1"));
    let answer = timeout(Duration::from_secs(10), chat).await;
    assert!(answer.is_ok(), "the wait goes on for ever");
    assert!(closed(&stand, &id).await);
}

#[tokio::test]
async fn a_turn_whose_waiting_is_broken_off_is_closed() {
    if in_parent() {
        return;
    }
    let stand = stand_in("broken", StatusCode::OK, r#"{"state":"asked","n":1}"#);
    let (state, id) = signed_in(Some(stand.program.clone())).await;
    let (waiting, profile) = (state.clone(), id.clone());
    let chat = tokio::spawn(async move {
        program::chat(&waiting, None, &profile, letter_of(&profile, "b1")).await
    });
    timeout(Duration::from_secs(10), async {
        while !stand
            .asked
            .lock()
            .unwrap()
            .iter()
            .any(|a| a.starts_with("GET /v1/turns/"))
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    chat.abort();
    let ended = timeout(Duration::from_secs(10), async {
        while !closed(&stand, &id).await {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    assert!(ended.await.is_ok(), "the turn stays open");
}

#[tokio::test]
async fn a_letter_the_model_has_worked_on_keeps_its_mark_at_a_limit() {
    if in_parent() {
        return;
    }
    let cut = r#"{"state":"cut","why":"limit","n":2,"until":4000000000}"#;
    let stand = stand_in("cut", StatusCode::OK, cut);
    let (state, id) = signed_in(Some(stand.program.clone())).await;
    let marked = async |request: &str| {
        let letter = replay::Letter::of(None, None);
        let key = replay::key(&id, "mira", request);
        let replay::Begin::Fresh(mut guard) =
            state.replays.begin_letter(key.clone(), letter.clone())
        else {
            panic!("a new letter")
        };
        program::chat(&state, Some(&mut guard), &id, letter_of(&id, request)).await;
        drop(guard);
        matches!(
            state.replays.record(&key, &letter),
            replay::Record::Marked(_)
        )
    };
    assert!(marked("c1").await, "it would be paid for twice");
    let refused = r#"{"state":"failed","why":"limit","n":3,"until":4000000000}"#;
    *stand.told.lock().unwrap() = (StatusCode::OK, refused.into());
    assert!(!marked("c2").await, "refused before any work");
    // Last: it signs the profile out.
    let cut = r#"{"state":"cut","why":"sign_in","n":4}"#;
    *stand.told.lock().unwrap() = (StatusCode::OK, cut.into());
    assert!(marked("c3").await, "it would be paid for twice");
}

#[tokio::test]
async fn a_turn_cut_by_a_pause_is_closed() {
    if in_parent() {
        return;
    }
    let stand = stand_in("paused", StatusCode::OK, r#"{"state":"asked","n":1}"#);
    let (state, id) = signed_in(Some(stand.program.clone())).await;
    let pausing = async {
        while !stand
            .asked
            .lock()
            .unwrap()
            .iter()
            .any(|a| a.starts_with("GET /v1/turns/"))
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        app_core::pause::set(true);
    };
    let chat = program::chat(&state, None, &id, letter_of(&id, "p1"));
    let both = async { tokio::join!(chat, pausing) };
    let (response, ()) = timeout(Duration::from_secs(10), both).await.unwrap();
    app_core::pause::set(false);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["started"], true, "{body}");
    let asked = stand.asked.lock().unwrap().clone();
    assert!(asked.iter().any(|a| a.ends_with("/stop")), "{asked:?}");
    assert!(closed(&stand, &id).await);
}

/// The server restarted while a turn was out: nobody waits for it, and the question about its letter is
/// the first to hear of its end.
#[tokio::test]
async fn a_turn_nobody_waits_for_after_a_restart_is_closed() {
    if in_parent() {
        return;
    }
    let done = r#"{"state":"answered","n":2,"text":"Done."}"#;
    let stand = stand_in("restart", StatusCode::OK, done);
    let (state, id) = signed_in(Some(stand.program.clone())).await;
    let turn = "r1";
    let ask = json!({
        "agent": "mira", "task": null, "turn": turn, "profile": id, "message": "The letter", "chat": {},
    });
    let declared = program::operation(&state, "declare", &ask).await;
    assert!(declared["refused"].is_null(), "{declared}");
    let letter = replay::Letter::of(None, None);
    let key = replay::key(&id, "mira", "restart");
    let replay::Begin::Fresh(mut guard) = state.replays.begin_letter(key.clone(), letter.clone())
    else {
        panic!("a new letter")
    };
    let mark = replay::Trace {
        session: format!("{}{turn}", replay::PROGRAM_TURN),
        offset: 0,
        store: None,
    };
    guard.sent(Some(mark)).unwrap();
    drop(guard);
    assert!(!closed(&stand, &id).await, "the turn is open");
    let program = Some(&*stand.program);
    let outcome = program::outcome(Some(&state), program, &state.replays, &key, &letter).await;
    assert!(matches!(
        outcome,
        Some(super::super::outcome::Outcome::Answered(reply)) if reply == "Done."
    ));
    assert!(closed(&stand, &id).await);
}

/// The status a task's letter is answered with when its turn stands as `told`, and whether its mark stays:
/// a marked letter does not go to a model again by itself.
async fn task_letter(state: &Shared, stand: &StandIn, id: &str, told: &str) -> (StatusCode, bool) {
    *stand.told.lock().unwrap() = (StatusCode::OK, told.into());
    let request = format!("task-{}", stand.asked.lock().unwrap().len());
    let letter = replay::Letter::of(Some("t"), Some("work"));
    let key = replay::key(id, "mira", &request);
    let replay::Begin::Fresh(mut guard) = state.replays.begin_letter(key.clone(), letter.clone())
    else {
        panic!("a new letter")
    };
    let mut asked = letter_of(id, &request);
    // The fixture's ready copy is on the branch of task `t`.
    asked["taskId"] = json!("t");
    let response = program::chat(state, Some(&mut guard), id, asked).await;
    drop(guard);
    let marked = matches!(
        state.replays.record(&key, &letter),
        replay::Record::Marked(_)
    );
    (response.status(), marked)
}

async fn a_task_letter_goes_again_only_if_no_model_was_asked(why: &str) {
    let stand = stand_in(why, StatusCode::OK, r#"{"state":"asked","n":1}"#);
    let (state, id) = signed_in(Some(stand.program.clone())).await;
    let cut = format!(r#"{{"state":"cut","why":"{why}","n":2}}"#);
    let (_, marked) = task_letter(&state, &stand, &id, &cut).await;
    assert!(marked, "the work would be done twice");
    let waiting = format!(r#"{{"state":"waiting","why":"{why}","n":3}}"#);
    let (status, marked) = task_letter(&state, &stand, &id, &waiting).await;
    assert!(!marked, "no model was asked: {status}");
}

#[tokio::test]
async fn a_task_the_model_has_worked_on_does_not_go_again_after_a_sign_in() {
    if in_parent() {
        return;
    }
    a_task_letter_goes_again_only_if_no_model_was_asked("sign_in").await;
}

#[tokio::test]
async fn a_task_the_model_has_worked_on_does_not_go_again_after_a_question() {
    if in_parent() {
        return;
    }
    a_task_letter_goes_again_only_if_no_model_was_asked("person").await;
}

/// What a chat is answered, waited for only so long.
async fn answered(state: &Shared, letter: &Value) -> (StatusCode, Value) {
    let chat = chat_reply(State(state.clone()), Body::from(letter.to_string()));
    let response = timeout(Duration::from_secs(10), chat)
        .await
        .expect("the chat was not answered");
    let status = response.status();
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

/// Until the program has been asked how a turn stands.
async fn waited_for(stand: &StandIn) {
    let looked = async {
        while !stand
            .asked
            .lock()
            .unwrap()
            .iter()
            .any(|a| a.starts_with("GET /v1/turns/"))
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(Duration::from_secs(10), looked)
        .await
        .expect("the program was not asked");
}

fn turns_handed(stand: &StandIn) -> usize {
    let asked = stand.asked.lock().unwrap();
    asked
        .iter()
        .filter(|a| a.starts_with("PUT /v1/turns/"))
        .count()
}

/// F54: the turn is the server's own, not the request's: whoever asked goes away and it goes on, and the
/// same letter asked again gets that one paid answer. The turn a machine runs for its server is its order's.
#[tokio::test]
async fn a_turn_outlives_its_request_and_is_paid_once() {
    if in_parent() {
        return;
    }
    let at_work = r#"{"state":"asked","n":1}"#;
    let stand = stand_in("outlives", StatusCode::OK, at_work);
    let (state, id) = signed_in(Some(stand.program.clone())).await;
    let letter = letter_of(&id, "closed-tab");
    let send = |letter: Value| {
        let state = state.clone();
        chat_reply(State(state), Body::from(letter.to_string()))
    };
    let first = tokio::spawn(send(letter.clone()));
    waited_for(&stand).await;
    first.abort();
    assert!(first.await.is_err());
    assert_eq!(answered(&state, &letter).await.0, StatusCode::CONFLICT);
    *stand.told.lock().unwrap() = (
        StatusCode::OK,
        r#"{"state":"answered","n":2,"text":"Thought long"}"#.into(),
    );
    let done = timeout(Duration::from_secs(10), async {
        loop {
            let (status, body) = answered(&state, &letter).await;
            if status != StatusCode::CONFLICT {
                break body;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the turn did not end");
    assert_eq!(done["reply"], "Thought long", "{done}");
    assert_eq!(turns_handed(&stand), 1);

    *stand.told.lock().unwrap() = (StatusCode::OK, at_work.into());
    let order = letter_of(&id, "broken-off");
    let delegated = Some(axum::Extension(app_core::access::Delegated));
    let body = Body::from(order.to_string());
    let broken = tokio::spawn(chat_route(State(state.clone()), delegated, body));
    stand.asked.lock().unwrap().clear();
    waited_for(&stand).await;
    broken.abort();
    assert!(broken.await.is_err());
    let (_, again) = answered(&state, &order).await;
    assert_eq!(again["code"], "outcome_unknown", "{again}");
}

/// Whether the hanging opening was reached, and whether it may end.
static OPENING: Mutex<(bool, bool)> = Mutex::new((false, false));
static OPENED: std::sync::Condvar = std::sync::Condvar::new();

fn hanging_copy(
    _: &app_core::access::Principal,
    _: &str,
    _: Value,
) -> Result<super::super::super::Lent, app_platform::operations::OperationError> {
    let mut at = OPENING.lock().unwrap();
    at.0 = true;
    OPENED.notify_all();
    drop(OPENED.wait_timeout_while(at, Duration::from_secs(20), |at| !at.1));
    Err(app_platform::operations::OperationError::Forbidden)
}

/// An agent whose copy takes long to open holds only itself: another agent's turn starts and is answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hanging_opening_of_one_agents_copy_holds_no_other_turn() {
    if in_parent() {
        return;
    }
    let done = r#"{"state":"answered","n":2,"text":"Answered"}"#;
    let stand = stand_in("hanging", StatusCode::OK, done);
    let (state, id) = signed_in_with(Some(stand.program.clone()), hanging_copy).await;
    let mut slow = letter_of(&id, "slow");
    slow["taskId"] = json!("t");
    let waiting = tokio::spawn(chat_reply(
        State(state.clone()),
        Body::from(slow.to_string()),
    ));
    let reached = tokio::task::spawn_blocking(|| {
        let at = OPENING.lock().unwrap();
        let wait = OPENED.wait_timeout_while(at, Duration::from_secs(10), |at| !at.0);
        wait.unwrap().0.0
    });
    assert!(reached.await.unwrap(), "the copy was not opened");
    let mut other = letter_of(&id, "other");
    other["agentId"] = json!("liza");
    let other = answered(&state, &other).await;
    OPENING.lock().unwrap().1 = true;
    OPENED.notify_all();
    timeout(Duration::from_secs(10), waiting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(other.1["reply"], "Answered", "{}", other.1);
}

/// The core takes such a turn up again by itself, so whoever asked waits for its answer.
#[tokio::test]
async fn a_turn_that_waits_for_room_or_for_another_is_waited_for() {
    if in_parent() {
        return;
    }
    let stand = stand_in(
        "room",
        StatusCode::OK,
        r#"{"state":"waiting","n":0,"why":"memory"}"#,
    );
    let (state, id) = signed_in(Some(stand.program.clone())).await;
    for why in ["memory", "behind"] {
        let waits = format!(r#"{{"state":"waiting","n":0,"why":"{why}"}}"#);
        *stand.told.lock().unwrap() = (StatusCode::OK, waits);
        let comes = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let done = r#"{"state":"answered","n":1,"text":"Done."}"#;
            *stand.told.lock().unwrap() = (StatusCode::OK, done.into());
        };
        let letter = letter_of(&id, why);
        let both = async { tokio::join!(answered(&state, &letter), comes) };
        let ((status, body), ()) = timeout(Duration::from_secs(10), both).await.unwrap();
        assert_eq!(status, StatusCode::OK, "{why}: {body}");
        assert_eq!(body["reply"], "Done.", "{why}: {body}");
    }
    // Nothing takes this one up again: it is answered at once, in the console's words.
    let broken = r#"{"state":"waiting","n":0,"why":"console","said":"it draws nothing"}"#;
    *stand.told.lock().unwrap() = (StatusCode::OK, broken.into());
    let letter = letter_of(&id, "console");
    let asked = timeout(Duration::from_secs(10), answered(&state, &letter)).await;
    let (status, body) = asked.expect("the wait goes on for ever");
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
    assert_eq!(body["error"], "it draws nothing", "{body}");
}

/// A limit that names no reset may be a busy server: the person reads what the provider said.
#[tokio::test]
async fn a_busy_server_is_told_in_the_providers_words() {
    if in_parent() {
        return;
    }
    let busy = r#"{"state":"failed","why":"limit","n":2,"said":"529 Overloaded"}"#;
    let stand = stand_in("busy", StatusCode::OK, busy);
    let (state, id) = signed_in(Some(stand.program.clone())).await;
    let (status, body) = answered(&state, &letter_of(&id, "o1")).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
    assert_eq!(body["error"], "529 Overloaded", "{body}");
    assert_eq!(body["reason"], "limit", "{body}");
    let used_up = r#"{"state":"failed","why":"limit","n":3,"until":4000000000,"said":"429"}"#;
    *stand.told.lock().unwrap() = (StatusCode::OK, used_up.into());
    let (status, body) = answered(&state, &letter_of(&id, "o2")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["error"], "The limit is used up", "{body}");
}

/// A turn that failed for the owner to act on says why: 502 with `reason` `limit` or `sign_in`.
#[tokio::test]
async fn a_limit_and_a_refused_sign_in_name_their_reason_in_the_502() {
    if in_parent() {
        return;
    }
    let stand = stand_in("reason", StatusCode::OK, r#"{"state":"asked","n":1}"#);
    let (state, id) = signed_in(Some(stand.program.clone())).await;
    // The sign-in last: it closes the profile.
    for (why, reason) in [
        ("model", None),
        ("limit", Some("limit")),
        ("sign_in", Some("sign_in")),
    ] {
        let told = format!(r#"{{"state":"failed","why":"{why}","n":2}}"#);
        *stand.told.lock().unwrap() = (StatusCode::OK, told);
        let (status, body) = answered(&state, &letter_of(&id, why)).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{why}: {body}");
        assert_eq!(
            body.get("reason").and_then(Value::as_str),
            reason,
            "{why}: {body}"
        );
    }
}
