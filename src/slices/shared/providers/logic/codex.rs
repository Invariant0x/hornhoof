//! Native Rust Codex CLI app-server + read-only tmux TUI lanes for `target.kind == "plan"`.
//! One bounded lane per (profile, employee): `codex app-server --listen unix://...`
//! over an ephemeral 0700 socket directory, WebSocket JSON-RPC via `tokio-tungstenite`
//! over `tokio::net::UnixStream`, and read-only `codex resume --remote unix://... <threadId>`
//! inside `runtime::terminal::Viewer`. The Docker node is the execution boundary for subscription agents.
#[cfg(test)]
use super::super::TempDir;
use super::super::{Dir, Kind, Lent, resources};
use super::lane::hand_in;
use super::tags::Tags;
use super::{
    attachments::Image,
    console,
    console::Turn,
    lane::COPY_MOVED,
    profiles::Target,
    runtime::{
        filters::Redactor,
        terminal::{self, PaneTarget},
    },
    session,
};
use app_core::pause;
use app_platform::processes::{MARK, end_marked, now};
use axum::http::StatusCode;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    net::UnixStream,
    process::Child,
    sync::{Mutex, mpsc, watch},
    task::JoinHandle,
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    client_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};

/// The chosen lane and the lane it replaced.
type Selected = (Arc<Lane>, Option<Arc<Lane>>);

const IDLE_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_WS_FRAME: usize = 2 * 1024 * 1024;
const MAX_BUFFERED_ITEMS: usize = 32;

const MSG_UNAVAILABLE: &str = "Codex CLI is unavailable";
const MSG_START_FAILED: &str = "Could not start the Codex session";
const MSG_NO_REPLY: &str = "Codex did not return a reply";
const MSG_CANCELLED: &str = "The operation is paused";
/// Whether a failed turn never reached Codex: its line did not start, or ended before the turn began.
pub(super) fn never_asked(error: &str) -> bool {
    [MSG_START_FAILED, MSG_UNAVAILABLE].contains(&error)
}
/// A task line's copy is no longer the lent folder at its path: the line did not start (`COPY_MOVED`).
const MOVED: StatusCode = StatusCode::PRECONDITION_FAILED;
/// The home of a line with a gateway, in its own folder: empty at the start (no sign-in), and nothing comes back.
const LINE_HOME: &str = "home";
const LINE_TMP: &str = "tmp";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Setting {
    Unspecified,
    Default,
    Value(String),
}

impl Setting {
    pub(super) fn from_model(model: Option<&str>) -> Self {
        match model {
            Some("auto") => Self::Default,
            Some(m) if !m.is_empty() => Self::Value(m.to_owned()),
            _ => Self::Unspecified,
        }
    }

    pub(super) fn from_effort(effort: Option<&str>) -> Self {
        match effort {
            Some("auto") => Self::Default,
            Some(e) if !e.is_empty() => Self::Value(e.to_owned()),
            _ => Self::Unspecified,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Prefs {
    model: Option<String>,
    effort: Option<String>,
}

impl Prefs {
    fn from_settings(model: &Setting, effort: &Setting) -> Self {
        Self {
            model: match model {
                Setting::Value(v) => Some(v.clone()),
                Setting::Unspecified | Setting::Default => None,
            },
            effort: match effort {
                Setting::Value(v) => Some(v.clone()),
                Setting::Unspecified | Setting::Default => None,
            },
        }
    }

    fn merged(&self, model: &Setting, effort: &Setting) -> Self {
        Self {
            model: match model {
                Setting::Unspecified => self.model.clone(),
                Setting::Default => None,
                Setting::Value(v) => Some(v.clone()),
            },
            effort: match effort {
                Setting::Unspecified => self.effort.clone(),
                Setting::Default => None,
                Setting::Value(v) => Some(v.clone()),
            },
        }
    }
}

fn valid_thread_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Removes everything in the sockets' folder once the server stopped; the folder itself goes with its
/// [`Sockets`].
fn clear(dir: &Dir) {
    for entry in dir.list("").unwrap_or_default() {
        let _ = match entry.kind {
            Kind::Dir => dir.remove_dir_all(&entry.name),
            _ => dir.remove_file(&entry.name),
        };
    }
}

/// The codex daemon's folder `/tmp/codex-daemon-<euid>` (grant `codex-daemon`, read only), when it is there
/// and ours.
fn codex_daemon() -> Option<Dir> {
    resources().dir("codex-daemon").ok()
}

/// Checks the app-server's socket without following any link the platform does not check. Accepted only:
/// a socket of the owner directly in the server's own private folder, or codex's standard link to
/// `<daemon>/<64 hex>`: the daemon folder is the `codex-daemon` grant (`/tmp/codex-daemon-<euid>`, ours,
/// closed to others, never a link), the target a socket of the same user with mode 0600. Gives the path to
/// connect to and the uid.
///
/// `own` is the server's sockets' folder, `sock` the socket's name in it, `daemon` the daemon's folder, asked
/// for only when there is a link.
fn checked_socket(
    own: &Dir,
    sock: &str,
    daemon: &dyn Fn() -> Option<Dir>,
) -> Option<(PathBuf, u32)> {
    let d = own.stat("").ok()?;
    if !d.is_dir() || d.mode & 0o777 != 0o700 {
        return None;
    }
    let uid = d.uid;
    let m = own.stat(sock).ok()?;
    if !m.is_symlink() {
        return (m.kind == Kind::Socket && m.uid == uid)
            .then(|| own.join(sock).ok())
            .flatten()
            .map(|path| (path, uid));
    }
    if m.uid != uid {
        return None;
    }
    let target = own.read_link(sock).ok()?;
    let name = target.file_name()?.to_str()?;
    if name.len() != 64 || !name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let daemon = daemon()?;
    if target.parent()? != daemon.path() {
        return None;
    }
    let tm = daemon.stat(name).ok()?;
    (tm.kind == Kind::Socket && tm.uid == uid && tm.mode & 0o777 == 0o600)
        .then(|| daemon.join(name).ok())
        .flatten()
        .map(|path| (path, uid))
}

/// The server's socket of a line, checked at every level: the line's folder is this user's, 0700.
fn server_socket(root: &Dir, daemon: &dyn Fn() -> Option<Dir>) -> Option<(PathBuf, u32)> {
    let r = root.stat("").ok()?;
    if !r.is_dir() || r.mode & 0o777 != 0o700 {
        return None;
    }
    checked_socket(root, "app.sock", daemon).filter(|(_, uid)| *uid == r.uid)
}

/// The server on the socket is this user's, proven: its credentials read and its uid `uid`. Credentials
/// that cannot be read refuse it like another user's (fail closed).
fn peer_ok(peer: std::io::Result<u32>, uid: u32) -> bool {
    peer.is_ok_and(|peer| peer == uid)
}

async fn fired(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() || rx.changed().await.is_err() {
            return;
        }
    }
}

fn reap_child_sync(child: &mut Child, wait: Duration) {
    let deadline = Instant::now() + wait;
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) if Instant::now() >= deadline => return,
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// Full mode: the container is the border, so every line has the shell, the network and search, and asks nothing.
const SANDBOX: &str = "danger-full-access";

const SETTINGS: [&str; 7] = [
    "cli_auth_credentials_store=\"file\"",
    "approval_policy=\"never\"",
    "sandbox_mode=\"danger-full-access\"",
    "web_search=\"live\"",
    "notify=[]",
    "otel.exporter=\"none\"",
    "otel.log_user_prompt=false",
];

fn thread_config() -> Value {
    json!({
        "cli_auth_credentials_store": "file",
        "sandbox_mode": SANDBOX,
        "approval_policy": "never",
        "web_search": "live"
    })
}

fn turn_policy() -> Value {
    json!({"type": "dangerFullAccess"})
}

fn server_args(listen_uri: &str) -> Vec<String> {
    let mut args = vec![
        "app-server".to_owned(),
        "--listen".to_owned(),
        listen_uri.to_owned(),
    ];
    args.extend(contained_config());
    args
}

/// The settings every line runs with; F94 tries a new Codex with them too.
pub(super) fn contained_config() -> Vec<String> {
    let settings = SETTINGS.into_iter().map(str::to_owned);
    settings.flat_map(|s| ["-c".to_owned(), s]).collect()
}

/// The line that runs `bin args…` in a task's copy (F91 A): the copy's own entry (`Lent::enter`), which
/// `exec`s `bin` only inside that very folder, or exits 124 before it starts.
fn server_line(copy: &Lent, bin: &Path, args: &[String]) -> Result<Vec<OsString>, String> {
    copy.enter(bin, args).map_err(|_| COPY_MOVED.to_owned())
}

/// The copy's entry, tried with nothing to start: a copy no longer at its path as the lent folder never
/// gets a line. The same check runs again in the server's own line, so a swap after this one stops the
/// server before it starts, never in another folder.
async fn probe(copy: &Lent) -> Result<(), String> {
    let line = server_line(copy, Path::new("/usr/bin/true"), &[])?;
    let Some((program, rest)) = line.split_first() else {
        return Err(COPY_MOVED.into());
    };
    let entered = tokio::process::Command::new(program)
        .args(rest)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .is_ok_and(|status| status.success());
    if entered {
        Ok(())
    } else {
        Err(COPY_MOVED.into())
    }
}

/// The variable a task line's Codex reads its key to the gateway from (`env_key`): the key is never in
/// an argument, a file or the TUI's environment.
const LINE_KEY_ENV: &str = "HORNHOOF_LINE_KEY";

/// K3: a task line's Codex reaches the model only through Hornhoof's gateway (Codex 0.175.0
/// `model_providers`), with the line's key from its environment and no sign-in of its own.
fn through_gateway(base_url: &str) -> Vec<String> {
    let base = Value::String(base_url.to_owned());
    let mut args = Vec::new();
    for set in [
        "model_provider=\"hornhoof\"".to_owned(),
        "model_providers.hornhoof.name=\"Hornhoof\"".to_owned(),
        format!("model_providers.hornhoof.base_url={base}"),
        format!("model_providers.hornhoof.env_key=\"{LINE_KEY_ENV}\""),
        "model_providers.hornhoof.wire_api=\"responses\"".to_owned(),
        "model_providers.hornhoof.requires_openai_auth=false".to_owned(),
        "model_providers.hornhoof.supports_websockets=false".to_owned(),
    ] {
        args.extend(["-c".to_owned(), set]);
    }
    args
}

/// A task line's TUI: only `resume --remote <uri> <thread>`, entered into the copy. Codex 0.175.0 refuses any
/// override on a remote resume: every setting is the server's. It holds no key.
fn tui_line(
    task: &TaskLine,
    bin: &Path,
    listen_uri: &str,
    thread_id: &str,
) -> Result<(PathBuf, Vec<String>), String> {
    let args = [
        "resume".to_owned(),
        "--remote".to_owned(),
        listen_uri.to_owned(),
        thread_id.to_owned(),
    ];
    let mut line = server_line(&task.dir, bin, &args)?
        .into_iter()
        .map(|piece| piece.into_string().map_err(|_| COPY_MOVED.to_owned()));
    let program = line.next().ok_or(COPY_MOVED)??;
    Ok((PathBuf::from(program), line.collect::<Result<_, _>>()?))
}

/// Ends the gateway's turn of a line when dropped (V2): the slot closes and what still streams is
/// cut, before the next turn can begin.
struct TurnEnd<'a>(Option<&'a Gate>);

impl Drop for TurnEnd<'_> {
    fn drop(&mut self) {
        if let Some(gate) = self.0 {
            gate.access.end_turn();
        }
    }
}

/// A `codex_api` line's gateway; a subscription's line has none.
struct Gate {
    access: Arc<dyn TaskAccess>,
    /// The gateway's mark of the line's turn begun last; 0 before the first.
    turn: AtomicU64,
}

impl Gate {
    fn new(access: Arc<dyn TaskAccess>) -> Self {
        Self {
            access,
            turn: AtomicU64::new(0),
        }
    }

    /// A turn of the line begins: the gateway marks it, and from here on the line's model is this turn's.
    fn begin_turn(&self) {
        self.turn.store(self.access.begin_turn(), Ordering::SeqCst);
    }

    /// F91: the model of the turn is the gateway's word for that very turn (V2), never a setting, what
    /// Codex said at its start, or an earlier turn's; `None` when the gateway did not say, and
    /// independence is then not confirmed. V1: the contract has no source for the gateway's word yet, and
    /// it is not the CLI's, so the model has no source until fork-repos adds one.
    fn facts(&self, mut facts: super::lane::RuntimeFacts) -> super::lane::RuntimeFacts {
        facts.model = match self.turn.load(Ordering::SeqCst) {
            0 => None,
            turn => self.access.ran_model(turn),
        };
        facts.model_source = None;
        facts
    }
}

/// A task's line: the lent copy it works in.
struct TaskLine {
    dir: Lent,
    /// Seam 3 (H2): the line's employee and task, and the token of the turn it goes on under: task-copies
    /// marks the copy with it, and the line holds that mark while its server lives. `None` once ended.
    agent: String,
    task: String,
    token: StdMutex<Option<String>>,
    /// How the mark is ended (task-copies' `end_turn`; tests give theirs).
    marks: super::task_copy::Call,
    /// The line's watch runs (it ends the mark when the server dies on its own).
    watching: AtomicBool,
}

impl TaskLine {
    fn new(work: super::lane::TaskWork, agent: &str, marks: super::task_copy::Call) -> Self {
        Self {
            dir: work.dir,
            agent: agent.to_owned(),
            task: work.task,
            token: StdMutex::new(Some(work.token)),
            marks,
            watching: AtomicBool::new(false),
        }
    }

    /// H2b: a later turn goes on in this line under its own token: the line takes it first, and the
    /// earlier mark is given back to be ended (never the new one). One mark per line, not one per turn.
    fn adopt(&self, token: &str) -> Option<String> {
        let mut held = self.token.lock().unwrap_or_else(|e| e.into_inner());
        match held.replace(token.to_owned()) {
            Some(old) if old != token => Some(old),
            _ => None,
        }
    }

    /// The line holds the mark of `token`.
    fn holds(&self, token: &str) -> bool {
        self.token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
            == Some(token)
    }

