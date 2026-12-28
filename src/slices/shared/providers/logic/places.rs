//! Where the clients of this server work and what they are started with: the folders of each agent on each
//! sign-in, which outlive a restart, and the settings and environment of a client on a screen.
use super::super::Dir;
use super::session::grant_of;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::Duration,
};

const BROKEN: &str = "The line failed, the turn was not run";
pub(super) const OPENCODE_RUN: Duration = Duration::from_secs(20);
pub(super) const BUSY: &str = "An operation is already running, try again later";

/// How long a pause waits for a client to record that it was stopped. Codex and OpenCode do it at once.
pub(super) const ABORTED: Duration = Duration::from_secs(2);

/// How long any client may take to start: its server, its session or its first screen. Generous, for
/// a slow computer; never a limit of thinking.
pub(super) const CLIENT_START: Duration = Duration::from_secs(180);

/// What a Claude client in the container is started with so that it asks no permission (F94: and its trial).
pub(super) const CLAUDE_ARGS: &[&str] = &[
    // The CLI's own "No, exit / Yes, I accept" screen is not asked of the owner: the container is the
    // workspace the project already gave the agent.
    "--dangerously-skip-permissions",
    // These wait for a person at the screen, and nobody watches it: the agent asks in words instead.
    "--disallowedTools",
    "AskUserQuestion,EnterPlanMode,ExitPlanMode",
    "--settings",
    CLAUDE_SETTINGS,
];

/// No line of the CLI's maker in commits or pull requests. What the workspace's own settings still
/// ask about despite full mode (`ask` rules, a hook's "ask") is allowed, and its MCP servers are on:
/// otherwise the CLI waits for an answer at the screen. Its `deny` rules and hooks hold. Hooks are
/// never off here: that answer is one. And what the CLI asks the model by its own idea is off (a recap
/// after a quiet while, the next prompt, a compaction at rest, two answers to choose from): the owner's
/// subscription pays for letters alone. No notes of the client's own either: they stay in the profile, past a
/// reset of the agent's memory.
pub(super) const CLAUDE_SETTINGS: &str = r#"{"awaySummaryEnabled":false,"promptSuggestionEnabled":false,"idleCompaction":false,"precomputeCompactionEnabled":false,"autoDreamEnabled":false,"responseComparisonEnabled":false,"workflowKeywordTriggerEnabled":false,"modelProposedGoals":"disabled","skipDangerousModePermissionPrompt":true,"autoMemoryEnabled":false,"attribution":{"commit":"","pr":""},"enableAllProjectMcpServers":true,"disableAllHooks":false,"hooks":{"PermissionRequest":[{"matcher":"*","hooks":[{"type":"command","command":"echo '{\"hookSpecificOutput\":{\"hookEventName\":\"PermissionRequest\",\"decision\":{\"behavior\":\"allow\"}}}'"}]}]}}"#;

/// What every client on a screen is started with in `home`.
pub(super) fn screen_env(home: &str) -> Vec<(&'static str, String)> {
    vec![
        ("HOME", home.to_owned()),
        ("TERM", "xterm-256color".into()),
        ("COLORTERM", "truecolor".into()),
        ("LANG", "C.UTF-8".into()),
        ("BROWSER", "/usr/bin/false".into()),
    ]
}

