//! F94: the trial of a downloaded client, on stand-in scripts in a real tmux.
use super::*;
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

/// A stand-in of `claude`: what it shows at its start, what `setup-token` prints, and, led to a model, one
/// turn: it tells that model the output of a command, and writes its journal as `journal` says (`$said`:
/// what the model answered).
fn claude(shown: &str, printed: &str, journal: &str) -> String {
    format!(
        r#"case "$1" in setup-token) echo '{printed}'; exec sleep 600;; esac
if [ -z "$ANTHROPIC_BASE_URL" ]; then echo '{shown}'; exec sleep 600; fi
stty -icanon -echo; echo '> '
# Control and G calls the "editor", which writes the letter; Enter sends it.
dd bs=1 count=1 >/dev/null 2>&1; $VISUAL "$CLAUDE_CONFIG_DIR/draft"
asked=$(head -n 1 "$CLAUDE_CONFIG_DIR/draft" | tr -d '"\\'); dd bs=1 count=1 >/dev/null 2>&1
said=$(curl -s "$ANTHROPIC_BASE_URL/v1/messages" -d '{{"messages":[{{"content":[{{"type":"tool_result","content":"hh-ran"}}]}}]}}' | grep -o 'hh-trial-text')
mkdir -p "$CLAUDE_CONFIG_DIR/projects/p"
{{ printf '{{"type":"user","message":{{"content":"%s"}}}}\n' "$asked"; {journal}; }} > "$CLAUDE_CONFIG_DIR/projects/p/$2.jsonl"
exec sleep 600"#
    )
}

/// A journal line of the model's message with this text block, ended by the client's own word.
fn line(text: &str) -> String {
    format!(
        r#"printf '{{"type":"assistant","message":{{"id":"m","content":[{{"type":"text","text":"%s"}}],"stop_reason":"end_turn"}}}}\n' "{text}""#
    )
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
    let tried = async |client, script: String, seconds| {
        let file = program(&shelf, &script);
        let patience = Duration::from_secs(seconds);
        run(&shelf, client, &file, Path::new("/bin/sh"), patience).await
    };
    let claude_is = async |script| tried(Client::Claude, script, 20).await;
    let read = line("$said");
    assert_eq!(claude_is(claude(known, &link(), &read)).await, Verdict::Fit);
    // It says the words, and no command of it ran.
    let idle = claude(known, &link(), &read).replace("hh-ran", "not found");
    assert_eq!(claude_is(idle).await, Verdict::Unfit);
    // Its reply is not what the model said, or there is none to read.
    let other = claude(known, &link(), &line("something else"));
    assert_eq!(claude_is(other).await, Verdict::Unfit);
    let wordless = claude(known, &link(), &line(""));
    assert_eq!(claude_is(wordless).await, Verdict::Silent);
    let trust = "Quick safety check: is this one you trust?";
    assert_eq!(
        claude_is(claude(trust, &link(), &read)).await,
        Verdict::Unfit
    );
    let refused = claude(known, "https://claude.ai/oauth/authorize?short", &read);
    assert_eq!(tried(Client::Claude, refused, 3).await, Verdict::Unfit);
    let linkless = claude(known, "one moment", &read);
    assert_eq!(tried(Client::Claude, linkless, 3).await, Verdict::Silent);
    // The known screen is not enough: these have no app-server and no `serve` to answer.
    let codex = "case \"$1\" in app-server) exit 1;; esac; printf 'Sign in with ChatGPT to use Codex\\nPress enter to continue\\n'; sleep 600";
    assert_eq!(
        tried(Client::Codex, codex.to_owned(), 10).await,
        Verdict::Silent
    );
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
        let verdict = run(&updater.shelf, client, &file, &updater.node, SCREEN).await;
        println!("{}: {verdict:?} in {:?}", file.display(), began.elapsed());
        verdicts.push((client.name(), verdict));
    }
    assert!(
        verdicts.iter().all(|(_, v)| *v == Verdict::Fit),
        "{verdicts:?}"
    );
}
