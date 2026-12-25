//! F45 (K1): a profile is used only when it is confirmed. A chat turn and a read of limits go to a profile whose
//! sign-in was confirmed (`confirmed: true`). A draft (`false`) and a removed one are refused before any client
//! starts. One nobody has probed yet (`None`: the old file has no such field) is probed once, through its own
//! client, as a list does, and goes on only when that says it is signed in; a draft is never probed again. The
//! Codex client here is a stand-in script that notes each call in `ran`; no account, network or real client is
//! used.
use super::*;
use axum::{body::to_bytes, http::HeaderValue};
use std::{env, fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

const CHILD: &str = "HORNHOOF_F45_CONFIRMED_FIXTURE";
const DRAFT: &str = "pb2";
const SIGNED: &str = "pa1";
const REMOVED: &str = "pd3";
/// Not probed yet (no `confirmed` in the file), and its client says it is not signed in.
const SIGNED_OUT: &str = "pc4";

/// Codex as the limits read meets it: `login status` says signed in through ChatGPT (not in a home that holds
/// `signed-out`); `app-server` answers one window. Every call writes its first word to `ran`.
fn write_codex(root: &Path) {
    let script = format!(
        r#"#!/bin/sh
set -eu
echo "$1" >> '{ran}'
case "$1" in
 login)
   # While the test holds the client (a `hold` file), it waits: a probe that is still running.
   n=0
   while test -e '{hold}' && test "$n" -lt 400; do sleep 0.02; n=$((n+1)); done
   test ! -e "$HOME/signed-out" || {{ echo 'Not logged in' >&2; exit 1; }}
   echo 'Logged in using ChatGPT';;
 app-server)
   # A sign-in into a home that is not signed in: the client says nothing, and the sign-in hangs.
   test ! -e "$HOME/signed-out" || exec sleep 20
   IFS= read -r _
   echo '{{"id":1,"result":{{}}}}'
   IFS= read -r _
   IFS= read -r _
   echo '{{"id":2,"result":{{"rateLimits":{{"primary":{{"usedPercent":12.0,"windowDurationMins":300,"resetsAt":4102444800}}}}}}}}';;
 logout) exit 0;;
 *) exit 1;;
