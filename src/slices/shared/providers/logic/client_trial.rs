//! F94: the trial of a downloaded CLI before it is put in use, without any account and in a home of its own:
//! its terminal start shows the screen Hornhoof knows and no other question, and Claude's `setup-token` gives
//! the sign-in link Hornhoof accepts. What the pinned versions were measured for is measured again here.
use super::super::{Dir, TempDir, resources};
use super::client_turn;
use super::client_update::Verdict;
use super::clients::{Client, Shelf};
use super::consent::owner_action;
use super::opencode_trial;
use super::places::{CLAUDE_ARGS, uuid};
use super::runtime::terminal;
use super::setup_token::SignInPane;
use app_platform::aicore::Aicore;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Twice what a lane waits for a first screen: Claude says it is not logged in only some seconds after it,
/// and a loaded machine is slow.
pub(super) const SCREEN: Duration = Duration::from_secs(90);
const TRIAL_MODEL: &str = "trial";
const POLL: Duration = Duration::from_millis(200);

/// What a start without an account must show: `consent.rs`'s name of the owner's screen, or for OpenCode,
/// which asks nothing, its input line.
fn expected(client: Client, screen: &str) -> Option<bool> {
    let provider = match client {
        Client::Claude => "claude",
        Client::Codex => "plan",
        Client::Kimi => "kimi",
        Client::OpenCode => {
            return screen
                .to_lowercase()
                .contains("ask anything")
                .then_some(true);
        }
        Client::Antigravity => return Some(false),
    };
    owner_action(provider, screen).map(|kind| kind == "login")
}

struct TrialPane {
    dir: TempDir,
    program: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
    work: PathBuf,
    patience: Duration,
}

impl terminal::PaneTarget for TrialPane {
    fn dir(&self) -> &Dir {
        &self.dir
    }
    fn cwd(&self) -> PathBuf {
        self.work.clone()
    }
    fn command(&self) -> (PathBuf, Vec<String>) {
        (self.program.clone(), self.args.clone())
    }
    fn env(&self) -> Vec<(String, String)> {
        self.env.clone()
    }
}

