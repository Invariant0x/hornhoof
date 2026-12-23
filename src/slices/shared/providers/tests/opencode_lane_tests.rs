//! F07/F66: OpenCode in a task's copy, the lane's own pieces (`opencode_lane.rs`). A stand-in `opencode` (a
//! shell script) says what it was given: its arguments, its folder, its environment and its pid. Nothing here
//! needs a boundary, a network or the real CLI, so no test is empty on a machine without them: each checks
//! the line, the environment, the config or what the stand-in wrote.
use super::super::runtime_facts::Source;
use super::*;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::PermissionsExt,
    process::Command,
};

/// What never stands on an OpenCode command line of a lane: a server or an attach to one (step 0), a port,
/// an address or mDNS (they start a listening server), and the switches that approve on their own.
const NEVER: [&str; 9] = [
    "serve",
    "attach",
    "web",
    "--port",
    "--hostname",
    "--mdns",
    "--auto",
    "--yolo",
    "--dangerously-skip-permissions",
];

/// The `OPENCODE_*` switches the lane sets, and no other.
const SWITCHES: [&str; 6] = [
    "OPENCODE_CONFIG",
    "OPENCODE_DISABLE_PROJECT_CONFIG",
    "OPENCODE_DISABLE_AUTOUPDATE",
    "OPENCODE_DISABLE_MODELS_FETCH",
    "OPENCODE_DISABLE_DEFAULT_PLUGINS",
    "OPENCODE_DISABLE_LSP_DOWNLOAD",
];

/// The line that starts the TUI in the copy: `Lent::enter` first, the TUI last.
fn launch_line(
    copy: &Lent,
    bin: &Path,
    session: Option<&str>,
    model: &str,
) -> io::Result<Vec<OsString>> {
    copy.enter(bin, &args(session, model))
}

/// Says what it was given into `$HOME/standin-<first argument>.txt`, then answers `export` and `session` from
/// files the test put beside it. Never listens on anything.
const STAND_IN: &str = r#"#!/bin/sh
mode=$1
out="$HOME/standin-$mode.txt"
{
  echo "pid=$$"
  echo "cwd=$(pwd -P)"
  for a in "$@"; do echo "arg=$a"; done
  /usr/bin/env | /usr/bin/sort | while IFS= read -r line; do echo "env=$line"; done
} > "$out"
case $mode in
  export) [ -f "$HOME/export.json" ] && /bin/cat "$HOME/export.json" ;;
  session) [ -f "$HOME/sessions.json" ] && /bin/cat "$HOME/sessions.json" ;;
esac
exit 0
"#;

/// Variables a shell adds by itself to what it exports; never set by the lane.
const SHELL_ADDS: [&str; 4] = ["PWD", "OLDPWD", "SHLVL", "_"];

struct Scene {
    /// The scene: the lane's folder `lane`, the task's copy `copy`, the stand-in `bin/opencode`.
    root: super::super::super::super::TempDir,
    lane: Dir,
    bin: PathBuf,
}

impl Scene {
    fn new(name: &str) -> Self {
        super::super::super::super::ensure_catalog();
        let root = super::super::super::super::resources().temp(name).unwrap();
        root.sub_create("copy", 0o700).unwrap();
        root.sub_create("bin", 0o700).unwrap();
        let lane = root.sub_create("lane", 0o700).unwrap();
        let bin = root.path().join("bin/opencode");
        fs::write(&bin, STAND_IN).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        Scene { root, lane, bin }
    }
    fn copy(&self) -> Lent {
        self.root.lend("copy").unwrap()
    }
    fn gateway(&self) -> Gateway {
        Gateway {
            url: "http://127.0.0.1:41234/v1".into(),
            token: "lane-token-0123456789abcdef".into(),
            model: "kimi-k2".into(),
            anthropic: false,
        }
    }
    /// Runs a line the way the lane does: cleared environment, then the lane's own.
    fn run(&self, line: &[OsString]) -> std::process::Output {
        Command::new(&line[0])
            .args(&line[1..])
            .env_clear()
            .envs(env(self.lane.path()))
            .current_dir(self.root.path())
            .output()
            .unwrap()
    }
    /// What the stand-in wrote for a mode: its pid, folder, arguments and environment.
    fn said(&self, mode: &str) -> Said {
        let text = fs::read_to_string(folder(self.lane.path()).join(format!("standin-{mode}.txt")))
            .unwrap();
        let mut said = Said::default();
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("pid=") {
                said.pid = v.parse().ok();
            } else if let Some(v) = line.strip_prefix("cwd=") {
                said.cwd = PathBuf::from(v);
            } else if let Some(v) = line.strip_prefix("arg=") {
                said.args.push(v.to_owned());
            } else if let Some(v) = line.strip_prefix("env=")
                && let Some((k, x)) = v.split_once('=')
                && !SHELL_ADDS.contains(&k)
            {
                said.env.insert(k.to_owned(), x.to_owned());
            }
        }
        said
    }
}

#[derive(Default)]
struct Said {
    pid: Option<u32>,
    cwd: PathBuf,
    args: Vec<String>,
    env: BTreeMap<String, String>,
}

