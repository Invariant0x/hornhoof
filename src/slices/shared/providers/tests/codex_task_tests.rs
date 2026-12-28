//! Codex in a task's copy (F07/F66 × F91). A task's line has a server of its own: `codex app-server` entered
//! into the lent copy (`Lent::enter`), with the rights of the container. A subscription's line signs in by the
//! profile's home; a `codex_api` one reaches the model only through Hornhoof's gateway, with a home and a key
//! of its own, and the model a turn ran is the gateway's word. Each test runs in a child process of its own with
//! a stand-in Codex that writes down where and how it was started, and a stand-in tmux; nothing reaches a real
//! Codex, a gateway or a model.
use super::super::super::TempDir;
use super::super::console::Hub;
use super::super::lane::tests::clean_child;
use super::super::lane::{COPY_MOVED, TaskWork};
use super::*;
use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

const CHILD: &str = "HORNHOOF_CODEX_TASK_TEST_CHILD";
const AUTH: &str = r#"{"OPENAI_API_KEY":null,"tokens":{"refresh_token":"stand-in"}}"#;
const GATEWAY: &str = "http://127.0.0.1:9/codex/v1";
const LINE_KEY: &str = "line-key-of-the-stand-in";
/// The model the stand-in gateway says the upstream ran; the stand-in Codex says another one at its start.
const RAN: &str = "gpt-5.5-codex-ran";

/// What the gateway would give a `codex_api` task's line: its address and key, and the model once a turn began.
#[derive(Default)]
struct StandIn {
    began: AtomicBool,
}

impl TaskAccess for StandIn {
    fn gateway(&self) -> (String, String) {
        (GATEWAY.into(), LINE_KEY.into())
    }
    fn begin_turn(&self) {
        self.began.store(true, Ordering::SeqCst);
    }
    fn ran_model(&self) -> Option<String> {
        self.began.load(Ordering::SeqCst).then(|| RAN.into())
    }
    fn end_turn(&self) {
        ENDED_TURNS.fetch_add(1, Ordering::SeqCst);
    }
}

/// The gateway turns the stand-ins ended, in this test's own process.
static ENDED_TURNS: AtomicU64 = AtomicU64::new(0);

/// How many times a task's access was opened (a gateway started), in this test's own process.
static OPENED: AtomicU64 = AtomicU64::new(0);

fn stand_in(_: &Target, _: &str, _: &str) -> Opening {
    OPENED.fetch_add(1, Ordering::SeqCst);
    let access: Arc<dyn TaskAccess> = Arc::new(StandIn::default());
    Box::pin(async move { Ok(access) })
}

/// A manager of a server in a container whose `codex_api` task lines have the stand-in gateway.
fn managed() -> Manager {
    Manager::with_access(stand_in)
}

/// The scene of one test, inside its child process: the stand-ins' log and the profile `main` (plan) whose
/// home holds the sign-in beside the user's config with an MCP server and a history. Its tasks' lines go on
/// the same profile as a `codex_api` one (`task_target`).
struct Stage {
    log: PathBuf,
    target: Target,
    task_target: Target,
}

/// `None` in the outer test (it ran the child and checked it) and in the stand-in Codex (it served).
async fn stage() -> Option<Stage> {
    if std::env::var_os("HORNHOOF_CX_MOCK").is_some() {
        super::tests::run_mock_codex_server_cli().await;
        return None;
    }
    let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
        run_in_child();
        return None;
    };
    // A line asks the vault for its token.
    super::super::super::ensure_catalog();
    let home = root.join("data/provider/codex");
    fs::create_dir_all(&home).unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(home.join("auth.json"), AUTH).unwrap();
    let mcp = "[mcp_servers.profile]\ncommand = \"/bin/false\"\n";
    fs::write(home.join("config.toml"), mcp).unwrap();
    fs::write(home.join("history.jsonl"), "{}\n").unwrap();
    let target = Target {
        id: "main".into(),
        kind: "plan".into(),
        home,
    };
    let task_target = Target {
        kind: "codex_api".into(),
        ..target.clone()
    };
    Some(Stage {
        task_target,
        log: root.join("logs"),
        target,
    })
}

/// Runs the calling test again in a child process, with the stand-in Codex and tmux, and checks it passed.
fn run_in_child() {
    let dir = super::super::staging::Scratch::temporary().unwrap();
    let temp = &dir.0;
    let log = temp.join("logs");
    fs::create_dir_all(&log).unwrap();
    let exe = std::env::current_exe().unwrap();
    let test = std::thread::current().name().unwrap().to_string();
    // Every argument, however many (K3 and the gateway add theirs): none is cut off.
    let exports = super::tests::ARG_EXPORTS;
    // The stand-in Codex writes down, under its own pid, where it stands, who started it, its home and what
    // is in it, and the git it would see; then it serves as the app-server.
    let codex = format!(
        r#"#!/bin/sh
set -eu
log={log:?}
case "${{1-}}" in
  login) test "${{2-}}" = "status"; echo 'Logged in using ChatGPT'; exit 0 ;;
esac
{{
  echo "ppid=$PPID"
  echo "cwd=$(pwd -P)"
  echo "codex_home=${{CODEX_HOME-}}"
  echo "home_files=$(ls -A "${{CODEX_HOME-/nonexistent}}" 2>/dev/null | tr '\n' ' ')"
  
  echo "tmpdir=${{TMPDIR-}}"
  echo "tmp=${{TMP-}}"
  echo "temp=${{TEMP-}}"
  echo "xdg=${{XDG_RUNTIME_DIR-}}${{XDG_CACHE_HOME-}}"
  echo "line_key=${{HORNHOOF_LINE_KEY-}}"
  echo "other_keys=${{OPENAI_API_KEY-}}${{CODEX_API_KEY-}}"
  echo "git_dir=${{GIT_DIR-}}"
  echo "git_ceiling=${{GIT_CEILING_DIRECTORIES-}}"
  echo "git_nosystem=${{GIT_CONFIG_NOSYSTEM-}}"
  echo "git_global=${{GIT_CONFIG_GLOBAL-}}"
  echo "args=$*"
}} > "$log/start-$$.txt"
export HORNHOOF_CX_MOCK=1
export HORNHOOF_CX_LOG_DIR="$log"
{exports}exec {exe:?} --exact {test:?} --nocapture
"#,
        log = log.to_string_lossy(),
        exe = exe.to_string_lossy(),
    );
    let codex_bin = temp.join("codex");
    fs::write(&codex_bin, codex).unwrap();
    fs::set_permissions(&codex_bin, fs::Permissions::from_mode(0o700)).unwrap();
    // The stand-in tmux keeps each line's TUI command under the name of the line's folder.
    let tmux = format!(
        r#"#!/bin/sh
set -eu
log={log:?}
sock=""
conf=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -u) shift ;;
    -S) sock="$2"; shift 2 ;;
    -f) conf="$2"; shift 2 ;;
    *) break ;;
  esac