esac
"#,
        ran = root.join("ran").display(),
        hold = root.join("hold").display()
    );
    let path = root.join("codex");
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn private(path: &Path) {
    fs::create_dir_all(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

/// A row of the profiles file; `None`: the old files have no `confirmed` at all.
fn row(id: &str, confirmed: Option<bool>) -> Value {
    let mut row = json!({"id": id, "name": id, "kind": "plan", "calls": 0, "limit": 0, "week": 0});
    if let Some(confirmed) = confirmed {
        row["confirmed"] = json!(confirmed);
    }
    row
}

/// The file the old versions left: the confirmed profile and the draft, no "main" (it comes with no field).
fn write_profiles(root: &Path) {
    let meta = json!({"active": SIGNED, "profiles": [
        row(SIGNED, Some(true)), row(DRAFT, Some(false)), row(SIGNED_OUT, None)]});
    private(&root.join("provider"));
    fs::write(root.join("provider/profiles.json"), meta.to_string()).unwrap();
    // The folders a confirmed profile and the old "main" have.
    private(&root.join("provider/profiles").join(SIGNED));
    private(&root.join("provider/profiles").join(DRAFT));
    private(&root.join("provider/profiles").join(SIGNED_OUT));
    fs::write(
        root.join("provider/profiles")
            .join(SIGNED_OUT)
            .join("signed-out"),
        [],
    )
    .unwrap();
    private(&root.join("provider/codex"));
}

fn calls(root: &Path, word: &str) -> usize {
    fs::read_to_string(root.join("ran"))
        .unwrap_or_default()
        .lines()
        .filter(|l| *l == word)
        .count()
}

async fn read_of(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), MAX_BODY).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn chat(state: &Shared, profile: &str) -> (StatusCode, Value) {
    let body = json!({"expectedProfile": profile, "agentId": "a1", "message": "hello"});
    read_of(chat_reply(State(state.clone()), Body::from(body.to_string())).await).await
}

async fn rates(state: &Shared, profile: &str) -> Value {
    let mut headers = HeaderMap::new();
    headers.insert(
        "x-hornhoof-profile",
        HeaderValue::from_str(profile).unwrap(),
    );
    let (status, body) = read_of(rates_read(State(state.clone()), headers).await).await;
    assert_eq!(status, StatusCode::OK, "{profile}");
    body
}

/// Whether a chat turn for `profile` passes the profile check (and is then only refused for what the turn is).
fn chat_target_ok(profile: &str) -> bool {
    chat_target(profile, &json!({})).is_ok()
}

/// The calling test again in a process of its own, with the stand-in Codex and the files `fixture` writes;
/// it passes when the child did and said so (`tested` in its folder).
fn run_in_child(name: &str, fixture: fn(&Path)) {
    let root = staging::Scratch::temporary().unwrap();
    let temp = &root.0;
    write_codex(temp);
    fs::write(temp.join("codex-code-mode-host"), []).unwrap();
    fixture(temp);
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", name])
        .arg("--nocapture")
        .env_clear()
        .env(CHILD, temp)
        .env("HOME", temp)
        .env("TMPDIR", temp)
        .env("APP_DATA_DIR", temp)
        .env("HORNHOOF_PRIVATE_DIR", temp)
        .env("HORNHOOF_CODEX_BIN", temp.join("codex"))
        .env("HORNHOOF_NODE_BIN", temp.join("unused"))
        .env("HORNHOOF_KIMI_JS", temp.join("unused"))
        .env("HORNHOOF_ANTIGRAVITY_BIN", temp.join("unused"))
        .env("HORNHOOF_CLAUDE_BIN", temp.join("unused"))
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(temp.join("tested").exists(), "{text}");
}

/// A turn or a read for a profile that is not confirmed is refused with the profile's own words. Its limits say
/// `signed_out` when the profile is written down as not signed in, so that the list asks for a sign-in.
async fn refused(state: &Shared, profile: &str, told: &str) {
    let (status, body) = chat(state, profile).await;
    assert_eq!(status, StatusCode::CONFLICT, "{profile}: {body}");
    let login = serde_json::json!({"error": "owner_action_required", "kind": "login"});
    assert_eq!(body, login, "{profile}");
    let limits = rates(state, profile).await;
    assert_eq!(limits["available"], false, "{profile}: {limits}");
    assert_eq!(limits["status"], told, "{profile}");
}

#[tokio::test]
async fn only_a_confirmed_profile_is_chatted_with_or_read_for_limits() {
    let Some(root) = env::var_os(CHILD).map(std::path::PathBuf::from) else {
        run_in_child(std::thread::current().name().unwrap(), write_profiles);
        return;
    };
    let state: Shared = Arc::new(Bridge::default());

    // A draft and a removed profile: refused, and not one client call is made (a draft is not probed). The
    // refusal changes nothing: the file is as it was.
    let before = fs::read(root.join("provider/profiles.json")).unwrap();
    refused(&state, DRAFT, "signed_out").await;
    refused(&state, REMOVED, "unavailable").await;
    assert!(!root.join("ran").exists(), "a client was started");
    assert_eq!(
        fs::read(root.join("provider/profiles.json")).unwrap(),
        before,
        "a refused turn changed the profiles file"
    );
    assert!(!chat_target_ok(DRAFT));

    // A profile nobody has probed, whose client says it is not signed in: probed once, then refused as a draft
    // is, and not probed again; no limits are asked of the client.
    refused(&state, SIGNED_OUT, "signed_out").await;
    refused(&state, SIGNED_OUT, "signed_out").await;
    assert_eq!(calls(&root, "login"), 1, "probed once");
    assert_eq!(calls(&root, "app-server"), 0);
    assert!(!chat_target_ok(SIGNED_OUT));

    // A confirmed profile is as before: it passes the check, and its limits are read once by the client.
    assert!(chat_target_ok(SIGNED));
    let limits = rates(&state, SIGNED).await;
    assert_eq!(limits["available"], true, "{limits}");
    assert_eq!(calls(&root, "app-server"), 1);

    // "Main" of an old file (None) whose client says it is signed in: probed at its first read, with no list
    // before it. Its limits are read (the answer is available), the answer is kept as confirmed, and a chat turn
    // for it passes the profile check. No chat turn is made here: a Codex plan turn with no task is a lawful
    // turn (chat_allowed admits it and a Codex line answers it), which this stand-in does not speak. The probe
    // in the chat path is the SIGNED_OUT case above (its first chat is the one `login`).
    assert_eq!(rates(&state, "main").await["available"], true);
    assert!(profiles::confirmed("main").is_ok());
    assert!(chat_target_ok("main"));

    // The probe is the list's own check and nothing more: the client was asked only `login status` (a probe
    // or a read's sign-in check) and, for the two limits reads, `app-server`; no turn ran, and the profile the
    // probe did not confirm is still not confirmed.
    let ran = fs::read_to_string(root.join("ran")).unwrap();
    assert!(
        ran.lines()
            .all(|word| matches!(word, "login" | "app-server")),
        "{ran}"
    );
    assert_eq!(calls(&root, "app-server"), 2, "{ran}");
    let listed = profiles::list(&state.runtime).await.unwrap();
    let is_listed = |id: &str| {
        listed["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == id)
    };
    assert!(is_listed("main") && is_listed(SIGNED), "{listed}");
    assert!(
        !is_listed(SIGNED_OUT),
        "an unconfirmed profile is listed: {listed}"
    );
    assert!(profiles::confirmed(SIGNED_OUT).is_err());
    fs::write(root.join("tested"), []).unwrap();
}

/// GET /rates of the same profile at the same moment, and twice more in a row, starts the client once; a sign-out and a new sign-in make the
/// next read start it again (the stored answer of the old account is not served to the new one).
#[tokio::test]
async fn the_limits_of_a_profile_are_read_once_a_minute_and_again_after_a_sign_out() {
    let Some(root) = env::var_os(CHILD).map(std::path::PathBuf::from) else {
        run_in_child(std::thread::current().name().unwrap(), write_profiles);
        return;
    };
    let state: Shared = Arc::new(Bridge::default());
    // Two reads at the same moment start the client once, and both get its answer.
    let (first, second) = tokio::join!(rates(&state, SIGNED), rates(&state, SIGNED));
    assert_eq!(first["available"], true, "{first}");
    assert_eq!(second["available"], true, "{second}");
    assert_eq!(
        calls(&root, "app-server"),
        1,
        "two reads at once started the client twice"
    );
    // Two more in a row, as another window or the same screen again would ask: no new client.
    for _ in 0..2 {
        assert_eq!(rates(&state, SIGNED).await["available"], true);
    }
    assert_eq!(calls(&root, "app-server"), 1, "the answer was kept");
    assert_eq!(calls(&root, "login"), 1);
    // The profile is signed out: it is not confirmed any more, and nothing is read for it.
    state.clear(SIGNED);
    profiles::set_connected(SIGNED, false).unwrap();
    assert_eq!(rates(&state, SIGNED).await["available"], false);
    assert_eq!(calls(&root, "app-server"), 1);
    // A new sign-in confirms it again: the next read starts the client (not the old account's stored answer).
    profiles::set_connected(SIGNED, true).unwrap();
    assert_eq!(rates(&state, SIGNED).await["available"], true);
    assert_eq!(calls(&root, "app-server"), 2, "the old answer was served");
    fs::write(root.join("tested"), []).unwrap();
}

/// A check with no ticket and no attempt under way only asks the sign-in's status:
/// that is no end of a sign-in and keeps the stored limits, so the next read starts no client.
#[tokio::test]
async fn asking_the_status_of_a_sign_in_does_not_clear_the_stored_limits() {
    let Some(root) = env::var_os(CHILD).map(std::path::PathBuf::from) else {
        run_in_child(std::thread::current().name().unwrap(), write_profiles);
        return;
    };
    let state: Shared = Arc::new(Bridge::default());
    assert_eq!(rates(&state, SIGNED).await["available"], true);
    assert_eq!(calls(&root, "app-server"), 1);
    for _ in 0..2 {
        let asked = check_login(State(state.clone()), None, Body::from("{}")).await;
        let (status, body) = read_of(asked).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "connected", "{body}");
        assert_eq!(rates(&state, SIGNED).await["available"], true);
    }
    assert_eq!(
        calls(&root, "app-server"),
        1,
        "a status read cleared the limits"
    );
    fs::write(root.join("tested"), []).unwrap();
}

#[tokio::test]
async fn the_button_signs_in_anew_into_a_profile_written_down_as_signed_out() {
    let Some(root) = env::var_os(CHILD).map(std::path::PathBuf::from) else {
        run_in_child(std::thread::current().name().unwrap(), write_profiles);
        return;
    };
    let state: Shared = Arc::new(Bridge::default());
    profiles::set_connected(SIGNED, false).unwrap();
    let ticket = json!({"expectedProfile": SIGNED, "attempt": "0123456789abcdef"});
    let (_, body) = read_of(operate(state, ticket, Operation::Start, true).await).await;
    assert_ne!(body["status"], "connected", "{body}");
    assert_eq!(calls(&root, "login"), 0, "the old sign-in was asked");
    fs::write(root.join("tested"), []).unwrap();
}

#[path = "probe_races_tests.rs"]
mod probe_races_tests;

/// The owner's ship: while a sign-in into one profile was under way, a letter for another was answered busy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_that_hangs_holds_no_turn_of_another_profile() {
    let Some(root) = env::var_os(CHILD).map(std::path::PathBuf::from) else {
        run_in_child(std::thread::current().name().unwrap(), write_profiles);
        return;
    };
    // A turn asks the stored crew who the officer is, and this child process has no catalog yet.
    super::super::ensure_catalog();
    let state: Shared = Arc::new(Bridge::default());
    let ticket = json!({"expectedProfile": SIGNED_OUT, "attempt": "0123456789abcdef"});
    let sign_in = tokio::spawn(operate(
        state.clone(),
        ticket.clone(),
        Operation::Start,
        true,
    ));
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while calls(&root, "app-server") == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the sign-in asked its client");

    let turn = tokio::time::timeout(std::time::Duration::from_secs(9), chat(&state, SIGNED)).await;
    let (status, body) = turn.expect("the turn of another profile was held");
    assert_ne!(body["code"], BUSY_CODE, "{status}: {body}");
    // Only the sign-in asked its client's status: a turn asks none.
    assert_eq!(calls(&root, "login"), 1, "{status}: {body}");
    // The profile being signed into takes no turn, and no second sign-in crosses the first.
    let (status, body) = chat(&state, SIGNED_OUT).await;
    assert_eq!(body["kind"], "login", "{status}: {body}");
    let (status, body) =
        read_of(operate(state.clone(), ticket, Operation::Start, true).await).await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::CONFLICT, &json!(BUSY_CODE))
    );
    assert!(!sign_in.is_finished(), "the sign-in did not hang");
    sign_in.abort();
    fs::write(root.join("tested"), []).unwrap();
}
