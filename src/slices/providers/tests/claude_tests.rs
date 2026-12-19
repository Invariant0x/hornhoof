// Only the temporary fixture executable below is launched. No user home,
// real command, account or network is required.
use super::super::staging::disconnect;
use super::*;
use serde_json::json;
use std::fs;
use std::os::unix::fs::PermissionsExt;

fn fixture() -> (Scratch, Client, PathBuf) {
    let root = Scratch::create(&env::temp_dir()).unwrap();
    let binary = root.0.join("client");
    let script = r#"#!/bin/sh
set -eu
test "$HOME" = "$CLAUDE_CONFIG_DIR"
test -d "$HOME"
test -d "$TMPDIR"
test "$PWD" != "$HOME"
test "$BROWSER" = "/usr/bin/false"
case "$1 $2" in
 "auth login")
   test "$3" = --claudeai
   printf 'Sign in\n'
   printf '%s\n' 'https://claude.ai/oauth/authorize?@CHALLENGE@' >&2
   IFS= read -r value
   test "$value" = "local-test-confirmation"
   printf accepted > "$HOME/signed"
   ;;
 "auth status")
   test "$3" = --json
   if test -s "$HOME/signed"; then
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
    .replace("@CHALLENGE@", &"Q".repeat(45));
    fs::write(&binary, script).unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let home = root.0.join("profiles").join("first");
    (root, Client { binary }, home)
}

#[tokio::test]
async fn private_login_can_be_cancelled_retried_and_used_without_tools() {
    let (_root, client, home) = fixture();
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
    verified.publish().unwrap();
    assert!(client.signed_in(&home).await.unwrap());
    assert!(
        !client
            .signed_in(&home.with_file_name("second"))
            .await
            .unwrap()
    );
    let (_, bad) = client.clone().login(&home).await.unwrap();
    let (tx, rx) = mpsc::channel(1);
    tx.send("rejected-input".into()).await.unwrap();
    assert!(bad.finish(rx).await.is_err());
    assert!(client.signed_in(&home).await.unwrap());
    disconnect(&home).unwrap();
    assert!(!home.exists());
}

#[test]
fn accepts_only_the_official_form_and_safe_provider_choices() {
    let link = format!("{AUTH_PREFIX}{}", "x".repeat(45));
    assert!(verification_link(&link));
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
    assert!(options(&json!({"model":"claude-haiku","effort":"high"})).is_err());
    assert!(options(&json!({"model":"gpt-5"})).is_err());
    assert_eq!(options(&json!({"effort":"auto"})).unwrap(), (None, None));
}

#[tokio::test]
async fn accepts_chunked_claudeai_prompt_and_only_claimed_origin() {
    let expected = format!("{AUTH_PREFIX}{}", "0a_B-".repeat(9));
    for s in [format!("Open\n{expected}\nPaste code:"), expected.clone()] {
        let (tx, mut rx) = mpsc::channel(1);
        let (mut writer, reader) = tokio::io::duplex(7);
        let run = tokio::spawn(observe(reader, tx));
        writer.write_all(s.as_bytes()).await.unwrap();
        drop(writer);
        run.await.unwrap();
        assert_eq!(rx.recv().await, Some(expected.clone()));
        assert_eq!(rx.recv().await, None);
    }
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
        let added =
            read(profiles_change(State(state.clone()), None, Body::from(body.to_string())).await)
                .await;
        let id = added["active"].as_str().unwrap();
        assert_eq!(profiles::list(&state.runtime).await.unwrap(), empty);
        let ticket = json!({"expectedProfile":id,"attempt":format!("local-attempt-{attempt:04}")});
        let waiting = read(operate(state.clone(), ticket.clone(), Operation::Start).await).await;
        assert_eq!(waiting["status"], "waiting");
        assert_eq!(profiles::list(&state.runtime).await.unwrap(), empty);
        if attempt < 11 {
            read(operate(state.clone(), ticket, Operation::Cancel).await).await;
            assert!(!root.join("provider/claude").join(id).exists());
            continue;
        }
        let mut code = ticket.clone();
        code["code"] = json!(if attempt == 11 {
            "invalid-input"
        } else {
            "local-test-confirmation"
        });
        read(operate(state.clone(), code, Operation::Confirm(String::new())).await).await;
        let final_status = timeout(Duration::from_secs(3), async {
            loop {
                let next =
                    read(operate(state.clone(), ticket.clone(), Operation::Check).await).await;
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
    read(profiles_change(State(state.clone()), None, Body::from(body.to_string())).await).await;
    let standalone = read(operate(state, json!({}), Operation::Start).await).await;
    assert_eq!(standalone["status"], "connected");
    fs::write(root.join("tested"), []).unwrap();
}
