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
    time::Duration,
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
const SWITCHES: [&str; 4] = [
    "OPENCODE_CONFIG_CONTENT",
    "OPENCODE_DISABLE_AUTOUPDATE",
    "OPENCODE_DISABLE_MODELS_FETCH",
    "OPENCODE_DISABLE_DEFAULT_PLUGINS",
];

/// The line that starts the TUI in the copy: `Lent::enter` first, the TUI last.
fn launch_line(copy: &Lent, bin: &Path, model: &str) -> io::Result<Vec<OsString>> {
    copy.enter(bin, &args(model))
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
            limits: Default::default(),
        }
    }
    /// Runs a line the way the lane does: cleared environment, then the lane's own.
    fn run(&self, line: &[OsString]) -> std::process::Output {
        Command::new(&line[0])
            .args(&line[1..])
            .env_clear()
            .envs(env(self.lane.path(), &self.gateway()))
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

/// The line is the copy's entry with the TUI at its end: the gateway's model, nothing that starts a server, attaches to one or approves on its own.
#[test]
fn the_tui_line_is_the_copys_entry_with_the_tui_and_no_server() {
    let scene = Scene::new("oc-line");
    let copy = scene.copy();
    let line = strings(&launch_line(&copy, &scene.bin, "kimi-k2").unwrap());
    let entry = strings(&copy.enter(&scene.bin, &[] as &[&str]).unwrap());
    assert!(line.len() > entry.len(), "{line:?}");
    assert_eq!(
        line[..entry.len()],
        entry[..],
        "the copy's entry comes first"
    );
    assert_eq!(
        line[entry.len()..],
        ["--model", "project/kimi-k2"],
        "the TUI comes last"
    );
    no_forbidden(&line);
}

/// Run as the lane runs it, the TUI is the process the entry started (`$$` is the child itself, nothing
/// stands between) and works in the copy.
#[test]
fn the_tui_runs_in_the_copy_as_the_entrys_own_process() {
    let scene = Scene::new("oc-cwd");
    seed(&scene.lane).unwrap();
    let line = launch_line(&scene.copy(), &scene.bin, "kimi-k2").unwrap();
    let mut child = Command::new(&line[0])
        .args(&line[1..])
        .env_clear()
        .envs(env(scene.lane.path(), &scene.gateway()))
        .current_dir(scene.root.path())
        .spawn()
        .unwrap();
    let pid = child.id();
    assert!(child.wait().unwrap().success());
    let said = scene.said("--model");
    assert_eq!(said.pid, Some(pid), "the entry execs the TUI itself");
    assert_eq!(
        said.cwd,
        fs::canonicalize(scene.root.path().join("copy")).unwrap()
    );
    assert_eq!(said.args, ["--model", "project/kimi-k2"]);
}

// ---- 2. A copy swapped before the start: 124, nothing runs ----------------------------------------------

/// The copy is lent, then swapped for a link to another folder: neither the TUI nor `export` starts, the
/// entry ends with 124 and nothing is written outside.
#[test]
fn a_swapped_copy_starts_nothing() {
    let scene = Scene::new("oc-swap");
    seed(&scene.lane).unwrap();
    let copy = scene.copy();
    scene.root.sub_create("outside", 0o700).unwrap();
    let path = scene.root.path().join("copy");
    fs::rename(&path, scene.root.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(scene.root.path().join("outside"), &path).unwrap();
    for line in [
        launch_line(&copy, &scene.bin, "kimi-k2").unwrap(),
        export_line(&copy, &scene.bin, "ses_1").unwrap(),
        session_line(&copy, &scene.bin).unwrap(),
    ] {
        assert!(!line.is_empty());
        let out = scene.run(&line);
        assert_eq!(out.status.code(), Some(124), "{:?}", strings(&line));
        assert!(String::from_utf8_lossy(&out.stderr).contains("unsafe_path"));
    }
    let here = folder(scene.lane.path());
    for mode in ["--model", "export", "session"] {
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

// ---- 3. One environment, exactly: the lane's folder and config, no password ---------------------------

/// The environment is exactly these keys. Home, temporary and XDG folders are the lane's OpenCode folder,
/// the lane's config is the variable that wins over the copy's own. No other `OPENCODE_*`: not a config folder, not
/// a TUI config, not a server password, not a permission.
#[test]
fn a_lane_with_a_kept_block_reads_it_into_the_system_text() {
    let lane = std::env::temp_dir().join(format!("hornhoof-standing-{}", std::process::id()));
    fs::create_dir_all(&lane).unwrap();
    let file = lane.join(super::super::STANDING);
    fs::write(&file, "block").unwrap();
    let gateway = Gateway {
        url: "http://127.0.0.1:41234/v1".into(),
        token: "lane-token".into(),
        model: "kimi-k2".into(),
        anthropic: false,
        limits: Default::default(),
    };
    let env: BTreeMap<String, String> = env(&lane, &gateway).into_iter().collect();
    let content: Value = serde_json::from_str(&env["OPENCODE_CONFIG_CONTENT"]).unwrap();
    assert_eq!(content["instructions"], json!([file]));
    fs::remove_dir_all(&lane).unwrap();
}

#[test]
fn the_environment_is_exactly_the_lanes_own() {
    let lane = Path::new("/lanes/0123456789ab");
    let gateway = Gateway {
        url: "http://127.0.0.1:41234/v1".into(),
        token: "lane-token".into(),
        model: "kimi-k2".into(),
        anthropic: false,
        limits: Default::default(),
    };
    let env: BTreeMap<String, String> = env(lane, &gateway).into_iter().collect();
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
    let content: Value = serde_json::from_str(&env["OPENCODE_CONFIG_CONTENT"]).unwrap();
    assert_eq!(content, config(&gateway));
    assert_eq!(env["PATH"], app_platform::processes::search_path());
    for k in [
        "OPENCODE_CONFIG_DIR",
        "OPENCODE_TUI_CONFIG",
        "OPENCODE_SERVER_PASSWORD",
        "OPENCODE_SERVER_USERNAME",
        "OPENCODE_PERMISSION",
    ] {
        assert!(!env.contains_key(k), "{k}");
    }
    for k in env.keys().filter(|k| k.starts_with("OPENCODE_")) {
        assert!(SWITCHES.contains(&k.as_str()), "{k}");
    }
}

/// O2: `export` and `session list` are whole OpenCode runs in the copy too. The stand-in sees there the very
/// environment the TUI sees, the lane's config in it, in the copy.
#[test]
fn export_and_session_list_run_with_the_tuis_environment_in_the_copy() {
    let scene = Scene::new("oc-export-env");
    seed(&scene.lane).unwrap();
    let copy = scene.copy();
    for line in [
        launch_line(&copy, &scene.bin, "kimi-k2").unwrap(),
        export_line(&copy, &scene.bin, "ses_1").unwrap(),
        session_line(&copy, &scene.bin).unwrap(),
    ] {
        assert!(!line.is_empty());
        no_forbidden(&strings(&line));
        assert!(scene.run(&line).status.success());
    }
    let (tui, export, list) = (
        scene.said("--model"),
        scene.said("export"),
        scene.said("session"),
    );
    let copy_path = fs::canonicalize(scene.root.path().join("copy")).unwrap();
    assert_eq!(export.env, tui.env, "export");
    assert_eq!(list.env, tui.env, "session list");
    assert!(tui.env.contains_key("OPENCODE_CONFIG_CONTENT"));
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

// ---- 4. The config: everything allowed, no snapshots, no server; the gateway as provider --------------

#[test]
fn the_config_allows_everything_and_knows_no_server_or_snapshot() {
    let scene = Scene::new("oc-config");
    let gateway = scene.gateway();
    let c = config(&gateway);
    assert_eq!(c["permission"]["*"], "allow");
    assert_eq!(c["permission"]["external_directory"], "allow");
    // A subagent has these rules and none of the calling agent's: no question for it either.
    assert_eq!(c["permission"]["question"], "deny");
    assert_eq!(c["snapshot"], false);
    assert_eq!(c["share"], "disabled");
    assert_eq!(c["autoupdate"], false);
    for absent in [
        "server",
        "mcp",
        "plugin",
        "instructions",
        "lsp",
        "formatter",
    ] {
        assert!(c.get(absent).is_none(), "{absent}: {c}");
    }
    let agent = &c["agent"][c["default_agent"].as_str().unwrap()];
    assert_eq!(agent["permission"]["*"], "allow");
    // A question in the terminal would hold the turn until someone looks there.
    assert_eq!(agent["permission"]["question"], "deny");
    assert_eq!(c["agent"]["title"]["disable"], true);
    assert_eq!(agent["tools"]["*"], true);
    // The gateway is the only provider, with the lane's token: never the provider's key.
    assert_eq!(c["enabled_providers"], json!(["project"]));
    assert_eq!(c["model"], "project/kimi-k2");
    let p = &c["provider"]["project"];
    assert_eq!(p["options"]["baseURL"], gateway.url);
    assert_eq!(p["options"]["apiKey"], gateway.token);
    // OpenCode's own 5 minutes are off: a slow model is waited for.
    assert_eq!(p["options"]["headerTimeout"], false);
    assert_eq!(p["options"]["chunkTimeout"], false);
    assert_eq!(p["npm"], "@ai-sdk/openai-compatible");
    let anthropic = config(&Gateway {
        anthropic: true,
        ..gateway
    });
    assert_eq!(anthropic["provider"]["project"]["npm"], "@ai-sdk/anthropic");
}

/// The lane's folder gets its OpenCode folder (0700), with the plugin marked installed so it is not fetched.
#[test]
fn seeding_makes_the_lanes_own_folder() {
    let scene = Scene::new("oc-seed");
    seed(&scene.lane).unwrap();
    let here = folder(scene.lane.path());
    let config = here.join("opencode");
    assert!(config.join("node_modules").is_dir());
    let lock: Value =
        serde_json::from_slice(&fs::read(config.join("package-lock.json")).unwrap()).unwrap();
    assert!(lock["packages"][""]["dependencies"]["@opencode-ai/plugin"].is_string());
    assert_eq!(
        fs::metadata(&here).unwrap().permissions().mode() & 0o777,
        0o700
    );
    seed(&scene.lane).unwrap();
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
    assert_eq!(reply_of(&done, None).as_deref(), Some("second"));
    // Still running, or failed: no reply taken from it, and never an earlier one instead.
    let running = export(json!([
        user,
        assistant("first", 5, Value::Null),
        user,
        assistant("partial", 0, Value::Null)
    ]));
    assert_eq!(reply_of(&running, None), None);
    let failed = export(json!([
        user,
        assistant("x", 9, json!({"name": "APIError"}))
    ]));
    assert_eq!(reply_of(&failed, None), None);
    // OpenCode goes on after a message that called a tool and after its own summary.
    let mut called = assistant("I will look", 9, Value::Null);
    called["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type": "tool"}));
    let mut summary = assistant("## Goal", 9, Value::Null);
    summary["info"]["summary"] = json!(true);
    for on in [called, summary] {
        assert_eq!(reply_of(&export(json!([user, on])), None), None);
    }
    // An answer that ended with no words is one all the same.
    let mut silent = assistant("", 9, Value::Null);
    silent["parts"] = json!([]);
    assert_eq!(
        reply_of(&export(json!([user, silent])), None).as_deref(),
        Some("")
    );
    // Of one turn: what was said on the way is not the answer, nor is that of the turn before.
    let asked = |id: &str| json!({"info": {"id": id, "role": "user"}, "parts": []});
    let mut way = assistant("I will look", 5, Value::Null);
    way["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type": "tool"}));
    // Ended with no words after some: those are the answer, not a turn that failed.
    for of in [None, Some("m1")] {
        let ended = export(json!([asked("m1"), way, silent]));
        assert_eq!(reply_of(&ended, of).as_deref(), Some("I will look"));
    }
    let told = export(json!([
        asked("m1"),
        assistant("before", 3, Value::Null),
        asked("m2"),
        way,
        assistant("answer", 9, Value::Null)
    ]));
    assert_eq!(reply_of(&told, Some("m2")).as_deref(), Some("answer"));
    let unanswered = export(json!([
        asked("m1"),
        assistant("before", 3, Value::Null),
        asked("m2")
    ]));
    assert_eq!(reply_of(&unanswered, Some("m2")), None);
    // Nothing made up from what is not an export.
    assert_eq!(reply_of(b"not json", None), None);
    assert_eq!(reply_of(b"{}", None), None);
}

/// The export a lane reads is the stand-in's, run through the copy's entry: the reply comes from there.
#[test]
fn the_reply_is_read_from_the_export_run_in_the_copy() {
    let scene = Scene::new("oc-reply");
    seed(&scene.lane).unwrap();
    let user = json!({"info": {"role": "user"}, "parts": []});
    fs::write(
        folder(scene.lane.path()).join("export.json"),
        export(json!([user, assistant("ok", 3, Value::Null)])),
    )
    .unwrap();
    let out = scene.run(&export_line(&scene.copy(), &scene.bin, "ses_1").unwrap());
    assert!(out.status.success());
    assert_eq!(reply_of(&out.stdout, None).as_deref(), Some("ok"));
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
use super::super::tests::alone_with;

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

/// The names a line is told of the vault and of what goes with it, as the lane sets them.
fn vault_names(lane: &super::super::NativeLane) -> Vec<String> {
    let lines = lane.vault.iter().flat_map(|line| line.env());
    lines.map(|(name, _)| name).collect()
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
    assert_eq!(said.args, args("lane-model"));
    no_forbidden(&said.args);

    // The lane's folder, exactly OpenCode's variables.
    let mut want: BTreeSet<String> = lane.client_env().into_iter().map(|(k, _)| k).collect();
    want.extend(vault_names(&lane));
    // The line's mark, given to the pane's program.
    want.insert(app_platform::processes::MARK.to_owned());
    // What tmux adds is never OpenCode's own, so leaving it out above hides nothing the lane set.
    for added in TMUX_ADDS.iter().chain(SHELL_ADDS.iter()) {
        assert!(!want.contains(*added), "{added} is OpenCode's own");
    }
    assert_eq!(
        keys, want,
        "the pane's variables are not exactly OpenCode's"
    );

    // Its home and temp are in the lanes' own place (in a ship, the private volume), not beside the socket.
    let home: std::collections::BTreeMap<_, _> = lane.env().into_iter().collect();
    let run = super::super::run_dir().unwrap();
    assert!(
        std::path::Path::new(&home["HOME"]).starts_with(run.path()),
        "{}",
        home["HOME"]
    );
    assert_eq!(home["TMPDIR"], home["HOME"]);
    assert!(!lane.dir().path().join("opencode").exists());

    // The CLI receives the policy of its node.
    let c = lane_config(&lane);
    assert_eq!(c["permission"]["*"], "allow");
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
    // Held while the view is open: a dropped one reads as the lane's end.
    let (_held, life) = tokio::sync::watch::channel(false);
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

/// The libraries OpenCode unpacked leave the folder of a line that stops, and what an earlier start left
/// there leaves at the next one; the conversation stays.
#[tokio::test]
async fn an_ended_opencode_lane_keeps_its_conversation_and_no_unpacked_library() {
    let (rig, target) = opencode_rig("oc-unpacked");
    let (scene, _copy) = lent_scene("oc-unpacked-copy");
    let lanes = gateway_lanes();
    let start = || {
        lanes.ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene, "t-unpacked")),
        )
    };
    let (old, _) = start().await.expect("an OpenCode lane starts");
    let own = folder(old.own.path());
    let (library, talk) = (own.join(".bun-1-0.so"), own.join("talk.db"));
    fs::write(&library, "x").unwrap();
    fs::write(&talk, "x").unwrap();

    old.stop().await;
    assert!(!library.exists() && talk.exists());

    fs::write(&library, "x").unwrap();
    let (new, started) = start().await.unwrap();
    assert!(started && !std::sync::Arc::ptr_eq(&old, &new));
    assert!(!library.exists() && talk.exists());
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

/// The config a lane's OpenCode is given.
fn lane_config(lane: &super::super::NativeLane) -> Value {
    let env: BTreeMap<String, String> = lane.client_env().into_iter().collect();
    serde_json::from_str(&env["OPENCODE_CONFIG_CONTENT"]).unwrap()
}

/// The gateway address and token a lane's OpenCode config names.
fn signed_in(lane: &super::super::NativeLane) -> (String, String) {
    let c = lane_config(lane);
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
        args("lane-model"),
        "the TUI runs another model than its gateway's"
    );
    let model = "lane-model";
    let (_turn_a, _turn_b) = (
        a.gateway.as_ref().expect("lane a's gateway").begin_turn(),
        b.gateway.as_ref().expect("lane b's gateway").begin_turn(),
    );
    assert_eq!(gateway_post(&url_a, &token_b, model).await, Some(403));
    assert_eq!(gateway_post(&url_b, &token_a, model).await, Some(403));
    assert_eq!(hits.load(SeqCst), 0);
    assert_eq!(gateway_post(&url_a, &token_a, model).await, Some(200));
    assert_eq!(hits.load(SeqCst), 1);
    a.stop().await;
    // A turn open again on its gateway: what refuses now is the revocation.
    let _again = a.gateway.as_ref().expect("lane a's gateway").begin_turn();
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
/// session. As OpenCode, each start of the TUI opens a session of its own, the list names the newest, a
/// message with STEP is answered in two messages, the first with a tool in it, and one with EMPTY with no
/// words. Every run says its kind, arguments, variable names and folder into `calls.jsonl` in its home.
const TURN_TUI: &str = r#"#!/usr/bin/python3
import os, sys, json, time, tty, urllib.request
args = sys.argv[1:]
home = os.environ["HOME"]
def log(kind):
    with open(home + "/calls.jsonl", "a") as f:
        f.write(json.dumps({"kind": kind, "argv": args, "env": sorted(os.environ.keys()), "cwd": os.getcwd()}) + "\n")
import glob
def load():
    found = sorted(glob.glob(home + "/session-*.json"), key=os.path.getmtime)
    return json.load(open(found[-1])) if found else None
own = {"info": {"id": "ses_%d" % os.getpid()}, "messages": []}
state = home + "/session-%s.json" % own["info"]["id"]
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
    if os.path.exists(home + "/list-fails"):
        sys.exit(1)
    s = load()
    print(json.dumps([] if s is None else [{"id": s["info"]["id"]}]))
    sys.exit(0)
log("tui")
cfg = json.loads(os.environ["OPENCODE_CONFIG_CONTENT"])
opts = cfg["provider"]["project"]["options"]
model = cfg["model"].split("/", 1)[1]
tty.setraw(0)
os.write(1, b"\x1b[?2004hOpenCode (stand-in)\r\n")
buf = b""
n = 0
while True:
    data = os.read(0, 65536)
    if not data:
        break
    if data == b"\x1b":
        continue
    buf += data
    if b"\x1b[201~" in buf:
        os.write(1, b"\r\n[Pasted %s]" % os.urandom(3).hex().encode())
    while b"\x1b[200~" in buf and b"\x1b[201~" in buf and b"\r" in buf.split(b"\x1b[201~", 1)[1]:
        _, rest = buf.split(b"\x1b[200~", 1)
        body, tail = rest.split(b"\x1b[201~", 1)
        buf = tail.split(b"\r", 1)[1]
        prompt = body.decode()
        n += 1
        s = own
        s["messages"].append({"info": {"id": "msg_u%d" % n, "role": "user"}, "parts": [{"type": "text", "text": prompt}]})
        info = {"id": "msg_a%d" % n, "role": "assistant", "time": {"created": int(time.time() * 1000)}}
        info.update(providerID="project", modelID="answered-model")
        s["messages"].append({"info": info, "parts": []})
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
            text = ask(prompt)
            if "TOOL" in prompt:
                # A long tool run between two requests of one answer.
                time.sleep(12)
                text = ask(prompt)
            if "TWICE" in prompt:
                ask(prompt)
            if "STEP" in prompt:
                s["messages"][-1]["parts"] = [{"type": "text", "text": "I will look"}, {"type": "tool"}]
                info["time"]["completed"] = int(time.time() * 1000)
                info["finish"] = "tool-calls"
                keep(s)
                time.sleep(3)
                info = dict(info, id="msg_b%d" % n, time={"created": int(time.time() * 1000)})
                s["messages"].append({"info": info, "parts": []})
                keep(s)
                text = ask(prompt)
            info["finish"] = "stop"
            s["messages"][-1]["parts"] = [] if "EMPTY" in prompt else [{"type": "text", "text": text}]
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
/// only through the lane's own gateway, with a turn open on it (every request of it is admitted and counted
/// by its test upstream); the answer is the session's last completed answer as `export` shows it, new for this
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
    // A turn that asks twice is served twice.
    assert_eq!(lane.ask("TWICE: третий вопрос").await, Ok("OK".to_owned()));
    assert_eq!(hits.load(SeqCst), 5);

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
        .envs(lane.client_env())
        .envs(vault_names(&lane).iter().map(|name| (name, "-")))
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
    assert_eq!(hits.load(SeqCst), 5);
    lanes.revoke_profile(&target.id).await;
}