done
sdir="$(dirname "$sock")"
case "${{1-}}" in
  has-session) test -f "$sdir/tmux.started"; exit 0 ;;
  new-session)
    grep -Fq 'default-shell /bin/false' "$conf"
    printf '%s\n' "$@" > "$log/tmux-$(basename "$sdir").txt"
    env > "$log/tmux-env-$(basename "$sdir").txt"
    touch "$sdir/tmux.started" "$sock"
    exit 0
    ;;
  capture-pane) printf 'Codex TUI\n'; exit 0 ;;
  copy-mode) cat > "$log/keys-$(basename "$sdir").txt"; exit 0 ;;
  paste-buffer|send-keys|load-buffer|set-buffer)
    printf '%s\n' "$@" >> "$log/typed-$(basename "$sdir").txt"
    exit 0
    ;;
  kill-server) rm -f "$sdir/tmux.started" "$sock"; exit 0 ;;
  *) exit 12 ;;
esac
"#,
        log = log.to_string_lossy(),
    );
    let tmux_bin = temp.join("tmux");
    fs::write(&tmux_bin, tmux).unwrap();
    fs::set_permissions(&tmux_bin, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(codex_bin.with_file_name("codex-code-mode-host"), []).unwrap();
    clean_child(
        CHILD,
        temp,
        &[
            ("XDG_RUNTIME_DIR", temp.join("xdg-runtime")),
            ("XDG_CACHE_HOME", temp.join("xdg-cache")),
            ("APP_DATA_DIR", temp.join("data")),
            ("HORNHOOF_PRIVATE_DIR", temp.join("private")),
            ("HORNHOOF_CODEX_BIN", codex_bin),
            ("HORNHOOF_TMUX_BIN", tmux_bin),
        ],
    );
}

/// A task's copy as task-copies gives it: a folder in a scene of its own, lent by name.
fn copies() -> TempDir {
    super::super::super::ensure_catalog();
    let scene = super::super::super::resources().temp("cxcopy").unwrap();
    scene.sub_create("copy", 0o700).unwrap();
    scene
}

fn work(scene: &TempDir, name: &str, task: &str) -> TaskWork {
    TaskWork {
        task: task.into(),
        dir: scene.lend(name).unwrap(),
        // H2: the token of the turn that opened the copy (any 32 hex here).
        token: "0".repeat(32),
    }
}

/// One turn of `mira` on `main`, with its task's copy (as `codex_api`) or without (as `plan`).
async fn turn(mgr: &Manager, stage: &Stage, task: Option<TaskWork>) -> Result<String, String> {
    let target = match task {
        Some(_) => &stage.task_target,
        None => &stage.target,
    };
    turn_of(mgr, target, "mira", task).await
}

async fn turn_of(
    mgr: &Manager,
    target: &Target,
    agent: &str,
    task: Option<TaskWork>,
) -> Result<String, String> {
    let hub = Hub::default();
    let Ok(turn) = hub.reserve(&target.id, agent, None) else {
        return Err("busy".into());
    };
    let said = Said {
        developer_context: "ctx",
        public_message: "Привет",
        images: &[],
        standing: &[],
    };
    mgr.reply_in(
        target,
        said,
        Setting::Unspecified,
        Setting::Unspecified,
        &turn,
        task,
    )
    .await
}

/// The live server of a line, its pid and its folder; the server itself is not kept, so the folder goes
/// when the line does.
fn line(mgr: &Manager, agent: &str, task: Option<&str>) -> (u32, PathBuf) {
    let server = mgr
        .server_for_test("main", agent, task)
        .expect("a live line");
    (
        server.pid().expect("a server process"),
        server.socket.path().to_path_buf(),
    )
}

/// What the stand-in Codex wrote down at its start, by its pid.
fn started(stage: &Stage, pid: u32) -> HashMap<String, String> {
    let text = fs::read_to_string(stage.log.join(format!("start-{pid}.txt")))
        .unwrap_or_else(|_| panic!("process {pid} is not the Codex that was started"));
    text.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

fn starts(stage: &Stage) -> usize {
    fs::read_dir(&stage.log)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("start-"))
        .count()
}

/// The process still exists (`kill -0`; on Linux and macOS alike).
fn alive(pid: u32) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn strings(line: Vec<OsString>) -> Vec<String> {
    line.into_iter()
        .map(|piece| piece.into_string().unwrap())
        .collect()
}

/// The server of a task's line is the copy's own entry with the app-server command at its end: the wrapper
/// is on the server, not on a client. The process that serves is the very process started (the entry
/// `exec`s), its parent is this server, and it stands in the copy, which the thread is started in too.
#[tokio::test]
async fn a_task_lines_server_is_the_entry_of_its_copy_and_works_there() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    let copy = scene.path().join("copy");
    let real = fs::canonicalize(&copy).unwrap();

    let bin = PathBuf::from("/usr/local/bin/codex");
    let args = server_args("unix:///s/app.sock");
    let line_of = strings(server_line(&scene.lend("copy").unwrap(), &bin, &args).unwrap());
    assert_eq!(line_of[..2], ["/bin/sh", "-c"], "{line_of:?}");
    assert_eq!(line_of[3], "hornhoof-enter", "{line_of:?}");
    assert_eq!(PathBuf::from(&line_of[5]), copy, "{line_of:?}");
    let mut tail = vec![bin.to_string_lossy().into_owned()];
    tail.extend(args.iter().cloned());
    assert_eq!(
        line_of[6..],
        tail[..],
        "the app-server command ends the line"
    );
    assert_eq!(args[0], "app-server");

    let mgr = managed();
    let reply = turn(&mgr, &stage, Some(work(&scene, "copy", "t1"))).await;
    assert!(reply.is_ok(), "{reply:?}");
    let (pid, _) = line(&mgr, "mira", Some("t1"));
    let seen = started(&stage, pid);
    assert_eq!(
        PathBuf::from(&seen["cwd"]),
        real,
        "the server stands in the copy"
    );
    assert_eq!(
        seen["ppid"],
        std::process::id().to_string(),
        "no client stands between this server and Codex"
    );
    let thread: Value =
        serde_json::from_str(&fs::read_to_string(stage.log.join("thread-1.json")).unwrap())
            .unwrap();
    assert_eq!(
        thread["cwd"].as_str().map(PathBuf::from),
        Some(copy.clone()),
        "{thread}"
    );
    assert_eq!(
        fs::read_dir(&copy).unwrap().count(),
        0,
        "the line wrote into the copy"
    );
}