fn strings(line: &[OsString]) -> Vec<String> {
    line.iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

fn no_forbidden(words: &[String]) {
    for word in words {
        for never in NEVER {
            assert!(
                word != never && !word.starts_with(&format!("{never}=")),
                "{never} on the line: {words:?}"
            );
        }
    }
}

// ---- 1. The TUI starts through the copy's entry, as the very process in the copy ---------------------

/// The line is the copy's entry with the TUI at its end: `--session` (when the lane has one) and the
/// gateway's model, nothing that starts a server, attaches to one or approves on its own.
#[test]
fn the_tui_line_is_the_copys_entry_with_the_tui_and_no_server() {
    let scene = Scene::new("oc-line");
    let copy = scene.copy();
    let line = strings(&launch_line(&copy, &scene.bin, Some("ses_1"), "kimi-k2").unwrap());
    let entry = strings(&copy.enter(&scene.bin, &[] as &[&str]).unwrap());
    assert!(line.len() > entry.len(), "{line:?}");
    assert_eq!(
        line[..entry.len()],
        entry[..],
        "the copy's entry comes first"
    );
    assert_eq!(
        line[entry.len()..],
        ["--session", "ses_1", "--model", "project/kimi-k2"],
        "the TUI comes last"
    );
    no_forbidden(&line);
    // A lane before its first turn has no session yet: the TUI starts without one.
    assert_eq!(args(None, "kimi-k2"), ["--model", "project/kimi-k2"]);
    no_forbidden(&args(Some("s"), "m"));
}

/// Run as the lane runs it, the TUI is the process the entry started (`$$` is the child itself, nothing
/// stands between) and works in the copy.
#[test]
fn the_tui_runs_in_the_copy_as_the_entrys_own_process() {
    let scene = Scene::new("oc-cwd");
    seed(&scene.lane, &scene.gateway()).unwrap();
    let line = launch_line(&scene.copy(), &scene.bin, Some("ses_1"), "kimi-k2").unwrap();
    let mut child = Command::new(&line[0])
        .args(&line[1..])
        .env_clear()
        .envs(env(scene.lane.path()))
        .current_dir(scene.root.path())
        .spawn()
        .unwrap();
    let pid = child.id();
    assert!(child.wait().unwrap().success());
    let said = scene.said("--session");
    assert_eq!(said.pid, Some(pid), "the entry execs the TUI itself");
    assert_eq!(
        said.cwd,
        fs::canonicalize(scene.root.path().join("copy")).unwrap()
    );
    assert_eq!(
        said.args,
        ["--session", "ses_1", "--model", "project/kimi-k2"]
    );
}

// ---- 2. A copy swapped before the start: 124, nothing runs ----------------------------------------------

/// The copy is lent, then swapped for a link to another folder: neither the TUI nor `export` starts, the
/// entry ends with 124 and nothing is written outside.
#[test]
fn a_swapped_copy_starts_nothing() {
    let scene = Scene::new("oc-swap");
    seed(&scene.lane, &scene.gateway()).unwrap();
    let copy = scene.copy();
    scene.root.sub_create("outside", 0o700).unwrap();
    let path = scene.root.path().join("copy");
    fs::rename(&path, scene.root.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(scene.root.path().join("outside"), &path).unwrap();
    for line in [
        launch_line(&copy, &scene.bin, Some("ses_1"), "kimi-k2").unwrap(),
        export_line(&copy, &scene.bin, "ses_1").unwrap(),
        session_line(&copy, &scene.bin).unwrap(),
    ] {
        assert!(!line.is_empty());
        let out = scene.run(&line);
        assert_eq!(out.status.code(), Some(124), "{:?}", strings(&line));
        assert!(String::from_utf8_lossy(&out.stderr).contains("unsafe_path"));
    }
    let here = folder(scene.lane.path());
    for mode in ["--session", "export", "session"] {
        assert!(
            !here.join(format!("standin-{mode}.txt")).exists(),
            "{mode} ran"
        );
    }
    assert_eq!(
        fs::read_dir(scene.root.path().join("outside"))
            .unwrap()
            .count(),
        0
    );
}

// ---- 3. One environment, exactly: the lane's folder, no project config, no password --------------------

/// The environment is exactly these keys. Home, temporary and XDG folders are the lane's OpenCode folder,
/// the config is the lane's, the project's own config is off. No other `OPENCODE_*`: not a config folder, not
/// a TUI config, not a server password, not a permission.
#[test]
fn the_environment_is_exactly_the_lanes_own() {
    let lane = Path::new("/lanes/0123456789ab");
    let env: BTreeMap<String, String> = env(lane).into_iter().collect();
    let keys: BTreeSet<&str> = env.keys().map(String::as_str).collect();
    let mut expected: BTreeSet<&str> = [
        "HOME",
        "TMPDIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "PATH",
        "TERM",
        "LANG",
        "COLORTERM",
        "npm_config_offline",
    ]
    .into_iter()
    .collect();
    expected.extend(SWITCHES);
    assert_eq!(keys, expected);
    let own = folder(lane).to_string_lossy().into_owned();
    for k in [
        "HOME",
        "TMPDIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
    ] {
        assert_eq!(env[k], own, "{k}");
    }
    assert_eq!(env["OPENCODE_CONFIG"], format!("{own}/{CONFIG}"));
    assert_eq!(env["OPENCODE_DISABLE_PROJECT_CONFIG"], "1");
    assert_eq!(env["PATH"], "/usr/bin:/bin");
    for k in [
        "OPENCODE_CONFIG_DIR",
        "OPENCODE_TUI_CONFIG",
        "OPENCODE_SERVER_PASSWORD",
        "OPENCODE_SERVER_USERNAME",
        "OPENCODE_PERMISSION",
        "OPENCODE_CONFIG_CONTENT",
    ] {
        assert!(!env.contains_key(k), "{k}");
    }
    for k in env.keys().filter(|k| k.starts_with("OPENCODE_")) {
        assert!(SWITCHES.contains(&k.as_str()), "{k}");
    }
}

/// O2: `export` and `session list` are whole OpenCode runs in the copy too. The stand-in sees there the very
/// environment the TUI sees, project config off, in the copy.
#[test]
fn export_and_session_list_run_with_the_tuis_environment_in_the_copy() {
    let scene = Scene::new("oc-export-env");
    seed(&scene.lane, &scene.gateway()).unwrap();
    let copy = scene.copy();
    for line in [
        launch_line(&copy, &scene.bin, Some("ses_1"), "kimi-k2").unwrap(),
        export_line(&copy, &scene.bin, "ses_1").unwrap(),
        session_line(&copy, &scene.bin).unwrap(),
    ] {
        assert!(!line.is_empty());
        no_forbidden(&strings(&line));
        assert!(scene.run(&line).status.success());
    }
    let (tui, export, list) = (
        scene.said("--session"),
        scene.said("export"),
        scene.said("session"),
    );
    let copy_path = fs::canonicalize(scene.root.path().join("copy")).unwrap();
    assert_eq!(export.env, tui.env, "export");
    assert_eq!(list.env, tui.env, "session list");
    assert_eq!(
        tui.env
            .get("OPENCODE_DISABLE_PROJECT_CONFIG")
            .map(String::as_str),
        Some("1")
    );
    assert!(!tui.env.contains_key("OPENCODE_SERVER_PASSWORD"));
    for said in [&tui, &export, &list] {
        assert_eq!(said.cwd, copy_path);
    }
    assert_eq!(export.args, ["export", "ses_1"]);
    assert_eq!(
        list.args,
        ["session", "list", "--format", "json", "--max-count", "1"]
    );
}

// ---- 4. The config: nothing allowed, no MCP, no snapshots, no server; the gateway as provider ---------

#[test]
fn the_config_allows_nothing_and_knows_no_server_mcp_plugin_or_snapshot() {
    let scene = Scene::new("oc-config");
    let gateway = scene.gateway();
    let c = config(&gateway, false);
    assert_eq!(c["permission"]["*"], "deny");
    assert_eq!(c["permission"]["external_directory"], "deny");
    for (k, v) in c["permission"].as_object().unwrap() {
        assert_eq!(v, "deny", "permission {k}");
    }
    // Reading the copy is closed too (the captain: only under a boundary proved to hold, which a lane in a
    // lent copy does not have): no read, glob, grep or list is allowed anywhere.
    for tool in [
        "read", "glob", "grep", "list", "edit", "bash", "webfetch", "task",
    ] {
        assert!(
            c["permission"].get(tool).is_none_or(|v| *v == "deny"),
            "{tool}"
        );
        assert!(
            c["agent"]["task"]["tools"]
                .get(tool)
                .is_none_or(|v| *v == false),
            "{tool}"
        );
    }
    assert_eq!(c["mcp"], json!({}));
    assert_eq!(c["snapshot"], false);
    assert_eq!(c["share"], "disabled");
    assert_eq!(c["autoupdate"], false);
    for absent in ["server", "plugin", "instructions", "lsp", "formatter"] {
        assert!(c.get(absent).is_none(), "{absent}: {c}");
    }
    // The one agent: every tool off, nothing allowed.
    let agent = &c["agent"][c["default_agent"].as_str().unwrap()];
    assert_eq!(agent["permission"]["*"], "deny");
    assert_eq!(agent["tools"]["*"], false);
    // The gateway is the only provider, with the lane's token: never the provider's key.
    assert_eq!(c["enabled_providers"], json!(["project"]));
    assert_eq!(c["model"], "project/kimi-k2");
    let p = &c["provider"]["project"];
    assert_eq!(p["options"]["baseURL"], gateway.url);
    assert_eq!(p["options"]["apiKey"], gateway.token);
    assert_eq!(p["npm"], "@ai-sdk/openai-compatible");
    let anthropic = config(
        &Gateway {
            anthropic: true,
            ..gateway
        },
        true,
    );
    assert_eq!(anthropic["permission"]["*"], "allow");
    assert_eq!(
        anthropic["agent"]["task"]["permission"]["external_directory"],
        "allow"
    );
    assert_eq!(anthropic["agent"]["task"]["tools"]["*"], true);
    assert_eq!(anthropic["provider"]["project"]["npm"], "@ai-sdk/anthropic");
}

/// The lane's folder gets its OpenCode folder (0700) with the config (0600) and nothing else; a link put at
/// the config's name is not written through.
#[test]
fn seeding_writes_only_the_config_into_the_lanes_own_folder() {
    let scene = Scene::new("oc-seed");
    let gateway = scene.gateway();
    seed(&scene.lane, &gateway).unwrap();
    let here = folder(scene.lane.path());
    let names: Vec<String> = fs::read_dir(&here)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [CONFIG]);
    assert_eq!(
        fs::metadata(&here).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let file = here.join(CONFIG);
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let written: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(written, config(&gateway, resources().in_container()));
    // Seeding again keeps it as it is; a link at the config's name is refused, the target untouched.
    seed(&scene.lane, &gateway).unwrap();
    fs::remove_file(&file).unwrap();
    let target = scene.root.path().join("elsewhere.json");
    fs::write(&target, b"{}").unwrap();
    std::os::unix::fs::symlink(&target, &file).unwrap();
    assert!(seed(&scene.lane, &gateway).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"{}");
}

// ---- 6. The reply and the model that ran, from what OpenCode recorded ----------------------------------

fn export(messages: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"info": {"id": "ses_1"}, "messages": messages})).unwrap()
}