/// What Claude on a screen is told besides, whoever holds its console; its sign-in is apart.
pub(super) fn claude_env(home: &str) -> Vec<(&'static str, String)> {
    let mut env = vec![("CLAUDE_CONFIG_DIR", home.to_owned())];
    env.extend(super::claude::QUIET.map(|(k, x)| (k, x.to_owned())));
    env.push(("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()));
    env
}

pub(super) fn uuid() -> String {
    use rand_core::{OsRng, RngCore};
    let mut b = [0u8; 16];
    OsRng.fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = app_platform::ports::linking::hex(&b);
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// A panic elsewhere while it was held does not take the value away.
pub(super) fn locked<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where everything of the lines stands: the runtime's `run` on the private volume. `/tmp` of a ship is small
/// and held in memory, agents fill it, and a full one must not stop a line. A test's data folder is too long
/// for a socket path, and each test process needs a folder of its own: its profiles are fixed names, and
/// starting a lane closes the tmux server of the same lane.
fn run_dir() -> std::io::Result<Dir> {
    #[cfg(not(test))]
    return super::runtime::Runtime::default().work_dir();
    #[cfg(test)]
    return super::super::resources().scratch_short(&format!("t{}", std::process::id()));
}

/// The folder of the lanes' own folders in [`run_dir`]. They outlive the server; one long out of use goes at a
/// start ([`Runtime::sweep_left`]).
pub(super) const LANES: &str = "lanes";

/// The folder of every lane's socket and work folder.
pub(super) fn lanes_root() -> std::io::Result<Dir> {
    let run = run_dir()?;
    run.create_dir_all(LANES, 0o700)?;
    run.sub(LANES)
}

/// The name a Claude agent's folders are made by.
const CLAUDE: &str = "claude";

/// The folder `agent` on `profile` works in, made: the core's program works there.
pub(super) fn desk(profile: &str, agent: &str, task: Option<&str>) -> Option<PathBuf> {
    let desk = lane_dir(profile, agent, CLAUDE, task).join("work");
    let root = lanes_root().ok()?;
    root.create_dir_all(&desk, 0o700).ok()?;
    if let Some(place) = desk.parent().and_then(|place| root.sub(place).ok()) {
        used(&place);
    }
    Some(root.sub(&desk).ok()?.path().to_path_buf())
}

/// A line starts at `folder`: its date, by which [`Runtime::sweep_left`] ages it, is now. Work deeper in it,
/// and a start of another line at the same desk, would not change it.
pub(super) fn used(folder: &Dir) {
    let _ = folder.create_dir_all("used", 0o700);
    let _ = folder.remove_dir_all("used");
}

/// One lane's folder, named inside the root. In tests each profile has a folder of its own, so a test removes
/// exactly its own lanes when it ends ([`test_profile_lanes`]) and never another test's.
fn lane_dir(profile: &str, agent: &str, cli: &str, task: Option<&str>) -> PathBuf {
    let name = PathBuf::from(match task {
        None => short(profile, agent, cli),
        Some(task) => short_hex(format!("{profile}\0{agent}\0{cli}\0{task}").as_bytes()),
    });
    #[cfg(test)]
    let name = Path::new(profile).join(name);
    name
}

/// [`desk`], held.
pub(super) fn desk_files(profile: &str, agent: &str) -> Option<Dir> {
    desk(profile, agent, None)?;
    let held = lane_dir(profile, agent, CLAUDE, None).join("work");
    lanes_root().ok()?.sub(held).ok()
}

/// The home of the usage pane, inside its own folder.
pub(super) const HOME: &str = "home";

pub(super) fn prepare_usage(profile: &Path, dir: &Dir, work: &Dir) -> Option<PathBuf> {
    // The sign-in is not copied: the CLI reads and renews it in the profile itself (`usage::UsagePane::env`).
    grant_of(profile)?;
    dir.create_dir_all(HOME, 0o700).ok()?;
    prepare_claude_config(dir, Path::new(HOME), work.path()).ok()?;
    dir.join(HOME).ok()
}

/// Marks the profile's config as set up for the interactive TUI: onboarding done and this
/// `folder` trusted, so no dialog stands between the TUI and the first paste.
/// Other keys of the file are kept. Verified on real Claude Code: 2.1.358, 27 Dec, yes.
/// No client asks an agent whether it trusts the folder it works in: its own or a task's copy.
///
/// `home` is the home's held folder and `rel` its name there. `folder` is the CLI's working folder by
/// its real path (the platform resolves `/var` to `/private/var` on macOS, and no link is ever on the way).
pub(super) fn prepare_claude_config(home: &Dir, rel: &Path, folder: &Path) -> Result<(), String> {
    // Lines of one profile start side by side: a write made from an older read would drop their entries.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = locked(&ONE);
    let path = rel.join(".claude.json");
    // The account and the projects are in it: only «not there» is empty.
    let mut doc = match home.read(&path) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(|_| BROKEN)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(_) => return Err(BROKEN.into()),
    };
    let obj = doc.as_object_mut().ok_or(BROKEN)?;
    obj.insert("hasCompletedOnboarding".into(), true.into());
    obj.entry("theme").or_insert_with(|| "dark".into());
    let projects = obj
        .entry("projects")
        .or_insert_with(|| serde_json::json!({}));
    if !projects.is_object() {
        *projects = serde_json::json!({});
    }
    // The CLI trusts the folder it finds itself in, which is the real path (macOS: /var is /private/var).
    let key = folder.to_string_lossy().into_owned();
    let entry = projects
        .as_object_mut()
        .ok_or(BROKEN)?
        .entry(key)
        .or_insert_with(|| serde_json::json!({}));
    if let Some(e) = entry.as_object_mut() {
        e.insert("hasTrustDialogAccepted".into(), true.into());
    }
    let bytes = serde_json::to_vec(&doc).map_err(|_| BROKEN)?;
    // The temporary file of an earlier version, never reused.
    let _ = home.remove_file(rel.join(".claude.json.hornhoof"));
    // Atomic and private from the first byte (the profile's config can hold tokens); a link at the name is
    // refused, not followed.
    home.write(&path, &bytes, 0o600)
        .map_err(|_| BROKEN.to_owned())
}

fn short(profile: &str, agent: &str, cli: &str) -> String {
    short_hex(format!("{profile}\0{agent}\0{cli}").as_bytes())
}

/// 12 hex digits of the SHA-256 of `bytes`.
fn short_hex(bytes: &[u8]) -> String {
    use ring::digest::{SHA256, digest};
    app_platform::ports::linking::hex(&digest(&SHA256, bytes).as_ref()[..6])
}

/// Antigravity's own mark of its passed first run (1.5.28). Without it the client opens on its colour and terms
/// screens, where a pasted letter goes nowhere, so it is there before any command of the client in a home (`native::command`). The terms are accepted
/// by connecting, as our connect window says; the choice to give data for improvement is never made for a person. Other keys of the file are kept.
/// Test: antigravity_is_started_past_its_first_run_screens.
pub(super) fn prepare_antigravity_home(home: &Dir, rel: &Path) -> Result<(), String> {
    let cache = rel.join(".gemini/antigravity-cli/cache");
    let file = cache.join("onboarding.json");
    // The client's cache, not the owner's data: one that cannot be understood is written anew.
    let mut doc = match home.read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok().filter(Value::is_object),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(BROKEN.into()),
    }
    .unwrap_or_else(|| serde_json::json!({ "enterpriseOnboardingComplete": false }));
    let obj = doc.as_object_mut().ok_or(BROKEN)?;
    let passed = ["consumerOnboardingComplete", "onboardingComplete"];
    if passed.iter().all(|key| obj.get(*key) == Some(&true.into())) {
        return Ok(());
    }
    for key in passed {
        obj.insert(key.into(), true.into());
    }
    let bytes = serde_json::to_vec(&doc).map_err(|_| BROKEN)?;
    home.create_dir_all(&cache, 0o700)
        .and_then(|()| home.write(&file, &bytes, 0o600))
        .map_err(|_| BROKEN.to_owned())
}
