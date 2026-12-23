// Only the temporary fixture executable below is launched. No user home,
// real command, account or network is required.
use super::super::staging::disconnect;
use super::*;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::{env, fs};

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
    let Some(root) = env::var_os(CHILD).map(PathBuf::from) else {
        let (root, client, _) = fixture();
        let run = std::process::Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env_clear()
            .env(CHILD, &root.0)
            .env("HOME", &root.0)
            .env("TMPDIR", &root.0)
            .env("APP_DATA_DIR", &root.0)
            .env("HORNHOOF_PRIVATE_DIR", &root.0)
            .env("HORNHOOF_CLAUDE_BIN", &client.binary)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(root.0.join("tested").exists());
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
    disconnect(&home).unwrap();
    assert!(!home.exists());
    fs::write(root.join("tested"), []).unwrap();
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
        let execution = std::process::Command::new(env::current_exe().unwrap())
            .arg("--exact")
            .arg(std::thread::current().name().unwrap())
            .env_clear()
            .env(CHILD, &root.0)
            .env("HOME", &root.0)
            .env("TMPDIR", &root.0)
            .env("APP_DATA_DIR", &root.0)
            .env("HORNHOOF_PRIVATE_DIR", &root.0)
            .env("HORNHOOF_CLAUDE_BIN", client.binary)
            .env("HORNHOOF_CODEX_BIN", codex)
            .output()
            .unwrap();
        assert!(
            execution.status.success(),
            "{}",
            String::from_utf8_lossy(&execution.stdout)
        );
        assert!(root.0.join("tested").exists());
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

    let state = Shared::default();
    let empty = json!({"profiles":[],"active":""});
    assert_eq!(profiles::list(&state.runtime).await.unwrap(), empty);
    assert_eq!(profiles::target(None).unwrap().id, "main");
    for attempt in 0..13 {
        let body = json!({"action":"add","kind":"claude","name":"Lee"});
        let added = read(
            profiles_change(
                State(state.clone()),
                None,
                None,
                Body::from(body.to_string()),
            )
            .await,
        )
        .await;
        let id = added["active"].as_str().unwrap();
        assert_eq!(profiles::list(&state.runtime).await.unwrap(), empty);
        let ticket = json!({"expectedProfile":id,"attempt":format!("local-attempt-{attempt:04}")});
        let waiting =
            read(operate(state.clone(), ticket.clone(), Operation::Start, false).await).await;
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
        // An earlier attempt's expiry (3 s in tests) may hold the state for a moment: then ask again.
        let confirmed = loop {
            let answer = operate(
                state.clone(),
                code.clone(),
                Operation::Confirm(String::new()),
                false,
            )
            .await;
            if answer.status() != 409 {
                break answer;
            }
            tokio::time::sleep(Duration::from_millis(8)).await;
        };
        read(confirmed).await;
        let final_status = timeout(Duration::from_secs(5), async {
            loop {
                let answer = operate(state.clone(), ticket.clone(), Operation::Check, false).await;
                if answer.status() != 409 {
                    let next = read(answer).await;
                    if next["status"] != "waiting" {
                        break next["status"].clone();
                    }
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
    read(
        profiles_change(
            State(state.clone()),
            None,
            None,
            Body::from(body.to_string()),
        )
        .await,
    )
    .await;
    let standalone = read(operate(state, json!({}), Operation::Start, false).await).await;
    assert_eq!(standalone["status"], "connected");
    fs::write(root.join("tested"), []).unwrap();
}

#[test]
fn the_models_the_assignment_offers_are_the_models_the_chat_accepts_and_no_other() {
    let offered = super::super::lane::assignment::claude_models();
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