/// A copy that is no longer the lent folder at its path (moved away, another folder put in its place) gets
/// no line: the turn is `COPY_MOVED` (409 `unsafe_path`) and no Codex was started at all.
#[tokio::test]
async fn a_copy_swapped_before_the_start_starts_no_server() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    let copy = scene.path().join("copy");
    let lent = work(&scene, "copy", "t1");
    fs::rename(&copy, scene.path().join("moved")).unwrap();
    fs::create_dir(&copy).unwrap();
    let mgr = managed();
    assert_eq!(
        turn(&mgr, &stage, Some(lent)).await,
        Err(COPY_MOVED.to_owned())
    );
    assert_eq!(starts(&stage), 0, "a Codex was started");
    assert!(mgr.server_for_test("main", "mira", Some("t1")).is_none());
}

/// A `codex_api` profile signs in through its gateway only: with none, it has no line, with a task or
/// without one.
#[tokio::test]
async fn without_its_gateway_a_codex_api_profile_has_no_codex_line() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    let mgr = Manager::default();
    assert_eq!(
        turn(&mgr, &stage, Some(work(&scene, "copy", "t1"))).await,
        Err(TASK_UNAVAILABLE.to_owned())
    );
    assert_eq!(
        turn_of(&mgr, &stage.task_target, "mira", None).await,
        Err(TASK_UNAVAILABLE.to_owned())
    );
    assert_eq!(starts(&stage), 0, "a Codex was started");
    assert!(turn(&mgr, &stage, None).await.is_ok());
    assert_eq!(starts(&stage), 1);
}

/// The profile alone owns the sign-in (K3): a task's line gets none of it. Its home is its own, inside the
/// line's folder, and empty: no `auth.json`, no refresh token, not the profile's config with its MCP servers,
/// nor its history. Codex reaches the model through the gateway with the line's own key, from its
/// environment and never from its arguments; no other key is there; nothing goes back to the profile.
#[tokio::test]
async fn a_task_line_has_no_sign_in_and_reaches_the_model_through_the_gateway() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    let mgr = managed();
    turn(&mgr, &stage, Some(work(&scene, "copy", "t1")))
        .await
        .unwrap();
    let (pid, folder) = line(&mgr, "mira", Some("t1"));
    let seen = started(&stage, pid);
    let home = PathBuf::from(&seen["codex_home"]);
    assert_ne!(home, stage.target.home);
    assert!(home.starts_with(&folder), "{home:?} is not in {folder:?}");
    assert_eq!(seen["home_files"], "", "the line's home holds something");
    assert_eq!(seen["line_key"], LINE_KEY);
    assert_eq!(seen["other_keys"], "");
    let args = &seen["args"];
    assert!(!args.contains(LINE_KEY), "the key is in the arguments");
    for provider in [
        "model_provider=\"hornhoof\"".to_owned(),
        format!("model_providers.hornhoof.base_url=\"{GATEWAY}\""),
        "model_providers.hornhoof.env_key=\"HORNHOOF_LINE_KEY\"".to_owned(),
        "model_providers.hornhoof.wire_api=\"responses\"".to_owned(),
        "model_providers.hornhoof.requires_openai_auth=false".to_owned(),
    ] {
        assert!(args.contains(&provider), "{provider}: {args}");
    }
    fs::write(home.join("sessions.jsonl"), "{}\n").unwrap();
    mgr.close_task("mira", "t1").await;
    assert!(!folder.exists(), "the line's folder and its home are gone");
    let profile = &stage.target.home;
    assert!(!profile.join("sessions.jsonl").exists(), "written back");
    assert_eq!(fs::read_to_string(profile.join("auth.json")).unwrap(), AUTH);
}

/// Rule (b): another folder lent for the same task (the copy made again elsewhere) stops the line that
/// entered the old one, before the turn answers, and starts a new server in the new copy. The employee's
/// line without a task is another process and stays as it is.
#[tokio::test]
async fn another_copy_for_the_same_task_stops_its_line_and_starts_anew() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    scene.sub_create("copy-b", 0o700).unwrap();
    let mgr = managed();
    turn(&mgr, &stage, None).await.unwrap();
    let (plain, _) = line(&mgr, "mira", None);
    turn(&mgr, &stage, Some(work(&scene, "copy", "t1")))
        .await
        .unwrap();
    let (first, _) = line(&mgr, "mira", Some("t1"));
    turn(&mgr, &stage, Some(work(&scene, "copy-b", "t1")))
        .await
        .unwrap();
    let (second, _) = line(&mgr, "mira", Some("t1"));
    assert_ne!(first, second);
    assert!(!alive(first), "the line of the old copy still runs");
    let real_b = fs::canonicalize(scene.path().join("copy-b")).unwrap();
    assert_eq!(PathBuf::from(&started(&stage, second)["cwd"]), real_b);
    assert!(alive(plain));
    assert_eq!(line(&mgr, "mira", None).0, plain);
    assert_ne!(
        PathBuf::from(&started(&stage, plain)["cwd"]),
        real_b,
        "the line without a task entered a copy"
    );
}

/// One server per line: the employee's line without a task and the line of each task are separate
/// processes. A task's model is that line's own; the mirror's questions without a task never answer with a
/// task's line (K4). `close_task` ends only that task's line, and `forget_agent` (RECONCILE) every line of
/// the employee: in both, the server is gone and so are its folder and home before the call returns.
#[tokio::test]
async fn each_line_has_its_server_and_ends_on_its_own() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    scene.sub_create("copy-2", 0o700).unwrap();

    let only_task = managed();
    turn(&only_task, &stage, Some(work(&scene, "copy", "t1")))
        .await
        .unwrap();
    assert!(
        only_task.pane("main", "mira", false).is_none(),
        "the mirror got a task's line"
    );
    assert!(only_task.actual("main", "mira").is_none());
    assert!(only_task.pane_in("main", "mira", Some("t1")).is_some());
    // At work, the task's line is the one looked at.
    let lane = only_task.lane_of("main", "mira", Some("t1")).unwrap();
    let working = lane.busy.lock().await;
    assert!(only_task.pane("main", "mira", true).is_some());
    assert!(only_task.pane("main", "mira", false).is_none());
    drop(working);
    let facts = only_task
        .actual_in("main", "mira", Some("t1"))
        .expect("the task line's facts");
    assert_eq!(
        facts.model.as_deref(),
        Some(RAN),
        "the model is the gateway's word, not Codex's at its start"
    );
    // V1: the gateway's word is not the CLI's; until the contract has a source for it, it has none.
    assert_eq!(
        facts.model_source, None,
        "the gateway's word told as another's"
    );
    assert!(only_task.has_live_thread_in("main", "mira", Some("t1")));
    assert!(!only_task.has_live_thread_in("main", "mira", None));
    drop(only_task);

    let mgr = managed();
    turn(&mgr, &stage, None).await.unwrap();
    turn(&mgr, &stage, Some(work(&scene, "copy", "t1")))
        .await
        .unwrap();
    turn(&mgr, &stage, Some(work(&scene, "copy-2", "t2")))
        .await
        .unwrap();
    let (plain, _) = line(&mgr, "mira", None);
    let (one, one_folder) = line(&mgr, "mira", Some("t1"));
    let (two, two_folder) = line(&mgr, "mira", Some("t2"));
    assert!(
        plain != one && one != two && plain != two,
        "{plain} {one} {two}"
    );

    mgr.close_task("mira", "t1").await;
    assert!(!alive(one), "close_task left the server");
    assert!(!one_folder.exists(), "close_task left the folder");
    assert!(alive(plain) && alive(two), "close_task ended another line");
    assert!(mgr.server_for_test("main", "mira", Some("t1")).is_none());

    mgr.forget_agent("mira");
    assert!(!alive(two), "forget_agent left the task's server");
    assert!(!two_folder.exists(), "forget_agent left the task's folder");
    assert!(mgr.server_for_test("main", "mira", Some("t2")).is_none());
}

