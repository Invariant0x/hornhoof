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

/// A stand-in of `claude`: what it shows at its start and what `setup-token` prints.
fn claude(shown: &str, printed: &str) -> String {
    format!(
        "case \"$1\" in setup-token) echo '{printed}';; *) echo '{shown}';; esac\nexec sleep 600"
    )
}

#[tokio::test]
async fn a_trial_tells_a_fit_client_a_wrong_one_and_a_silent_one() {
    let temp = resources().temp_short("fit").unwrap();
    let shelf = Shelf::new(temp.try_clone().unwrap());
    let known = "Not logged in · run /login";
    let tried = async |client, script: String, seconds| {
        let file = program(&shelf, &script);
        let patience = Duration::from_secs(seconds);
        run(&shelf, client, &file, Path::new("/bin/sh"), patience).await
    };
    let claude_is = async |script| tried(Client::Claude, script, 10).await;
    assert_eq!(claude_is(claude(known, &link())).await, Verdict::Fit);
    let trust = "Quick safety check: is this one you trust?";
    assert_eq!(claude_is(claude(trust, &link())).await, Verdict::Unfit);
    let refused = claude(known, "https://claude.ai/oauth/authorize?short");
    assert_eq!(tried(Client::Claude, refused, 3).await, Verdict::Unfit);
    let linkless = claude(known, "one moment");
    assert_eq!(tried(Client::Claude, linkless, 3).await, Verdict::Silent);
    // The known screen is not enough: these have no app-server and no `serve` to answer.
    let codex = "case \"$1\" in app-server) exit 1;; esac; printf 'Sign in with ChatGPT to use Codex\\nPress enter to continue\\n'; sleep 600";
    assert_eq!(tried(Client::Codex, codex.to_owned(), 10).await, Verdict::Silent);
    let opencode = "case \"$1\" in serve) exit 1;; esac; echo 'Ask anything…'; sleep 600";
    assert_eq!(tried(Client::OpenCode, opencode.to_owned(), 10).await, Verdict::Silent);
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
    assert_eq!(lane_args(Client::OpenCode), ["--model", "project/trial"]);
    let temp = resources().temp_short("bare").unwrap();
    let shelf = Shelf::new(temp.try_clone().unwrap());
    let script = "printf 'Choose how you want to use Codex\\nPress enter to continue\\n'; sleep 600";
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
