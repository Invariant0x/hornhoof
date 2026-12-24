//! Sign-in over the real handlers, with fixture CLIs only: no account, network or real client is used.
//! The steps cover Claude, Kimi and Antigravity: a stale or foreign attempt never finishes or cancels the
//! current one, every way out removes the staging directory, a failed attempt takes no profile slot, and
//! neither the link nor the code reaches an error body, the server's output or the activity feed.
use super::super::staging::Scratch;
use super::super::{Operation, Shared, lane, operate, profiles, profiles_change};
use super::*;
use axum::{
    body::{Body, to_bytes},
    extract::State,
    http::StatusCode,
    response::Response,
};
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

const CHILD: &str = "HORNHOOF_F45_LOGIN_FIXTURE";
const CHALLENGE: &str = "QQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQ";
const TOKEN: &str = "sk-ant-oat01-fixture_token-0123456789abcdefghij";
const SECRETS: [&str; 9] = [
    TOKEN,
    CHALLENGE,
    "local-test-confirmation",
    "invalid-input",
    "ABCD-1234",
    "authorize_device",
    "client_id=fixture",
    "good-code-1234",
    "bad-code-0000",
];

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{body}")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn write_fixtures(root: &Path) {
    // Claude: the link on stderr, the code on stdin, `signed` on success.
    script(
        &root.join("claude"),
        &format!(
            r#"case "$1 ${{2:-}}" in
 "setup-token ")
   printf '%s\n' 'https://claude.ai/oauth/authorize?{CHALLENGE}'
   IFS= read -r value
   test "$value" = "local-test-confirmation" || exit 1
   printf '\n%s\n\nStore this token securely.\n' '{TOKEN}';;
 "auth status")
   if test "${{CLAUDE_CODE_OAUTH_TOKEN:-}}" = '{TOKEN}'; then echo '{{"loggedIn":true,"authMethod":"oauth_token"}}';
   elif test -s "$HOME/signed"; then echo '{{"loggedIn":true,"authMethod":"claude.ai"}}'; else echo '{{"loggedIn":false,"authMethod":"none"}}'; exit 1; fi;;
 *) exit 97;;
esac
"#
        ),
    );
    // Kimi (run as `node main.mjs login --region global`): a device code, then it waits for the gate file.
    let gate = root.join("kimi-gate");
    script(
        &root.join("node"),
        &format!(
            r#"test "$2 $3 $4" = "login --region global"
printf 'Opening browser for Kimi device login: https://www.kimi.com/code/authorize_device?user_code=ABCD-1234\n'
printf 'enter code: ABCD-1234\n'
while ! test -e '{gate}'; do sleep 0.05; done
test "$(cat '{gate}')" = ok
mkdir -p "$HOME/credentials"
printf token > "$HOME/credentials/kimi"
"#,
            gate = gate.display()
        ),
    );
    fs::write(root.join("main.mjs"), "").unwrap();
    // A CLI in a lane: it draws its screen and waits.
    script(&root.join("lane"), "echo ready\nexec sleep 600\n");
    // Antigravity: a Google link on stdout, the code on stdin, `signed` on success.
    script(
        &root.join("agy"),
        r#"case "$1 $2" in
 "login --no-browser")
   printf '%s\n' 'https://accounts.google.com/o/oauth2/v2/auth?client_id=fixture&state=abc'
   IFS= read -r value
   test "$value" = "good-code-1234"
   printf ok > "$HOME/signed";;
 "login --status") test -s "$HOME/signed";;
 *) exit 97;;
esac
"#,
    );
    // Codex: `app-server` speaks the device-code handshake and stays; a file says the client was started at all.
    // Every other call (`login status`) says it is not signed in.
    let ran = root.join("codex-ran");
    script(
        &root.join("codex"),
        &format!(
            r#"case "$1" in
 app-server)
   : > '{ran}'
   IFS= read -r _
   printf '%s\n' '{{"id":1,"result":{{}}}}'
   IFS= read -r _
   IFS= read -r _
   printf '%s\n' '{{"id":2,"result":{{"loginId":"login-1","verificationUrl":"https://auth.openai.com/codex/device","userCode":"WXYZ-1234"}}}}'
   while IFS= read -r _; do :; done;;
 *) echo 'Not logged in' >&2; exit 1;;
esac
"#,
            ran = ran.display()
        ),
    );
}

async fn call(response: Response) -> (StatusCode, Value, String) {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::Null),
        text,
    )
}

fn ticket(profile: &str, attempt: &str) -> Value {
    json!({"expectedProfile": profile, "attempt": format!("attempt-{attempt:0>12}")})
}