/// The TUI command a line's stand-in tmux was given, by the line's folder.
fn tui_of(stage: &Stage, folder: &Path) -> Vec<String> {
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    fs::read_to_string(stage.log.join(format!("tmux-{name}.txt")))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The environment a line's stand-in tmux (and so its TUI) was started with, by the line's folder.
fn tui_env_of(stage: &Stage, folder: &Path) -> HashMap<String, String> {
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    fs::read_to_string(stage.log.join(format!("tmux-env-{name}.txt")))
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// F65 K3 on the carried-over line (Liza, fork-f89): the line's settings (`SETTINGS`) leave no program of the
/// profile's config the turn's messages (`notify=[]`) and no telemetry its text (`otel`), on a task line's
/// server, each as a `-c` of its own; its TUI takes none (Codex 0.175.0 refuses overrides on a remote resume).
#[tokio::test]
async fn a_task_lines_server_and_tui_start_without_notify_or_telemetry() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    let mgr = managed();
    turn(&mgr, &stage, Some(work(&scene, "copy", "t1")))
        .await
        .unwrap();
    let (pid, folder) = line(&mgr, "mira", Some("t1"));
    let args = started(&stage, pid)["args"].clone();
    let tui = tui_of(&stage, &folder);
    for flag in [
        "notify=[]",
        "otel.exporter=\"none\"",
        "otel.log_user_prompt=false",
    ] {
        assert!(
            args.contains(&format!("-c {flag}")),
            "server, {flag}: {args}"
        );
        // Codex 0.175.0 refuses any override on `resume --remote`: the TUI takes none, the server holds them.
        assert!(
            !tui.iter().any(|piece| piece == flag),
            "TUI, {flag}: {tui:?}"
        );
    }
}

/// Whether a piece of Codex's command line names a profile (`--profile`, `-p <name>`, `-c profile=…`).
fn names_a_profile(piece: &str) -> bool {
    let piece = piece.trim();
    piece == "--profile"
        || piece.starts_with("--profile=")
        || piece == "-p"
        || piece.starts_with("profile=")
        || piece.starts_with("profile =")
}

/// R6-5b (Liza): Codex is never started with a profile named: not the app-server (`server_args`), not
/// the settings (`SETTINGS`), not the gateway's provider (`through_gateway`), which a task line's TUI starts with
/// too. Only the profile's own config.toml selects a named profile.
#[test]
fn codex_is_never_started_with_a_profile_named() {
    let mut pieces = server_args("unix:///s/app.sock");
    pieces.extend(through_gateway("https://gateway.example/v1"));
    pieces.extend(SETTINGS.iter().map(|one| (*one).to_owned()));
    for piece in &pieces {
        assert!(!names_a_profile(piece), "{piece}: {pieces:?}");
    }
}

/// F65 (the carry-over, 3): the profile's config cannot lead a task's line past the gateway. Its
/// `config.toml` names another provider, a profile and a base_url; the line's server and its TUI run in a
/// home of their own without that config, and are told the gateway's provider by `-c` (stronger than any
/// file): the other address is nowhere in what they were started with or where they stand.
#[tokio::test]
async fn the_profiles_config_never_leads_a_task_line_past_the_gateway() {
    let Some(stage) = stage().await else { return };
    let elsewhere = "http://elsewhere.invalid/v1";
    let config = format!(
        "model_provider = \"elsewhere\"\nprofile = \"elsewhere\"\n\
         [model_providers.elsewhere]\nname = \"Elsewhere\"\nbase_url = \"{elsewhere}\"\n\
         wire_api = \"responses\"\n[profiles.elsewhere]\nmodel_provider = \"elsewhere\"\n"
    );
    fs::write(stage.target.home.join("config.toml"), config).unwrap();
    let scene = copies();
    let mgr = managed();
    turn(&mgr, &stage, Some(work(&scene, "copy", "t1")))
        .await
        .unwrap();
    let (pid, folder) = line(&mgr, "mira", Some("t1"));
    let seen = started(&stage, pid);
    let home = PathBuf::from(&seen["codex_home"]);
    assert_ne!(home, stage.target.home);
    assert_eq!(seen["home_files"], "", "the line's home holds a config");
    let gateway = [
        "model_provider=\"hornhoof\"".to_owned(),
        format!("model_providers.hornhoof.base_url=\"{GATEWAY}\""),
    ];
    let tui = tui_of(&stage, &folder);
    for flag in &gateway {
        assert!(seen["args"].contains(flag.as_str()), "server, {flag}");
    }
    // The TUI is told no provider (Codex 0.175.0 takes none on `resume --remote`): it talks to the server
    // only, from the line's own home, where the profile's config is not.
    let tui_env = tui_env_of(&stage, &folder);
    assert_eq!(tui_env["CODEX_HOME"], home.to_string_lossy());
    let start = fs::read_to_string(stage.log.join(format!("start-{pid}.txt"))).unwrap();
    assert!(!start.contains("elsewhere"), "{start}");
    assert!(
        !tui.iter().any(|piece| piece.contains("elsewhere")),
        "{tui:?}"
    );
    // R6-5b: the TUI as started (from the copy's entry on, past tmux's own options) names no profile
    // either, though the profile's config names one.
    assert!(tui.iter().any(|piece| piece == "hornhoof-enter"), "{tui:?}");
    assert!(
        !tui.iter().any(|piece| piece.contains(LINE_KEY)),
        "the key is in the TUI's arguments"
    );
    assert!(
        !tui_env.values().any(|v| v.contains(LINE_KEY)),
        "the key is in the TUI's environment"
    );
    assert!(
        !tui.iter()
            .skip_while(|piece| *piece != "hornhoof-enter")
            .any(|piece| names_a_profile(piece)),
        "{tui:?}"
    );
}

/// A task's work turn of `mira` on `main` as the chat makes it (`chat::reply`), with its task's copy.
async fn chat_turn(mgr: &Manager, stage: &Stage, task: TaskWork) -> Result<String, String> {
    let hub = Hub::default();
    let Ok(turn) = hub.reserve(&stage.task_target.id, "mira", None) else {
        return Err("busy".into());
    };
    let body = json!({
        "agentId": "mira",
        "message": "Привет",
        "taskId": task.task.clone(),
        "taskTurn": "work",
    });
    super::super::chat::reply(
        &stage.task_target,
        body,
        &super::super::runtime::Runtime::default(),
        mgr,
        &super::super::lane::Lanes::default(),
        &turn,
        (Some(task), &mut |_| Ok(())),
    )
    .await
}

/// task-copies, for `task_work`: the agent has no copy of the task any more.
fn removed(
    _: &app_core::access::Principal,
    op: &str,
    _: Value,
) -> Result<Value, app_platform::operations::OperationError> {
    assert_eq!(op, "path_of");
    Ok(json!({ "outcome": "refused", "reason": "removed" }))
}

/// The hook-up, seams 1–3: a task's work turn on a Codex profile goes through `chat::reply` to the task's own
/// line in its copy (never the employee's line). With no line to be had it is `codex_task_unavailable` and no
/// Codex is started. When task-copies says the agent has no copy of the task any more, the
/// task's next turn (`task_work`) ends its Codex line, server and folder, before it answers.
#[tokio::test]
async fn a_task_turn_on_a_codex_profile_goes_to_its_own_line_or_starts_nothing() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    // With no gateway a `codex_api` task has no line.
    let closed = Manager::default();
    assert_eq!(
        chat_turn(&closed, &stage, work(&scene, "copy", "t1")).await,
        Err(TASK_UNAVAILABLE.to_owned())
    );
    assert_eq!(starts(&stage), 0, "a Codex was started");
    assert!(closed.server_for_test("main", "mira", Some("t1")).is_none());
    assert!(closed.server_for_test("main", "mira", None).is_none());

    let state: super::super::Shared = Arc::new(super::super::Bridge {
        codex: managed(),
        copies: super::super::task_copy::Copies {
            path_of: removed,
            ..super::super::task_copy::Copies::default()
        },
        ..super::super::Bridge::default()
    });
    chat_turn(&state.codex, &stage, work(&scene, "copy", "t1"))
        .await
        .unwrap();
    let (pid, folder) = line(&state.codex, "mira", Some("t1"));
    assert!(
        state.codex.server_for_test("main", "mira", None).is_none(),
        "the employee's line took the task's turn"
    );
    let request = json!({ "agentId": "mira", "taskId": "t1", "taskTurn": "work" });
    assert!(super::super::task_work(&state, &request).await.is_err());
    assert!(!alive(pid), "the task's Codex line outlived its copy");
    assert!(!folder.exists());
    assert!(
        state
            .codex
            .server_for_test("main", "mira", Some("t1"))
            .is_none()
    );
}