fn assistant(text: &str, completed: u64, error: Value) -> Value {
    json!({
        "info": {"role": "assistant", "providerID": "project", "modelID": "kimi-k2",
                 "time": {"created": 1, "completed": completed}, "error": error},
        "parts": [{"type": "reasoning", "text": "hidden"}, {"type": "text", "text": text}]
    })
}

#[test]
fn the_reply_is_that_of_the_last_completed_answer() {
    let user = json!({"info": {"role": "user", "time": {"created": 1}}, "parts": [{"type": "text", "text": "hi"}]});
    let done = export(json!([
        user,
        assistant("first", 5, Value::Null),
        user,
        assistant("second", 9, Value::Null)
    ]));
    assert_eq!(reply_of(&done).as_deref(), Some("second"));
    // Still running, or failed: no reply taken from it, and never an earlier one instead.
    let running = export(json!([
        user,
        assistant("first", 5, Value::Null),
        user,
        assistant("partial", 0, Value::Null)
    ]));
    assert_eq!(reply_of(&running), None);
    let failed = export(json!([
        user,
        assistant("x", 9, json!({"name": "APIError"}))
    ]));
    assert_eq!(reply_of(&failed), None);
    // Nothing made up from what is not an export.
    assert_eq!(reply_of(b"not json"), None);
    assert_eq!(reply_of(b"{}"), None);
}

/// The export a lane reads is the stand-in's, run through the copy's entry: the reply comes from there.
#[test]
fn the_reply_is_read_from_the_export_run_in_the_copy() {
    let scene = Scene::new("oc-reply");
    seed(&scene.lane, &scene.gateway()).unwrap();
    let user = json!({"info": {"role": "user"}, "parts": []});
    fs::write(
        folder(scene.lane.path()).join("export.json"),
        export(json!([user, assistant("ok", 3, Value::Null)])),
    )
    .unwrap();
    let out = scene.run(&export_line(&scene.copy(), &scene.bin, "ses_1").unwrap());
    assert!(out.status.success());
    assert_eq!(reply_of(&out.stdout).as_deref(), Some("ok"));
}

#[test]
fn the_session_is_the_newest_one_listed() {
    let list = json!([{"id": "ses_new", "updated": 9}, {"id": "ses_old", "updated": 1}]);
    assert_eq!(
        session_of(&serde_json::to_vec(&list).unwrap()).as_deref(),
        Some("ses_new")
    );
    // `session list` prints nothing before the first turn.
    assert_eq!(session_of(b""), None);
    assert_eq!(session_of(b"[]"), None);
    assert_eq!(session_of(br#"[{"id": ""}]"#), None);
}

// ---- The lane itself (F65: what runs, where, and that it ends). Step 2 (fork-repos) starts the TUI; O5
// gives it a gateway of its own; its turn goes through that gateway and its answer comes from `export`.

/// Lanes whose OpenCode lanes get gateways over a test upstream of their own (O5); no model is called.
fn gateway_lanes() -> super::super::Lanes {
    super::super::Lanes::over_gateways(std::sync::Arc::new(|_: &super::super::Target, _: &str| {
        Box::pin(async {
            Some(super::super::super::runtime::LaneGateway::for_test(Default::default()).await)
        })
    }))
}

/// The TUI stand-in in the lane's pane: says its pid, folder, arguments and variable names into
/// `$HOME/tui.txt`, then waits on its terminal. Every call of this program, by anyone, is written beside it
/// (`calls`), so a `serve`, `attach` or `web` started for the lane would show.
const TUI: &str = r#"#!/bin/sh
echo "$*" >> "$(/usr/bin/dirname "$0")/calls"
case $1 in
  export) [ -f "$HOME/export.json" ] && /bin/cat "$HOME/export.json"; exit 0 ;;
  session) [ -f "$HOME/sessions.json" ] && /bin/cat "$HOME/sessions.json"; exit 0 ;;
esac
{
  echo "pid=$$"
  echo "cwd=$(pwd -P)"
  for a in "$@"; do echo "arg=$a"; done
  /usr/bin/env | /usr/bin/cut -d= -f1 | /usr/bin/sort | while IFS= read -r k; do echo "key=$k"; done
} > "$HOME/tui.tmp" && /bin/mv "$HOME/tui.tmp" "$HOME/tui.txt"
echo "$$" >> "$HOME/tui.starts"
printf 'OpenCode (stand-in)\r\n'
while IFS= read -r line; do :; done
"#;

/// Variables tmux puts into every pane by itself (`SHELL`: tmux 3.6a on a Mac, even under `env -i`). None of
/// them is OpenCode's own (`env`), as the test asserts: one the lane set would not pass for tmux's.
const TMUX_ADDS: [&str; 5] = [
    "TMUX",
    "TMUX_PANE",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "SHELL",
];

type Rig = super::super::tests::Rig;

/// A rig of the lane tests, with the OpenCode stand-in beside its own and a profile of an OpenCode runtime.
fn opencode_rig(name: &str) -> (Rig, super::super::Target) {
    let rig = Rig::new(name);
    let bin = rig.spec().bin.with_file_name("opencode");
    fs::write(&bin, TUI).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let target = super::super::Target {
        id: rig.target.id.clone(),
        kind: "api".into(),
        home: rig.target.home.clone(),
    };
    assert_eq!(
        super::super::Cli::for_task(&target.kind),
        Some(super::super::Cli::OpenCode)
    );
    (rig, target)
}

