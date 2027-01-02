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
    let written = serde_json::from_value(written).unwrap();
    let added = vault.add(written, None).unwrap();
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

/// The tools: the list carries no key, a key is only in the answer that was asked for, and neither it nor a
/// refusal's words are in the log.
#[test]
fn a_tool_takes_a_key_and_the_log_says_who_and_for_what_without_it() {
    let (vault, _secret) = vault("tool");
    keeps(&vault, "ship", "made-up");
    let listed = super::super::entries(&vault).ok().unwrap();
    assert!(!listed.to_string().contains("made-up"));
    let got = tool(&vault, "ada", "github", "push");
    assert_eq!(got, json!({ "done": "login: ship\nmade-up" }));
    let no = tool(&vault, "ada", "nothing", "push");
    assert_eq!(no, json!({ "refused": "There is no such entry" }));
    let log = vault.book().ok().unwrap().log;
    let said = serde_json::to_string(&log).unwrap();
    assert!(!said.contains("made-up"), "{said}");
    let takings: Vec<_> = log.iter().filter(|line| line.kind == "taken").collect();
    assert_eq!(takings.len(), 1);
    assert_eq!(takings[0].agent.as_deref(), Some("ada"));
    assert_eq!(takings[0].task, None);
    assert_eq!(takings[0].reason.as_deref(), Some("push"));
}

#[tokio::test]
async fn on_a_computer_that_joined_a_ship_the_line_takes_from_the_ship_and_is_told_its_refusal() {
    let (mut vault, _secret) = vault("anywhere");
    keeps(&vault, "here", "of-this-computer");
    let asked: Arc<std::sync::Mutex<Vec<Value>>> = Arc::default();
    let seen = asked.clone();
    Arc::get_mut(&mut vault).unwrap().ship = Box::new(move |input| {
        seen.lock().unwrap().push(input.clone());
        let answer = match input["name"].as_str() {
            Some("GitHub") => (
                200,
                json!({ "name": "GitHub", "login": "ship", "secret": "made-up" }),
            ),
            _ => (403, json!({ "error": "The ship refuses this" })),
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
    let refused = said(take("nothing", false)).await;
    assert_eq!(refused.0, 403);
    assert!(
        refused.1.contains("The ship refuses this"),
        "{}",
        refused.1
    );
    assert_eq!(
        asked.lock().unwrap()[0],
        json!({ "agent": "ada", "name": "GitHub", "reason": "push" })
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
    let got = asked(&vault, "ada", None, "GitHub", "push");
    assert_eq!(got["status"], 500, "{got}");
    let log = vault.book().ok().unwrap().log;
    assert!(log.iter().all(|line| line.kind != "taken"));
}

#[test]
fn an_agent_on_another_computer_takes_from_the_ship_and_the_log_says_who_and_for_what() {
    let (vault, _secret) = vault("asked");
    keeps(&vault, "ship", "made-up");
    let unreasoned = asked(&vault, "ada", None, "GitHub", "  ");
    assert_eq!(unreasoned["body"]["secret"], "made-up", "{unreasoned}");
    let got = asked(&vault, "ada", Some("T7".into()), "github", "push");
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

/// A key an agent saves is the crew's: another takes the very same text, and the log names who added it.
#[test]
fn an_agent_saves_a_key_that_another_takes_and_none_replaces() {
    let (vault, _secret) = vault("save");
    let key = ["ghp", "_", &"A1b2".repeat(9)].concat();
    let input = json!({ "name": " Deploy ", "site": "github.com", "secret": key });
    let said = saved(&vault, "ada", &input);
    assert_eq!(said, json!({ "done": "Saved in the vault as \"Deploy\"." }));
    let got = tool(&vault, "lara", "deploy", "push");
    assert_eq!(got, json!({ "done": key }));

    let again = json!({ "name": "DEPLOY", "site": "x", "secret": "another" });
    let refused = json!({ "refused": "An entry with this name already exists" });
    assert_eq!(saved(&vault, "lara", &again), refused);
    assert_eq!(tool(&vault, "lara", "Deploy", "push"), json!({ "done": key }));
    let none = saved(&vault, "ada", &json!({ "name": "Empty", "site": "x" }));
    assert_eq!(none, json!({ "refused": "Enter a password or key" }));

    let log = vault.book().ok().unwrap().log;
    let added: Vec<_> = log.iter().filter(|line| line.kind == "created").collect();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].agent.as_deref(), Some("ada"));
    assert!(!serde_json::to_string(&log).unwrap().contains(&key));
    let book = vault.store.read_json::<Value>("vault/entries.json").unwrap();
    assert!(!book.unwrap().to_string().contains(&key));
}

/// The core keeps nothing of the call, and only the secret itself is passed on uncleaned.
#[test]
fn the_tool_that_saves_is_a_secret_one_with_one_whole_field() {
    let contract: Value = serde_json::from_str(include_str!("../contract/operations.json")).unwrap();
    let tool = &contract["save_key"]["tool"];
    assert_eq!(tool["secret"], true);
    assert_eq!(tool["whole"], json!(["secret"]));
    assert_eq!(tool["input"]["required"], json!([]));
}

/// An SSH key an agent made comes back byte for byte: its line breaks and the last one.
#[test]
fn a_whole_key_file_comes_back_byte_for_byte() {
    let (vault, _secret) = vault("file");
    let body = "b3BlbnNzaC1rZXktdjEAAAAA".repeat(3);
    let mark = |end: &str| ["-----", end, " OPENSSH PRIVATE ", "KEY-----"].concat();
    let file = format!("{}\n{body}\n{body}\nAAAECw==\n{}\n", mark("BEGIN"), mark("END"));
    let input = json!({ "name": "Deploy key", "site": "github.com", "secret": file });
    assert!(saved(&vault, "ada", &input)["done"].is_string());
    let got = tool(&vault, "lara", "Deploy key", "push");
    assert_eq!(got, json!({ "done": file }));
}

#[test]
fn an_entry_is_found_by_its_name_or_id_and_only_its_id_is_told() {
    let (vault, _secret) = vault("entry");
    let id = keeps(&vault, "ship", "ghp_x");
    for named in [" github ", "GitHub", &id] {
        assert_eq!(super::super::id_of(&vault, named), Some(id.clone()));
    }
    assert_eq!(super::super::id_of(&vault, "Nothing"), None);
}

#[test]
fn a_kept_entry_is_renamed_and_changed_and_what_is_not_given_stays() {
    let (vault, _secret) = vault("change");
    let id = keeps(&vault, "ship", "ghp_old");
    let said = saved(&vault, "ada", &json!({ "of": "github", "name": "Git" }));
    assert_eq!(said, json!({ "done": "Saved in the vault as \"Git\"." }));
    let got = tool(&vault, "ada", "Git", "push");
    assert_eq!(got, json!({ "done": "login: ship\nghp_old" }));
    saved(&vault, "ada", &json!({ "of": id, "secret": "ghp_new", "login": "bo" }));
    let got = tool(&vault, "ada", "Git", "push");
    assert_eq!(got, json!({ "done": "login: bo\nghp_new" }));
    let none = saved(&vault, "ada", &json!({ "of": "Nothing", "name": "X" }));
    assert_eq!(none, json!({ "refused": "There is no such entry" }));
    let log = vault.book().ok().unwrap().log;
    let changed = log.iter().find(|line| line.kind == "changed").unwrap();
    assert_eq!(changed.agent.as_deref(), Some("ada"));
}