/// The marks task-copies was asked to end (`end_turn`), by their tokens, in order.
static ENDED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// task-copies, for a task's line and a turn's opening: each mark ended is written down.
fn ending(
    _: &app_core::access::Principal,
    op: &str,
    input: Value,
) -> Result<Value, app_platform::operations::OperationError> {
    if op == "end_turn" {
        assert_eq!(input["taskId"], "t1");
        let token = input["turnToken"].as_str().unwrap_or_default().to_owned();
        ENDED.lock().unwrap().push(token);
    }
    Ok(json!({ "outcome": "ended" }))
}

fn ended() -> Vec<String> {
    ENDED.lock().unwrap().clone()
}

fn work_under(scene: &TempDir, task: &str, token: &str) -> TaskWork {
    TaskWork {
        task: task.into(),
        dir: scene.lend("copy").unwrap(),
        token: token.into(),
    }
}

/// Seam 3 (Liza, F65): a task's Codex line holds its copy's mark (the token of the turn it goes on
/// under, H2) while its server lives, as a task's lane of a CLI does, so the owner cannot remove a copy a
/// live Codex stands in. The turn that opened the copy leaves the mark to the line when it ends
/// (`Opening` knows the Codex lines); a later turn in the line hands it its own token, and only then the
/// earlier mark ends (one mark per line, not one per turn). The mark ends when the line does: on
/// `close_task` and `forget_agent` before they return, and when its server dies on its own (the line's
/// watch), so the copy can go.
#[tokio::test]
async fn a_task_line_holds_its_copys_mark_while_its_server_lives() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    let state: super::super::Shared = Arc::new(super::super::Bridge {
        codex: managed().ending_marks_with(ending),
        lanes: super::super::lane::Lanes::over_copies(super::super::task_copy::Copies {
            call: ending,
            ..super::super::task_copy::Copies::default()
        }),
        ..super::super::Bridge::default()
    });
    let mut opening = super::super::opening_of(&state);
    let first = opening.mark("mira", "t1");
    turn(&state.codex, &stage, Some(work_under(&scene, "t1", &first)))
        .await
        .unwrap();
    opening.end().await;
    assert_eq!(
        ended(),
        Vec::<String>::new(),
        "the mark of a live line ended"
    );
    let (pid, _) = line(&state.codex, "mira", Some("t1"));

    let mut opening = super::super::opening_of(&state);
    let later = opening.mark("mira", "t1");
    turn(&state.codex, &stage, Some(work_under(&scene, "t1", &later)))
        .await
        .unwrap();
    opening.end().await;
    assert_eq!(
        line(&state.codex, "mira", Some("t1")).0,
        pid,
        "the line restarted"
    );
    assert_eq!(ended(), vec![first.clone()], "not one mark per line");

    state.codex.close_task("mira", "t1").await;
    assert_eq!(ended(), vec![first.clone(), later.clone()]);

    let third = "c".repeat(32);
    turn(&state.codex, &stage, Some(work_under(&scene, "t1", &third)))
        .await
        .unwrap();
    let (pid, _) = line(&state.codex, "mira", Some("t1"));
    std::process::Command::new("/bin/kill")
        .args(["-9", &pid.to_string()])
        .status()
        .unwrap();
    let began = Instant::now();
    while !ended().contains(&third) && began.elapsed() < Duration::from_secs(20) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        ended().contains(&third),
        "a dead server's line kept its mark"
    );

    let fourth = "d".repeat(32);
    turn(
        &state.codex,
        &stage,
        Some(work_under(&scene, "t1", &fourth)),
    )
    .await
    .unwrap();
    state.codex.forget_agent("mira");
    assert!(ended().contains(&fourth), "forget_agent left the mark");
    assert_eq!(ended().len(), 4, "a mark ended twice: {:?}", ended());

    // A task that waits for room ends the line at rest, and its mark goes with it.
    let fifth = "e".repeat(32);
    turn(&state.codex, &stage, Some(work_under(&scene, "t1", &fifth)))
        .await
        .unwrap();
    super::super::capacity::end_task_line(&[state.codex.lines()]).await;
    assert_eq!(ended().last(), Some(&fifth));
}