/// The lane's spec for the rig's OpenCode stand-in.
fn opencode_spec(rig: &Rig) -> super::super::Spec {
    super::super::Spec {
        cli: super::super::Cli::OpenCode,
        bin: rig.spec().bin.with_file_name("opencode"),
        lead: vec![],
        model: Some("kimi-k2".into()),
        effort: None,
    }
}

/// A task's copy as task-copies lends it: a folder `copy` in a scene of its own.
fn lent_scene(name: &str) -> (super::super::super::super::TempDir, PathBuf) {
    super::super::super::super::ensure_catalog();
    let scene = super::super::super::super::resources().temp(name).unwrap();
    scene.sub_create("copy", 0o700).unwrap();
    let copy = scene.path().join("copy");
    (scene, copy)
}

fn work(scene: &super::super::super::super::TempDir, task: &str) -> super::super::TaskWork {
    super::super::TaskWork {
        task: task.into(),
        dir: scene.lend("copy").unwrap(),
        // H2: the token of the turn that opened the copy (any 32 hex here).
        token: "0".repeat(32),
        picture: None,
    }
}

/// What the TUI stand-in of a lane said, once it said it (or `None` after ten seconds).
async fn tui_of(lane: &super::super::NativeLane) -> Option<(Said, BTreeSet<String>)> {
    let file = folder(lane.own.path()).join("tui.txt");
    for _ in 0..100 {
        if let Ok(text) = fs::read_to_string(&file) {
            let mut said = Said::default();
            let mut keys = BTreeSet::new();
            for line in text.lines() {
                if let Some(v) = line.strip_prefix("pid=") {
                    said.pid = v.parse().ok();
                } else if let Some(v) = line.strip_prefix("cwd=") {
                    said.cwd = PathBuf::from(v);
                } else if let Some(v) = line.strip_prefix("arg=") {
                    said.args.push(v.to_owned());
                } else if let Some(k) = line.strip_prefix("key=")
                    && !SHELL_ADDS.contains(&k)
                    && !TMUX_ADDS.contains(&k)
                {
                    keys.insert(k.to_owned());
                }
            }
            return Some((said, keys));
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    None
}

/// Every process of this machine with its parent, as `ps` lists them on Linux and macOS alike.
fn processes() -> Vec<(u32, u32)> {
    let out = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .expect("ps runs");
    assert!(out.status.success(), "ps failed");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut cols = line.split_whitespace();
            Some((cols.next()?.parse().ok()?, cols.next()?.parse().ok()?))
        })
        .collect()
}

/// Whether a process is gone, waiting up to five seconds for it to end.
async fn gone(pid: u32) -> bool {
    for _ in 0..50 {
        if !processes().iter().any(|&(p, _)| p == pid) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    false
}

/// The process and all its descendants, from the parents `ps` gives.
fn tree(pid: u32) -> Vec<u32> {
    let table = processes();
    let mut all = vec![pid];
    let mut i = 0;
    while i < all.len() {
        let parent = all[i];
        all.extend(
            table
                .iter()
                .filter(|&&(_, pp)| pp == parent)
                .map(|&(p, _)| p),
        );
        i += 1;
    }
    all
}

/// The inodes of the TCP sockets of this machine that listen (state 0A), IPv4 and IPv6.
#[cfg(target_os = "linux")]
fn listening() -> BTreeSet<String> {
    let mut inodes = BTreeSet::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for line in fs::read_to_string(table)
            .unwrap_or_default()
            .lines()
            .skip(1)
        {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.get(3) == Some(&"0A")
                && let Some(inode) = cols.get(9)
            {
                inodes.insert((*inode).to_owned());
            }
        }
    }
    inodes
}

/// The socket inodes a process holds open.
#[cfg(target_os = "linux")]
fn sockets_of(pid: u32) -> BTreeSet<String> {
    let mut inodes = BTreeSet::new();
    for fd in fs::read_dir(format!("/proc/{pid}/fd"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if let Ok(link) = fs::read_link(fd.path())
            && let Some(inode) = link
                .to_string_lossy()
                .strip_prefix("socket:[")
                .and_then(|s| s.strip_suffix(']'))
        {
            inodes.insert(inode.to_owned());
        }
    }
    inodes
}

/// What a line is told of the vault: its address and token, and only where `shared/vault` is built.
fn vault_names() -> &'static [&'static str] {
    let built =
        option_env!("APP_SLICE").is_none_or(|ids| ids.split(',').any(|id| id == "shared/vault"));
    if built {
        &["HORNHOOF_VAULT", "HORNHOOF_VAULT_LINE"]
    } else {
        &[]
    }
}

/// F65 (O2, O3, the lane): OpenCode's TUI is the very process in the lane's pane, entered into the lent
/// copy, with the lane's own folder and exactly OpenCode's variables (plus what tmux adds to every pane).
/// No `serve`, `attach` or `web` is started for it and nothing of it listens on TCP. It keeps plan, writes
/// nothing into the copy, a viewer sees that same process, and `stop` ends it.
#[tokio::test]
async fn opencode_runs_in_the_lane_pane_in_the_copy_and_ends_with_it() {
    use super::super::super::runtime::{
        filters::Redactor,
        terminal::{PaneTarget, Viewer},
    };
    let (rig, target) = opencode_rig("oc-lane");
    let (scene, copy) = lent_scene("oc-lane-copy");
    let lanes = gateway_lanes();
    let (lane, fresh) = lanes
        .ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene, "t-oc")),
        )
        .await
        .expect("an OpenCode lane in a lent copy starts");
    assert!(fresh);
    let (said, keys) = tui_of(&lane).await.expect("the TUI stand-in never ran");
    let real = fs::canonicalize(&copy).unwrap();

    // The very process in the pane, in the copy.
    let pid = lane.pid().await.expect("pane pid");
    assert_eq!(said.pid, Some(pid), "the TUI is not the pane's process");
    assert_eq!(said.cwd, real);
    // On a Mac this is not checked: there is no /proc there; the working environment is a Linux container.
    #[cfg(target_os = "linux")]
    assert_eq!(fs::read_link(format!("/proc/{pid}/cwd")).unwrap(), real);
    assert_eq!(lane.cwd(), real);

    // Entered through the copy's own entry, the line of `launch_line`, nothing forbidden on it.
    let (_, entered) = lane
        .entered
        .clone()
        .expect("entered through the copy's entry");
    assert!(entered.iter().any(|a| a == "hornhoof-enter"), "{entered:?}");
    // O5: the model its gateway lets through, not the spec's.
    assert_eq!(said.args, args(None, "lane-model"));
    no_forbidden(&said.args);

    // The lane's folder, exactly OpenCode's variables.
    let mut want: BTreeSet<String> = env(lane.own.path()).into_iter().map(|(k, _)| k).collect();
    want.extend(vault_names().iter().map(|name| name.to_string()));
    // What tmux adds is never OpenCode's own, so leaving it out above hides nothing the lane set.
    for added in TMUX_ADDS.iter().chain(SHELL_ADDS.iter()) {
        assert!(!want.contains(*added), "{added} is OpenCode's own");
    }
    assert_eq!(
        keys, want,
        "the pane's variables are not exactly OpenCode's"
    );

    // Its home and temp are on the private volume, not beside the socket: a ship's `/tmp` is 16 MB and
    // runs nothing.
    let home: std::collections::BTreeMap<_, _> = lane.env().into_iter().collect();
    assert!(
        home["HOME"].contains("/agent-runtime/run/lane-"),
        "{}",
        home["HOME"]
    );
    assert_eq!(home["TMPDIR"], home["HOME"]);
    assert!(!lane.dir().path().join("opencode").exists());

    // The CLI receives the policy of its node, never a config from the task.
    assert!(lane.autonomy.is_none());
    assert_eq!(
        lane.dir().read("autonomy").ok().as_deref(),
        Some(&b"lent_copy"[..])
    );
    let config = folder(lane.own.path()).join(CONFIG);
    assert_eq!(
        fs::metadata(&config).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let c: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    assert_eq!(
        c["permission"]["*"],
        if resources().in_container() {
            "allow"
        } else {
            "deny"
        }
    );
    assert_eq!(c["snapshot"], false);
    assert_eq!(
        fs::read_dir(&copy).unwrap().count(),
        0,
        "the lane wrote into the copy"
    );

    // Only the TUI was started: no server of OpenCode, and nothing of the pane listens on TCP.
    let calls = fs::read_to_string(spec_calls(&rig)).unwrap();
    for call in calls.lines() {
        let first = call.split_whitespace().next().unwrap_or_default();
        assert!(
            !["serve", "attach", "web"].contains(&first),
            "OpenCode was started as {call:?}"
        );
    }
    // On a Mac this is not checked: there is no /proc there; the working environment is a Linux container.
    #[cfg(target_os = "linux")]
    {
        let open = listening();
        for p in tree(pid) {
            assert!(
                sockets_of(p).is_disjoint(&open),
                "process {p} of the lane listens on TCP"
            );
        }
    }

    // A viewer sees that same process; viewing starts nothing.
    let (_, life) = tokio::sync::watch::channel(false);
    let viewer = Viewer::attach(lane.clone(), 100, 30, Redactor::new(&[]), life).await;
    assert!(viewer.is_ok(), "the viewer did not attach");
    assert_eq!(lane.pid().await, Some(pid));
    let starts = fs::read_to_string(folder(lane.own.path()).join("tui.starts")).unwrap();
    assert_eq!(starts.lines().collect::<Vec<_>>(), [pid.to_string()]);
    drop(viewer);

    // `stop` ends it: the pane's process and everything under it.
    let under = tree(pid);
    lane.stop().await;
    assert!(!lane.alive().await);
    for p in under {
        assert!(gone(p).await, "process {p} of the lane outlived stop");
    }
    lanes.revoke_profile(&target.id).await;
}