    /// The line's mark, taken to be ended: only once.
    fn take_mark(&self) -> Option<String> {
        self.token.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// task-copies ends the mark of `token`, off the async workers.
    async fn end_mark(&self, token: String) {
        super::task_copy::end_turn_aside(self.marks, &self.agent, &self.task, token).await;
    }

    /// The line ended here and now: its mark ends with it.
    fn end_now(&self) {
        if let Some(token) = self.take_mark() {
            super::task_copy::end_turn(self.marks, &self.agent, &self.task, &token);
        }
    }
}

/// A task's Codex line is not there: no gateway for a `codex_api` profile.
/// Nothing was started.
pub(super) const TASK_UNAVAILABLE: &str = "codex_task_unavailable";

/// The gateway of a `codex_api` task's line (the runtime's). The line holds no sign-in of its own: the profile
/// alone owns its key (K3).
pub(super) trait TaskAccess: Send + Sync {
    /// The gateway's Responses API base for this line and the line's own key to it (not the profile's).
    fn gateway(&self) -> (String, String);
    /// Before a turn of this line: the gateway's mark of the turn (V2). From here on it tells the model of
    /// this turn only; what an earlier turn ran is not this turn's.
    fn begin_turn(&self) -> u64;
    /// The model the upstream named for the turn `turn` (a mark `begin_turn` gave); `None`: that turn did
    /// not reach the gateway, or the gateway did not say, so not confirmed.
    fn ran_model(&self, turn: u64) -> Option<String>;
    /// The turn `begin_turn` began is over (V2): the gateway closes its slot and cuts what still streams.
    fn end_turn(&self) {}
}

/// The opening of a task's line's access: its gateway started, or why there is none.
pub(super) type Opening = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<Arc<dyn TaskAccess>, &'static str>> + Send>,
>;

/// The access of (profile, agent, task), opened when its line starts.
pub(super) type Access = fn(&Target, &str, &str) -> Opening;

/// No gateway: a `codex_api` task has no line. The server's access is the runtime's.
fn no_access(_: &Target, _: &str, _: &str) -> Opening {
    Box::pin(async { Err(TASK_UNAVAILABLE) })
}

fn deny_server_request(id: &Value, method: &str) -> Value {
    match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            json!({"jsonrpc": "2.0", "id": id, "result": {"decision": "decline"}})
        }
        "execCommandApproval" | "applyPatchApproval" => {
            json!({"jsonrpc": "2.0", "id": id, "result": {"decision": "denied"}})
        }
        "item/permissions/requestApproval" => {
            json!({"jsonrpc": "2.0", "id": id, "result": {"permissions": {}, "scope": "turn"}})
        }
        "mcpServer/elicitation/request" => {
            json!({"jsonrpc": "2.0", "id": id, "result": {"action": "decline"}})
        }
        _ => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": "Action not permitted"}})
        }
    }
}

enum RpcEvent {
    Response {
        id: u64,
        result: Option<Value>,
        error: bool,
    },
    /// An item that is neither a word nor a thought: the turn has done something.
    Worked { thread_id: String },
    ItemCompleted {
        thread_id: String,
        turn_id: String,
        text: String,
    },
    TurnCompleted {
        thread_id: String,
        turn_id: String,
        completed: bool,
        /// Why the turn failed, when that is the owner's to act on.
        refused: Option<super::failure::Reason>,
        fallback_text: Option<String>,
    },
}

/// The reason a failed turn's `codexErrorInfo` names: `"unauthorized"` (a token that could not be refreshed) or a
/// request answered 401 (no sign-in at all), `"usageLimitExceeded"` or a request answered 429. A 403 is often the
/// region, the network or the model, and closing the profile would end other turns on it.
fn refusal(info: &Value) -> Option<super::failure::Reason> {
    use super::failure::Reason;
    let status = info
        .as_object()
        .and_then(|kind| kind.values().next()?["httpStatusCode"].as_u64());
    match (info.as_str(), status) {
        (Some("unauthorized"), _) | (_, Some(401)) => Some(Reason::SignIn),
        (Some("usageLimitExceeded"), _) | (_, Some(429)) => Some(Reason::Limit),
        _ => None,
    }
}

fn extract_agent_message(item: &Value) -> Option<String> {
    if item["type"] != "agentMessage" {
        return None;
    }
    item["text"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

fn extract_turn_fallback(turn: &Value) -> Option<String> {
    let mut last = None;
    for item in turn["items"].as_array().into_iter().flatten() {
        if let Some(text) = extract_agent_message(item) {
            last = Some(text);
        }
    }
    last
}

/// What one turn says to the Codex thread: the hidden developer context (injected once per turn),
/// the public message, and the letter's images (`localImage` items after the message). `standing` is the
/// constant part of the letter, the rules of every chat first: a new thread is started with it, and the
/// marked parts it already has are left out of the turn.
#[derive(Clone, Copy)]
pub(super) struct Said<'a> {
    pub(super) developer_context: &'a str,
    pub(super) public_message: &'a str,
    pub(super) images: &'a [Image],
    pub(super) standing: &'a [String],
}

/// The input of `turn/start`: the public message, then each image of the letter as a
/// `localImage` item (the copy's absolute path; the app-server reads it, nothing runs it).
fn turn_input(public_message: &str, images: &[Image]) -> Value {
    let mut input = vec![json!({ "type": "text", "text": public_message })];
    for image in images {
        input.push(json!({ "type": "localImage", "path": image.path.to_string_lossy() }));
    }
    Value::Array(input)
}

/// A line's folder on the private volume ([`super::lane::temp_dir`]): the app-server's and tmux's sockets,
/// and [`LINE_TMP`], the line's temporary files. Removed with the line.
struct Folder {
    line: PathBuf,
    dir: Dir,
}

impl Folder {
    fn make() -> Result<Self, String> {
        let line = PathBuf::from(format!("cx{}", &super::lane::uuid()[..8]));
        let dir = super::lane::temp_dir(&line)?;
        dir.create_dir_all(LINE_TMP, 0o700)
            .map_err(|_| MSG_START_FAILED.to_string())?;
        Ok(Self { line, dir })
    }
}

impl std::ops::Deref for Folder {
    type Target = Dir;
    fn deref(&self) -> &Dir {
        &self.dir
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        super::lane::drop_temp(&self.line);
    }
}

struct Server {
    bin: PathBuf,
    codex_home: PathBuf,
    work_dir: PathBuf,
    /// Where the TUI's tmux stands: the server's work folder, or a task line's own folder (never the copy:
    /// the TUI enters the copy itself, see `tui`).
    pane_cwd: PathBuf,
    /// F91: a task line's TUI, through the copy's entry; made once the thread is known.
    tui: Option<(PathBuf, Vec<String>)>,
    /// F91 K2: a task line's git ceiling (the copy's parent); `None` for a line without a task.
    git_ceiling: Option<PathBuf>,
    /// The sockets' folder as granted ([`PaneTarget::dir`]); `socket_dir` is its path.
    socket: Folder,
    socket_dir: PathBuf,
    sock_path: PathBuf,
    listen_uri: String,
    thread_id: String,
    /// What the thread was started with: Codex takes no new instructions on a thread it has.
    standing: String,
    /// The model and effort Codex said it took for the thread (F46); empty when it did not say.
    started: super::lane::RuntimeFacts,
    /// The model and effort the thread was started with; `started` speaks only for these.
    launched: Prefs,
    child: StdMutex<Option<Child>>,
    tmux_started: AtomicBool,
    dead: Arc<AtomicBool>,
    turn_active: Arc<AtomicBool>,
    /// The thread is at a turn, ours or one typed into its TUI, as the app-server tells it.
    at_turn: Arc<AtomicBool>,
    /// A turn of ours gave this thread its context: it holds the conversation up to there.
    briefed: AtomicBool,
    next_id: AtomicU64,
    out_tx: mpsc::Sender<Message>,
    ev_rx: Mutex<mpsc::Receiver<RpcEvent>>,
    rpc_lock: Mutex<()>,
    life: watch::Sender<bool>,
    task: StdMutex<Option<JoinHandle<()>>>,
    /// A2: what this line takes keys with, until the server goes.
    vault: Option<super::vault_line::VaultLine>,
    /// The line's mark, which its app-server and TUI are started with.
    tag: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop_sync();
    }
}

impl PaneTarget for Server {
    fn tag(&self) -> Option<&str> {
        (!self.tag.is_empty()).then_some(&self.tag)
    }

    fn dir(&self) -> &Dir {
        &self.socket
    }

    fn cwd(&self) -> PathBuf {
        self.pane_cwd.clone()
    }

    fn env(&self) -> Vec<(String, String)> {
        let mut env = vec![
            (
                "HOME".to_string(),
                self.codex_home.to_string_lossy().into_owned(),
            ),
            (
                "CODEX_HOME".to_string(),
                self.codex_home.to_string_lossy().into_owned(),
            ),
            (
                "TMPDIR".to_string(),
                self.socket_dir
                    .join(LINE_TMP)
                    .to_string_lossy()
                    .into_owned(),
            ),
            ("PATH".to_string(), app_platform::processes::search_path()),
            ("TERM".to_string(), "xterm-256color".to_string()),
            ("LANG".to_string(), "C.UTF-8".to_string()),
            ("COLORTERM".to_string(), "truecolor".to_string()),
            ("RUST_LOG".to_string(), "error".to_string()),
        ];
        if let Some(ceiling) = &self.git_ceiling {
            env.push((
                "GIT_CEILING_DIRECTORIES".to_string(),
                ceiling.to_string_lossy().into_owned(),
            ));
        }
        env.extend(self.vault.iter().flat_map(|line| line.env()));
        env
    }

    fn command(&self) -> (PathBuf, Vec<String>) {
        if let Some(line) = &self.tui {
            return line.clone();
        }
        (
            self.bin.clone(),
            vec![
                "resume".to_string(),
                "--remote".to_string(),
                self.listen_uri.clone(),
                self.thread_id.clone(),
            ],
        )
    }

    fn mark_tmux_started(&self) {
        self.tmux_started.store(true, Ordering::SeqCst);
    }
}

impl Server {
    /// The server process's id while it runs.
    #[cfg(test)]
    fn pid(&self) -> Option<u32> {
        self.child
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(Child::id)
    }

    fn redactor(&self) -> Redactor {
        let dir = self.socket_dir.to_string_lossy();
        let sock = self.sock_path.to_string_lossy();
        let home = self.codex_home.to_string_lossy();
        let work = self.work_dir.to_string_lossy();
        Redactor::with_token_scrub(&[dir.as_ref(), sock.as_ref(), home.as_ref(), work.as_ref()])
    }

    /// The server's exit code once it has ended.
    fn exit_code(&self) -> Option<i32> {
        self.child
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
            .and_then(|c| c.try_wait().ok().flatten())
            .and_then(|status| status.code())
    }

    /// A turn runs in it, one typed into its TUI too.
    fn works(&self) -> bool {
        self.at_turn.load(Ordering::SeqCst) && !self.exited()
    }