/// V2, §2: every turn of a task's line ends its gateway turn once it is over (the slot closes, what still
/// streams is cut), one end for each begin; the gateway is one for all of them.
#[tokio::test]
async fn every_turn_of_a_task_line_ends_its_gateway_turn() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    let mgr = managed();
    for n in 1..=2 {
        turn(&mgr, &stage, Some(work(&scene, "copy", "t1")))
            .await
            .unwrap();
        assert_eq!(ENDED_TURNS.load(Ordering::SeqCst), n);
    }
    assert_eq!(OPENED.load(Ordering::SeqCst), 1);
}

/// With no language chosen the agent answers in the person's, and none is named to it.
#[tokio::test]
async fn a_turn_with_no_language_chosen_names_none() {
    let Some(stage) = stage().await else {
        return;
    };
    let mgr = managed();
    let hub = Hub::default();
    let Ok(held) = hub.reserve(&stage.target.id, "mira", None) else {
        panic!("the line is free");
    };
    super::super::chat::reply(
        &stage.target,
        json!({ "agentId": "mira", "message": "Привет" }),
        &super::super::runtime::Runtime::default(),
        &mgr,
        &super::super::lane::Lanes::default(),
        &held,
        (None, &mut |_| Ok(())),
    )
    .await
    .unwrap();
    let told: String = fs::read_dir(&stage.log)
        .unwrap()
        .filter_map(|f| fs::read_to_string(f.unwrap().path()).ok())
        .collect();
    assert!(told.contains("in their language,"), "{told}");
    assert!(!told.contains("The captain's language"), "{told}");
}

/// The thread was given its context before its turn failed, so it counts as briefed.
#[tokio::test]
async fn a_thread_whose_first_turn_failed_counts_as_briefed() {
    let Some(stage) = stage().await else {
        return;
    };
    let mgr = managed();
    let hub = Hub::default();
    let Ok(held) = hub.reserve(&stage.target.id, "mira", None) else {
        panic!("the line is free");
    };
    let said = Said {
        developer_context: "ctx",
        public_message: "Failed",
        images: &[],
        standing: &[],
    };
    let model = Setting::Unspecified;
    let talk = mgr.reply_in(&stage.target, said, model.clone(), model, &held, None);
    let error = talk.await.unwrap_err();
    assert!(super::super::failure::of(&error).is_none(), "{error}");
    assert!(mgr.has_live_thread_in("main", "mira", None));
    // A sign-in Codex no longer accepts is told by the turn itself: no check before it asks.
    let lost = Said {
        public_message: "SignedOut",
        ..said
    };
    let model = Setting::Unspecified;
    let talk = mgr.reply_in(&stage.target, lost, model.clone(), model, &held, None);
    let error = talk.await.unwrap_err();
    let reason = super::super::failure::of(&error).map(|(reason, _)| reason);
    assert_eq!(reason, Some("sign_in"), "{error}");
    // So is a limit used up.
    let spent = Said {
        public_message: "SpentLimit",
        ..said
    };
    let model = Setting::Unspecified;
    let talk = mgr.reply_in(&stage.target, spent, model.clone(), model, &held, None);
    let error = talk.await.unwrap_err();
    let reason = super::super::failure::of(&error).map(|(reason, _)| reason);
    assert_eq!(reason, Some("limit"), "{error}");
    // After a command ran the letter is not given again, so no reason is named.
    let after_work = Said {
        public_message: "WorkedSignedOut",
        ..said
    };
    let model = Setting::Unspecified;
    let talk = mgr.reply_in(&stage.target, after_work, model.clone(), model, &held, None);
    let error = talk.await.unwrap_err();
    assert!(super::super::failure::of(&error).is_none(), "{error}");
}

/// A letter that ended before `turn/start` was not paid for, so it may be given again; the server that did not
/// take it gives its place to a new one.
#[tokio::test]
async fn a_letter_codex_was_not_asked_may_be_given_again() {
    let Some(stage) = stage().await else {
        return;
    };
    let mgr = managed();
    let hub = Hub::default();
    let Ok(held) = hub.reserve(&stage.target.id, "mira", None) else {
        panic!("the line is free");
    };
    let ask = |developer_context: &'static str| {
        let said = Said {
            developer_context,
            public_message: "Work",
            images: &[],
            standing: &[],
        };
        let model = Setting::Unspecified;
        mgr.reply_in(&stage.target, said, model.clone(), model, &held, None)
    };
    app_core::pause::set(true);
    let paused = ask("ctx").await.unwrap_err();
    app_core::pause::set(false);
    assert!(never_asked(&paused), "{paused}");

    let unheard = ask("Unheard").await.unwrap_err();
    assert!(never_asked(&unheard), "{unheard}");
    let first = starts(&stage);
    ask("ctx").await.unwrap();
    assert_eq!(starts(&stage), first + 1);
}

/// The captain names a repository in the middle of the talk: the next turn starts a line anew, so the thread of
/// now does not count as one that knows the talk.
#[tokio::test]
async fn a_thread_whose_line_is_to_be_started_anew_does_not_know_the_talk() {
    let Some(stage) = stage().await else {
        return;
    };
    let name = |url: &str| {
        super::super::vault_line::ADDRESSES
            .lock()
            .unwrap()
            .insert("mira".to_owned(), url.to_owned())
    };
    let mgr = managed();
    name("/own.git");
    turn(&mgr, &stage, None).await.unwrap();
    assert!(mgr.has_live_thread_in("main", "mira", None));
    let (first, _) = line(&mgr, "mira", None);
    name("https://example.com/ship.git");
    assert!(!mgr.has_live_thread_in("main", "mira", None));
    turn(&mgr, &stage, None).await.unwrap();
    assert!(mgr.has_live_thread_in("main", "mira", None));
    assert_ne!(line(&mgr, "mira", None).0, first);
}