/// Rule (b) for OpenCode: another folder lent for the same task stops the lane (its TUI ends), and the
/// new lane's TUI runs in the folder lent now.
#[tokio::test]
async fn another_copy_for_the_task_ends_the_opencode_lane_and_starts_one_there() {
    let (rig, target) = opencode_rig("oc-other");
    let (scene, copy) = lent_scene("oc-other-copy");
    let lanes = gateway_lanes();
    let (old, _) = lanes
        .ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene, "t-oc")),
        )
        .await
        .expect("an OpenCode lane in a lent copy starts");
    let (said, _) = tui_of(&old).await.expect("the TUI stand-in never ran");
    let old_pid = said.pid.expect("pid");

    fs::rename(&copy, scene.path().join("before")).unwrap();
    scene.sub_create("copy", 0o700).unwrap();
    let real = fs::canonicalize(&copy).unwrap();
    let (new, started) = lanes
        .ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene, "t-oc")),
        )
        .await
        .unwrap();
    assert!(started && !std::sync::Arc::ptr_eq(&old, &new));
    assert!(!old.alive().await);
    assert!(
        gone(old_pid).await,
        "the TUI of the other folder still runs"
    );
    let (said, _) = tui_of(&new).await.expect("the new TUI never ran");
    assert_eq!(said.cwd, real);
    assert_ne!(said.pid, Some(old_pid));
    lanes.revoke_profile(&target.id).await;
}

/// The file every call of the rig's OpenCode stand-in is written to.
fn spec_calls(rig: &Rig) -> PathBuf {
    rig.spec().bin.with_file_name("calls")
}

/// One request to a lane gateway `url` (OpenAI protocol) with `token`; `None` when nothing answers.
async fn gateway_post(url: &str, token: &str, model: &str) -> Option<u16> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .ok()?;
    let res = client
        .post(format!("{url}/chat/completions"))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(json!({ "model": model }).to_string())
        .send()
        .await
        .ok()?;
    Some(res.status().as_u16())
}

/// The gateway address and token a lane's OpenCode config names.
fn signed_in(lane: &super::super::NativeLane) -> (String, String) {
    let c: Value =
        serde_json::from_slice(&fs::read(folder(lane.own.path()).join(CONFIG)).unwrap()).unwrap();
    let options = &c["provider"]["project"]["options"];
    (
        options["baseURL"].as_str().unwrap_or_default().to_owned(),
        options["apiKey"].as_str().unwrap_or_default().to_owned(),
    )
}

/// O5 (the captain): each OpenCode lane signs in to a gateway of its own with a token of its own (the
/// lane's config, 0600), and runs the gateway's model; one lane's token is refused at the other's gateway;
/// `stop` revokes the lane's token: refused after it, the upstream never reached with it. Only a test
/// upstream answers.
#[tokio::test]
async fn an_opencode_lanes_gateway_token_is_its_own_and_ends_with_the_lane() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let (rig, target) = opencode_rig("oc-gateway");
    let (scene_a, _) = lent_scene("oc-gateway-a");
    let (scene_b, _) = lent_scene("oc-gateway-b");
    let hits = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let lanes = super::super::Lanes::over_gateways(std::sync::Arc::new(
        move |_: &super::super::Target, _: &str| {
            let counted = counted.clone();
            Box::pin(async move {
                Some(super::super::super::runtime::LaneGateway::for_test(counted).await)
            })
        },
    ));
    let (a, _) = lanes
        .ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene_a, "t-a")),
        )
        .await
        .expect("lane a");
    let (b, _) = lanes
        .ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene_b, "t-b")),
        )
        .await
        .expect("lane b");
    let ((url_a, token_a), (url_b, token_b)) = (signed_in(&a), signed_in(&b));
    assert!(!token_a.is_empty() && !url_a.is_empty());
    assert_ne!(token_a, token_b, "two lanes share a token");
    let (said, _) = tui_of(&a).await.expect("the TUI stand-in never ran");
    assert_eq!(
        said.args,
        args(None, "lane-model"),
        "the TUI runs another model than its gateway's"
    );
    let model = "lane-model";
    let (_turn_a, _turn_b) = (
        a.gateway
            .as_ref()
            .expect("lane a's gateway")
            .open_turn_for_test(),
        b.gateway
            .as_ref()
            .expect("lane b's gateway")
            .open_turn_for_test(),
    );
    assert_eq!(gateway_post(&url_a, &token_b, model).await, Some(403));
    assert_eq!(gateway_post(&url_b, &token_a, model).await, Some(403));
    assert_eq!(hits.load(SeqCst), 0);
    assert_eq!(gateway_post(&url_a, &token_a, model).await, Some(200));
    assert_eq!(hits.load(SeqCst), 1);
    a.stop().await;
    // A turn open again on its gateway: what refuses now is the revocation, not the one-shot admission.
    let _again = a
        .gateway
        .as_ref()
        .expect("lane a's gateway")
        .open_turn_for_test();
    let after = gateway_post(&url_a, &token_a, model).await;
    assert!(matches!(after, None | Some(403)), "{after:?}");
    assert_eq!(
        hits.load(SeqCst),
        1,
        "a stopped lane's token reached the upstream"
    );
    assert_eq!(gateway_post(&url_b, &token_b, model).await, Some(200));
    lanes.revoke_profile(&target.id).await;
}