    fn exited(&self) -> bool {
        if self.dead.load(Ordering::SeqCst) || *self.life.borrow() {
            return true;
        }
        match self
            .child
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            Some(c) => !matches!(c.try_wait(), Ok(None)),
            None => true,
        }
    }

    fn has_tmux(&self) -> bool {
        self.tmux_started.load(Ordering::SeqCst)
            || self.socket.stat("tmux.sock").is_ok_and(|m| !m.is_symlink())
    }

    async fn stop(&self) {
        self.dead.store(true, Ordering::SeqCst);
        self.life.send_replace(true);
        if let Some(handle) = self.task.lock().unwrap_or_else(|e| e.into_inner()).take() {
            handle.abort();
        }
        if self.has_tmux() {
            terminal::kill_server(self).await;
            self.tmux_started.store(false, Ordering::SeqCst);
        }
        let child = self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut c) = child {
            let _ = c.kill().await;
        }
        clear(&self.socket);
    }

    fn stop_sync(&self) {
        self.dead.store(true, Ordering::SeqCst);
        self.life.send_replace(true);
        if let Some(handle) = self.task.lock().unwrap_or_else(|e| e.into_inner()).take() {
            handle.abort();
        }
        if self.has_tmux() {
            terminal::kill_server_sync(self);
            self.tmux_started.store(false, Ordering::SeqCst);
        }
        let child = self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut c) = child {
            let _ = c.start_kill();
            reap_child_sync(&mut c, Duration::from_millis(500));
        }
        clear(&self.socket);
    }

    async fn send_json(&self, value: &Value) -> Result<(), String> {
        let text = value.to_string();
        if text.len() > MAX_WS_FRAME {
            return Err(MSG_UNAVAILABLE.to_string());
        }
        self.out_tx
            .send(Message::Text(text.into()))
            .await
            .map_err(|_| MSG_UNAVAILABLE.to_string())
    }

    async fn rpc_call(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .await?;
        let mut ev_rx = self.ev_rx.lock().await;
        let mut life_rx = self.life.subscribe();
        let fut = async {
            loop {
                tokio::select! {
                    _ = fired(&mut life_rx) => return Err(MSG_CANCELLED.to_string()),
                    ev = ev_rx.recv() => match ev {
                        None => return Err(MSG_UNAVAILABLE.to_string()),
                        Some(RpcEvent::Response { id: rid, result, error }) if rid == id => {
                            if error {
                                return Err(MSG_NO_REPLY.to_string());
                            }
                            return Ok(result.unwrap_or(Value::Null));
                        }
                        Some(_) => {}
                    }
                }
            }
        };
        // A slow computer answers as slowly as it starts.
        timeout(super::lane::CLIENT_START, fut)
            .await
            .map_err(|_| MSG_UNAVAILABLE.to_string())?
    }

    /// Starts a line's server. With `task`, a task's line (F91): the server is the copy's own entry and works in
    /// the copy.
    async fn launch(
        target: &Target,
        prefs: &Prefs,
        lane_life: &watch::Receiver<bool>,
        of: LineOf<'_>,
        vault: Option<super::vault_line::VaultLine>,
        standing: &[String],
    ) -> Result<Self, String> {
        let bin = session::codex_bin_path()?;
        // F94: a downloaded client is checked again before each new lane.
        if !super::clients::usable(bin.clone()).await {
            return Err(super::lane::CHANGED_CLIENT.into());
        }
        if of.task.is_none() && of.gate.is_none() {
            session::private_dir(&target.home)?;
        }
        let server = Self::connect(bin, target, prefs, lane_life, of, vault).await?;
        server.open_thread(prefs, of.task, standing).await
    }

    /// The app-server of the file `bin`, started and past `initialize`; no thread and no turn yet.
    async fn connect(
        bin: PathBuf,
        target: &Target,
        prefs: &Prefs,
        lane_life: &watch::Receiver<bool>,
        LineOf { task, gate, tag }: LineOf<'_>,
        vault: Option<super::vault_line::VaultLine>,
    ) -> Result<Self, String> {
        if *lane_life.borrow() {
            return Err(MSG_CANCELLED.to_string());
        }
        let socket = Folder::make()?;
        let socket_dir = socket.path().to_path_buf();
        let sock_path = socket_dir.join("app.sock");
        let listen_uri = format!("unix://{}", sock_path.display());
        let mut args = server_args(&listen_uri);
        let mut key = None;
        // With a gateway the line has a home of its own that holds no sign-in; else the profile's.
        let home = match gate {
            Some(gate) => {
                let (base_url, secret) = gate.access.gateway();
                args.extend(through_gateway(&base_url));
                key = Some(secret);
                socket
                    .create_dir_all(LINE_HOME, 0o700)
                    .map_err(|_| MSG_START_FAILED.to_string())?;
                socket_dir.join(LINE_HOME)
            }
            None => target.home.clone(),
        };

        let (mut cmd, work_dir, codex_home, git_ceiling) = match task {
            None => {
                let work_dir = session::codex_work_dir()?;
                let mut cmd = session::cli_of(&bin, &home)?;
                cmd.args(&args);
                (cmd, work_dir, home, None)
            }
            Some(task) => {
                probe(&task.dir).await?;
                let ceiling = task
                    .dir
                    .path()
                    .parent()
                    .map(Path::to_path_buf)
                    .ok_or(COPY_MOVED)?;
                let entered = server_line(&task.dir, &bin, &args)?;
                let (program, rest) = entered.split_first().ok_or(COPY_MOVED)?;
                let mut cmd = session::cli_of(Path::new(program), &home)?;
                cmd.args(rest).env("GIT_CEILING_DIRECTORIES", &ceiling);
                let work_dir = task.dir.path().to_path_buf();
                (cmd, work_dir, home, Some(ceiling))
            }
        };
        cmd.env("TMPDIR", socket_dir.join(LINE_TMP));
        if let Some(key) = key {
            cmd.env(LINE_KEY_ENV, key);
        }
        let pane_cwd = match task {
            Some(_) => socket_dir.clone(),
            None => work_dir.clone(),
        };
        if !tag.is_empty() {
            cmd.env(MARK, tag);
        }
        cmd.envs(vault.iter().flat_map(|line| line.env()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // On a failure the socket folder goes with `socket`.
        let child = cmd.spawn().map_err(|_| MSG_START_FAILED.to_string())?;
        child
            .id()
            .into_iter()
            .for_each(app_platform::processes::expendable);

        let (life_tx, life_rx) = watch::channel(false);
        let (out_tx, mut out_rx) = mpsc::channel::<Message>(64);
        let (ev_tx, ev_rx) = mpsc::channel::<RpcEvent>(64);
        let dead = Arc::new(AtomicBool::new(false));
        let turn_active = Arc::new(AtomicBool::new(false));
        let at_turn = Arc::new(AtomicBool::new(false));

        // From here on, Drop owns cleanup of the child process and private socket dir.
        let server = Server {
            bin,
            codex_home,
            work_dir: work_dir.clone(),
            pane_cwd,
            tui: None,
            git_ceiling,
            socket,
            socket_dir: socket_dir.clone(),
            sock_path: sock_path.clone(),
            listen_uri,
            thread_id: String::new(),
            standing: String::new(),
            started: super::lane::RuntimeFacts::default(),
            launched: prefs.clone(),
            child: StdMutex::new(Some(child)),
            tmux_started: AtomicBool::new(false),
            dead: dead.clone(),
            turn_active: turn_active.clone(),
            at_turn: at_turn.clone(),
            briefed: AtomicBool::new(false),
            next_id: AtomicU64::new(1),
            out_tx,
            ev_rx: Mutex::new(ev_rx),
            rpc_lock: Mutex::new(()),
            life: life_tx,
            task: StdMutex::new(None),
            vault,
            tag: tag.to_owned(),
        };

        let deadline = Instant::now() + super::lane::CLIENT_START;
        let stream = loop {
            if *lane_life.borrow() {
                return Err(MSG_CANCELLED.to_string());
            }
            if server.exited() || Instant::now() >= deadline {
                // The copy's entry refused (exit 124): the copy was swapped after the probe.
                if task.is_some() && server.exit_code() == Some(124) {
                    return Err(COPY_MOVED.to_string());
                }
                return Err(MSG_START_FAILED.to_string());
            }
            if let Some((path, uid)) = server_socket(&server.socket, &codex_daemon)
                && let Ok(stream) = UnixStream::connect(&path).await
            {
                if !peer_ok(stream.peer_cred().map(|c| c.uid()), uid) {
                    return Err(MSG_START_FAILED.to_string());
                }
                break stream;
            }
            sleep(Duration::from_millis(25)).await;
        };

        let mut ws_cfg = WebSocketConfig::default();
        ws_cfg.max_message_size = Some(MAX_WS_FRAME);
        ws_cfg.max_frame_size = Some(MAX_WS_FRAME);
        let (ws_stream, _) = timeout(
            super::lane::CLIENT_START,
            client_async_with_config("ws://localhost/", stream, Some(ws_cfg)),
        )
        .await
        .map_err(|_| MSG_START_FAILED.to_string())?
        .map_err(|_| MSG_START_FAILED.to_string())?;

        let mut ws = ws_stream;
        let mut pump_life = life_rx;
        let mut pump_lane_life = lane_life.clone();
        let pump_dead = dead.clone();
        let pump_turn_active = turn_active.clone();

        let handle = tokio::spawn(async move {
            'run: loop {
                tokio::select! {
                    _ = fired(&mut pump_life) => break,
                    _ = fired(&mut pump_lane_life) => break,
                    outgoing = out_rx.recv() => match outgoing {
                        Some(msg) => {
                            if ws.send(msg).await.is_err() {
                                break;
                            }
                        }
                        None => break,
                    },
                    incoming = ws.next() => match incoming {
                        Some(Ok(Message::Text(txt))) => {
                            if txt.len() > MAX_WS_FRAME {
                                break;
                            }
                            let Ok(v) = serde_json::from_str::<Value>(txt.as_str()) else {
                                continue;
                            };
                            let has_id = v.get("id").is_some_and(|i| !i.is_null());
                            let method = v.get("method").and_then(Value::as_str);
                            if has_id && let Some(m) = method {
                                let reply = deny_server_request(&v["id"], m);
                                if ws.send(Message::Text(reply.to_string().into())).await.is_err() {
                                    break;
                                }
                                continue;
                            }
                            let ev = if has_id {
                                let Some(id) = v["id"].as_u64() else {
                                    continue;
                                };
                                RpcEvent::Response {
                                    id,
                                    result: v.get("result").cloned(),
                                    error: v.get("error").is_some_and(|e| !e.is_null()),
                                }
                            } else {
                                if let Some(turn @ ("turn/started" | "turn/completed")) = method {
                                    at_turn.store(turn == "turn/started", Ordering::SeqCst);
                                }
                                if !pump_turn_active.load(Ordering::SeqCst) {
                                    continue;
                                }
                                let params = &v["params"];
                                let thread_id =
                                    params["threadId"].as_str().unwrap_or_default().to_owned();
                                match method {
                                    Some("item/completed") => {
                                        let item = &params["item"];
                                        match extract_agent_message(item) {
                                            Some(text) => RpcEvent::ItemCompleted {
                                                thread_id,
                                                turn_id: params["turnId"]
                                                    .as_str()
                                                    .unwrap_or_default()
                                                    .to_owned(),
                                                text,
                                            },
                                            None if matches!(
                                                item["type"].as_str(),
                                                Some("userMessage" | "reasoning" | "agentMessage")
                                            ) => continue,
                                            None => RpcEvent::Worked { thread_id },
                                        }
                                    }
                                    Some("turn/completed") => {
                                        let turn = &params["turn"];
                                        RpcEvent::TurnCompleted {
                                            thread_id,
                                            turn_id: turn["id"]
                                                .as_str()
                                                .unwrap_or_default()
                                                .to_owned(),
                                            completed: turn["status"] == "completed",
                                            refused: refusal(&turn["error"]["codexErrorInfo"]),
                                            fallback_text: extract_turn_fallback(turn),
                                        }
                                    }
                                    _ => continue,
                                }
                            };
                            tokio::select! {
                                _ = fired(&mut pump_life) => break 'run,
                                _ = fired(&mut pump_lane_life) => break 'run,
                                res = ev_tx.send(ev) => {
                                    if res.is_err() {
                                        break 'run;
                                    }
                                }
                            }
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            if ws.send(Message::Pong(payload)).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {}
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                        _ => {}
                    }
                }
            }
            let _ = ws.send(Message::Close(None)).await;
            pump_dead.store(true, Ordering::SeqCst);
        });
        *server.task.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);

        // Initialize with experimentalApi: true so thread/inject_items is enabled.
        server
            .rpc_call(
                "initialize",
                json!({
                    "clientInfo": { "name": "hornhoof", "version": env!("CARGO_PKG_VERSION") },
                    "capabilities": { "experimentalApi": true },
                }),
            )
            .await
            .map_err(|_| MSG_START_FAILED.to_string())?;
        server
            .send_json(&json!({ "jsonrpc": "2.0", "method": "initialized" }))
            .await
            .map_err(|_| MSG_START_FAILED.to_string())?;
        Ok(server)
    }

    /// Opens the line's thread on a server just connected, and for a task makes its TUI's line.
    async fn open_thread(
        mut self,
        prefs: &Prefs,
        task: Option<&TaskLine>,
        standing: &[String],
    ) -> Result<Self, String> {
        let server = &mut self;
        let work_dir = server.work_dir.clone();
        let mut cfg = thread_config();
        if let Some(effort) = prefs.effort.as_deref() {
            cfg["model_reasoning_effort"] = json!(effort);
        }
        let mut start_params = json!({
            "cwd": work_dir.to_string_lossy(),
            "sandbox": SANDBOX,
            "approvalPolicy": "never",
            "config": cfg,
        });
        if let Some(model) = prefs.model.as_deref() {
            start_params["model"] = json!(model);
        }
        if !standing.is_empty() {
            server.standing = standing.join("\n\n");
            start_params["developerInstructions"] = json!(server.standing);
        }
        let started = server
            .rpc_call("thread/start", start_params)
            .await
            .map_err(|_| MSG_START_FAILED.to_string())?;
        let thread_id = started
            .get("thread")
            .and_then(|t| t.get("id"))
            .and_then(Value::as_str)
            .or_else(|| started.get("threadId").and_then(Value::as_str))
            .filter(|s| valid_thread_id(s))
            .ok_or_else(|| MSG_START_FAILED.to_string())?
            .to_owned();
        // Codex 0.175 creates the rollout lazily. Naming the thread makes it
        // resumable before a first turn, without adding a message or spending a call.
        server
            .rpc_call(
                "thread/name/set",
                json!({"threadId":thread_id,"name":"Hornhoof"}),
            )
            .await
            .map_err(|_| MSG_START_FAILED.to_string())?;
        server.thread_id = thread_id;
        if let Some(task) = task {
            server.tui = Some(tui_line(
                task,
                &server.bin,
                &server.listen_uri,
                &server.thread_id,
            )?);
        }
        server.started = super::lane::runtime_facts::codex_started(&started)
            .at(super::lane::facts_cache::now_ms());
        Ok(self)
    }

    /// Runs one chat turn on this thread:
    /// 1. `thread/inject_items` (hidden developer role, once per turn)
    /// 2. `turn/start` (public user message only)
    /// 3. Captures `item/completed` (`agentMessage`) + `turn/completed` (`completed`)
    ///
    /// Never retries once `turn/start` is sent.
    async fn chat_turn(
        &self,
        said: Said<'_>,
        prefs: &Prefs,
        lane_life: &watch::Receiver<bool>,
    ) -> Result<String, String> {
        let Said {
            developer_context,
            public_message,
            images,
            standing,
        } = said;
        let _rpc = self.rpc_lock.lock().await;
        if self.exited() || *lane_life.borrow() {
            return Err(MSG_UNAVAILABLE.to_string());
        }
        let pause_gen = pause::epoch();

        // Drain any stale events left before starting this turn.
        {
            let mut ev_rx = self.ev_rx.lock().await;
            while ev_rx.try_recv().is_ok() {}
        }

        let knows = |part: &str| self.standing.contains(part);
        let public_message = app_core::standing::sift(public_message, |part| !knows(part));
        let mut developer_context =
            app_core::standing::sift(developer_context, |part| !knows(part));
        if let Some(rules) = standing.first().filter(|rules| knows(rules))
            && let Some(rest) = developer_context.strip_prefix(rules.as_str())
        {
            developer_context = rest.trim_start().to_owned();
        }

        // 1. Inject isolated hidden developer context once per turn before turn/start.
        if !developer_context.trim().is_empty() {
            let told = self
                .rpc_call(
                    "thread/inject_items",
                    json!({
                        "threadId": self.thread_id,
                        "items": [
                            {
                                "type": "message",
                                "role": "developer",
                                "content": [
                                    {
                                        "type": "input_text",
                                        "text": developer_context
                                    }
                                ]
                            }
                        ]
                    }),
                )
                .await;
            // `turn/start` was not sent and no model was asked. A server that did not take it is not asked again.
            if told.is_err() {
                self.dead.store(true, Ordering::SeqCst);
                return Err(MSG_UNAVAILABLE.to_string());
            }
        }
        self.briefed.store(true, Ordering::SeqCst);

        if pause::paused_since(pause_gen) || *lane_life.borrow() {
            return Err(MSG_UNAVAILABLE.to_string());
        }

        struct ActiveTurnGuard<'a> {
            server: &'a Server,
            clean: bool,
            since: u64,
        }
        impl Drop for ActiveTurnGuard<'_> {
            fn drop(&mut self) {
                self.server.turn_active.store(false, Ordering::SeqCst);
                if !self.clean {
                    // Abort socket on cancelled/timed-out in-flight turn so next turn never reads stale events.
                    self.server.dead.store(true, Ordering::SeqCst);
                    self.server.life.send_replace(true);
                    // A server still alive could start something after the sweep below; `stop` reaps it.
                    if let Some(child) = self
                        .server
                        .child
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_mut()
                    {
                        let _ = child.start_kill();
                    }
                    // The turn was stopped: its server is not used again, and what the turn started goes too.
                    end_marked(self.since, None, |mark| mark == self.server.tag);
                }
            }
        }

        self.turn_active.store(true, Ordering::SeqCst);
        let mut guard = ActiveTurnGuard {
            server: self,
            clean: false,
            since: now(),
        };

        // 2. Send public displayMessage ONLY to turn/start. Never retry after sending.
        let req_id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut turn_params = json!({
            "threadId": self.thread_id,
            "input": turn_input(&public_message, images),
            "approvalPolicy": "never",
            "sandboxPolicy": turn_policy()
        });
        if let Some(model) = prefs.model.as_deref() {
            turn_params["model"] = json!(model);
        }
        if let Some(effort) = prefs.effort.as_deref() {
            turn_params["effort"] = json!(effort);
        }
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": "turn/start",
            "params": turn_params,
        }))
        .await
        .map_err(|_| MSG_NO_REPLY.to_string())?;

        // 3. Collect agentMessage items and wait for turn/completed.
        let mut ev_rx = self.ev_rx.lock().await;
        let mut life_rx = self.life.subscribe();
        let mut lane_life_rx = lane_life.clone();
        let redactor = self.redactor();

        async {
            let mut active_turn_id: Option<String> = None;
            let mut buffered: Vec<(String, String)> = Vec::new();
            let mut answer = String::new();
            let mut worked = false;
            loop {
                tokio::select! {
                    _ = fired(&mut life_rx) => return Err(MSG_CANCELLED.to_string()),
                    _ = fired(&mut lane_life_rx) => return Err(MSG_CANCELLED.to_string()),
                    _ = app_platform::work::wait_paused_since(pause_gen) => return Err(MSG_CANCELLED.to_string()),
                    ev = ev_rx.recv() => match ev {
                        None => return Err(MSG_NO_REPLY.to_string()),
                        Some(RpcEvent::Response { id, result, error }) if id == req_id => {
                            if error {
                                guard.clean = true;
                                return Err(MSG_NO_REPLY.to_string());
                            }
                            active_turn_id = result
                                .as_ref()
                                .and_then(|r| {
                                    r.get("turn")
                                        .and_then(|t| t.get("id"))
                                        .and_then(Value::as_str)
                                        .or_else(|| r.get("turnId").and_then(Value::as_str))
                                })
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned);
                            for (item_tid, text) in buffered.drain(..) {
                                let matches = active_turn_id
                                    .as_deref()
                                    .is_none_or(|a| item_tid.is_empty() || item_tid == a);
                                if matches {
                                    answer = redactor.scrub(&text);
                                }
                            }
                        }
                        Some(RpcEvent::ItemCompleted { thread_id, turn_id, text }) => {
                            if thread_id != self.thread_id {
                                continue;
                            }
                            if let Some(ref active) = active_turn_id {
                                if !turn_id.is_empty() && turn_id != *active {
                                    continue;
                                }
                                answer = redactor.scrub(&text);
                            } else if buffered.len() < MAX_BUFFERED_ITEMS {
                                buffered.push((turn_id, text));
                            }
                        }
                        Some(RpcEvent::Worked { thread_id }) => {
                            worked |= thread_id == self.thread_id;
                        }
                        Some(RpcEvent::TurnCompleted { thread_id, turn_id, completed, refused, fallback_text }) => {
                            if thread_id != self.thread_id {
                                continue;
                            }
                            if let Some(ref active) = active_turn_id
                                && !turn_id.is_empty()
                                && turn_id != *active
                            {
                                continue;
                            }
                            guard.clean = true;
                            if !completed {
                                // With a word said or anything done, no reason is given, so the letter is
                                // not given again.
                                let reason = refused.filter(|_| !worked && answer.is_empty());
                                return Err(super::failure::marked(reason, MSG_NO_REPLY.to_string()));
                            }
                            if answer.trim().is_empty()
                                && let Some(fb) = fallback_text
                            {
                                answer = redactor.scrub(&fb);
                            }
                            if answer.trim().is_empty() {
                                return Err(MSG_NO_REPLY.to_string());
                            }
                            return Ok(answer);
                        }
                        Some(_) => {}
                    }
                }
            }
        }
        .await
    }
}