/// A read of the session is a run of OpenCode: a turn with a tool running for twelve seconds is read a few
/// times, at growing distances, not twice a second.
#[tokio::test]
async fn a_long_tool_step_costs_few_reads_of_the_session() {
    let (rig, target) = opencode_turn_rig("oc-rare");
    let (scene, _copy) = lent_scene("oc-rare-copy");
    let lanes = gateway_lanes();
    let (lane, _) = lanes
        .ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene, "t-rare")),
        )
        .await
        .expect("an OpenCode lane in a lent copy starts");
    assert_eq!(lane.ask("TOOL: собери").await, Ok("OK".to_owned()));
    let exports = turn_calls(&lane)
        .iter()
        .filter(|c| c["kind"] == "export")
        .count();
    assert!((1..=9).contains(&exports), "{exports} reads");
    lanes.revoke_profile(&target.id).await;
}

/// A line started again opens a session of its own beside the old one: its answers are those of the new one.
/// A step with a tool is no answer yet, and an answer with no
/// words ends the turn as a failure.
#[tokio::test]
async fn a_line_started_again_answers_from_its_new_session() {
    let (rig, target) = opencode_turn_rig("oc-again");
    let (scene, _copy) = lent_scene("oc-again-copy");
    let lanes = gateway_lanes();
    let start = || {
        lanes.ensure_in(
            &target,
            "mira",
            opencode_spec(&rig),
            Some(work(&scene, "t-again")),
        )
    };
    let ask = async |lane: &super::super::NativeLane, text: &str| {
        tokio::time::timeout(Duration::from_secs(40), lane.ask(text))
            .await
            .expect("the turn ends")
    };
    let (old, _) = start()
        .await
        .expect("an OpenCode lane in a lent copy starts");
    assert_eq!(ask(&old, "Первый вопрос").await, Ok("OK".to_owned()));
    old.stop().await;

    let (new, started) = start().await.unwrap();
    assert!(started);
    assert_eq!(ask(&new, "STEP: посмотри").await, Ok("OK".to_owned()));
    assert!(ask(&new, "EMPTY").await.is_err());
    assert_eq!(ask(&new, "Ещё вопрос").await, Ok("OK".to_owned()));
    let folder = folder(new.own.path());
    // The sessions could not be listed: nothing was pasted, so the letter is not counted as sent.
    fs::write(folder.join("list-fails"), "").unwrap();
    let mut sent = false;
    let mut mark = |_| {
        sent = true;
        Ok(())
    };
    let turn = new.ask_marked("Не дошло", &mut mark);
    assert!(turn.await.is_err());
    assert!(!sent);
    fs::remove_file(folder.join("list-fails")).unwrap();
    let sessions = fs::read_dir(&folder)
        .unwrap()
        .filter(|f| {
            let name = f.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with("session-")
        })
        .count();
    assert_eq!(sessions, 2);

    // The line ended by itself before its task did: its folder goes with the task all the same.
    lanes.end_where("idle", |_, _| true).await;
    assert!(folder.exists());
    lanes.close_task("mira", "t-again").await;
    assert!(!folder.exists());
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
/// sign-in, 500 nothing. A turn that answers leaves no reason.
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
    ] {
        assert!(lane.ask(message).await.is_err(), "{message}");
        assert_eq!(lane.failure(), reason, "{message}");
    }
    assert_eq!(lane.ask("обычный вопрос").await, Ok("OK".to_owned()));
    assert_eq!(lane.failure(), None);
    lanes.revoke_profile(&target.id).await;
}

