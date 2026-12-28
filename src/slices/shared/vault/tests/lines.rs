use super::*;
use app_platform::storage::Store;

fn vault(name: &str) -> (Arc<Vault>, super::super::super::TempDir) {
    super::super::super::ensure_catalog();
    let data = std::env::temp_dir().join(format!("hornhoof-lines-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let store = Store::new(data, 2_000_000)
        .for_slice("shared/vault")
        .unwrap();
    let secret = super::super::super::resources().temp("lines").unwrap();
    let mut vault = Vault::new(store, secret.try_clone().ok());
    vault.lines = app_platform::access::lines::Lines::temp();
    (Arc::new(vault), secret)
}

/// A line of `agent`, with the address of the vault on it.
fn open(vault: &Arc<Vault>, agent: &str, task: Option<&str>) -> Option<Value> {
    vault.lines.serve("vault", app(vault.clone()));
    let mut line = vault.lines.open(agent, task)?;
    line["url"] = format!("{}/vault", line["url"].as_str()?).into();
    Some(line)
}

/// Keeps a made-up entry "GitHub" and gives its id.
fn keeps(vault: &Vault, login: &str, secret: &str) -> String {
    let written =
        json!({ "name": "GitHub", "site": "github.com", "login": login, "secret": secret });
    let added = vault.add(serde_json::from_value(written).unwrap()).unwrap();
    added["id"].as_str().unwrap().to_owned()
}

#[test]
fn a_key_for_git_goes_without_the_line_end_pasted_after_it() {
    let (vault, _secret) = vault("owner");
    let id = keeps(&vault, "ship", "ghp_x\n");
    let got = for_owner(&vault, &id, "checking").unwrap();
    assert_eq!(got["secret"], "ghp_x");
}

#[tokio::test]
async fn a_line_takes_a_secret_by_name_with_a_reason_and_only_while_it_lives() {
    let (vault, _secret) = vault("take");
    let id = keeps(&vault, "ship", "ghp_x\nsecond");
    let line = open(&vault, "ada", Some("T7")).unwrap();
    let url = line["url"].as_str().unwrap();
    assert!(url.starts_with("http://127.0.0.1:"));
    let token = line["token"].as_str().unwrap();
    let http = reqwest::Client::new();
    let take = async |token: &str, body: Value| {
        let sent = http
            .post(format!("{url}/take"))
            .bearer_auth(token)
            .json(&body);
        let answer = sent.send().await.unwrap();
        (answer.status().as_u16(), answer.text().await.unwrap())
    };

    let list = http.get(url).bearer_auth(token).send().await.unwrap();
    let list = list.text().await.unwrap();
    assert!(list.contains("GitHub") && !list.contains("ghp_x"), "{list}");

    let reasoned = json!({ "name": "github", "reason": "git: github.com" });
    assert_eq!(take("not-a-token", reasoned.clone()).await.0, 401);
    assert_eq!(
        take(token, json!({ "name": "nothing", "reason": "x" }))
            .await
            .0,
        404
    );
    // None of the refusals is a taking.
    assert!(
        vault
            .book()
            .ok()
            .unwrap()
            .log
            .iter()
            .all(|l| l.kind != "taken")
    );

    let (status, got) = take(token, reasoned.clone()).await;
    assert_eq!(status, 200);
    let got: Value = serde_json::from_str(&got).unwrap();
    assert_eq!(got["secret"], "ghp_x\nsecond");
    assert_eq!(got["login"], "ship");
    let log = vault.book().ok().unwrap().log;
    let said = log.last().unwrap();
    assert_eq!(
        (said.entry.as_str(), said.kind.as_str()),
        (id.as_str(), "taken")
    );
    assert_eq!(said.agent.as_deref(), Some("ada"));
    assert_eq!(said.task.as_deref(), Some("T7"));
    assert_eq!(said.reason.as_deref(), Some("git: github.com"));

    // Another agent's line: the log names whose token it was, whatever the call says of itself.
    let other = open(&vault, "lara", None).unwrap();
    let other = other["token"].as_str().unwrap();
    let claiming = json!({ "name": "GitHub", "reason": "x", "agent": "ada" });
    assert_eq!(take(other, claiming).await.0, 422);
    let long = format!("ship\nthe  branch {}", "я".repeat(400));
    let body = json!({ "name": "GitHub", "reason": long });
    assert_eq!(take(other, body).await.0, 200);
    let log = vault.book().ok().unwrap().log;
    let said = log.last().unwrap();
    assert_eq!(
        (said.agent.as_deref(), said.task.as_deref()),
        (Some("lara"), None)
    );
    let reason = said.reason.as_deref().unwrap();
    assert!(reason.starts_with("ship the branch я"), "{reason}");
    assert_eq!(reason.chars().count(), 200);

    // A reason not named keeps nothing from the agent: the log says so.
    assert_eq!(take(other, json!({ "name": "GitHub" })).await.0, 200);
    let log = vault.book().ok().unwrap().log;
    assert_eq!(
        log.last().unwrap().reason.as_deref(),
        Some("no reason given")
    );

    // Git's credential helper reads lines, and may name the entry by its id.
    let git = json!({ "name": id, "reason": "git: github.com", "git": true });
    let (status, said) = take(other, git).await;
    assert_eq!(status, 200);
    assert_eq!(said, "username=ship\npassword=ghp_x\nsecond\n");

    vault.lines.revoke(|agent, _| agent == "ada");
    assert_eq!(take(token, reasoned.clone()).await.0, 401);
    assert_eq!(take(other, reasoned).await.0, 200);
}

/// F99: the commands of the instruction, run by a shell; then a reset of the agent's memory.
#[tokio::test(flavor = "multi_thread")]
async fn a_line_reads_and_rewrites_the_notes_of_its_own_agent_only() {
    let (vault, secret) = vault("notes");
    let (ada, lara) = (
        open(&vault, "ada", None).unwrap(),
        open(&vault, "lara", None).unwrap(),
    );
    let file = std::env::temp_dir().join(format!("hornhoof-notes-{}", std::process::id()));
    let run = |line: &Value, command: String| {
        let out = std::process::Command::new("sh")
            .args(["-c", &command])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HORNHOOF_VAULT", line["url"].as_str().unwrap())
            .env("HORNHOOF_VAULT_LINE", line["token"].as_str().unwrap())
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    };
    let save = app_core::vault_words::NOTES_SAVE.replace("FILE", file.to_str().unwrap());
    let read = app_core::vault_words::NOTES_READ.to_owned();
    std::fs::write(&file, "Помнить: ветка main\nвторая строка\n").unwrap();
    assert!(run(&ada, save.clone()).0);
    assert_eq!(
        run(&ada, read.clone()).1,
        "Помнить: ветка main\nвторая строка\n"
    );
    assert_eq!(run(&lara, read.clone()).1, "");
    std::fs::write(&file, "x".repeat(32 * 1024 + 1)).unwrap();
    let (ok, said) = run(&ada, save);
    assert!(
        !ok && said.contains("Notes are longer than 32 KB"),
        "{said}"
    );
    let told = asked(&vault, "ada", None, None, "", Some(&json!(true)));
    assert!(
        told["body"]["text"]
            .as_str()
            .unwrap()
            .starts_with("Помнить"),
        "{told}"
    );
    assert!(
        vault.book().ok().unwrap().log.is_empty(),
        "notes are no taking of a key"
    );
    let later = app_core::clock::now_ms() + 1;
    app_core::exclusion::publish_resets([("ada".to_owned(), later)].into());
    assert_eq!(run(&ada, read).1, "");
    app_core::exclusion::publish_resets(Default::default());
    let _ = std::fs::remove_file(file);
    drop(secret);
}

/// The very commands of the common instruction, run by a shell with real curl against the door.
#[tokio::test(flavor = "multi_thread")]
async fn the_commands_of_the_instruction_list_and_take() {
    let (vault, _secret) = vault("said");
    keeps(&vault, "", "ghp_said");
    let line = open(&vault, "ada", None).unwrap();
    let run = |command: String| {
        let out = std::process::Command::new("sh")
            .args(["-c", &command])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HORNHOOF_VAULT", line["url"].as_str().unwrap())
            .env("HORNHOOF_VAULT_LINE", line["token"].as_str().unwrap())
            .output()
            .unwrap();
        assert!(out.status.success(), "{command}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let listed = run(app_core::vault_words::LIST.to_owned());
    assert!(
        listed.contains("GitHub") && !listed.contains("ghp_said"),
        "{listed}"
    );
    let take = app_core::vault_words::TAKE
        .replace("NAME", "GitHub")
        .replace("WHY", "push the branch");
    assert!(run(take).contains("ghp_said"));
}

#[tokio::test]
async fn on_a_computer_that_joined_a_ship_the_line_takes_from_the_ship_and_is_told_its_refusal() {
    let (mut vault, _secret) = vault("anywhere");
    keeps(&vault, "here", "of-this-computer");
    let asked: Arc<std::sync::Mutex<Vec<Value>>> = Arc::default();
    let seen = asked.clone();
    Arc::get_mut(&mut vault).unwrap().ship = Box::new(move |input| {
        seen.lock().unwrap().push(input.clone());
        if input.get("notes").is_some() {
            let answer = (200, json!({ "text": "kept on the ship" }));
            return Some(Box::pin(async move { answer }));
        }
        let answer = match input["name"].as_str() {
            Some("GitHub") => (
                200,
                json!({ "name": "GitHub", "login": "ship", "secret": "made-up" }),
            ),
            _ => (403, json!({ "error": "The ship gives this turn no keys" })),
        };
        Some(Box::pin(async move { answer }))
    });
    let line = open(&vault, "ada", None).unwrap();
    let url = line["url"].as_str().unwrap();
    let http = reqwest::Client::new();
    let token = line["token"].as_str().unwrap();
    let said = async |sent: reqwest::RequestBuilder| {
        let answer = sent.bearer_auth(token).send().await.unwrap();
        (answer.status().as_u16(), answer.text().await.unwrap())
    };
    let take = |name: &str, git: bool| {
        http.post(format!("{url}/take"))
            .json(&json!({ "name": name, "reason": "push", "git": git }))
    };
    let got = said(take("GitHub", false)).await;
    assert_eq!(got.0, 200);
    assert!(
        got.1.contains("made-up") && !got.1.contains("of-this-computer"),
        "{}",
        got.1
    );
    assert_eq!(
        said(take("GitHub", true)).await.1,
        "username=ship\npassword=made-up\n"
    );
    let refused = said(http.get(url)).await;
    assert_eq!(refused.0, 403);
    assert!(
        refused.1.contains("The ship gives this turn no keys"),
        "{}",
        refused.1
    );
    assert_eq!(
        asked.lock().unwrap()[0],
        json!({ "agent": "ada", "name": "GitHub", "reason": "push" })
    );
    assert_eq!(
        said(http.get(format!("{url}/notes"))).await.1,
        "kept on the ship"
    );
    said(http.post(format!("{url}/notes")).body("mine\nnow")).await;
    let sent = asked.lock().unwrap().clone();
    assert_eq!(
        sent[sent.len() - 2],
        json!({ "agent": "ada", "notes": true })
    );
    assert_eq!(
        sent[sent.len() - 1],
        json!({ "agent": "ada", "notes": "mine\nnow" })
    );
    // Nothing of it is in the book of this computer.
    assert!(
        vault
            .book()
            .ok()
            .unwrap()
            .log
            .iter()
            .all(|line| line.kind != "taken")
    );
}

#[test]
fn a_secret_that_cannot_be_opened_is_refused_and_is_no_taking() {
    let (vault, _secret) = vault("sealed");
    keeps(&vault, "ship", "made-up");
    let spoiled = vault.change(|book| {
        book.entries[0].secret = "spoiled".to_owned();
        Ok(())
    });
    assert!(spoiled.is_ok());
    let got = asked(&vault, "ada", None, Some("GitHub"), "push", None);
    assert_eq!(got["status"], 500, "{got}");
    let log = vault.book().ok().unwrap().log;
    assert!(log.iter().all(|line| line.kind != "taken"));
}

#[test]
fn an_agent_on_another_computer_takes_from_the_ship_and_the_log_says_who_and_for_what() {
    let (vault, _secret) = vault("asked");
    keeps(&vault, "ship", "made-up");
    let listed = asked(&vault, "ada", None, None, "", None);
    assert_eq!(listed["status"], 200);
    assert_eq!(listed["body"]["entries"][0]["name"], "GitHub");
    assert!(!listed.to_string().contains("made-up"));
    let unreasoned = asked(&vault, "ada", None, Some("GitHub"), "  ", None);
    assert_eq!(unreasoned["body"]["secret"], "made-up", "{unreasoned}");
    let got = asked(
        &vault,
        "ada",
        Some("T7".into()),
        Some("github"),
        "push",
        None,
    );
    assert_eq!(got["body"]["secret"], "made-up");
    let book = vault.book().ok().unwrap();
    let taken: Vec<&super::super::Line> = book
        .log
        .iter()
        .filter(|line| line.kind == "taken")
        .collect();
    assert_eq!(taken.len(), 2);
    assert!(
        taken
            .iter()
            .all(|line| line.agent.as_deref() == Some("ada"))
    );
    assert_eq!(taken[0].reason.as_deref(), Some("no reason given"));
    assert_eq!(taken[1].task.as_deref(), Some("T7"));
    assert_eq!(taken[1].reason.as_deref(), Some("push"));
}