/// What the lane runs with (F46 v2). What Codex said it took for the thread is the fact while the
/// lane still runs with the model and effort the thread was started with; a model or effort chosen
/// since is sent with every turn and shown as the setting, and one left to Codex since is unknown.
fn runtime_facts(
    prefs: &Prefs,
    launched: &Prefs,
    started: &super::lane::RuntimeFacts,
) -> super::lane::RuntimeFacts {
    let said = if prefs == launched {
        started.clone()
    } else {
        super::lane::RuntimeFacts::default()
    };
    said.or_setting(prefs.model.as_deref(), prefs.effort.as_deref())
}

struct Live {
    server: Option<Arc<Server>>,
    place: Option<super::capacity::Place>,
}

/// What a line gives to its server. The default: a server of no line.
#[derive(Clone, Copy, Default)]
struct LineOf<'a> {
    task: Option<&'a TaskLine>,
    gate: Option<&'a Gate>,
    /// See `Lane::tag`.
    tag: &'a str,
}

struct Lane {
    agent: String,
    /// The talk's line: its start is a start for a person.
    talk: bool,
    /// The mark of what the line's servers start; empty for a line of no manager.
    tag: String,
    /// F91: the task's copy, lent; the line's server is entered into it (`Lent::enter`).
    /// `None`: the line without a task, in its own empty folder.
    copy: Option<TaskLine>,
    gate: Option<Gate>,
    prefs: StdMutex<Prefs>,
    life: watch::Sender<bool>,
    busy: Mutex<()>,
    live: Mutex<Live>,
    last: StdMutex<Instant>,
}

impl Lane {
    #[cfg(test)]
    fn new(agent: String, prefs: Prefs) -> Self {
        Self::with_copy(agent, prefs, None, None)
    }

    fn with_copy(agent: String, prefs: Prefs, copy: Option<TaskLine>, gate: Option<Gate>) -> Self {
        let (life, _) = watch::channel(false);
        Self {
            agent,
            talk: false,
            tag: String::new(),
            copy,
            gate,
            prefs: StdMutex::new(prefs),
            life,
            busy: Mutex::new(()),
            live: Mutex::new(Live {
                server: None,
                place: None,
            }),
            last: StdMutex::new(Instant::now()),
        }
    }

    fn touch(&self) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    fn last_used(&self) -> Instant {
        *self.last.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn is_busy(&self) -> bool {
        self.busy.try_lock().is_err()
    }

    fn prefs(&self) -> Prefs {
        self.prefs.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn update_prefs(&self, prefs: Prefs) {
        *self.prefs.lock().unwrap_or_else(|e| e.into_inner()) = prefs;
    }

    /// The server running now; `None` also while one is being started or stopped.
    fn running(&self) -> Option<Arc<Server>> {
        let server = self.live.try_lock().ok()?.server.clone()?;
        (!server.exited()).then_some(server)
    }

    /// Like [`Lane::running`], but a line being started or stopped counts as running.
    fn may_run(&self) -> bool {
        self.live
            .try_lock()
            .map(|live| live.server.as_ref().is_some_and(|s| !s.exited()))
            .unwrap_or(true)
    }

    /// What this lane really runs with; `None` when no Codex runs for it (F46).
    fn actual(&self) -> Option<super::lane::RuntimeFacts> {
        Some(self.facts(self.running()?.as_ref()))
    }

    /// What the line runs with (F46); a gateway's line has the model of its turn from it (F91).
    fn facts(&self, server: &Server) -> super::lane::RuntimeFacts {
        let facts = runtime_facts(&self.prefs(), &server.launched, &server.started);
        match &self.gate {
            Some(gate) => gate.facts(facts),
            None => facts,
        }
    }

    /// A line told another address of the ship's repository than it is now is started anew, but never in a turn.
    fn keeps(&self, server: &Server) -> bool {
        server.at_turn.load(Ordering::SeqCst)
            || !server.vault.as_ref().is_some_and(|v| v.moved(&self.agent))
    }

    /// `standing` is for a thread this call starts.
    async fn open(&self, target: &Target, standing: &[String]) -> Result<Arc<Server>, StatusCode> {
        let mut live = self.live.lock().await;
        if *self.life.borrow() {
            return Err(StatusCode::CONFLICT);
        }
        if let Some(server) = &live.server
            && !server.exited()
            && self.keeps(server)
        {
            return Ok(server.clone());
        }
        if let Some(old_server) = live.server.take() {
            old_server.stop().await;
        }
        live.place = None;
        if pause::is_paused() {
            return Err(StatusCode::CONFLICT);
        }
        super::room_to_launch().await?;
        let Some(place) = super::capacity::room(self.talk).await else {
            return Err(super::capacity::FULL);
        };
        let prefs = self.prefs();
        let lane_life = self.life.subscribe();
        let task = self.copy.as_ref().map(|line| line.task.as_str());
        let vault = super::vault_line::VaultLine::open(&self.agent, task);
        let of = LineOf {
            task: self.copy.as_ref(),
            gate: self.gate.as_ref(),
            tag: &self.tag,
        };
        let server = Server::launch(target, &prefs, &lane_life, of, vault, standing)
            .await
            .map_err(|e| {
                if e == COPY_MOVED {
                    MOVED
                } else {
                    StatusCode::BAD_GATEWAY
                }
            })?;
        if *self.life.borrow() {
            server.stop().await;
            return Err(StatusCode::CONFLICT);
        }
        let server = Arc::new(server);
        // The native TUI is part of the lane: it is there before anybody looks.
        if terminal::start(server.as_ref(), 120, 36).await.is_err() {
            server.stop().await;
            return Err(StatusCode::BAD_GATEWAY);
        }
        live.server = Some(server.clone());
        place.started(&self.agent);
        live.place = Some(place);
        Ok(server)
    }

    async fn stop(&self) {
        self.life.send_replace(true);
        let _busy = self.busy.lock().await;
        let mut live = self.live.lock().await;
        if let Some(server) = live.server.take() {
            server.stop().await;
        }
        live.place = None;
        drop(live);
        // Seam 3: the server is gone, so the copy's mark the line held ends.
        self.end_mark().await;
    }

    fn stop_sync(&self) {
        self.life.send_replace(true);
        if let Ok(mut live) = self.live.try_lock() {
            if let Some(server) = live.server.take() {
                server.stop_sync();
            }
            live.place = None;
        }
        if let Some(line) = &self.copy {
            line.end_now();
        }
    }

    /// Seam 3: task-copies ends the mark this task's line held (once), off the async workers.
    async fn end_mark(&self) {
        if let Some(line) = &self.copy
            && let Some(token) = line.take_mark()
        {
            line.end_mark(token).await;
        }
    }

    /// The task's line holds the mark of `token` and its server lives (a turn running counts as live).
    fn holds_mark(&self, token: &str) -> bool {
        self.copy.as_ref().is_some_and(|line| line.holds(token))
            && !*self.life.borrow()
            && self.may_run()
    }
}

/// How often a task's line looks whether its server died on its own.
const MARK_WATCH: Duration = Duration::from_secs(1);

/// Seam 3 (F65): a task's line watches its server while it lives; one that died on its own (not stopped:
/// a stop ends the mark itself) ends the copy's mark, so the owner can remove the copy without waiting
/// for Hornhoof's restart. One watch per line at a time.
fn watch_mark(lane: &Arc<Lane>) {
    let Some(line) = &lane.copy else {
        return;
    };
    if line.watching.swap(true, Ordering::SeqCst) {
        return;
    }
    let lane = Arc::downgrade(lane);
    tokio::spawn(async move {
        loop {
            sleep(MARK_WATCH).await;
            let Some(lane) = lane.upgrade() else {
                return;
            };
            if *lane.life.borrow() {
                return;
            }
            if !lane.may_run() {
                if let Some(line) = &lane.copy {
                    line.watching.store(false, Ordering::SeqCst);
                }
                lane.end_mark().await;
                return;
            }
        }
    });
}

impl Drop for Lane {
    fn drop(&mut self) {
        self.life.send_replace(true);
        let live = self.live.get_mut();
        if let Some(server) = live.server.take() {
            server.stop_sync();
        }
        if let Some(line) = &self.copy {
            line.end_now();
        }
    }
}

/// A line: (profile, employee, and the task when the line works in that task's copy). The manager holds Codex
/// lines only, so the CLI is not part of the key: it is the key (profile, agent, CLI, task) of F65 with the
/// CLI fixed.
type Key = (String, String, Option<String>);

fn key(profile: &str, agent: &str, task: Option<&str>) -> Key {
    (
        profile.to_owned(),
        agent.to_owned(),
        task.map(str::to_owned),
    )
}

/// The profile kinds under which Codex works a task, on a line of its own in the task's copy.
pub(super) fn takes_copy(kind: &str) -> bool {
    matches!(kind, "plan" | "codex_api")
}

/// Ends removed lines. A task's line ends before this returns (its server, folder and home), so nothing of
/// it outlives a revoke; the others end as before, in the background when there is a runtime.
fn end_lines(removed: Vec<(Key, Arc<Lane>)>) {
    let mut later = Vec::new();
    for ((_, _, line), lane) in removed {
        lane.life.send_replace(true);
        if console::of_task(line.as_deref()).is_some() {
            lane.stop_sync();
        } else {
            later.push(lane);
        }
    }
    if later.is_empty() {
        return;
    }
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            for lane in later {
                lane.stop().await;
            }
        });
    } else {
        for lane in later {
            lane.stop_sync();
        }
    }
}

/// F94: one turn of the file `bin` in the folder `home`, whose config names a model on this machine: the
/// app-server Hornhoof talks to, a thread, and the reply as a line reads it. `None`: no reply in time.
pub(super) async fn turn(
    bin: &Path,
    home: &Path,
    text: &str,
    patience: Duration,
) -> Option<String> {
    let target = Target {
        id: "trial".into(),
        kind: "plan".into(),
        home: home.to_owned(),
    };
    let (_life, lane_life) = watch::channel(false);
    let prefs = Prefs::default();
    let started = async {
        let server = Server::connect(
            bin.to_owned(),
            &target,
            &prefs,
            &lane_life,
            LineOf::default(),
            None,
        )
        .await?;
        server.open_thread(&prefs, None, &[]).await
    };
    let server = timeout(patience, started).await.ok()?.ok()?;
    let said = Said {
        developer_context: "",
        public_message: text,
        images: &[],
        standing: &[],
    };
    let reply = timeout(patience, server.chat_turn(said, &prefs, &lane_life)).await;
    server.stop().await;
    reply.ok()?.ok()
}

impl Lane {
    /// `None`: no Codex runs here, or it is starting or ending (a start is counted by `capacity::room`, and
    /// asks while it holds `live`). `Some(None)`: one does and is at work or watched; else how long it has
    /// stood idle.
    fn open_idle(&self) -> Option<Option<Duration>> {
        let server = self.running()?;
        let now = Instant::now();
        let watched = terminal::watched(server.as_ref());
        let free = !self.is_busy() && !watched && !server.works();
        Some(free.then(|| now.saturating_duration_since(self.last_used())))
    }
}

/// [`super::capacity::idlest`] of the lines in `map`; with `task`, of those that hold a task's copy.
fn idlest_of(map: &HashMap<Key, Arc<Lane>>, task: bool) -> (bool, Option<(Duration, Key)>) {
    let asked = map
        .iter()
        .filter(|(key, _)| !task || console::of_task(key.2.as_deref()).is_some());
    super::capacity::idlest(asked.map(|(key, lane)| (lane.open_idle(), key.clone())))
}

impl super::capacity::Lines for StdMutex<HashMap<Key, Arc<Lane>>> {
    fn look(&self, task: bool) -> super::capacity::Step<'_, (bool, Option<Duration>)> {
        Box::pin(async move {
            let map = self.lock().unwrap_or_else(|e| e.into_inner());
            let (runs, idlest) = idlest_of(&map, task);
            (runs, idlest.map(|(idle, _)| idle))
        })
    }

    fn end_idlest(&self, task: bool) -> super::capacity::Step<'_, bool> {
        Box::pin(async move {
            let found = {
                let mut map = self.lock().unwrap_or_else(|e| e.into_inner());
                let (_, idlest) = idlest_of(&map, task);
                idlest.and_then(|(_, key)| map.remove(&key))
            };
            let Some(lane) = found else {
                return false;
            };
            if let Some(place) = &lane.live.lock().await.place {
                place.ends_for("memory");
            }
            lane.stop().await;
            true
        })
    }
}

pub(super) struct Manager {
    lanes: Arc<StdMutex<HashMap<Key, Arc<Lane>>>>,
    /// The gateway of a `codex_api` task's line; by default none.
    access: Access,
    /// How a task's line ends its copy's mark (task-copies' `end_turn`; tests give theirs).
    marks: super::task_copy::Call,
    /// What these lines' servers start is marked with.
    tags: Tags<(String, String, Option<String>)>,
}

impl Default for Manager {
    fn default() -> Self {
        Self::with_access(no_access)
    }
}

impl Manager {
    /// A manager whose `codex_api` task lines get their gateway from `access`.
    pub(super) fn with_access(access: Access) -> Self {
        let lanes: Arc<StdMutex<HashMap<Key, Arc<Lane>>>> = Arc::default();
        let held = Arc::downgrade(&lanes);
        super::capacity::register(move || Some(held.upgrade()?));
        Self {
            lanes,
            access,
            marks: super::task_copy::copies_op,
            tags: Tags::default(),
        }
    }

    /// For tests: task lines end their copies' marks through `marks` (a task-copies of the test's own).
    #[cfg(test)]
    pub(super) fn ending_marks_with(mut self, marks: super::task_copy::Call) -> Self {
        self.marks = marks;
        self
    }