/// O5: no gateway of its own (the profile is not connected), no OpenCode lane: nothing starts in the copy.
#[tokio::test]
async fn an_opencode_lane_without_a_gateway_does_not_start() {
    let (rig, target) = opencode_rig("oc-no-gateway");
    let (scene, copy) = lent_scene("oc-no-gateway-copy");
    let lanes = super::super::Lanes::over_gateways(std::sync::Arc::new(
        |_: &super::super::Target, _: &str| Box::pin(async { None }),
    ));
    let refused = lanes
        .ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene, "t-none")),
        )
        .await
        .err();
    assert_eq!(refused.as_deref(), Some(super::super::OPENCODE_NO_GATEWAY));
    assert_eq!(fs::read_dir(&copy).unwrap().count(), 0);
    let calls = fs::read_to_string(spec_calls(&rig)).unwrap_or_default();
    assert!(calls.is_empty(), "OpenCode ran: {calls:?}");
}

/// The OpenCode stand-in of a turn: as the TUI it takes a pasted message (bracketed), asks the lane's
/// gateway from its config (only a test upstream answers behind it): for a new session's first message
/// its title first, as OpenCode does, and a message with TWICE twice; it keeps the session as `export`
/// shows it, an answer running then completed (or failed); as `session list` and `export` it prints that
/// session. A message with STALL asks for nothing but the title and stays running, its session not listed
/// until the message ends (Esc aborts it): only a read after the turn's end can know that session. Every
/// run says its kind, arguments, variable names and folder into `calls.jsonl` in its home.
const TURN_TUI: &str = r#"#!/usr/bin/python3
import os, sys, json, time, tty, urllib.request
args = sys.argv[1:]
home = os.environ["HOME"]
def log(kind):
    with open(home + "/calls.jsonl", "a") as f:
        f.write(json.dumps({"kind": kind, "argv": args, "env": sorted(os.environ.keys()), "cwd": os.getcwd()}) + "\n")
state = home + "/session.json"
def load():
    try:
        return json.load(open(state))
    except Exception:
        return None
def keep(s):
    json.dump(s, open(state + ".new", "w"))
    os.replace(state + ".new", state)
if args[:1] == ["export"]:
    log("export")
    s = load()
    if s is None or args[1:2] != [s["info"]["id"]]:
        sys.exit(1)
    print(json.dumps(s))
    sys.exit(0)
if args[:2] == ["session", "list"]:
    log("session")
    s = load()
    print(json.dumps([] if s is None or s.get("unlisted") else [{"id": s["info"]["id"]}]))
    sys.exit(0)
log("tui")
cfg = json.load(open(os.environ["OPENCODE_CONFIG"]))
opts = cfg["provider"]["project"]["options"]
model = cfg["model"].split("/", 1)[1]
tty.setraw(0)
os.write(1, b"\x1b[?2004hOpenCode (stand-in)\r\n")
buf = b""
n = 0
running = None
while True:
    data = os.read(0, 65536)
    if not data:
        break
    if data == b"\x1b":
        # Esc: the running message is aborted, and its session listed.
        if running is not None:
            s, info = running
            info["error"] = {"name": "MessageAbortedError"}
            info["time"]["completed"] = int(time.time() * 1000)
            s.pop("unlisted", None)
            keep(s)
            running = None
        continue
    buf += data
    while b"\x1b[200~" in buf and b"\x1b[201~" in buf and b"\r" in buf.split(b"\x1b[201~", 1)[1]:
        _, rest = buf.split(b"\x1b[200~", 1)
        body, tail = rest.split(b"\x1b[201~", 1)
        buf = tail.split(b"\r", 1)[1]
        prompt = body.decode()
        n += 1
        s = load() or {"info": {"id": "ses_standin"}, "messages": []}
        s["messages"].append({"info": {"id": "msg_u%d" % n, "role": "user"}, "parts": [{"type": "text", "text": prompt}]})
        info = {"id": "msg_a%d" % n, "role": "assistant", "time": {"created": int(time.time() * 1000)}}
        info.update(providerID="project", modelID="answered-model")
        s["messages"].append({"info": info, "parts": []})
        if "STALL" in prompt:
            s["unlisted"] = True
        keep(s)
        def ask(content):
            req = urllib.request.Request(
                opts["baseURL"] + "/chat/completions",
                data=json.dumps({"model": model, "messages": [{"role": "user", "content": content}]}).encode(),
                headers={"Authorization": "Bearer " + opts["apiKey"], "Content-Type": "application/json"},
            )
            with urllib.request.urlopen(req, timeout=10) as r:
                return json.loads(r.read())["choices"][0]["message"]["content"]
        try:
            if n == 1:
                # A new session's first message: OpenCode asks the model for its title too.
                ask("Title for: " + prompt)
            if "STALL" in prompt:
                running = (s, info)
                continue
            text = ask(prompt)
            if "TWICE" in prompt:
                ask(prompt)
            s["messages"][-1]["parts"] = [{"type": "text", "text": text}]
        except Exception:
            info["error"] = {"name": "APIError"}
        info["time"]["completed"] = int(time.time() * 1000)
        keep(s)
        os.write(1, b"answered\r\n")
"#;

/// A rig whose OpenCode stand-in is the turn's ([`TURN_TUI`]).
fn opencode_turn_rig(name: &str) -> (Rig, super::super::Target) {
    let (rig, target) = opencode_rig(name);
    let bin = rig.spec().bin.with_file_name("opencode");
    fs::write(&bin, TURN_TUI).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    (rig, target)
}

