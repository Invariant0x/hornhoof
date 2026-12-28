//! F94: the trial of a downloaded client, on stand-in scripts in a real tmux.
use super::*;
use app_platform::aicore::Aicore;
use axum::{Router, body::Bytes, http::Method, http::Uri};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::{fs, os::unix::fs::PermissionsExt};

fn link() -> String {
    format!("https://claude.ai/oauth/authorize?{}", "a".repeat(44))
}

fn program(shelf: &Shelf, script: &str) -> PathBuf {
    let path = shelf.dir.join("program").unwrap();
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

/// A stand-in of `claude`: what it shows at its start and what `setup-token` prints.
fn claude(shown: &str, printed: &str) -> String {
    format!(
        r#"case "$1" in setup-token) echo '{printed}'; exec sleep 600;; esac
echo '{shown}'; exec sleep 600"#
    )
}

/// A stand-in of the core's program: at the turn its client tells the model the agent was led to the output of
/// a command (`ran`), and the turn is answered with `said`.
struct Program {
    held: Arc<Aicore>,
    folder: PathBuf,
    /// The agents it was told of: the path and the declaration.
    declared: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn core(ran: &'static str, said: &'static str) -> Program {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    // Short enough for a socket's path.
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let folder = std::env::temp_dir().join(format!("ct{n}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let socket = tokio::net::UnixListener::bind(folder.join("socket")).unwrap();
    let led = Arc::new(Mutex::new(String::new()));
    let declared = Arc::new(Mutex::new(Vec::new()));
    let told = declared.clone();
    let app = Router::new().fallback(move |method: Method, uri: Uri, sent: Bytes| {
        let (led, told) = (led.clone(), told.clone());
        async move {
            let sent: Value = serde_json::from_slice(&sent).unwrap_or_default();
            if method == Method::PUT && uri.path().starts_with("/v1/agents/") {
                let path = uri.path().to_owned();
                told.lock().unwrap().push((path, sent.clone()));
            }
            if let Some(url) = sent["env"]["ANTHROPIC_BASE_URL"].as_str() {
                *led.lock().unwrap() = url.to_owned();
            }
            if method != Method::GET || !uri.path().starts_with("/v1/turns/") {
                return json!({ "state": "asked", "n": 1 }).to_string();
            }
            let url = format!("{}/v1/messages", led.lock().unwrap());
            let result = json!({ "type": "tool_result", "content": ran });
            let body = json!({ "messages": [{ "content": [result] }] });
            reqwest::Client::new()
                .post(url)
                .json(&body)
                .send()
                .await
                .unwrap();
            json!({ "state": "answered", "n": 2, "text": said }).to_string()
        }
    });
    tokio::spawn(async move { axum::serve(socket, app).await });
    let held = Arc::new(Aicore::new("/nonexistent".into(), folder.clone()).unwrap());
    Program {
        held,
        folder,
        declared,
    }
}

/// A shelf where the server has it (`clients::SHELF`), in a folder of the test's own.
fn shelf_of(name: &str) -> Shelf {
    let clients = resources().dir("clients").unwrap();
    let _ = clients.remove_dir_all(name);
    Shelf::new(clients.sub_create(name, 0o700).unwrap())
}

/// The trial's lane starts only with a home in a granted folder.
#[test]
fn the_trial_home_of_a_shelf_as_the_server_makes_it_is_granted() {
    let home = shelf_of("granted").scratch("claude").unwrap().join("home");
    assert!(super::super::staging::granted(&home).is_some());
}

#[tokio::test]
async fn a_trial_tells_a_fit_client_a_wrong_one_and_a_silent_one() {
    let shelf = shelf_of("fit");
    let known = "Not logged in · run /login";
    let good = core("hh-ran", "hh-trial-text");
    let tried_by = async |client, script: String, seconds, told: &Program| {
        let file = program(&shelf, &script);
        let patience = Duration::from_secs(seconds);
        let told = Some(told.held.as_ref());
        run(&shelf, client, &file, Path::new("/bin/sh"), patience, told).await
    };
    let tried = async |client, script, seconds| tried_by(client, script, seconds, &good).await;
    let turns =
        async |told: Program| tried_by(Client::Claude, claude(known, &link()), 20, &told).await;
    assert_eq!(turns(core("hh-ran", "hh-trial-text")).await, Verdict::Fit);
    // The trial goes the agents' own road, under one name for the client.
    let script = claude(known, &link());
    assert_eq!(tried(Client::Claude, script, 20).await, Verdict::Fit);
    let told = good.declared.lock().unwrap().clone();
    let (path, declaration) = &told[0];
    assert_eq!(path, "/v1/agents/trial-claude_code");
    assert_eq!(
        (&declaration["terminal"], &declaration["apart"]),
        (&json!(true), &json!(true))
    );
    // Nothing of it stays: its console and talk are taken back.
    assert_eq!(told[1].0, "/v1/agents/trial-claude_code/floors");
    // Kimi's console keeps no talk apart: the program refuses a declaration that asks for it.
    let other = core("hh-ran", "");
    let login = "echo 'Run /login or /provider to get started.'; sleep 600";
    tried_by(Client::Kimi, login.to_owned(), 3, &other).await;
    assert_eq!(other.declared.lock().unwrap()[0].1["apart"], json!(false));
    // It says the words, and no command of it ran.
    assert_eq!(
        turns(core("not found", "hh-trial-text")).await,
        Verdict::Unfit
    );
    // Its reply is not what the model said, or there is none to read.
    assert_eq!(
        turns(core("hh-ran", "something else")).await,
        Verdict::Unfit
    );
    assert_eq!(turns(core("hh-ran", "")).await, Verdict::Silent);
    let trust = "Quick safety check: is this one you trust?";
    let script = claude(trust, &link());
    assert_eq!(tried(Client::Claude, script, 20).await, Verdict::Unfit);
    let refused = claude(known, "https://claude.ai/oauth/authorize?short");
    assert_eq!(tried(Client::Claude, refused, 3).await, Verdict::Unfit);
    let linkless = claude(known, "one moment");
    assert_eq!(tried(Client::Claude, linkless, 3).await, Verdict::Silent);
    // The known screen is not enough: this one has no `serve` to answer.
    let opencode = "case \"$1\" in serve) exit 1;; esac; echo 'Ask anything…'; sleep 600";
    assert_eq!(
        tried(Client::OpenCode, opencode.to_owned(), 10).await,
        Verdict::Silent
    );
    let unknown = "echo 'What next?'; sleep 600".to_owned();
    assert_eq!(tried(Client::OpenCode, unknown, 2).await, Verdict::Silent);
    let dead = "exit 1".to_owned();
    assert_eq!(tried(Client::OpenCode, dead, 2).await, Verdict::Silent);
}

/// The first screens of the real clients without an account, as they stood in a container (2026-12-22).
#[test]
fn the_screens_of_the_real_clients_are_known() {
    let claude = "                 Not logged in · run /login\n❯\n  ⏵⏵ bypass permissions on";
    let codex = "  Welcome to Codex, OpenAI's command-line coding agent\n  Choose how you want \
        to use Codex.\n> 1. Sign in with ChatGPT\n  2. Sign in with Device Code\n  3. Sign in \
        another way\n  Press enter to continue";
    let kimi = "│  ▐█████▌  Run /login or /provider to get started.\n Never Ask";
    let opencode = "┃  Ask anything… \"Fix broken tests\"\n┃  Task · trial Project";
    for (client, screen) in [
        (Client::Claude, claude),
        (Client::Codex, codex),
        (Client::Kimi, kimi),
        (Client::OpenCode, opencode),
    ] {
        assert_eq!(expected(client, screen), Some(true), "{}", client.name());
    }
}

/// The trial starts each client as a lane in the container does, and a program without arguments still
/// runs without a shell.
#[tokio::test]
async fn a_trial_starts_a_client_as_its_lane_does() {
    assert!(lane_args(Client::Claude).contains(&"--dangerously-skip-permissions".to_owned()));
    assert_eq!(lane_args(Client::Kimi), ["--auto"]);
    assert!(lane_args(Client::Codex).contains(&"approval_policy=\"never\"".to_owned()));
    assert_eq!(
        lane_args(Client::OpenCode),
        ["--model", "project/trial", "--auto"]
    );
    let temp = resources().temp_short("bare").unwrap();
    let shelf = Shelf::new(temp.try_clone().unwrap());
    let script =
        "printf 'Choose how you want to use Codex\\nPress enter to continue\\n'; sleep 600";
    let pane = TrialPane {
        dir: resources().temp_short("trial").unwrap(),
        program: program(&shelf, script),
        args: vec![],
        env: environment(temp.path(), temp.path()),
        work: temp.path().to_path_buf(),
        patience: Duration::from_secs(10),
    };
    assert_eq!(shows_its_screen(Client::Codex, &pane).await, Verdict::Fit);
}

/// F94 on the stand: the real clients, fetched as the server fetches them and tried against the model on this
/// machine. `HORNHOOF_F94_SOURCE` is `pinned` or `newest`; Kimi's node is `HORNHOOF_F94_NODE`.
#[tokio::test]
#[ignore = "downloads the real clients, for a Linux stand"]
async fn f94_the_real_clients_pass_the_trial() {
    use super::super::{client_api::REGISTRY, client_update::Updater, clients};
    let source = std::env::var("HORNHOOF_F94_SOURCE").expect("HORNHOOF_F94_SOURCE");
    assert!(["pinned", "newest"].contains(&source.as_str()), "{source}");
    let node = std::env::var("HORNHOOF_F94_NODE").unwrap_or_else(|_| "/usr/local/bin/node".into());
    let updater = Updater {
        shelf: std::sync::Arc::new(shelf_of("stand")),
        registry: REGISTRY.into(),
        room: |_| true,
        // The trial is run below, on this shelf.
        trial: |_, _| Box::pin(async { Verdict::Fit }),
        image: |_| "/nonexistent/client".into(),
        node: node.into(),
    };
    let mut verdicts = Vec::new();
    for client in Client::ALL {
        // Its publisher gives no checksums, so it is never updated.
        if client == Client::Antigravity {
            continue;
        }
        if source == "pinned" {
            let pin = clients::pin(client).unwrap();
            updater.ensure(client, pin).await.unwrap();
        } else {
            let release = updater.latest(client).await.expect("a newest release");
            assert_eq!(updater.take(client, release).await, Ok(true));
        }
        let file = updater.shelf.path(client).unwrap();
        let began = std::time::Instant::now();
        let told = app_platform::aicore::ship();
        let told = told.as_deref();
        let verdict = run(&updater.shelf, client, &file, &updater.node, SCREEN, told).await;
        println!("{}: {verdict:?} in {:?}", file.display(), began.elapsed());
        verdicts.push((client.name(), verdict));
    }
    assert!(
        verdicts.iter().all(|(_, v)| *v == Verdict::Fit),
        "{verdicts:?}"
    );
}