    /// Seam 3: a live task's line of `agent` on `task` holds the copy's mark of `token`, so the chat
    /// turn that opened the copy leaves the mark to it ([`super::lane::Opening`]).
    pub(super) fn holds_mark(&self, agent: &str, task: &str, token: &str) -> bool {
        self.lanes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|((_, a, t), lane)| {
                a == agent && t.as_deref() == Some(task) && lane.holds_mark(token)
            })
    }

    /// The lines to end: those nobody has used or watched for long, and at once those on another file than
    /// `current`, the one a new line would start (F94), when their turn is over. Never one starting or ending.
    fn collect_reapable(&self, now: Instant, current: &Path) -> Vec<Arc<Lane>> {
        let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        map.extract_if(|_, lane| {
            if lane.is_busy() {
                return false;
            }
            let Ok(live) = lane.live.try_lock() else {
                return false;
            };
            let server = live.server.as_ref();
            let kept = now.saturating_duration_since(lane.last_used()) < IDLE_TTL
                || server.is_some_and(|s| terminal::watched(s.as_ref()));
            // A turn typed into the TUI goes on when its terminal is closed.
            if server.is_some_and(|s| s.works()) {
                return false;
            }
            // A turn that took the line and is not at it yet holds it.
            let held = Arc::strong_count(lane) > 1;
            let end = !kept || (!held && server.is_some_and(|s| s.bin != current));
            if let Some(place) = live.place.as_ref().filter(|_| end) {
                place.ends_for(if kept { "newer client" } else { "idle" });
            }
            end
        })
        .map(|(_, lane)| lane)
        .collect()
    }

    /// Takes the lines `pick` names out of the map.
    fn take(&self, pick: impl Fn(&Key) -> bool) -> Vec<(Key, Arc<Lane>)> {
        let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        map.extract_if(|key, _| pick(key)).collect()
    }

    /// Every line of the profile ends, the lines of tasks included.
    pub(super) fn forget(&self, profile_id: &str) {
        end_lines(self.take(|(p, _, _)| p == profile_id));
    }

    /// The employee's lanes of every profile end (the member was excluded from the crew).
    pub(super) fn forget_agent(&self, agent: &str) {
        self.forget_agent_outside(agent, None);
    }

    /// The employee's lanes of every profile but `keep` end (the assignment moved to another profile), the
    /// lines of tasks included.
    pub(super) fn forget_agent_outside(&self, agent: &str, keep: Option<&str>) {
        end_lines(self.take(|(p, a, _)| a == agent && Some(p.as_str()) != keep));
    }

    /// The agent is removed: what its lines left running goes too.
    pub(super) fn end_left(&self, agent: &str) {
        self.tags.end(|(_, a, _)| a == agent);
    }

    /// The sign-in is taken away: what the lines of the profile left running goes too.
    pub(super) fn end_left_profile(&self, profile: &str) {
        self.tags.end(|(p, _, _)| p == profile);
    }

    /// Decision B: the hand-in of `agent`'s line on `task`, by the very function a CLI's lane calls. Never
    /// beside a turn of the line (`busy`); `None` when no Codex line works in the task's copy.
    pub(super) async fn hand_in(
        &self,
        agent: &str,
        task: &str,
        copies: super::task_copy::Copies,
    ) -> Option<Value> {
        let lane = self
            .lanes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|((_, a, t), _)| a == agent && t.as_deref() == Some(task))
            .map(|(_, lane)| lane.clone())?;
        let line = lane.copy.as_ref()?;
        let Ok(_busy) = lane.busy.try_lock() else {
            return Some(hand_in::answer(Err("busy")));
        };
        let server = lane.live.lock().await.server.clone()?;
        let done = hand_in::run(
            &line.dir,
            &server.socket,
            hand_in::HOME,
            agent,
            task,
            &copies,
        );
        Some(hand_in::answer(done.await))
    }

    /// The lines of this manager, for [`super::capacity`].
    pub(super) fn lines(&self) -> Arc<dyn super::capacity::Lines> {
        self.lanes.clone()
    }

    /// F91: the lines of `agent` on `task` end, with their servers, folders and homes, before this returns:
    /// task-copies said the agent has no copy of the task any more.
    pub(super) async fn close_task(&self, agent: &str, task: &str) {
        let gone = self.take(|(_, a, t)| a == agent && t.as_deref() == Some(task));
        for (_, lane) in gone {
            lane.stop().await;
        }
        self.tags
            .end(|(_, a, t)| a == agent && t.as_deref() == Some(task));
    }

    fn lane_of(&self, profile: &str, agent: &str, task: Option<&str>) -> Option<Arc<Lane>> {
        let lane = self
            .lanes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key(profile, agent, task))
            .cloned()?;
        let live = !*lane.life.borrow();
        live.then_some(lane)
    }

    /// The lane of this work exists and is being started (or restarted) right now: `open` holds
    /// `live` while Codex, its thread and the TUI start, so there is no pane yet, but it is coming.
    /// A view says `starting`, not that there is no lane (N3). An ended lane is not starting. Only the
    /// line without a task: the mirror shows no task's line (K4).
    pub(super) fn starting(&self, profile_id: &str, agent: &str) -> bool {
        self.lane_of(profile_id, agent, None)
            .is_some_and(|lane| lane.live.try_lock().is_err())
    }

    #[cfg(test)]
    pub(super) fn has_live_thread(&self, profile_id: &str, agent: &str) -> bool {
        self.has_live_thread_in(profile_id, agent, None)
    }

    /// The line (of `task`, or without one) has a live thread given its context, and the next turn goes on in
    /// it. A new one, as a terminal opened before any letter, holds nothing: it is given the whole history.
    pub(super) fn has_live_thread_in(
        &self,
        profile_id: &str,
        agent: &str,
        task: Option<&str>,
    ) -> bool {
        self.lane_of(profile_id, agent, task)
            .and_then(|lane| lane.running().filter(|server| lane.keeps(server)))
            .is_some_and(|server| server.briefed.load(Ordering::SeqCst))
    }

    /// The line of this work, made when there is none. With `task`, the line of that task in its copy: rule
    /// (b), a line serves only the folder it entered, so another folder lent now (the copy moved, made again
    /// or swapped) replaces it, and the caller stops the old one.
    fn select_or_insert_in(
        &self,
        profile_id: &str,
        agent: &str,
        (name, task, gate): (Option<&str>, Option<TaskLine>, Option<Gate>),
        mut prefs: Prefs,
    ) -> Result<Selected, StatusCode> {
        let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        let key = key(profile_id, agent, name);
        if let Some(existing) = map.get(&key) {
            let alive = !*existing.life.borrow()
                && existing
                    .live
                    .try_lock()
                    .map(|l| l.server.as_ref().is_none_or(|s| !s.exited()))
                    .unwrap_or(true);
            let same_copy = match (&existing.copy, &task) {
                (Some(held), Some(now)) => held.dir.identity() == now.dir.identity(),
                (held, now) => held.is_none() && now.is_none(),
            };
            if alive && same_copy {
                existing.touch();
                return Ok((existing.clone(), None));
            }
            if existing.is_busy() {
                return Err(StatusCode::CONFLICT);
            }
            // The new line keeps what the old one ran with, where nothing else is asked for.
            let held = existing.prefs();
            prefs.model = prefs.model.or(held.model);
            prefs.effort = prefs.effort.or(held.effort);
        }
        let mut fresh = Lane::with_copy(agent.to_owned(), prefs, task, gate);
        fresh.tag = self.tags.line(key.clone());
        fresh.talk = name.is_none();
        let fresh = Arc::new(fresh);
        let old = map.insert(key, fresh.clone());
        Ok((fresh, old))
    }

    /// The gateway of a `codex_api` line of (profile, agent, task); `task` is empty without one.
    async fn gate(
        &self,
        target: &Target,
        agent: &str,
        task: &str,
    ) -> Result<Option<Gate>, &'static str> {
        if target.kind == "plan" {
            return Ok(None);
        }
        let access = (self.access)(target, agent, task)
            .await
            .map_err(|_| TASK_UNAVAILABLE)?;
        Ok(Some(Gate::new(access)))
    }

    /// Opening the terminal starts the work's lane (TERMINAL-ETA 1): Codex, its thread and the TUI
    /// with the assigned model and effort, and no turn, so nothing is asked of the model. A live
    /// lane is kept as it is (its settings too); while it starts, `starting` says so.
    /// `CONFLICT`: paused, no room for a lane, or the lane is ending.
    pub(super) async fn open_lane(
        &self,
        target: &Target,
        agent: &str,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<(), StatusCode> {
        if !takes_copy(&target.kind) {
            return Err(StatusCode::BAD_REQUEST);
        }
        if pause::is_paused() {
            return Err(StatusCode::CONFLICT);
        }
        let prefs = Prefs::from_settings(
            &Setting::from_model(model.as_deref()),
            &Setting::from_effort(effort.as_deref()),
        );
        let gate = self
            .gate(target, agent, "")
            .await
            .map_err(|_| StatusCode::BAD_GATEWAY)?;
        let (lane, old) = self.select_or_insert_in(&target.id, agent, (None, None, gate), prefs)?;
        if let Some(old_lane) = old {
            old_lane.stop().await;
        }
        lane.touch();
        let opened = lane.open(target, &[]).await.map(|_| ());
        opened.map_err(super::capacity::for_view)
    }

    /// One turn of the employee's line; with `task`, the executor's turn on that task, on the task's own
    /// line in its lent copy (F91): a server of its own entered into the copy, in plan. A copy that is no longer the
    /// lent folder at its path is `COPY_MOVED`, and nothing was started.
    pub(super) async fn reply_in(
        &self,
        target: &Target,
        said: Said<'_>,
        model: Setting,
        effort: Setting,
        turn: &Turn,
        task: Option<super::lane::TaskWork>,
    ) -> Result<String, String> {
        if !takes_copy(&target.kind) {
            return Err("Codex profile required".into());
        }
        let token = task.as_ref().map(|work| work.token.clone());
        let work_task = task.as_ref().map_or("", |work| work.task.as_str());
        let gate = self
            .gate(target, &turn.agent, work_task)
            .await
            .map_err(str::to_owned)?;
        let (name, line) = match task {
            Some(work) => {
                let name = work.task.clone();
                let line = TaskLine::new(work, &turn.agent, self.marks);
                (Some(name), Some(line))
            }
            None => (None, None),
        };
        let initial_prefs = Prefs::from_settings(&model, &effort);
        let (lane, old) = self
            .select_or_insert_in(
                &target.id,
                &turn.agent,
                (turn.line(name.as_deref()), line, gate),
                initial_prefs,
            )
            .map_err(|_| MSG_UNAVAILABLE.to_string())?;
        if let Some(old_lane) = old {
            old_lane.stop().await;
        }
        // H2b: a live task's line goes on under this turn's token; its earlier mark ends after that.
        if let (Some(line), Some(token)) = (&lane.copy, token.as_deref())
            && let Some(earlier) = line.adopt(token)
        {
            line.end_mark(earlier).await;
        }
        let Ok(_busy) = lane.busy.try_lock() else {
            return Err(super::lane::BUSY.into());
        };
        lane.touch();
        let effective = lane.prefs().merged(&model, &effort);
        lane.update_prefs(effective.clone());

        let opening = lane.open(target, said.standing).await;
        let server = opening.map_err(|status| match status {
            StatusCode::CONFLICT => MSG_UNAVAILABLE.to_string(),
            MOVED => COPY_MOVED.to_string(),
            super::capacity::FULL => super::lane::BUSY.to_string(),
            _ => MSG_START_FAILED.to_string(),
        })?;
        let lane_life = lane.life.subscribe();
        if let Some(gate) = &lane.gate {
            gate.begin_turn();
        }
        // V2: the gateway's turn ends when this one does, however it ends (an answer, an error, or the
        // turn dropped while it waits).
        let _turn_end = TurnEnd(lane.gate.as_ref());
        watch_mark(&lane);
        let result = server.chat_turn(said, &effective, &lane_life).await;
        lane.touch();
        result
    }

    /// The model and effort the live lane of this work really runs with; `None` without a live lane.
    pub(super) fn actual(&self, profile: &str, agent: &str) -> Option<super::lane::RuntimeFacts> {
        self.actual_in(profile, agent, None)
    }

    /// Like [`Manager::actual`], for the line of `task` (F46, F91: the fact of the model that ran the task).
    pub(super) fn actual_in(
        &self,
        profile: &str,
        agent: &str,
        task: Option<&str>,
    ) -> Option<super::lane::RuntimeFacts> {
        self.lane_of(profile, agent, task)?.actual()
    }

    /// F94: the file the agent's running line was started with, a line on another file than `current`
    /// before the others.
    pub(super) fn line(&self, agent: &str, current: &Path) -> Option<PathBuf> {
        let lanes = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        let mut running = None;
        for lane in lanes.values().filter(|lane| lane.agent == agent) {
            if let Some(server) = lane.running()
                && (running.is_none() || server.bin != current)
            {
                running = Some(server.bin.clone());
            }
        }
        running
    }

    /// What the mirror shows for this work: the lane's own TUI, with the model and effort the
    /// lane really runs with. Looking never starts, restarts or changes anything. A task's line is shown only with
    /// `tasks` ([`console::shown_line`]).
    pub(super) fn pane(
        &self,
        profile: &str,
        agent: &str,
        tasks: bool,
    ) -> Option<super::mirror::Pane> {
        let names: Vec<Option<String>> = self
            .lanes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .filter(|(p, a, _)| p == profile && a == agent)
            .map(|(_, _, line)| line.clone())
            .collect();
        let lines: Vec<_> = names
            .iter()
            .filter_map(|line| {
                let lane = self.lane_of(profile, agent, line.as_deref())?;
                lane.running()?;
                Some((line.as_deref(), lane.is_busy()))
            })
            .collect();
        self.pane_in(profile, agent, console::shown_line(&lines, tasks))
    }

    /// Like [`Manager::pane`], for the line of `task`.
    pub(super) fn pane_in(
        &self,
        profile: &str,
        agent: &str,
        task: Option<&str>,
    ) -> Option<super::mirror::Pane> {
        let lane = self.lane_of(profile, agent, task)?;
        let server = lane.running()?;
        let facts = lane.facts(&server);
        Some(super::mirror::Pane {
            redactor: server.redactor(),
            life: lane.life.subscribe(),
            model: facts.model,
            effort: facts.effort,
            busy: lane.is_busy(),
            target: server,
        })
    }

    /// The live server of a line, for tests.
    #[cfg(test)]
    fn server_for_test(
        &self,
        profile: &str,
        agent: &str,
        task: Option<&str>,
    ) -> Option<Arc<Server>> {
        self.lane_of(profile, agent, task)?.running()
    }

    /// The server stops: every line ends, all at once.
    pub(super) async fn end_all(&self) {
        let mut ending = tokio::task::JoinSet::new();
        for (_, lane) in self.lanes.lock().unwrap_or_else(|e| e.into_inner()).drain() {
            ending.spawn(async move { lane.stop().await });
        }
        while ending.join_next().await.is_some() {}
    }

    pub(super) async fn reap(&self, now: Instant, current: &Path) {
        let expired_lanes = self.collect_reapable(now, current);
        for lane in expired_lanes {
            lane.stop().await;
        }
    }

    #[cfg(test)]
    pub(super) async fn age_lane_for_test(
        &self,
        profile: &str,
        agent: &str,
        age: Duration,
    ) -> bool {
        let lane = {
            let map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&key(profile, agent, None)).cloned()
        };
        let Some(lane) = lane else {
            return false;
        };
        *lane.last.lock().unwrap_or_else(|e| e.into_inner()) =
            Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
        if let Some(server) = &lane.live.lock().await.server {
            terminal::look_away_for_test(server.as_ref());
        }
        true
    }

    #[cfg(test)]
    pub(super) fn has_lane(&self, profile: &str, agent: &str) -> bool {
        self.lanes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&key(profile, agent, None))
    }

    #[cfg(test)]
    pub(super) fn lane_count(&self) -> usize {
        self.lanes.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// Mirror matrix entry (real Codex, no login): the lane's server and TUI, and what keeps them up.
#[cfg(test)]
pub(super) async fn matrix_pane(
    home: &std::path::Path,
) -> Option<(Arc<dyn PaneTarget>, Box<dyn std::any::Any>)> {
    use std::{fs, os::unix::fs::PermissionsExt};
    fs::create_dir_all(home).ok()?;
    fs::set_permissions(home, fs::Permissions::from_mode(0o700)).ok()?;
    let target = Target {
        id: "main".into(),
        kind: "plan".into(),
        home: home.to_path_buf(),
    };
    let lane = Arc::new(Lane::new("mira".into(), Prefs::default()));
    let server = lane.open(&target, &[]).await.ok()?;
    Some((server, Box::new(lane)))
}

#[cfg(test)]
#[path = "../tests/codex_socket_tests.rs"]
mod socket_tests;

#[cfg(test)]
#[path = "../tests/codex_task_tests.rs"]
mod task_tests;

#[cfg(test)]
mod tests {
    use super::super::lane::tests::clean_child;
    use super::super::{Bridge, Shared, chat_reply};
    use super::*;

    #[tokio::test]
    async fn a_line_that_is_starting_alone_does_not_keep_itself_out() {
        use super::super::capacity::{Lines, make_room};
        let lanes: Arc<StdMutex<HashMap<Key, Arc<Lane>>>> = Arc::default();
        let lane = Arc::new(Lane::new("mira".to_owned(), Prefs::default()));
        lanes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key("p1", "mira", None), lane.clone());
        // As while `open` starts Codex and asks for room.
        let _starting = lane.live.lock().await;
        let lines: Vec<Arc<dyn Lines>> = vec![lanes];
        assert!(make_room(&lines, false, || false).await);
    }
    use axum::{
        body::{Body, to_bytes},
        extract::State,
    };
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};
    use tokio::net::UnixListener;
    use tokio_tungstenite::accept_async;

    /// The real Codex of the pinned release in an empty profile: the lane opens its app-server
    /// and its native TUI without any login and without asking a model. Run by hand:
    /// `source qa.env; cargo test -- --ignored real_codex`.
    #[tokio::test]
    #[ignore = "needs the real Codex CLI (HORNHOOF_CODEX_BIN)"]
    async fn real_codex_lane_brings_up_its_tui_without_a_login() {
        super::super::super::ensure_catalog();
        if std::env::var_os("HORNHOOF_CODEX_BIN").is_none() {
            return;
        }
        // A home the CLI commands reach only through a held folder (`session::grant_of`).
        let home = super::super::session::rig_root(&format!("real-codex-{}", std::process::id()));
        let target = Target {
            id: "main".into(),
            kind: "plan".into(),
            home: home.clone(),
        };
        let lane = Lane::new("mira".into(), Prefs::default());
        let opened = lane.open(&target, &[]).await;
        let server = match opened {
            Ok(s) => s,
            // Without a login the real CLI may refuse to start a thread: that is "unavailable".
            Err(status) => {
                assert_eq!(status, StatusCode::BAD_GATEWAY);
                eprintln!("Offline Codex did not create a thread");
                lane.stop().await;
                let _ = fs::remove_dir_all(&home);
                return;
            }
        };
        let mut screen = String::new();
        for _ in 0..40 {
            if let Some(out) = terminal::run(
                server.as_ref(),
                &["capture-pane", "-p", "-t", terminal::SESSION],
                None,
            )
            .await
            {
                screen = String::from_utf8_lossy(&out).into_owned();
            }
            if !screen.trim().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        eprintln!("Offline Codex display length: {}", screen.trim().len());
        assert!(!screen.trim().is_empty(), "the TUI drew nothing");
        lane.stop().await;
        let _ = fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn a_codex_lane_being_started_is_starting_and_not_no_lane() {
        let app: Shared = Arc::new(Bridge::default());
        let manager = &app.codex;
        assert!(!manager.starting("p1", "mira"));
        let (lane, _) = manager
            .select_or_insert_in("p1", "mira", (None, None, None), Prefs::default())
            .unwrap();
        // A lane with no Codex and nobody starting one is not starting.
        assert!(!manager.starting("p1", "mira"));
        // `open` holds `live` while Codex and the TUI start: starting, and no pane yet.
        let held = lane.live.lock().await;
        assert!(manager.starting("p1", "mira"));
        assert!(manager.pane("p1", "mira", false).is_none());
        // Another agent or profile is not starting.
        assert!(!manager.starting("p1", "hugo"));
        assert!(!manager.starting("p2", "mira"));
        // A lane being stopped is not starting.
        lane.life.send_replace(true);
        assert!(!manager.starting("p1", "mira"));
        lane.life.send_replace(false);
        drop(held);
        assert!(!manager.starting("p1", "mira"));
    }

    #[tokio::test]
    async fn an_excluded_member_loses_the_codex_lane_and_stays_refused() {
        let app: Shared = Arc::new(Bridge::default());
        let manager = &app.codex;
        manager
            .select_or_insert_in("p1", "zed-excluded", (None, None, None), Prefs::default())
            .unwrap();
        manager
            .select_or_insert_in("p1", "zed-kept", (None, None, None), Prefs::default())
            .unwrap();
        assert_eq!(manager.lane_count(), 2);
        app_core::exclusion::publish_excluded(["zed-excluded".to_owned()].into());
        // The sweep the server runs at start and every moment after: only the excluded one ends.
        app.stop_excluded().await;
        assert_eq!(manager.lane_count(), 1);
        // Chat and the session of the excluded member are refused before anything else is looked at.
        let chat = chat_reply(
            State(app.clone()),
            Body::from(
                json!({"expectedProfile":"main","agentId":"zed-excluded","message":"hi"})
                    .to_string(),
            ),
        )
        .await;
        assert_eq!(chat.status(), StatusCode::FORBIDDEN);
        let session = super::super::mirror::handle(
            &app,
            json!({"expectedProfile":"main","agentId":"zed-excluded","action":"attach"}),
        )
        .await;
        assert_eq!(session.unwrap_err(), StatusCode::FORBIDDEN);
        app_core::exclusion::publish_excluded(Default::default());
    }

    #[tokio::test]
    async fn a_member_moved_to_another_profile_loses_only_the_old_line_at_once() {
        let app: Shared = Arc::new(Bridge::default());
        let manager = &app.codex;
        for (profile, agent) in [
            ("p1", "mover"),
            ("p2", "mover"),
            ("p1", "stayer"),
            ("p1", "unbound"),
            ("p3", "outsider"),
        ] {
            manager
                .select_or_insert_in(profile, agent, (None, None, None), Prefs::default())
                .unwrap();
        }
        assert_eq!(manager.lane_count(), 5);
        let crew = json!({
            "subscriptions": [{"id":"s1","profileId":"p1"},{"id":"s2","profileId":"p2"}],
            "members": [
                {"id":"mover","kind":"agent","subscriptionId":"s2"},
                {"id":"stayer","kind":"agent","subscriptionId":"s1"},
                {"id":"unbound","kind":"agent"},
                {"id":"captain","kind":"person","subscriptionId":"s1"},
            ],
        });
        app.close_old_lines(&crew).await;
        // mover: p1 closed, p2 kept; stayer kept; unbound: its only line closed; a profile
        // used by someone outside the crew is not touched.
        assert_eq!(manager.lane_count(), 3);
        assert!(manager.has_lane("p2", "mover"));
        assert!(manager.has_lane("p1", "stayer"));
        assert!(manager.has_lane("p3", "outsider"));
        assert!(!manager.has_lane("p1", "mover"));
        assert!(!manager.has_lane("p1", "unbound"));
        // the same crew again changes nothing
        app.close_old_lines(&crew).await;
        assert_eq!(manager.lane_count(), 3);
    }

    #[test]
    fn approval_requests_are_always_denied_and_redactor_scrubs_secrets_preserving_vt() {
        assert_eq!(
            deny_server_request(&json!(7), "item/commandExecution/requestApproval")["result"]["decision"],
            "decline"
        );
        assert_eq!(
            deny_server_request(&json!(8), "item/fileChange/requestApproval")["result"]["decision"],
            "decline"
        );
        assert_eq!(
            deny_server_request(&json!(9), "execCommandApproval")["result"]["decision"],
            "denied"
        );
        assert_eq!(
            deny_server_request(&json!(10), "item/permissions/requestApproval")["result"]["permissions"],
            json!({})
        );
        assert_eq!(
            deny_server_request(&json!(11), "mcpServer/elicitation/request")["result"]["action"],
            "decline"
        );
        assert!(deny_server_request(&json!(12), "unknown/tool")["error"].is_object());

        let r = Redactor::with_token_scrub(&["/tmp/hh-cx-secretdir", "/tmp/codex-home"]);
        let raw = "\x1b[32mCheck task-list\x1b[0m dir=/tmp/hh-cx-secretdir home=/tmp/codex-home \
                   Bearer tok-999999 sk-live-secret123456 access_token=acc-77777";
        let scrubbed = r.scrub(raw);
        assert!(scrubbed.contains("\x1b[32mCheck task-list\x1b[0m"));
        assert!(!scrubbed.contains("/tmp/hh-cx-secretdir"));
        assert!(!scrubbed.contains("/tmp/codex-home"));
        assert!(!scrubbed.contains("tok-999999"));
        assert!(!scrubbed.contains("sk-live-secret123456"));
        assert!(!scrubbed.contains("acc-77777"));
        assert!(scrubbed.contains("[private]"));
    }

    /// The stand-in Codex hands every argument it got to the test it runs (`HORNHOOF_CX_A<i>`, and their
    /// count `HORNHOOF_CX_AN`), however many: K3 and the gateway put more than two dozen on a task line.
    pub(super) const ARG_EXPORTS: &str = "i=0\nfor a in \"$@\"; do i=$((i + 1)); export \"HORNHOOF_CX_A$i=$a\"; done\nexport HORNHOOF_CX_AN=$i\n";

    pub(super) async fn run_mock_codex_server_cli() {
        let log_dir = PathBuf::from(std::env::var_os("HORNHOOF_CX_LOG_DIR").expect("log dir"));
        let count: usize = std::env::var("HORNHOOF_CX_AN")
            .expect("the stand-in passes its arguments' count")
            .parse()
            .expect("a count");
        let cli_args: Vec<String> = (1..=count)
            .map(|i| std::env::var(format!("HORNHOOF_CX_A{i}")).expect("every argument"))
            .collect();
        let sub = cli_args.first().map(String::as_str).unwrap_or("");
        match sub {
            "login" => {
                assert_eq!(cli_args.get(1).map(String::as_str), Some("status"));
                println!("Logged in using ChatGPT");
            }
            "app-server" => {
                for arg in server_args("").into_iter().skip(3) {
                    assert!(cli_args.contains(&arg), "{arg}");
                }
                // F65 K3: no program gets the turn's messages and no telemetry carries its text out,
                // whatever the profile's config.toml says.
                for flag in [
                    "notify=[]",
                    "otel.exporter=\"none\"",
                    "otel.log_user_prompt=false",
                ] {
                    let at = cli_args.iter().position(|a| a == flag).expect(flag);
                    assert_eq!(cli_args[at - 1], "-c", "{flag}");
                }
                let listen_idx = cli_args
                    .iter()
                    .position(|a| a == "--listen")
                    .expect("--listen");
                let listen_uri = &cli_args[listen_idx + 1];
                let sock_path = listen_uri.strip_prefix("unix://").expect("unix://");
                let sock_dir = Path::new(sock_path).parent().unwrap();
                assert_eq!(
                    fs::metadata(sock_dir).unwrap().permissions().mode() & 0o777,
                    0o700
                );
                let listener = UnixListener::bind(sock_path).unwrap();
                let (stream, _) = listener.accept().await.unwrap();
                let mut ws = accept_async(stream).await.unwrap();
                let seq = fs::read_dir(&log_dir)
                    .unwrap()
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("thread-"))
                    .count()
                    + 1;
                let thread_id = format!("thr_mock_{seq}");
                let mut turn_n = 0u64;
                let mut last_injected = String::new();
                let mut saw_experimental = false;
                while let Some(Ok(msg)) = ws.next().await {
                    let Message::Text(txt) = msg else {
                        if matches!(msg, Message::Close(_)) {
                            break;
                        }
                        continue;
                    };
                    let v: Value = serde_json::from_str(txt.as_str()).unwrap();
                    let method = v["method"].as_str().unwrap_or("");
                    let id = v.get("id").cloned();
                    match method {
                        "initialize" => {
                            saw_experimental =
                                v["params"]["capabilities"]["experimentalApi"] == true;
                            assert!(saw_experimental);
                            let _ = ws
                                .send(Message::Text(
                                    json!({"jsonrpc":"2.0","id":id,"result":{"userAgent":"codex-mock"}})
                                        .to_string()
                                        .into(),
                                ))
                                .await;
                        }
                        "initialized" => {}
                        "thread/start" => {
                            assert!(saw_experimental);
                            assert_eq!(v["params"]["sandbox"], SANDBOX);
                            assert_eq!(v["params"]["approvalPolicy"], "never");
                            let _ = fs::write(
                                log_dir.join(format!("thread-{seq}.json")),
                                v["params"].to_string(),
                            );
                            let _ = ws
                                .send(Message::Text(
                                    // Like Codex: the model and effort it took, the default when none was asked.
                                    json!({"jsonrpc":"2.0","id":id,"result":{
                                        "thread":{"id":thread_id},
                                        "model": v["params"]["model"].as_str().unwrap_or("gpt-5-codex"),
                                        "reasoningEffort": v["params"]["config"]["model_reasoning_effort"].as_str().unwrap_or("medium"),
                                    }})
                                        .to_string()
                                        .into(),
                                ))
                                .await;
                        }
                        "thread/name/set" => {
                            assert_eq!(v["params"]["threadId"], thread_id);
                            assert_eq!(v["params"]["name"], "Hornhoof");
                            let _ = ws
                                .send(Message::Text(
                                    json!({"jsonrpc":"2.0","id":id,"result":{}})
                                        .to_string()
                                        .into(),
                                ))
                                .await;
                        }
                        "thread/inject_items" => {
                            assert_eq!(v["params"]["threadId"], thread_id);
                            let item = &v["params"]["items"][0];
                            assert_eq!(item["type"], "message");
                            assert_eq!(item["role"], "developer");
                            last_injected =
                                item["content"][0]["text"].as_str().unwrap_or("").to_owned();
                            let _ = fs::write(
                                log_dir.join(format!("inject-{seq}-{}.txt", turn_n + 1)),
                                &last_injected,
                            );
                            let key = if last_injected == "Unheard" {
                                "error"
                            } else {
                                "result"
                            };
                            let _ = ws
                                .send(Message::Text(
                                    json!({"jsonrpc":"2.0","id":id,key:{}}).to_string().into(),
                                ))
                                .await;
                        }
                        "turn/start" => {
                            turn_n += 1;
                            assert_eq!(v["params"]["threadId"], thread_id);
                            assert_eq!(v["params"]["approvalPolicy"], "never");
                            assert_eq!(v["params"]["sandboxPolicy"], turn_policy());
                            let pub_text = v["params"]["input"][0]["text"]
                                .as_str()
                                .unwrap_or("")
                                .to_owned();
                            let _ = fs::write(
                                log_dir.join(format!("turn-{seq}-{turn_n}.json")),
                                v["params"].to_string(),
                            );
                            let turn_id = format!("turn_{seq}_{turn_n}");
                            let _ = ws
                                .send(Message::Text(
                                    json!({"jsonrpc":"2.0","id":id,"result":{"turn":{"id":turn_id}}})
                                        .to_string()
                                        .into(),
                                ))
                                .await;
                            // Send a server-initiated approval request and verify the client declines it.
                            let _ = ws
                                .send(Message::Text(
                                    json!({
                                        "jsonrpc": "2.0",
                                        "id": 900 + turn_n,
                                        "method": "item/commandExecution/requestApproval",
                                        "params": {"threadId": thread_id, "turnId": turn_id, "command": "rm -rf /"}
                                    })
                                    .to_string()
                                    .into(),
                                ))
                                .await;
                            if let Some(Ok(Message::Text(resp_txt))) = ws.next().await {
                                let resp: Value = serde_json::from_str(resp_txt.as_str()).unwrap();
                                assert_eq!(resp["id"], 900 + turn_n);
                                assert_eq!(resp["result"]["decision"], "decline");
                                let _ = fs::write(log_dir.join("approval.declined"), "1");
                            }
                            // A model that says nothing: the turn stays open until it is cut.
                            if pub_text == "Silent" {
                                let _ = fs::write(log_dir.join("turn.silent"), "1");
                                continue;
                            }
                            // A turn Codex ends without an answer.
                            if pub_text.ends_with("SignedOut")
                                || matches!(pub_text.as_str(), "Failed" | "SpentLimit")
                            {
                                if pub_text == "WorkedSignedOut" {
                                    let ran = json!({"jsonrpc": "2.0", "method": "item/completed",
                                        "params": {"threadId": thread_id, "turnId": turn_id,
                                            "item": {"type": "commandExecution"}}});
                                    let _ = ws.send(Message::Text(ran.to_string().into())).await;
                                }
                                let info = match pub_text.as_str() {
                                    "Failed" => Value::Null,
                                    "SpentLimit" => json!("usageLimitExceeded"),
                                    _ => json!({"httpConnectionFailed": {"httpStatusCode": 401}}),
                                };
                                let failed = json!({"jsonrpc": "2.0", "method": "turn/completed",
                                    "params": {"threadId": thread_id,
                                        "turn": {"id": turn_id, "status": "failed", "items": [],
                                            "error": {"message": "no", "codexErrorInfo": info}}}});
                                let _ = ws.send(Message::Text(failed.to_string().into())).await;
                                continue;
                            }
                            let reply = format!(
                                "Genuine answer for [{pub_text}] (ctx_len={}) Bearer secret-leak-999",
                                last_injected.len()
                            );
                            let _ = ws
                                .send(Message::Text(
                                    json!({
                                        "jsonrpc": "2.0",
                                        "method": "item/completed",
                                        "params": {
                                            "threadId": thread_id,
                                            "turnId": turn_id,
                                            "completedAtMs": 1,
                                            "item": {
                                                "type": "agentMessage",
                                                "id": format!("msg_{turn_n}"),
                                                "text": reply
                                            }
                                        }
                                    })
                                    .to_string()
                                    .into(),
                                ))
                                .await;
                            let _ = ws
                                .send(Message::Text(
                                    json!({
                                        "jsonrpc": "2.0",
                                        "method": "turn/completed",
                                        "params": {
                                            "threadId": thread_id,
                                            "turn": {
                                                "id": turn_id,
                                                "status": "completed",
                                                "items": []
                                            }
                                        }
                                    })
                                    .to_string()
                                    .into(),
                                ))
                                .await;
                            // A turn somebody types into the TUI starts.
                            if pub_text == "Typed next" {
                                let started = json!({"jsonrpc": "2.0", "method": "turn/started",
                                    "params": {"threadId": thread_id, "turn": {"id": "typed"}}});
                                let _ = ws.send(Message::Text(started.to_string().into())).await;
                            }
                        }
                        _ => {}
                    }
                }
            }
            other => panic!("unexpected mock codex subcommand: {other}"),
        }
    }

    /// Steps 4c and 4d of the lane test: what the Codex lane reported, seen with no live line.
    async fn kept_facts_after_a_restart_and_a_new_assignment() {
        // 4c. F46 v2: a restart (a new server state over the same data) with no live line: the
        // card is told what Codex reported, kept, with when it was confirmed.
        let restarted: Shared = Arc::new(Bridge {
            crew: super::super::mirror::test_crew("main", &["mira"]),
            ..Bridge::default()
        });
        let card = |app: Shared| async move {
            super::super::mirror::handle(
                &app,
                json!({"expectedProfile":"main","agentId":"mira","action":"facts"}),
            )
            .await
            .unwrap()
        };
        let kept = card(restarted.clone()).await;
        assert_eq!(restarted.codex.lane_count(), 0);
        assert_eq!(
            without_time(kept),
            json!({
                "model": "gpt-5-codex",
                "effort": "medium",
                "modelSource": "cli-cached",
                "effortSource": "cli-cached",
                "via": "protocol"
            })
        );
        // 4d. The member is given another model: the old fact is not shown, the assignment is.
        let crew = json!({
            "subscriptions": [{"id": "sub", "profileId": "main"}],
            "members": [{"id": "mira", "kind": "agent", "subscriptionId": "sub", "model": "gpt-5-mini"}],
        });
        let reassigned: Shared = Arc::new(Bridge {
            crew: super::super::mirror::Crew(Arc::new(move || Some(crew.clone()))),
            ..Bridge::default()
        });
        assert_eq!(
            card(reassigned).await,
            json!({"model": "gpt-5-mini", "modelSource": "setting"})
        );
        // Back on "auto", the dropped fact does not come back: nothing is known.
        assert_eq!(card(restarted).await, json!({}));
    }

    /// Step 0 of the lane test (TERMINAL-ETA 1): the owner opens the terminal of a work that has
    /// no lane yet. Codex, the thread and the TUI start with the assigned model and effort; no turn
    /// is sent, so the model is asked nothing; opening again starts nothing more.
    async fn opening_the_terminal_starts_the_lane_without_a_turn(app: &Shared, log_dir: &Path) {
        let target = super::super::profiles::confirmed("main").unwrap();
        assert!(app.codex.pane("main", "mira", false).is_none());
        let model = Some("gpt-5".to_owned());
        let effort = Some("high".to_owned());
        app.codex
            .open_lane(&target, "mira", model.clone(), effort.clone())
            .await
            .unwrap();
        let started: Value =
            serde_json::from_str(&fs::read_to_string(log_dir.join("thread-1.json")).unwrap())
                .unwrap();
        assert_eq!(started["model"], "gpt-5");
        assert_eq!(started["config"]["model_reasoning_effort"], "high");
        assert!(log_dir.join("tmux-cmd.txt").exists(), "the TUI is there");
        let asked = fs::read_dir(log_dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with("turn-") || n.starts_with("inject-"))
            .collect::<Vec<_>>();
        assert!(asked.is_empty(), "nothing is asked of the model: {asked:?}");
        let pane = app
            .codex
            .pane("main", "mira", false)
            .expect("the mirror sees the lane");
        assert_eq!(
            (pane.model.as_deref(), pane.effort.as_deref()),
            (Some("gpt-5"), Some("high"))
        );
        assert!(!app.codex.starting("main", "mira"));
        // A thread no turn went to holds no conversation: the next letter brings the whole history.
        assert!(!app.codex.has_live_thread("main", "mira"));
        // Opened again (another view, a reload): the live lane, no second thread or lane.
        app.codex
            .open_lane(&target, "mira", model, effort)
            .await
            .unwrap();
        assert!(!log_dir.join("thread-2.json").exists());
        assert_eq!(app.codex.lane_count(), 1);
        // Only a Codex profile has a Codex lane.
        let other = Target {
            kind: "claude".into(),
            ..target
        };
        assert_eq!(
            app.codex.open_lane(&other, "mira", None, None).await,
            Err(StatusCode::BAD_REQUEST)
        );
    }

    /// Step 6 of the lane test (TERMINAL-ETA 1, through fork-f73's attach `start`): with no lane, a
    /// look starts nothing; the owner's open is `starting` (read only, no connection) and then the
    /// live lane with input, a new thread and no turn; opening again starts nothing more.
    async fn opening_the_terminal_from_the_mirror_starts_the_lane(app: &Shared, log_dir: &Path) {
        // The lane of step 4b ends as an idle one does.
        assert!(
            app.codex
                .age_lane_for_test("main", "mira", IDLE_TTL + Duration::from_secs(5))
                .await
        );
        app.codex.reap(Instant::now(), &session::codex_bin()).await;
        assert_eq!(app.codex.lane_count(), 0);
        let count = |prefixes: &[&str]| {
            fs::read_dir(log_dir)
                .unwrap()
                .filter_map(|e| e.ok()?.file_name().into_string().ok())
                .filter(|n| prefixes.iter().any(|p| n.starts_with(p)))
                .count()
        };
        let (threads, asked) = (count(&["thread-"]), count(&["turn-", "inject-"]));
        let attach = |extra: Value| {
            let mut v = json!({"expectedProfile":"main","agentId":"mira","action":"attach","cols":100,"rows":32});
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            super::super::mirror::handle(app, v)
        };
        let look = attach(json!({})).await.unwrap();
        assert_eq!(look["state"], "no-lane");
        assert_eq!(app.codex.lane_count(), 0);
        let mut opened = Value::Null;
        for _ in 0..300 {
            let r = attach(json!({"start": true})).await.unwrap();
            if r["state"] != "starting" {
                opened = r;
                break;
            }
            assert_eq!(r["write"], false, "{r}");
            assert!(r.get("connection").is_none(), "{r}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(opened["state"], "live", "{opened}");
        assert_eq!(opened["write"], true, "{opened}");
        assert_eq!(count(&["thread-"]), threads + 1);
        assert_eq!(
            count(&["turn-", "inject-"]),
            asked,
            "nothing is asked of the model"
        );
        // Opened again (a reload): the same lane, no new thread.
        let again = attach(json!({"start": true, "takeover": true}))
            .await
            .unwrap();
        assert_eq!(again["state"], "live", "{again}");
        assert_eq!(count(&["thread-"]), threads + 1);
        assert_eq!(app.codex.lane_count(), 1);
    }

    /// MEDIA to the first officer on Codex, in a lane and a profile of its own (its own sandbox):
    /// the photo goes as a `localImage` item from a copy in the slice's own folder, the voice is
    /// told not delivered, and what became of each is kept.
    #[tokio::test]
    async fn a_letter_with_files_reaches_codex_as_far_as_it_takes_files() {
        let Some(root) = in_codex_sandbox().await else {
            return;
        };
        let app: Shared = Arc::new(Bridge {
            crew: super::super::mirror::test_crew("main", &["mira"]),
            ..Bridge::default()
        });
        let codex_home = root.join("data/provider/codex");
        fs::create_dir_all(&codex_home).unwrap();
        fs::set_permissions(&codex_home, fs::Permissions::from_mode(0o700)).unwrap();
        super::super::profiles::set_connected("main", true).unwrap();
        a_photo_and_a_voice_reach_codex_as_far_as_it_takes_files(&app, &root.join("logs")).await;
    }

    async fn a_photo_and_a_voice_reach_codex_as_far_as_it_takes_files(
        app: &Shared,
        log_dir: &Path,
    ) {
        use super::super::attachments::tests::{PHOTO, TOLD, VOICE, stand_in};
        stand_in();
        let lines = format!(
            "[[hh-file:{PHOTO}:5:image%2Fpng:photo.png]]\n[[hh-file:{VOICE}:4:audio%2Fwebm:voice.webm]]"
        );
        let before: Vec<_> = fs::read_dir(log_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        let res = chat_reply(
            State(app.clone()),
            Body::from(
                json!({
                    "expectedProfile": "main",
                    "agentId": "mira",
                    "message": format!("Hidden role: First Officer.\nВот макет\n\n{lines}"),
                    "displayMessage": format!("Вот макет\n\n{lines}"),
                })
                .to_string(),
            ),
        )
        .await;
        assert!(res.status().is_success());
        let turn: Value = fs::read_dir(log_dir)
            .unwrap()
            .flatten()
            .filter(|e| !before.contains(&e.file_name()))
            .find(|e| e.file_name().to_string_lossy().starts_with("turn-"))
            .map(|e| serde_json::from_str(&fs::read_to_string(e.path()).unwrap()).unwrap())
            .unwrap();
        let input = turn["input"].as_array().unwrap();
        assert_eq!(input.len(), 2, "{turn}");
        let text = input[0]["text"].as_str().unwrap();
        assert!(!text.contains("[[hh-file:"), "{text}");
        assert!(text.contains(&format!(
            "attachments/{PHOTO}/фото.png (image/png, 5 bytes), attached to this message]"
        )));
        assert!(text.contains("(audio/webm, 4 bytes); a voice message as a file, no transcript]"));
        assert_eq!(input[1]["type"], "localImage");
        let path = PathBuf::from(input[1]["path"].as_str().unwrap());
        assert!(path.is_absolute());
        assert!(path.ends_with(format!("attachments/{PHOTO}/фото.png")));
        assert_eq!(fs::read(&path).unwrap(), b"\x89PNG!");
        let told = TOLD.lock().unwrap().clone();
        assert!(told.contains(&json!({"who": "crew:mira", "thread": "direct:mira", "id": PHOTO, "cli": "codex", "outcome": "received"})), "{told:?}");
        assert!(told.contains(&json!({"who": "crew:mira", "thread": "direct:mira", "id": VOICE, "cli": "codex", "outcome": "voice_file"})), "{told:?}");
    }

    #[test]
    fn a_turn_carries_its_images_after_the_text() {
        let image = Image {
            path: PathBuf::from("/tmp/x/attachments/a/фото.png"),
            mime: "image/png".into(),
            name: "фото.png".into(),
        };
        assert_eq!(
            turn_input("Привет", &[]),
            json!([{"type": "text", "text": "Привет"}])
        );
        assert_eq!(
            turn_input("Привет", &[image]),
            json!([
                {"type": "text", "text": "Привет"},
                {"type": "localImage", "path": "/tmp/x/attachments/a/фото.png"},
            ])
        );
    }

    /// A reported fact without its time, after checking that the time is there.
    fn without_time(mut v: Value) -> Value {
        let at = v.as_object_mut().and_then(|o| o.remove("confirmedAt"));
        assert!(
            at.is_some_and(|t| t.as_u64().is_some_and(|t| t > 0)),
            "confirmedAt in {v}"
        );
        v
    }

    /// F94: the trial of a downloaded Codex asks its app-server to `initialize`, as a line does.
    #[tokio::test]
    async fn f94_a_trial_of_codex_takes_a_turn_through_the_app_server() {
        if in_codex_sandbox().await.is_none() {
            return;
        }
        let bin = session::codex_bin_path().unwrap();
        let home = resources().temp("cx94").unwrap();
        let second = Duration::from_secs(30);
        let reply = turn(&bin, home.path(), "one", second).await;
        assert!(reply.is_some_and(|r| !r.is_empty()));
        let none = turn(Path::new("/usr/bin/false"), home.path(), "one", second).await;
        assert_eq!(none, None);
    }

    /// Runs the calling test again in a child process with a stand-in Codex (this test binary as
    /// its app-server) and tmux, in a scratch folder of its own: the child gets that folder, the
    /// parent and the stand-in Codex get `None` (the parent once the child passed).
    async fn in_codex_sandbox() -> Option<PathBuf> {
        const SUB_MARKER: &str = "HORNHOOF_CODEX_LANE_TEST_CHILD";
        if std::env::var_os("HORNHOOF_CX_MOCK").is_some() {
            run_mock_codex_server_cli().await;
            return None;
        }
        if let Some(root) = std::env::var_os(SUB_MARKER).map(PathBuf::from) {
            // A turn asks the stored crew who the officer is and a line asks the vault for its token, and this
            // child process has no catalog yet.
            super::super::super::ensure_catalog();
            return Some(root);
        }
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let temp = &dir.0;
        let log_dir = temp.join("logs");
        fs::create_dir_all(&log_dir).unwrap();
        let exe = std::env::current_exe().unwrap();
        let test_name = std::thread::current().name().unwrap().to_string();

        let codex_bin = temp.join("codex");
        let env_exports = ARG_EXPORTS;
        let codex_script = format!(
            "#!/bin/sh\nset -eu\ncase \"${{1-}}\" in\n  login)\n    test \"${{2-}}\" = \"status\"\n    echo 'Logged in using ChatGPT'\n    exit 0\n    ;;\nesac\nexport HORNHOOF_CX_MOCK=1\nexport HORNHOOF_CX_LOG_DIR={log:?}\n{env_exports}exec {exe:?} --exact {test:?} --nocapture\n",
            log = log_dir.to_string_lossy(),
            exe = exe.to_string_lossy(),
            test = test_name
        );
        fs::write(&codex_bin, codex_script).unwrap();
        fs::set_permissions(&codex_bin, fs::Permissions::from_mode(0o700)).unwrap();

        let tmux_bin = temp.join("tmux");
        let tmux_script = format!(
            r#"#!/bin/sh
set -eu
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
  has-session)
    test -f "$sdir/tmux.started"
    exit 0
    ;;
  new-session)
    grep -Fq 'default-shell /bin/false' "$conf"
    grep -Fq 'unbind -a' "$conf"
    printf '%s\n' "$@" > "{}/tmux-cmd.txt"
    touch "$sdir/tmux.started"
    exit 0
    ;;
  capture-pane)
    printf '\033[36mCodex TUI\033[0m sock=%s Bearer secret-tui-555\n' "$sdir/app.sock"
    exit 0
    ;;
  -C)
    test "${{2-}}" = "attach"
    test "${{3-}}" = "-r"
    IFS= read -r first || exit 0
    case "$first" in
      refresh-client\ -C\ *) ;;
      *) exit 9 ;;
    esac
    while IFS= read -r line; do
      case "$line" in
        *capture-pane*)
          printf '%%begin 1 2 1\nhh-cursor 0 0 1\n%%end 1 2 1\n%%begin 1 3 1\n\033[36mCodex TUI\033[0m sock=%s Bearer secret-tui-555\n%%end 1 3 1\n' "$sdir/app.sock"
          printf '%%output %%0 \\033[32mlive codex frame\\033[0m sk-live-secret987654\n'
          ;;
        refresh-client\ -C\ *) printf '%s\n' "$line" >> "$sdir/tmux.resizes" ;;
      esac
    done
    exit 0
    ;;
  kill-server)
    rm -f "$sdir/tmux.started"
    touch "{}/tmux.killed"
    exit 0
    ;;
  *) exit 12 ;;