/// Every run of the turn stand-in of a lane, as it said it.
fn turn_calls(lane: &super::super::NativeLane) -> Vec<Value> {
    fs::read_to_string(folder(lane.own.path()).join("calls.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// F07/F66 (after G1): an OpenCode lane's turn. The message is pasted into the TUI; the model is reached
/// only through the lane's own gateway, with a turn open on it (counted by its test upstream: a new
/// session's first turn admits its title and its answer, a later turn one request, F65 L1); the answer is
/// the session's last completed answer as `export` shows it, new for this
/// turn (the second turn gets its own, not the first's). `session list` and `export` run through the
/// copy's entry with exactly the TUI's variables (O2), in the copy. A turn whose gateway refuses fails,
/// and nothing reaches the upstream. No real model or session is used.
#[tokio::test]
async fn an_opencode_turn_goes_through_the_lanes_gateway_and_its_answer_comes_from_export() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let (rig, target) = opencode_turn_rig("oc-turn");
    let (scene, copy) = lent_scene("oc-turn-copy");
    let hits = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let lanes = super::super::Lanes::over_gateways(std::sync::Arc::new(
        move |_: &super::super::Target, _: &str| {
            let counted = counted.clone();
            Box::pin(async move {
                Some(super::super::super::runtime::LaneGateway::for_test(counted).await)
            })
        },
    ));
    let (lane, _) = lanes
        .ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene, "t-turn")),
        )
        .await
        .expect("an OpenCode lane in a lent copy starts");
    // The first turn of the lane's new session: its title and its answer, two requests.
    assert_eq!(lane.ask("Первый вопрос").await, Ok("OK".to_owned()));
    assert_eq!(hits.load(SeqCst), 2);
    // F91: what answered is the line's report.
    let facts = lane.actual().await;
    assert_eq!(facts.model.as_deref(), Some("answered-model"));
    assert_eq!(facts.model_source, Some(Source::Cli));
    assert_eq!(lane.ask("Второй вопрос").await, Ok("OK".to_owned()));
    assert_eq!(
        hits.load(SeqCst),
        3,
        "a turn's answer was the earlier one's"
    );
    // F65 L1: a later turn of the same session admits one request: a second one is refused (403) and
    // the turn fails; the upstream saw exactly one.
    assert!(lane.ask("TWICE: третий вопрос").await.is_err());
    assert_eq!(
        hits.load(SeqCst),
        4,
        "a later turn reached the upstream twice"
    );

    // O2: `session list` and `export` ran through the copy's entry, with exactly the TUI's variables.
    // Compare the exact set against a clean invocation of the same interpreter in the same
    // directory. macOS's Python launcher adds SDK variables and the entry shell adds PWD.
    let probe = scene
        .lend("copy")
        .unwrap()
        .enter(
            Path::new("/usr/bin/python3"),
            &[
                "-c",
                "import os,json; print(json.dumps(sorted(os.environ)))",
            ],
        )
        .unwrap();
    let clean = Command::new(&probe[0])
        .args(&probe[1..])
        .env_clear()
        .envs(env(lane.own.path()))
        .envs(vault_names().iter().map(|name| (name, "-")))
        .output()
        .unwrap();
    assert!(clean.status.success());
    let want: Vec<String> = serde_json::from_slice(&clean.stdout).unwrap();
    let real = fs::canonicalize(&copy).unwrap();
    let calls = turn_calls(&lane);
    let reads: Vec<&Value> = calls.iter().filter(|c| c["kind"] != "tui").collect();
    assert!(reads.iter().any(|c| c["kind"] == "session"), "{calls:?}");
    assert!(reads.iter().any(|c| c["kind"] == "export"), "{calls:?}");
    for call in reads {
        assert_eq!(call["env"], json!(want), "{call}");
        assert_eq!(call["cwd"], json!(real.to_string_lossy()), "{call}");
    }

    // Its gateway refusing (stopped): the turn fails, and nothing reaches the upstream.
    lane.gateway.as_ref().expect("the lane's gateway").stop();
    assert!(lane.ask("Четвёртый вопрос").await.is_err());
    assert_eq!(hits.load(SeqCst), 4);
    lanes.revoke_profile(&target.id).await;
}

/// The upstream's status a turn's message asks for by its word; 200 without one.
fn status_by_word(body: &[u8]) -> u16 {
    let asked = String::from_utf8_lossy(body);
    [("SAY-429", 429), ("SAY-401", 401), ("SAY-500", 500)]
        .iter()
        .find(|(word, _)| asked.contains(word))
        .map_or(200, |(_, status)| *status)
}

/// A task's OpenCode lane names why its turn failed by the status its own gateway saw: 429 the limit, 401 the
/// sign-in, 500 nothing. The gateway's own refusal of a second request (403) is no refusal of the sign-in, and a
/// turn that answers leaves no reason.
#[tokio::test]
async fn an_opencode_lanes_failed_turn_names_the_reason_its_gateway_saw() {
    use super::super::failure::Reason;
    let (rig, target) = opencode_turn_rig("oc-reason");
    let (scene, _copy) = lent_scene("oc-reason-copy");
    let lanes = super::super::Lanes::over_gateways(std::sync::Arc::new(
        |_: &super::super::Target, _: &str| {
            Box::pin(async {
                Some(
                    super::super::super::runtime::LaneGateway::for_test_answering(status_by_word)
                        .await,
                )
            })
        },
    ));
    let (lane, _) = lanes
        .ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene, "t-reason")),
        )
        .await
        .expect("an OpenCode lane in a lent copy starts");
    for (message, reason) in [
        ("SAY-429", Some(Reason::Limit)),
        ("SAY-401", Some(Reason::SignIn)),
        ("SAY-500", None),
        ("TWICE: два запроса", None),
    ] {
        assert!(lane.ask(message).await.is_err(), "{message}");
        assert_eq!(lane.failure(), reason, "{message}");
    }
    assert_eq!(lane.ask("обычный вопрос").await, Ok("OK".to_owned()));
    assert_eq!(lane.failure(), None);
    lanes.revoke_profile(&target.id).await;
}

/// Runs the calling test again in a process of its own (the pause is the process's): in the child it
/// gives `true`; in the parent it waits for the child, which must pass, and gives `false`.
fn alone(marker: &str) -> bool {
    alone_with(marker, &[])
}

/// As [`alone`], the child's OpenCode (`HORNHOOF_OPENCODE_BIN`) the stand-in `stand_in`, written into a
/// folder of the parent's own (the runtime's way to OpenCode is read from the process's variables).
fn alone_with_opencode(marker: &str, stand_in: &str) -> bool {
    if std::env::var_os(marker).is_some() {
        return true;
    }
    let dir = super::super::super::super::resources()
        .temp("oc-bin")
        .unwrap();
    let bin = dir.path().join("opencode");
    fs::write(&bin, stand_in).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    alone_with(marker, &[("HORNHOOF_OPENCODE_BIN", bin.as_os_str())])
}

fn alone_with(marker: &str, vars: &[(&str, &std::ffi::OsStr)]) -> bool {
    if std::env::var_os(marker).is_some() {
        return true;
    }
    let current = std::thread::current().name().unwrap().to_string();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &current, "--test-threads=1"])
        .env(marker, "1")
        .envs(vars.iter().copied())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

/// The answers of the stand-in's session that have ended, as it keeps them.
fn ended_answers(lane: &super::super::NativeLane) -> usize {
    let s: Value = fs::read(folder(lane.own.path()).join("session.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    s["messages"].as_array().map_or(0, |m| {
        m.iter()
            .filter(|m| {
                m["info"]["role"] == "assistant" && !m["info"]["time"]["completed"].is_null()
            })
            .count()
    })
}