/// Staging directories and profile homes left under `provider/<kind>/`.
fn leftovers(root: &Path, kind: &str) -> Vec<String> {
    fs::read_dir(root.join("provider").join(kind))
        .map(|rows| {
            rows.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

struct Run {
    root: PathBuf,
    state: Shared,
    kind: &'static str,
    quiet: Vec<String>,
}

impl Run {
    async fn add(&mut self) -> String {
        let body = json!({"action":"add","kind":self.kind,"name":"Lee"});
        let (status, value, _) = call(
            profiles_change(
                State(self.state.clone()),
                None,
                Body::from(body.to_string()),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{}", self.kind);
        value["active"].as_str().unwrap().to_owned()
    }

    async fn send(&mut self, task: Operation, body: Value, expect: StatusCode) -> Value {
        let (status, value, text) =
            call(operate(self.state.clone(), body, task, false).await).await;
        assert_eq!(status, expect, "{}: {text}", self.kind);
        if value["status"] != "waiting" {
            self.quiet.push(text);
        }
        value
    }

    async fn settle(&mut self, who: &Value) -> Value {
        timeout(Duration::from_secs(8), async {
            loop {
                let next = self
                    .send(Operation::Check, who.clone(), StatusCode::OK)
                    .await;
                if next["status"] != "waiting" {
                    break next;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap()
    }

    fn clean(&self, step: &str) {
        let rows = leftovers(&self.root, self.kind);
        assert!(
            rows.iter().all(|n| !n.starts_with(".hh-claude-")),
            "{} {step}: staging left: {rows:?}",
            self.kind
        );
    }

    async fn profile_count(&self) -> usize {
        profiles::list(&self.state.runtime).await.unwrap()["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["kind"] == self.kind || p["kind"].is_null())
            .count()
    }
}

async fn matrix(root: &Path, kind: &'static str) -> Vec<String> {
    let mut run = Run {
        root: root.to_path_buf(),
        state: Shared::default(),
        kind,
        quiet: vec![],
    };
    let gate = root.join("kimi-gate");
    let good = match kind {
        "claude" => "local-test-confirmation",
        "antigravity" => "good-code-1234",
        _ => "",
    };
    let bad = if kind == "antigravity" {
        "bad-code-0000"
    } else {
        "invalid-input"
    };
    let code = |who: &Value, text: &str| {
        let mut body = who.clone();
        body["code"] = json!(text);
        body
    };

    // 1. A started attempt is the only one that can be checked, confirmed or cancelled.
    let first = run.add().await;
    let mine = ticket(&first, "one");
    let waiting = run
        .send(Operation::Start, mine.clone(), StatusCode::OK)
        .await;
    assert_eq!(waiting["status"], "waiting", "{kind}");
    assert!(waiting["url"].as_str().unwrap().starts_with("https://"));
    let foreign = ticket(&first, "other");
    let elsewhere = ticket("p-someone-else", "one");
    for stranger in [&foreign, &elsewhere] {
        run.send(Operation::Check, stranger.clone(), StatusCode::CONFLICT)
            .await;
        run.send(Operation::Cancel, stranger.clone(), StatusCode::CONFLICT)
            .await;
        run.send(Operation::Start, stranger.clone(), StatusCode::CONFLICT)
            .await;
        run.send(
            Operation::Confirm(String::new()),
            code(stranger, good),
            StatusCode::CONFLICT,
        )
        .await;
    }
    let still = run
        .send(Operation::Check, mine.clone(), StatusCode::OK)
        .await;
    assert_eq!(
        still["status"], "waiting",
        "{kind}: a stranger ended the attempt"
    );

    // 2. The owner's cancel removes everything; a late ticket changes nothing afterwards.
    run.send(Operation::Cancel, mine.clone(), StatusCode::OK)
        .await;
    run.clean("cancel");
    assert!(
        !leftovers(root, kind).contains(&first),
        "{kind}: profile home left"
    );
    assert_eq!(run.profile_count().await, 0);
    let late = run
        .send(Operation::Check, mine.clone(), StatusCode::OK)
        .await;
    assert_eq!(late["status"], "failed", "{kind}");
    run.send(
        Operation::Confirm(String::new()),
        code(&mine, good),
        StatusCode::CONFLICT,
    )
    .await;

    // 3. A late confirmation of the old attempt cannot join the new one.
    let second = run.add().await;
    let fresh = ticket(&second, "two");
    run.send(Operation::Start, fresh.clone(), StatusCode::OK)
        .await;
    run.send(
        Operation::Confirm(String::new()),
        code(&mine, good),
        StatusCode::CONFLICT,
    )
    .await;
    run.send(Operation::Cancel, mine.clone(), StatusCode::CONFLICT)
        .await;
    assert_eq!(
        run.send(Operation::Check, fresh.clone(), StatusCode::OK)
            .await["status"],
        "waiting",
        "{kind}: the old attempt touched the new one"
    );

    // 4. Expiry: the timer (not a poll) ends the wait and removes the staging directory; no slot is taken.
    tokio::time::sleep(Duration::from_millis(3600)).await;
    run.clean("expiry");
    let expired = run
        .send(Operation::Check, fresh.clone(), StatusCode::OK)
        .await;
    assert_eq!(expired["status"], "failed", "{kind}");
    assert_eq!(
        run.profile_count().await,
        0,
        "{kind}: an expired attempt took a slot"
    );

    // 5. A refused code: the attempt fails, nothing is kept.
    let _ = fs::remove_file(&gate);
    let third = run.add().await;
    let refused = ticket(&third, "three");
    run.send(Operation::Start, refused.clone(), StatusCode::OK)
        .await;
    if kind == "kimi" {
        fs::write(&gate, "no").unwrap();
    } else {
        run.send(
            Operation::Confirm(String::new()),
            code(&refused, bad),
            StatusCode::OK,
        )
        .await;
    }
    assert_eq!(run.settle(&refused).await["status"], "failed", "{kind}");
    run.clean("refused");
    assert_eq!(
        run.profile_count().await,
        0,
        "{kind}: a refused attempt took a slot"
    );

    // 6. The right code: connected, one profile, no staging, reusable and deletable.
    let _ = fs::remove_file(&gate);
    let fourth = run.add().await;
    let done = ticket(&fourth, "four");
    run.send(Operation::Start, done.clone(), StatusCode::OK)
        .await;
    if kind == "kimi" {
        fs::write(&gate, "ok").unwrap();
    } else {
        run.send(
            Operation::Confirm(String::new()),
            code(&done, good),
            StatusCode::OK,
        )
        .await;
    }
    assert_eq!(run.settle(&done).await["status"], "connected", "{kind}");
    // The answer was lost on the way and is asked for again.
    let again = run
        .send(Operation::Check, done.clone(), StatusCode::OK)
        .await;
    assert_eq!(again["status"], "connected", "{kind}");
    run.clean("connected");
    assert_eq!(run.profile_count().await, 1, "{kind}");
    assert!(leftovers(root, kind).contains(&fourth));

    if kind == "claude" {
        only_a_renewed_sign_in_ends_old_lanes(&mut run, &fourth, good).await;
    }

    // 7. A confirmed profile is used again with no new sign-in: a start for it answers connected at once, nothing
    // is staged and no slot is taken.
    let reused = run
        .send(Operation::Start, ticket(&fourth, "five"), StatusCode::OK)
        .await;
    assert_eq!(reused["status"], "connected", "{kind}");
    run.clean("reuse");
    assert_eq!(run.profile_count().await, 1, "{kind}: a reuse took a slot");
    assert!(leftovers(root, kind).contains(&fourth));
    let removed = json!({"action":"delete","id":fourth});
    let (status, _, _) = call(
        profiles_change(
            State(run.state.clone()),
            None,
            Body::from(removed.to_string()),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!leftovers(root, kind).contains(&fourth));
    // Asked again, with nothing left to take off: deleted all the same.
    let again = Body::from(removed.to_string());
    let (status, _, _) = call(profiles_change(State(run.state.clone()), None, again).await).await;
    assert_eq!(status, StatusCode::OK);
    run.quiet
}

/// F45: a lane got its sign-in when it started, so a renewed one ends it: the next turn or terminal starts
/// with the new one. A lane opened while the sign-in was under way ends too. An attempt that failed or ran
/// out of time leaves the old sign-in, and ends nothing.
async fn only_a_renewed_sign_in_ends_old_lanes(run: &mut Run, profile: &str, good: &str) {
    // A starting lane asks the stored crew.
    super::super::super::ensure_catalog();
    let target = profiles::confirmed(profile).unwrap();
    for end in ["failed", "expired", "connected"] {
        // An attempt lasts three seconds in tests and a loaded machine may start the lane later: again then.
        let mut ended = false;
        for round in 0..5 {
            let _ = fs::remove_file(target.home.join("claude-oauth-token"));
            let who = ticket(profile, &format!("{end}{round}"));
            let (_, waiting, _) =
                call(operate(run.state.clone(), who.clone(), Operation::Start, false).await).await;
            if waiting["status"] != "waiting" {
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }
            let spec = lane::Spec {
                cli: lane::Cli::Claude,
                bin: run.root.join("lane"),
                lead: vec![],
                model: None,
                effort: None,
            };
            let lanes = run.state.lanes.clone();
            lanes.ensure(&target, "mira", spec).await.unwrap();
            if end == "expired" {
                tokio::time::sleep(Duration::from_millis(3600)).await;
            } else {
                let mut code = who.clone();
                code["code"] = json!(if end == "failed" {
                    "invalid-input"
                } else {
                    good
                });
                let confirm = Operation::Confirm(String::new());
                call(operate(run.state.clone(), code, confirm, false).await).await;
            }
            let status = run.settle(&who).await["status"].clone();
            // The answer was lost on the way and is asked for again: the same.
            let again = operate(run.state.clone(), who.clone(), Operation::Check, false).await;
            assert_eq!(call(again).await.1["status"], status, "{end}");
            if end == "connected" {
                // A restarted server saw no attempt end, so it vouches for none.
                run.state.auth.write().await.login = Default::default();
                let after = operate(run.state.clone(), who.clone(), Operation::Check, false).await;
                assert_eq!(call(after).await.1["status"], "failed");
            }
            if status
                != if end == "connected" {
                    "connected"
                } else {
                    "failed"
                }
            {
                continue;
            }
            let left = lanes.get(profile, "mira", lane::Cli::Claude).await;
            assert_eq!(left.is_none(), end == "connected", "{end}");
            ended = true;
            break;
        }
        assert!(ended, "no attempt ended {end}");
    }
}

fn child(name: &str, root: &Path, wires: bool) -> std::process::Output {
    let mut cmd = Command::new(env::current_exe().unwrap());
    cmd.args(["--exact", name, "--nocapture"])
        .env_clear()
        .env(CHILD, root)
        .env("HOME", root)
        .env("TMPDIR", root)
        .env("APP_DATA_DIR", root)
        .env("HORNHOOF_PRIVATE_DIR", root);
    if wires {
        fs::write(root.join("codex-code-mode-host"), []).unwrap();
        cmd.env("HORNHOOF_CLAUDE_BIN", root.join("claude"))
            .env("HORNHOOF_NODE_BIN", root.join("node"))
            .env("HORNHOOF_KIMI_JS", root.join("main.mjs"))
            .env("HORNHOOF_ANTIGRAVITY_BIN", root.join("agy"))
            .env("HORNHOOF_CODEX_BIN", root.join("codex"));
    }
    cmd.output().unwrap()
}

#[tokio::test]
async fn sign_in_races_cleanup_and_secrets_for_claude_kimi_and_antigravity() {
    let Some(root) = env::var_os(CHILD).map(PathBuf::from) else {
        let root = Scratch::temporary().unwrap();
        write_fixtures(&root.0);
        let run = child(std::thread::current().name().unwrap(), &root.0, true);
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(run.status.success(), "{output}");
        assert!(root.0.join("tested").exists(), "{output}");
        // The server's own output (everything the process printed) never carries a link or a code.
        for secret in SECRETS {
            assert!(
                !output.contains(secret),
                "the server output leaked {secret}"
            );
        }
        return;
    };
    let mut quiet = vec![];
    for kind in ["claude", "kimi", "antigravity"] {
        quiet.extend(matrix(&root, kind).await);
    }
    // Error and plain answers never carry the link or the code.
    for text in &quiet {
        for secret in SECRETS {
            assert!(!text.contains(secret), "a response leaked {secret}: {text}");
        }
    }
    // The activity feed holds only subjects and states.
    let feed = format!("{:?}", app_core::activity::snapshot());
    for secret in SECRETS {
        assert!(!feed.contains(secret), "the activity feed leaked {secret}");
    }
    fs::write(root.join("tested"), []).unwrap();
}

#[tokio::test]
async fn a_delegated_machine_cannot_rename_or_limit_a_profile() {
    let Some(root) = env::var_os(CHILD).map(PathBuf::from) else {
        let root = Scratch::temporary().unwrap();
        let run = child(std::thread::current().name().unwrap(), &root.0, false);
        let mut output = String::from_utf8_lossy(&run.stdout).into_owned();
        output.push_str(&String::from_utf8_lossy(&run.stderr));
        assert!(run.status.success(), "{output}");
        assert!(root.0.join("tested").exists(), "{output}");
        return;
    };
    let state = Shared::default();
    let send = |body: Value, delegated: bool| {
        let state = state.clone();
        async move {
            let who = delegated.then_some(axum::Extension(app_core::access::Delegated));
            call(profiles_change(State(state), who, Body::from(body.to_string())).await).await
        }
    };
    let (status, added, _) = send(json!({"action":"add","kind":"plan","name":"Lee"}), false).await;
    assert_eq!(status, StatusCode::OK);
    let id = added["active"].as_str().unwrap().to_owned();
    let before = fs::read(root.join("provider/profiles.json")).ok();
    for body in [
        json!({"action":"rename","id":id,"name":"Other"}),
        json!({"action":"limit","id":id,"limit":5}),
    ] {
        let (status, reply, text) = send(body.clone(), true).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}: {text}");
        assert!(reply["error"].is_string());
    }
    assert_eq!(
        fs::read(root.join("provider/profiles.json")).ok(),
        before,
        "a refused change wrote"
    );
    // Staging a new profile and selecting stay allowed for the machine.
    let (status, _, text) = send(json!({"action":"add","kind":"plan","name":"Remote"}), true).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let (status, _, text) = send(json!({"action":"select","id":"main"}), true).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    fs::write(root.join("tested"), []).unwrap();
}

#[tokio::test]
async fn a_codex_sign_in_needs_its_ticket_and_a_stranger_gets_nothing_and_ends_nothing() {
    let Some(root) = env::var_os(CHILD).map(PathBuf::from) else {
        let root = Scratch::temporary().unwrap();
        write_fixtures(&root.0);
        let run = child(std::thread::current().name().unwrap(), &root.0, true);
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(run.status.success(), "{output}");
        assert!(root.0.join("tested").exists(), "{output}");
        return;
    };
    let mut run = Run {
        root: root.clone(),
        state: Shared::default(),
        kind: "plan",
        quiet: vec![],
    };
    let ran = root.join("codex-ran");
    let code = |who: &Value, text: &str| {
        let mut body = who.clone();
        body["code"] = json!(text);
        body
    };

    // 1. A start with no ticket is refused, as Claude's is, and the client is not even started.
    let bare = run
        .send(Operation::Start, json!({}), StatusCode::BAD_GATEWAY)
        .await;
    assert!(bare["error"].is_string());
    assert!(!ran.exists(), "a sign-in with no ticket started the client");
    assert_ne!(
        run.send(Operation::Check, json!({}), StatusCode::OK).await["status"],
        "waiting"
    );

    // 2. With its ticket it starts, and the code is for the one who holds the ticket.
    let first = run.add().await;
    let mine = ticket(&first, "one");
    let waiting = run
        .send(Operation::Start, mine.clone(), StatusCode::OK)
        .await;
    assert_eq!(waiting["status"], "waiting");
    assert_eq!(waiting["code"], "WXYZ-1234");
    assert!(ran.exists());

    // 3. No ticket, another attempt's, another profile's: nothing is given and nothing is ended.
    let strangers = [
        json!({}),
        ticket(&first, "other"),
        ticket("p-someone-else", "one"),
    ];
    for stranger in &strangers {
        let (status, body, text) =
            call(operate(run.state.clone(), stranger.clone(), Operation::Check, false).await).await;
        assert_eq!(status, StatusCode::CONFLICT, "{stranger}: {text}");
        assert!(
            body.get("url").is_none() && body["code"] != json!("WXYZ-1234"),
            "{text}"
        );
        assert!(
            !text.contains("WXYZ-1234") && !text.contains("auth.openai.com"),
            "a stranger was given the link or the code: {text}"
        );
        run.send(Operation::Cancel, stranger.clone(), StatusCode::CONFLICT)
            .await;
        run.send(Operation::Start, stranger.clone(), StatusCode::CONFLICT)
            .await;
        run.send(
            Operation::Confirm(String::new()),
            code(stranger, "good-code-1234"),
            StatusCode::CONFLICT,
        )
        .await;
    }
    let still = run
        .send(Operation::Check, mine.clone(), StatusCode::OK)
        .await;
    assert_eq!(still["status"], "waiting", "a stranger ended the attempt");

    // 4. Its owner's cancel ends it; a late ticket changes nothing afterwards.
    run.send(Operation::Cancel, mine.clone(), StatusCode::OK)
        .await;
    let late = run
        .send(Operation::Check, mine.clone(), StatusCode::OK)
        .await;
    assert_eq!(late["status"], "failed");
    fs::write(root.join("tested"), []).unwrap();
}