/// Runs the calling test again in a process of its own, the child's OpenCode (`HORNHOOF_OPENCODE_BIN`) the stand-in `stand_in`, written into a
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

/// A task's work turn on `lanes` as the chat makes it (`chat::reply`), with the task's copy lent.
async fn task_turn(
    target: &super::super::Target,
    lanes: &super::super::Lanes,
    scene: &super::super::super::super::TempDir,
    task: &str,
    message: &str,
) -> Result<String, String> {
    let hub = super::super::super::console::Hub::default();
    let turn = hub.reserve(&target.id, "mira", None).ok().unwrap();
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

/// OpenCode cuts a long export off in a pipe: a run writes into a regular file, read once it has ended.
#[tokio::test]
async fn a_long_answer_comes_whole_through_a_file_that_leaves_no_name() {
    let scene = Scene::new("oc-output");
    let run = |script: &str| {
        fs::write(&scene.bin, script).unwrap();
        let mut cmd = tokio::process::Command::new(&scene.bin);
        cmd.kill_on_drop(true);
        cmd
    };
    let long = run(
        "#!/bin/sh\n[ -f /dev/stdout ] && echo file || echo other\n/usr/bin/head -c 1500000 /dev/zero\n",
    );
    let out = output(long, &scene.lane, Duration::from_secs(20))
        .await
        .expect("the run ends well");
    assert!(out.starts_with(b"file\n"), "stdout is not a regular file");
    assert_eq!(out.len(), "file\n".len() + 1_500_000);
    assert!(scene.lane.list("").unwrap().is_empty());
    let late = run("#!/bin/sh\nexec /bin/sleep 30\n");
    assert!(
        output(late, &scene.lane, Duration::from_millis(200))
            .await
            .is_none()
    );
    assert!(scene.lane.list("").unwrap().is_empty());
}