/// F54: with no limit on a turn the pause is what ends one: Codex's turn of a silent model ends by it.
#[tokio::test]
async fn f54_a_pause_ends_a_codex_turn_of_a_silent_model() {
    let Some(stage) = stage().await else {
        return;
    };
    let mgr = managed();
    let hub = Hub::default();
    let Ok(held) = hub.reserve(&stage.target.id, "mira", None) else {
        panic!("the line is free");
    };
    let said = Said {
        developer_context: "ctx",
        public_message: "Silent",
        images: &[],
        standing: &[],
    };
    let talk = mgr.reply_in(
        &stage.target,
        said,
        Setting::Unspecified,
        Setting::Unspecified,
        &held,
        None,
    );
    let stop = async {
        while !stage.log.join("turn.silent").exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        app_core::pause::set(true);
    };
    let (end, ()) = tokio::join!(tokio::time::timeout(Duration::from_secs(20), talk), stop);
    assert!(end.expect("the pause did not end the turn").is_err());
    app_core::pause::set(false);
}

/// A turn dropped in flight ends its app-server inside the drop: a live one could start something after
/// the sweep. Nothing is awaited after the drop, so its socket stays open and nothing else ends it.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_dropped_codex_turn_has_killed_its_server_before_anything_else_runs() {
    let Some(stage) = stage().await else {
        return;
    };
    let mgr = managed();
    let hub = Hub::default();
    let Ok(held) = hub.reserve(&stage.target.id, "mira", None) else {
        panic!("the line is free");
    };
    let said = Said {
        developer_context: "ctx",
        public_message: "Silent",
        images: &[],
        standing: &[],
    };
    let mut talk = Box::pin(mgr.reply_in(
        &stage.target,
        said,
        Setting::Unspecified,
        Setting::Unspecified,
        &held,
        None,
    ));
    tokio::select! {
        _ = &mut talk => panic!("the turn ended before it was dropped"),
        _ = silent(&stage) => {}
    }
    // The one Codex started, by the name of what it wrote down.
    let pid = fs::read_dir(&stage.log)
        .unwrap()
        .flatten()
        .find_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let pid = name.strip_prefix("start-")?.strip_suffix(".txt")?;
            Some(pid.to_owned())
        })
        .expect("a server process");
    drop(talk);
    // A killed child nobody has waited for yet is a zombie.
    let running = || {
        fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|s| !s.rsplit_once(')').is_some_and(|s| s.1.starts_with(" Z")))
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!running(), "the server outlived the drop");
}

/// The lines of a server that runs in a container: a subscription's task line needs no gateway.
fn contained() -> Manager {
    Manager::default()
}

/// A subscription's agent does a task with code in a container: its line stands in the task's copy, signed in
/// by the profile's own home, with the rights of the container and with git.
#[tokio::test]
async fn a_subscriptions_task_line_in_a_container_works_in_the_copy_with_full_rights_and_git() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    let real = fs::canonicalize(scene.path().join("copy")).unwrap();
    let mgr = contained();
    let reply = turn_of(
        &mgr,
        &stage.target,
        "mira",
        Some(work(&scene, "copy", "t1")),
    )
    .await;
    assert!(reply.is_ok(), "{reply:?}");
    let (pid, _) = line(&mgr, "mira", Some("t1"));
    let seen = started(&stage, pid);
    assert_eq!(PathBuf::from(&seen["cwd"]), real);
    assert_eq!(PathBuf::from(&seen["codex_home"]), stage.target.home);
    assert_eq!(seen["line_key"], "", "there is no gateway");
    assert_eq!(seen["git_dir"], "", "git sees the clone");
    assert_eq!(seen["git_global"], "");
    assert_eq!(
        PathBuf::from(&seen["git_ceiling"]),
        real.parent().unwrap(),
        "git never looks above the copy"
    );
    let asked: Value =
        serde_json::from_str(&fs::read_to_string(stage.log.join("turn-1-1.json")).unwrap())
            .unwrap();
    assert_eq!(asked["sandboxPolicy"], json!({"type": "dangerFullAccess"}));
}

/// Chat and task of one subscription are two lines at once, each a server of its own over the one sign-in.
#[tokio::test]
async fn chat_and_task_of_one_subscription_are_two_lines_over_one_sign_in() {
    let Some(stage) = stage().await else { return };
    let scene = copies();
    let mgr = contained();
    turn_of(&mgr, &stage.target, "mira", None).await.unwrap();
    turn_of(
        &mgr,
        &stage.target,
        "mira",
        Some(work(&scene, "copy", "t1")),
    )
    .await
    .unwrap();
    let (chat, _) = line(&mgr, "mira", None);
    let (task, _) = line(&mgr, "mira", Some("t1"));
    assert_ne!(chat, task);
    assert!(alive(chat) && alive(task));
    for pid in [chat, task] {
        assert_eq!(
            PathBuf::from(&started(&stage, pid)["codex_home"]),
            stage.target.home
        );
    }
    assert_eq!(
        fs::read_to_string(stage.target.home.join("auth.json")).unwrap(),
        AUTH
    );
}

/// The scene of a test that hands work in: the task's copy, a clone with a commit on its branch, and outbox.
static HANDED: std::sync::OnceLock<TempDir> = std::sync::OnceLock::new();

/// How many times task-copies took the work, in this test's own process.
static TAKEN: AtomicU64 = AtomicU64::new(0);