/// F65 L1 (the edge): a first turn that ends before any read of the turn knew the session (here a pause
/// while OpenCode's session is not listed yet, its title already asked) still makes the session known:
/// after any end of a first turn `session list` is read, so the next turn is not a first one and admits
/// one request: a second one is refused (403), the turn fails, the upstream sees exactly one.
#[tokio::test]
async fn a_first_turn_ending_early_still_leaves_later_turns_one_request() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    if !alone("HORNHOOF_L1_EDGE_SUBPROC") {
        return;
    }
    let (rig, target) = opencode_turn_rig("oc-l1-edge");
    let (scene, _copy) = lent_scene("oc-l1-edge-copy");
    let hits = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let lanes = super::super::Lanes::over_gateways(std::sync::Arc::new(
        move |_: &super::super::Target, _: &str| {
            let counted = counted.clone();
            Box::pin(async move {
                Some(super::super::super::runtime::LaneGateway::for_test(counted).await)
            })
        },
    ));
    let (lane, _) = lanes
        .ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene, "t-edge")),
        )
        .await
        .expect("an OpenCode lane in a lent copy starts");
    let watched = hits.clone();
    let (first, ()) = tokio::join!(lane.ask("STALL: первый вопрос"), async move {
        let began = std::time::Instant::now();
        while watched.load(SeqCst) < 1 && began.elapsed() < std::time::Duration::from_secs(20) {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        app_core::pause::set(true);
    });
    app_core::pause::set(false);
    assert!(first.is_err(), "the paused turn answered: {first:?}");
    assert_eq!(hits.load(SeqCst), 1, "only the title was asked");

    assert!(lane.ask("TWICE: второй вопрос").await.is_err());
    let began = std::time::Instant::now();
    while ended_answers(&lane) < 2 && began.elapsed() < std::time::Duration::from_secs(20) {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(ended_answers(&lane), 2);
    assert_eq!(
        hits.load(SeqCst),
        2,
        "a later turn reached the upstream twice"
    );
    lanes.revoke_profile(&target.id).await;
}

/// A task's work turn on `lanes` as the chat makes it (`chat::reply`), with the task's copy lent.
async fn task_turn(
    target: &super::super::Target,
    lanes: &super::super::Lanes,
    scene: &super::super::super::super::TempDir,
    task: &str,
    message: &str,
) -> Result<String, String> {
    let hub = super::super::super::console::Hub::default();
    let turn = hub.reserve(&target.id, "mira").ok().unwrap();
    let body = json!({
        "agentId": "mira",
        "message": message,
        "taskId": task,
        "taskTurn": "work",
    });
    super::super::super::chat::reply(
        target,
        body,
        &super::super::super::runtime::Runtime::default(),
        &super::super::super::codex::Manager::default(),
        lanes,
        &turn,
        (Some(work(scene, task)), &mut |_| Ok(())),
    )
    .await
}

/// The hook-up (F65, the captain): a task's work turn on a profile whose runtime is OpenCode goes to the
/// lane in the task's copy (`Cli::for_task`, the OpenCode of `HORNHOOF_OPENCODE_BIN`), never to the
/// runtime's one-off call: the answer is the lane's, the upstream reached only through the lane's own
/// gateway (a new session: its title and its answer). `close_task` stops the lane, and its gateway token
/// is refused after it; the upstream sees nothing more.
#[tokio::test]
async fn a_task_turn_on_an_opencode_profile_runs_in_its_copys_lane_until_close_task() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    if !alone_with_opencode("HORNHOOF_OC_HOOKUP_SUBPROC", TURN_TUI) {
        return;
    }
    let (rig, target) = opencode_rig("oc-hookup");
    let (scene, _copy) = lent_scene("oc-hookup-copy");
    let hits = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let lanes = super::super::Lanes::over_gateways(std::sync::Arc::new(
        move |_: &super::super::Target, _: &str| {
            let counted = counted.clone();
            Box::pin(async move {
                Some(super::super::super::runtime::LaneGateway::for_test(counted).await)
            })
        },
    ));
    assert_eq!(
        task_turn(&target, &lanes, &scene, "t-hookup", "Первый вопрос").await,
        Ok("OK".to_owned())
    );
    assert_eq!(hits.load(SeqCst), 2);
    let lane = lanes
        .get_task(&target.id, "mira", super::super::Cli::OpenCode, "t-hookup")
        .await
        .expect("the task's OpenCode lane");
    let (url, token) = signed_in(&lane);
    lanes.close_task("mira", "t-hookup").await;
    assert!(
        lanes
            .get_task(&target.id, "mira", super::super::Cli::OpenCode, "t-hookup")
            .await
            .is_none()
    );
    let after = gateway_post(&url, &token, "lane-model").await;
    assert!(matches!(after, None | Some(403)), "{after:?}");
    assert_eq!(hits.load(SeqCst), 2);
    drop(rig);
}

/// The hook-up: a task's work turn on an OpenCode profile with no gateway of its lane (none given, or the
/// profile not signed in, as the runtime has it) is refused before any request to a model, and OpenCode
/// never starts (its stand-in writes each start beside itself); no ordinary chat takes its place.
#[tokio::test]
async fn a_task_turn_on_an_opencode_profile_without_its_gateway_is_refused_and_starts_nothing() {
    if !alone_with_opencode("HORNHOOF_OC_NO_GATEWAY_SUBPROC", TUI) {
        return;
    }
    let bin = PathBuf::from(std::env::var_os("HORNHOOF_OPENCODE_BIN").unwrap());
    let (rig, target) = opencode_rig("oc-hookup-none");
    let (scene, _copy) = lent_scene("oc-hookup-none-copy");
    let none = super::super::Lanes::over_gateways(std::sync::Arc::new(
        |_: &super::super::Target, _: &str| Box::pin(async { None }),
    ));
    for lanes in [none, super::super::Lanes::default()] {
        assert_eq!(
            task_turn(&target, &lanes, &scene, "t-none", "Первый вопрос").await,
            Err(super::super::OPENCODE_NO_GATEWAY.to_owned())
        );
        assert!(
            lanes
                .get_task(&target.id, "mira", super::super::Cli::OpenCode, "t-none")
                .await
                .is_none()
        );
    }
    assert!(!bin.with_file_name("calls").exists(), "OpenCode ran");
    drop(rig);
}

/// F65 H3: OpenCode in a task's copy receives no files, so a letter that comes with files is refused
/// before the turn (`ATTACHMENTS_UNSUPPORTED`, the route's 409 `attachments_unsupported`), never sent on
/// without them: the lane does not start, OpenCode never runs, the upstream is never reached, though
/// the lane's gateway is there.
#[tokio::test]
async fn a_letter_with_files_to_a_tasks_opencode_lane_is_refused_before_the_turn() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    if !alone_with_opencode("HORNHOOF_OC_FILES_SUBPROC", TUI) {
        return;
    }
    let bin = PathBuf::from(std::env::var_os("HORNHOOF_OPENCODE_BIN").unwrap());
    let (rig, target) = opencode_rig("oc-hookup-files");
    let (scene, _copy) = lent_scene("oc-hookup-files-copy");
    let hits = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let lanes = super::super::Lanes::over_gateways(std::sync::Arc::new(
        move |_: &super::super::Target, _: &str| {
            let counted = counted.clone();
            Box::pin(async move {
                Some(super::super::super::runtime::LaneGateway::for_test(counted).await)
            })
        },
    ));
    let letter = format!(
        "Посмотри файл\n[[hh-file:{}:12:text/plain:notes.txt]]",
        "a".repeat(32)
    );
    assert_eq!(
        task_turn(&target, &lanes, &scene, "t-files", &letter).await,
        Err(super::super::super::chat::ATTACHMENTS_UNSUPPORTED.to_owned())
    );
    assert!(
        lanes
            .get_task(&target.id, "mira", super::super::Cli::OpenCode, "t-files")
            .await
            .is_none()
    );
    assert!(!bin.with_file_name("calls").exists(), "OpenCode ran");
    assert_eq!(hits.load(SeqCst), 0);
    drop(rig);
}