esac
"#,
            log_dir.to_string_lossy(),
            log_dir.to_string_lossy()
        );
        fs::write(&tmux_bin, tmux_script).unwrap();
        fs::set_permissions(&tmux_bin, fs::Permissions::from_mode(0o700)).unwrap();

        clean_child(
            SUB_MARKER,
            temp,
            &[
                ("APP_DATA_DIR", temp.join("data")),
                ("HORNHOOF_PRIVATE_DIR", temp.join("private")),
                ("HORNHOOF_CODEX_BIN", codex_bin),
                ("HORNHOOF_TMUX_BIN", tmux_bin),
            ],
        );
        None
    }

    #[tokio::test]
    async fn codex_app_server_lane_chat_tui_settings_change_and_idle_cleanup() {
        let Some(root) = in_codex_sandbox().await else {
            return;
        };

        let log_dir = root.join("logs");
        let app: Shared = Arc::new(Bridge {
            crew: super::super::mirror::test_crew("main", &["mira"]),
            ..Bridge::default()
        });
        // Prepare confirmed main ("plan") Codex profile home.
        let codex_home = root.join("data/provider/codex");
        fs::create_dir_all(&codex_home).unwrap();
        fs::set_permissions(&codex_home, fs::Permissions::from_mode(0o700)).unwrap();
        super::super::profiles::set_connected("main", true).unwrap();

        // 0. Opening the terminal starts the lane before any work, and asks nothing of the model.
        opening_the_terminal_starts_the_lane_without_a_turn(&app, &log_dir).await;

        // 1. The first work uses that lane: its thread, with the chosen model and effort, and its TUI.
        let chat_res = chat_reply(
            State(app.clone()),
            Body::from(
                json!({
                    "expectedProfile": "main",
                    "agentId": "mira",
                    "message": "Hidden role: First Officer. Answer concisely.\nПривет!",
                    "displayMessage": "Привет!",
                    "model": "gpt-5",
                    "effort": "high"
                })
                .to_string(),
            ),
        )
        .await;
        assert!(chat_res.status().is_success());
        let chat_json: Value =
            serde_json::from_slice(&to_bytes(chat_res.into_body(), 65536).await.unwrap()).unwrap();
        let reply = chat_json["reply"].as_str().unwrap();
        assert!(reply.contains("Genuine answer for [Привет!]"));
        assert!(!reply.contains("secret-leak-999"));
        assert!(log_dir.join("approval.declined").exists());
        let t1_start: Value =
            serde_json::from_str(&fs::read_to_string(log_dir.join("thread-1.json")).unwrap())
                .unwrap();
        assert_eq!(t1_start["model"], "gpt-5");
        assert_eq!(t1_start["config"]["model_reasoning_effort"], "high");
        let tmux_cmd = fs::read_to_string(log_dir.join("tmux-cmd.txt")).unwrap();
        assert!(tmux_cmd.contains("resume"));
        assert!(tmux_cmd.contains("--remote"));
        assert!(tmux_cmd.contains("unix://"));
        assert!(tmux_cmd.contains("thr_mock_1"));
        let injected = fs::read_to_string(log_dir.join("inject-1-1.txt")).unwrap();
        assert!(injected.contains("Hidden role: First Officer."));
        let turn_sent: Value =
            serde_json::from_str(&fs::read_to_string(log_dir.join("turn-1-1.json")).unwrap())
                .unwrap();
        assert_eq!(turn_sent["input"][0]["text"], "Привет!");
        assert_eq!(turn_sent["input"].as_array().map(Vec::len), Some(1));

        // 2. Viewing: the lane's actual model and effort, scrubbed frames, no restart.
        let ask = |v: Value| async { super::super::mirror::handle(&app, v).await };
        let att = ask(json!({"expectedProfile":"main","agentId":"mira","action":"attach","cols":100,"rows":32}))
            .await
            .unwrap();
        assert_eq!(att["kind"], "plan");
        assert_eq!(att["state"], "live");
        assert_eq!(att["write"], true);
        assert_eq!(att["model"], "gpt-5");
        assert_eq!(att["effort"], "high");
        let conn1 = att["connection"].as_str().unwrap().to_owned();
        let rd1 = ask(json!({"expectedProfile":"main","agentId":"mira","action":"read","connection":conn1,"cursor":0}))
            .await
            .unwrap();
        let screen = rd1["data"].as_str().unwrap();
        assert!(screen.contains("Codex TUI"), "screen={screen:?}");
        assert!(!screen.contains("secret-tui-555"));
        assert!(!screen.contains("hh-cx-"));
        assert!(screen.contains("[private]"));
        assert_eq!(
            ask(json!({"expectedProfile":"main","agentId":"mira","action":"attach"}))
                .await
                .unwrap_err(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            ask(
                json!({"expectedProfile":"main","agentId":"mira","action":"input","data":"whoami"})
            )
            .await
            .unwrap_err(),
            StatusCode::FORBIDDEN
        );
        let rsz = ask(json!({"expectedProfile":"main","agentId":"mira","action":"resize","connection":conn1,"cols":120,"rows":40}))
            .await
            .unwrap();
        assert_eq!(rsz["state"], "live");
        // Another model and effort in the request change nothing: same lane, same thread.
        let att2 = ask(json!({"expectedProfile":"main","agentId":"mira","action":"attach","model":"gpt-5-mini","effort":"auto","takeover":true}))
            .await
            .unwrap();
        assert_eq!(att2["model"], "gpt-5");
        assert_eq!(att2["effort"], "high");
        assert!(!log_dir.join("thread-2.json").exists());
        let conn2 = att2["connection"].as_str().unwrap().to_owned();
        // Somebody who is not on the crew with this profile sees nothing.
        assert_eq!(
            ask(json!({"expectedProfile":"main","agentId":"stranger","action":"attach"}))
                .await
                .unwrap_err(),
            StatusCode::FORBIDDEN
        );

        // 3. A stale viewer recovers on a normal attach; detach never touches the lane.
        assert!(
            app.mirrors
                .age_for_test(
                    "main",
                    "mira",
                    terminal::VIEWER_IDLE_TTL + Duration::from_secs(2)
                )
                .await
        );
        let att3 = ask(json!({"expectedProfile":"main","agentId":"mira","action":"attach"}))
            .await
            .unwrap();
        let conn3 = att3["connection"].as_str().unwrap().to_owned();
        assert_ne!(conn3, conn2);
        // The owner left the TUI in the console: its server still runs, so the next look brings the TUI back.
        let server = app.codex.server_for_test("main", "mira", None).unwrap();
        let session = server.socket_dir.join("tmux.started");
        drop(server);
        fs::remove_file(&session).unwrap();
        let back = ask(
            json!({"expectedProfile":"main","agentId":"mira","action":"attach","takeover":true}),
        )
        .await
        .unwrap();
        assert_eq!(back["state"], "live");
        assert!(session.exists());
        let conn3 = back["connection"].as_str().unwrap().to_owned();
        let det = ask(
            json!({"expectedProfile":"main","agentId":"mira","action":"detach","connection":conn3}),
        )
        .await
        .unwrap();
        assert_eq!(det["state"], "live");
        assert!(app.codex.has_live_thread("main", "mira"));
        // F46: what Codex said it took for the thread started with the chosen model and effort.
        assert_eq!(
            app.codex
                .actual("main", "mira")
                .map(|f| without_time(f.to_json())),
            Some(json!({
                "model": "gpt-5",
                "effort": "high",
                "modelSource": "cli",
                "effortSource": "cli",
                "via": "protocol"
            }))
        );
        assert_eq!(app.codex.actual("main", "stranger"), None);
        // F94: the running line tells the file it was started with.
        let started = app.codex.line("mira", Path::new("/newer")).unwrap();
        assert!(started.is_file());
        assert_eq!(app.codex.line("stranger", &started), None);

        // 4. F94: a lane on another file than a new one would start ends once its turn is over, its console
        // open; the viewer is then told there is no lane.
        let open = ask(json!({"expectedProfile":"main","agentId":"mira","action":"attach"}))
            .await
            .unwrap();
        ask(json!({"expectedProfile":"main","agentId":"mira","action":"read","connection":open["connection"],"cursor":0}))
            .await
            .unwrap();
        app.codex.reap(Instant::now(), &session::codex_bin()).await;
        assert_eq!(app.codex.lane_count(), 1);
        let taken = app.codex.lane_of("main", "mira", None).unwrap();
        app.codex.reap(Instant::now(), Path::new("/newer")).await;
        assert_eq!(app.codex.lane_count(), 1, "a turn has just taken it");
        drop(taken);
        // A turn typed into the TUI, as the app-server tells it, holds the line until it is over.
        // Sent with the first turn's choice: what is kept under it is not shown to a member on "auto".
        let turn = |message: &str| {
            let body = json!({"expectedProfile":"main","agentId":"mira","message":message,"model":"gpt-5","effort":"high"});
            chat_reply(State(app.clone()), Body::from(body.to_string()))
        };
        assert!(turn("Typed next").await.status().is_success());
        let server = app.codex.server_for_test("main", "mira", None).unwrap();
        for _ in 0..500 {
            if server.at_turn.load(Ordering::SeqCst) {
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
        drop(server);
        // Its terminal is closed and nobody has written for long: neither rest nor short memory ends it.
        app.codex
            .age_lane_for_test("main", "mira", IDLE_TTL + Duration::from_secs(5))
            .await;
        app.codex.reap(Instant::now(), Path::new("/newer")).await;
        assert_eq!(app.codex.lane_count(), 1, "the typed turn is not cut");
        let lines: &dyn super::super::capacity::Lines = &*app.codex.lanes;
        assert!(!lines.end_idlest(false).await, "nor for its memory");
        assert!(turn("Its end").await.status().is_success());
        app.codex.reap(Instant::now(), Path::new("/newer")).await;
        assert_eq!(app.codex.lane_count(), 0);
        assert!(log_dir.join("tmux.killed").exists());
        assert_eq!(
            ask(json!({"expectedProfile":"main","agentId":"mira","action":"attach"}))
                .await
                .unwrap()["state"],
            "no-lane"
        );
        assert_eq!(app.codex.actual("main", "mira"), None);
        assert_eq!(
            ask(json!({"expectedProfile":"main","agentId":"mira","action":"facts"}))
                .await
                .unwrap(),
            json!({})
        );

        // 4b. F46: left to Codex, the lane reports what the answer of thread/start named.
        let auto = chat_reply(
            State(app.clone()),
            Body::from(
                json!({
                    "expectedProfile": "main",
                    "agentId": "mira",
                    "message": "Какая модель?",
                    "model": "auto",
                    "effort": "auto"
                })
                .to_string(),
            ),
        )
        .await;
        assert!(auto.status().is_success());
        let took = json!({
            "model": "gpt-5-codex",
            "effort": "medium",
            "modelSource": "cli",
            "effortSource": "cli",
            "via": "protocol"
        });
        assert_eq!(
            app.codex
                .actual("main", "mira")
                .map(|f| without_time(f.to_json())),
            Some(took.clone())
        );
        // The mirror and a card are told the same: the model Codex took, not "Automatic".
        let facts = ask(json!({"expectedProfile":"main","agentId":"mira","action":"facts"}))
            .await
            .unwrap();
        assert_eq!(without_time(facts), took);
        let seen = ask(json!({"expectedProfile":"main","agentId":"mira","action":"attach"}))
            .await
            .unwrap();
        assert_eq!(
            (seen["model"].as_str(), seen["effort"].as_str()),
            (Some("gpt-5-codex"), Some("medium"))
        );

        kept_facts_after_a_restart_and_a_new_assignment().await;

        // 5. The owner opens the terminal through the mirror: the lane starts, nothing is asked.
        opening_the_terminal_from_the_mirror_starts_the_lane(&app, &log_dir).await;
    }
}