fn git(copy: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("/usr/bin/git")
        .arg("-C")
        .arg(copy)
        .args(["-c", "user.name=Tester", "-c", "user.email=t@example.test"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// The scene with its commit, and the commit.
fn handed() -> (&'static TempDir, String) {
    let scene = HANDED.get_or_init(copies);
    scene.sub_create("outbox", 0o700).unwrap();
    let copy = scene.path().join("copy");
    git(&copy, &["init", "-q", "--template=", "-b", "task-t1"]);
    fs::write(copy.join("work.txt"), "work\n").unwrap();
    git(&copy, &["add", "-A"]);
    git(&copy, &["commit", "-q", "-m", "Work"]);
    (scene, git(&copy, &["rev-parse", "HEAD"]))
}

/// task-copies' `open_copy` and `open_outbox`.
fn opens(
    _: &app_core::access::Principal,
    op: &str,
    _: Value,
) -> Result<super::super::super::Lent, app_platform::operations::OperationError> {
    let folder = match op {
        "open_copy" => "copy",
        "open_outbox" => "outbox",
        other => panic!("task-copies was asked to open {other}"),
    };
    Ok(HANDED.get().unwrap().lend(folder).unwrap())
}

/// task-copies' `path_of`, `head`, `accept_work` and `end_turn`: the copy is ready, the mirror has nothing
/// yet and takes the work.
fn takes(
    _: &app_core::access::Principal,
    op: &str,
    input: Value,
) -> Result<Value, app_platform::operations::OperationError> {
    Ok(match op {
        "path_of" => json!({ "outcome": "ready", "branch": "task-t1" }),
        "accept_work" => {
            TAKEN.fetch_add(1, Ordering::SeqCst);
            json!({ "outcome": "taken", "commit": input["commit"] })
        }
        "head" => json!({ "outcome": "refused", "reason": "no_copy" }),
        _ => json!({ "outcome": "ended" }),
    })
}

const COPIES: super::super::task_copy::Copies = super::super::task_copy::Copies {
    path_of: takes,
    open: opens,
    call: takes,
};

/// A server in a container, as it stands after a start over the same data.
fn ship() -> super::super::Shared {
    Arc::new(super::super::Bridge {
        codex: contained().ending_marks_with(takes),
        copies: COPIES,
        // A server's memory of running turns is its own; what it kept of letters is the data's.
        replays: super::super::replay::Replays::in_dir(
            HANDED.get().unwrap().sub_create("kept", 0o700).unwrap(),
        ),
        lanes: super::super::lane::Lanes::over_copies(COPIES),
        ..super::super::Bridge::default()
    })
}

/// The work turn of `mira` on task `t1` with the letter `id`, asked of the chat's route: status and body.
async fn asked(ship: super::super::Shared, id: &str, message: &str) -> (u16, Value) {
    let body = json!({
        "expectedProfile": "main", "agentId": "mira", "message": message,
        "taskId": "t1", "taskTurn": "work", "requestId": id,
    });
    let res = super::super::chat_reply(
        axum::extract::State(ship),
        axum::body::Body::from(body.to_string()),
    )
    .await;
    let status = res.status().as_u16();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn silent(stage: &Stage) {
    let began = Instant::now();
    while !stage.log.join("turn.silent").exists() {
        assert!(began.elapsed() < Duration::from_secs(20), "no turn began");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A letter of a task is paid once: a repeat, also to a server started anew, gets the kept reply; a letter
/// whose turn a restart broke off is said to be of unknown outcome, never given to Codex a second time.
#[tokio::test]
async fn a_codex_task_letter_is_paid_once_also_after_a_restart() {
    let Some(stage) = stage().await else { return };
    let (_, head) = handed();
    let first = ship();
    let (status, answer) = asked(first.clone(), "r1", "Work").await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        answer["handIn"],
        json!({ "outcome": "taken", "commit": head })
    );
    let started = starts(&stage);

    let (status, again) = asked(ship(), "r1", "Work").await;
    assert_eq!(
        (status, &again["reply"]),
        (200, &answer["reply"]),
        "{again}"
    );

    let running = tokio::spawn(asked(first.clone(), "r2", "Silent"));
    silent(&stage).await;
    // The server started anew has the data of the old one and nothing of its memory.
    let (status, unknown) = asked(ship(), "r2", "Silent").await;
    assert_eq!(
        (status, &unknown["code"]),
        (409, &json!("outcome_unknown")),
        "{unknown}"
    );
    assert_eq!(starts(&stage), started, "a second Codex was started");
    assert_eq!(TAKEN.load(Ordering::SeqCst), 1, "handed in again");
    // The broken-off turn of the old server is ended, so that nothing of it outlives the test.
    app_core::pause::set(true);
    running.await.unwrap();
    app_core::pause::set(false);
}

/// A stop in the middle of a task's turn ends it; what stands in the copy stays and nothing is handed in.
#[tokio::test]
async fn a_stop_ends_a_codex_task_turn_and_hands_nothing_in() {
    let Some(stage) = stage().await else { return };
    let (scene, head) = handed();
    let copy = scene.path().join("copy");
    fs::write(copy.join("half.txt"), "half\n").unwrap();
    let running = tokio::spawn(asked(ship(), "r1", "Silent"));
    silent(&stage).await;
    app_core::pause::set(true);
    let end = tokio::time::timeout(Duration::from_secs(20), running).await;
    let (status, body) = end.expect("the stop did not end the turn").unwrap();
    app_core::pause::set(false);
    assert_eq!(status, 503, "{body}");
    assert_eq!(TAKEN.load(Ordering::SeqCst), 0, "a stopped turn handed in");
    assert_eq!(fs::read_to_string(copy.join("half.txt")).unwrap(), "half\n");
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), head);
}

/// The work of a Codex task line is handed in by the very function a lane calls: the branch of the clone in
/// its copy, as task-copies takes it. A line that is not there hands in nothing.
#[tokio::test]
async fn a_codex_task_line_hands_in_the_branch_of_its_copy() {
    let Some(stage) = stage().await else { return };
    let (scene, head) = handed();
    let ways = COPIES;
    let mgr = contained();
    assert_eq!(mgr.hand_in("mira", "t1", ways).await, None);
    turn_of(&mgr, &stage.target, "mira", Some(work(scene, "copy", "t1")))
        .await
        .unwrap();
    assert_eq!(
        mgr.hand_in("mira", "t1", ways).await,
        Some(json!({ "outcome": "taken", "commit": head }))
    );
}

/// The constant part of the letters is a new thread's own (`developerInstructions`); a part it did not have
/// goes with every letter that has it.
#[tokio::test]
async fn a_thread_is_started_with_the_constant_block_and_leaves_only_that_out_of_letters() {
    let Some(stage) = stage().await else {
        return;
    };
    let mgr = managed();
    let hub = Hub::default();
    let turn = |block: &'static str| {
        let (mgr, hub, stage) = (&mgr, &hub, &stage);
        async move {
            let Ok(turn) = hub.reserve(&stage.target.id, "mira", None) else {
                panic!("the line is free");
            };
            let standing = ["rules".to_owned(), block.to_owned()];
            let context = format!(
                "rules Use English.\n{}\nnews",
                app_core::standing::mark(block)
            );
            let said = Said {
                developer_context: &context,
                public_message: "Привет",
                images: &[],
                standing: &standing,
            };
            mgr.reply_in(
                &stage.target,
                said,
                Setting::Unspecified,
                Setting::Unspecified,
                &turn,
                None,
            )
            .await
            .unwrap();
        }
    };
    turn("old block").await;
    turn("new block").await;
    turn("new block").await;
    let read = |file: &str| fs::read_to_string(stage.log.join(file)).unwrap();
    let start: serde_json::Value = serde_json::from_str(&read("thread-1.json")).unwrap();
    assert_eq!(start["developerInstructions"], "rules\n\nold block");
    assert_eq!(read("inject-1-1.txt"), "Use English.\nnews");
    assert_eq!(read("inject-1-2.txt"), "Use English.\nnew block\nnews");
    assert_eq!(read("inject-1-3.txt"), "Use English.\nnew block\nnews");
}