/// The environment of a lane, every folder of its own in the trial's `home`.
fn environment(home: &Path, work: &Path) -> Vec<(String, String)> {
    let home = home.to_string_lossy();
    let homes = [
        "HOME",
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
        "KIMI_CODE_HOME",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
    ];
    let fixed = [
        ("TMPDIR", work.to_str().unwrap_or("/tmp")),
        ("PATH", "/usr/bin:/bin"),
        ("LANG", "C.UTF-8"),
        ("BROWSER", "/usr/bin/false"),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ("KIMI_CODE_TRUST_WORKSPACE", "1"),
    ];
    homes
        .into_iter()
        .map(|k| (k, home.as_ref()))
        .chain(fixed)
        .chain(super::claude::QUIET)
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// What a lane in the container starts the client with, from the lane's own builders.
fn lane_args(client: Client) -> Vec<String> {
    match client {
        Client::Claude => ["--session-id".to_owned(), uuid()]
            .into_iter()
            .chain(CLAUDE_ARGS.iter().map(|x| (*x).to_owned()))
            .collect(),
        Client::Kimi => vec!["--auto".to_owned()],
        // The TUI's own shared server would stay behind the trial (and update itself).
        Client::Codex => {
            let settings = super::program::codex_settings().into_iter();
            let config =
                settings.flat_map(|(name, value)| ["-c".into(), format!("{name}={value}")]);
            std::iter::once("--no-daemon".into())
                .chain(config)
                .collect()
        }
        Client::OpenCode => opencode_trial::args(TRIAL_MODEL).into(),
        Client::Antigravity => vec![],
    }
}

/// OpenCode's config and environment as a lane has them, with a gateway nothing listens on.
fn opencode_lane(lane: &Dir, path: &Path) -> Option<Vec<(String, String)>> {
    let nowhere = opencode_trial::Gateway {
        url: "http://127.0.0.1:9".into(),
        token: "trial".into(),
        model: TRIAL_MODEL.into(),
        anthropic: false,
        limits: Default::default(),
    };
    opencode_trial::seed(lane).ok()?;
    Some(opencode_trial::env(path, &nowhere))
}

impl Drop for TrialPane {
    fn drop(&mut self) {
        terminal::kill_server_sync(self);
    }
}

/// What the start showed, or that nothing known was seen in time.
async fn shows_its_screen(client: Client, pane: &TrialPane) -> Verdict {
    if terminal::start(pane, 200, 50).await.is_err() {
        return Verdict::Silent;
    }
    let looked = tokio::time::timeout(pane.patience, async {
        loop {
            tokio::time::sleep(POLL).await;
            let args = ["capture-pane", "-p", "-t", terminal::SESSION];
            let screen = terminal::run(pane, &args, None).await?;
            if let Some(known) = expected(client, &String::from_utf8_lossy(&screen)) {
                return Some(known);
            }
        }
    });
    match looked.await.ok().flatten() {
        Some(true) => Verdict::Fit,
        Some(false) => Verdict::Unfit,
        None => Verdict::Silent,
    }
}

/// The link of Claude's `setup-token`: one that Hornhoof does not accept is told from none at all.
async fn gives_its_link(file: &Path, home: &Path, work: &Path, patience: Duration) -> Verdict {
    let Some(signin) = SignInPane::start(file, home, work).await else {
        return Verdict::Silent;
    };
    match tokio::time::timeout(patience, signin.link()).await {
        Ok(Some(_)) => Verdict::Fit,
        _ if signin.shows_another_link().await => Verdict::Unfit,
        _ => Verdict::Silent,
    }
}

/// `node` runs a script (Kimi); `patience`: how long each screen is waited for.
pub(super) async fn run(
    shelf: &Shelf,
    client: Client,
    file: &Path,
    node: &Path,
    patience: Duration,
    core: Option<&Aicore>,
) -> Verdict {
    let verdict = run_in(shelf, client, file, node, patience, core).await;
    shelf.clear(client.name());
    verdict.unwrap_or(Verdict::Silent)
}

/// `None`: the trial itself could not be set up.
async fn run_in(
    shelf: &Shelf,
    client: Client,
    file: &Path,
    node: &Path,
    patience: Duration,
    core: Option<&Aicore>,
) -> Option<Verdict> {
    let root = shelf.scratch(client.name())?;
    let rel = Path::new("scratch").join(client.name());
    // `signin`: the home or folder of the second step.
    for folder in ["home", "work", "signin"] {
        shelf.dir.create_dir_all(rel.join(folder), 0o700).ok()?;
    }
    let (home, work) = (root.join("home"), root.join("work"));
    if client == Client::Claude {
        // As a lane writes it: onboarding done and its own folder trusted.
        super::places::prepare_claude_config(&shelf.dir, &rel.join("home"), &work).ok()?;
    }
    let env = match client {
        Client::OpenCode => opencode_lane(&shelf.dir.sub(rel.join("home")).ok()?, &home)?,
        _ => environment(&home, &work),
    };
    let script = file.to_string_lossy().into_owned();
    let (program, args) = match client {
        Client::Kimi => (node.to_owned(), [vec![script], lane_args(client)].concat()),
        _ => (file.to_owned(), lane_args(client)),
    };
    let pane = TrialPane {
        dir: resources().temp_short("trial").ok()?,
        program,
        args,
        env,
        work: work.clone(),
        patience,
    };
    let shown = shows_its_screen(client, &pane).await;
    drop(pane);
    if shown != Verdict::Fit {
        return Some(shown);
    }
    // What Hornhoof itself asks of the client where that is not its screen: the sign-in link, and a whole turn.
    if client == Client::Claude {
        let link = gives_its_link(file, &root.join("signin"), &work, patience).await;
        if link != Verdict::Fit {
            return Some(link);
        }
    }
    let places = client_turn::Places {
        home: root.join("home"),
        work,
        serve: shelf.dir.sub(rel.join("signin")).ok()?,
    };
    Some(client_turn::run(client, file, places, patience, core).await)
}

#[cfg(test)]
#[path = "../tests/client_trial_tests.rs"]
mod tests;
