//! Native Rust Codex CLI app-server + read-only tmux TUI lanes for `target.kind == "plan"`.
//! One bounded lane per (profile, employee): `codex app-server --listen unix://...`
//! over an ephemeral 0700 socket directory, WebSocket JSON-RPC via `tokio-tungstenite`
//! over `tokio::net::UnixStream`, and read-only `codex resume --remote unix://... <threadId>`
//! inside `runtime::terminal::Viewer`. No shell, no user input to tmux, no raw error leaks.
use super::{
    console::Turn,
    profiles::Target,
    runtime::{
        filters::Redactor,
        terminal::{self, PaneTarget, Viewer},
    },
    session,
};
use app_core::{
    activity::{self, Source, State as ActivityState},
    pause,
};
use axum::http::StatusCode;
use futures_util::{SinkExt, StreamExt};
use rand_core::{OsRng, RngCore};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, DirBuilder},
    os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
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

/// Expired lanes and the stale viewer panes the reaper collects together.
type Reapable = (Vec<Arc<Lane>>, Vec<(String, Arc<Viewer>)>);
/// The chosen lane, the lane it replaced, and whether it was newly inserted.
type Selected = (Arc<Lane>, Option<Arc<Lane>>, bool);

const MAX_LANES: usize = 32;
const IDLE_TTL: Duration = Duration::from_secs(5 * 60);
const REAP_INTERVAL: Duration = Duration::from_secs(15);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
const RPC_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_WS_FRAME: usize = 2 * 1024 * 1024;
const MAX_BUFFERED_ITEMS: usize = 32;
const LAUNCH_HEADROOM_BYTES: u64 = 4 * 1024 * 1024;
const UNIX_PATH_LIMIT: usize = 100;

const MSG_UNAVAILABLE: &str = "Codex CLI недоступен";
const MSG_START_FAILED: &str = "Не удалось запустить сессию Codex";
const MSG_NO_REPLY: &str = "Codex did not return a reply";
const MSG_CANCELLED: &str = "Операция приостановлена";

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

    fn matches(&self, model: &Setting, effort: &Setting) -> bool {
        let model_ok = match model {
            Setting::Unspecified => true,
            Setting::Default => self.model.is_none(),
            Setting::Value(v) => self.model.as_deref() == Some(v.as_str()),
        };
        let effort_ok = match effort {
            Setting::Unspecified => true,
            Setting::Default => self.effort.is_none(),
            Setting::Value(v) => self.effort.as_deref() == Some(v.as_str()),
        };
        model_ok && effort_ok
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

fn hex(n: usize) -> Result<String, String> {
    let mut b = vec![0u8; n];
    OsRng
        .try_fill_bytes(&mut b)
        .map_err(|_| MSG_START_FAILED.to_string())?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn valid_thread_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn create_socket_dir() -> Result<PathBuf, String> {
    let name = format!("hh-cx-{}", hex(6)?);
    let temp = std::env::temp_dir();
    let candidate = temp.join(&name);
    let dir = if candidate.join("tmux.sock").as_os_str().len() < UNIX_PATH_LIMIT {
        candidate
    } else {
        PathBuf::from("/tmp").join(&name)
    };
    DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|_| MSG_START_FAILED.to_string())?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
        .map_err(|_| MSG_START_FAILED.to_string())?;
    Ok(dir)
}

/// Проверяет сокет app-server без перехода по произвольным ссылкам.
/// Допустимы только: прямой сокет владельца в приватном каталоге 0700, либо штатный симлинк
/// на /tmp/codex-daemon-<uid>/<64-hex> (каталог строго 0700, сокет 0600, тот же UID,
/// родитель каталога совпадает с canonicalize(/tmp)). Возвращает путь для connect и UID.
fn checked_socket(sock: &Path, dir: &Path) -> Option<(PathBuf, u32)> {
    let d = fs::symlink_metadata(dir).ok()?;
    if !d.is_dir() || d.mode() & 0o777 != 0o700 {
        return None;
    }
    let uid = d.uid();
    let m = fs::symlink_metadata(sock).ok()?;
    if !m.file_type().is_symlink() {
        return (m.file_type().is_socket() && m.uid() == uid).then(|| (sock.to_path_buf(), uid));
    }
    if m.uid() != uid {
        return None;
    }
    let target = fs::read_link(sock).ok()?;
    let name = target.file_name()?.to_str()?;
    if name.len() != 64 || !name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let daemon = fs::canonicalize("/tmp")
        .ok()?
        .join(format!("codex-daemon-{uid}"));
    if target.parent()? != daemon.as_path() {
        return None;
    }
    let dm = fs::symlink_metadata(&daemon).ok()?;
    if !dm.is_dir() || dm.uid() != uid || dm.mode() & 0o777 != 0o700 {
        return None;
    }
    let tm = fs::symlink_metadata(&target).ok()?;
    (tm.file_type().is_socket() && tm.uid() == uid && tm.mode() & 0o777 == 0o600)
        .then_some((target, uid))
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
    ItemCompleted {
        thread_id: String,
        turn_id: String,
        text: String,
    },
    TurnCompleted {
        thread_id: String,
        turn_id: String,
        completed: bool,
        fallback_text: Option<String>,
    },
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

struct Server {
    bin: PathBuf,
    codex_home: PathBuf,
    work_dir: PathBuf,
    socket_dir: PathBuf,
    sock_path: PathBuf,
    listen_uri: String,
    thread_id: String,
    child: StdMutex<Option<Child>>,
    tmux_started: AtomicBool,
    dead: Arc<AtomicBool>,
    turn_active: Arc<AtomicBool>,
    next_id: AtomicU64,
    out_tx: mpsc::Sender<Message>,
    ev_rx: Mutex<mpsc::Receiver<RpcEvent>>,
    rpc_lock: Mutex<()>,
    life: watch::Sender<bool>,
    task: StdMutex<Option<JoinHandle<()>>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop_sync();
    }
}

impl PaneTarget for Server {
    fn dir(&self) -> &Path {
        &self.socket_dir
    }

    fn cwd(&self) -> PathBuf {
        self.work_dir.clone()
    }

    fn env(&self) -> Vec<(String, String)> {
        vec![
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
                self.socket_dir.to_string_lossy().into_owned(),
            ),
            (
                "PATH".to_string(),
                "/usr/local/bin:/usr/bin:/bin".to_string(),
            ),
            ("TERM".to_string(), "xterm-256color".to_string()),
            ("LANG".to_string(), "C.UTF-8".to_string()),
            ("COLORTERM".to_string(), "truecolor".to_string()),
            ("RUST_LOG".to_string(), "error".to_string()),
        ]
    }

    fn command(&self) -> (PathBuf, Vec<String>) {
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

    // The TUI comes up with the lane (`Lane::open`); viewing never starts it.
    fn viewer_starts(&self) -> bool {
        false
    }
}

impl Server {
    fn redactor(&self) -> Redactor {
        let dir = self.socket_dir.to_string_lossy();
        let sock = self.sock_path.to_string_lossy();
        let home = self.codex_home.to_string_lossy();
        let work = self.work_dir.to_string_lossy();
        Redactor::with_token_scrub(&[dir.as_ref(), sock.as_ref(), home.as_ref(), work.as_ref()])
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
            || fs::symlink_metadata(self.socket_dir.join("tmux.sock"))
                .is_ok_and(|m| !m.file_type().is_symlink())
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
        let _ = fs::remove_dir_all(&self.socket_dir);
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
        let _ = fs::remove_dir_all(&self.socket_dir);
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

    async fn rpc_call(&self, method: &str, params: Value, wait: Duration) -> Result<Value, String> {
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
        timeout(wait, fut)
            .await
            .map_err(|_| MSG_UNAVAILABLE.to_string())?
    }

    async fn launch(
        target: &Target,
        prefs: &Prefs,
        lane_life: &watch::Receiver<bool>,
    ) -> Result<Self, String> {
        if *lane_life.borrow() {
            return Err(MSG_CANCELLED.to_string());
        }
        let bin = session::codex_bin_path()?;
        let work_dir = session::codex_work_dir()?;
        let socket_dir = create_socket_dir()?;
        let sock_path = socket_dir.join("app.sock");
        let listen_uri = format!("unix://{}", sock_path.display());

        let mut cmd = session::cli(target)?;
        cmd.env("TMPDIR", &socket_dir)
            .args([
                "app-server",
                "--listen",
                &listen_uri,
                "-c",
                "cli_auth_credentials_store=\"file\"",
                "-c",
                "sandbox_mode=\"read-only\"",
                "-c",
                "approval_policy=\"never\"",
                "-c",
                "web_search=\"disabled\"",
                "-c",
                "features.shell_tool=false",
                "-c",
                "features.unified_exec=false",
                "-c",
                "features.plugins=false",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = cmd.spawn().map_err(|_| {
            let _ = fs::remove_dir_all(&socket_dir);
            MSG_START_FAILED.to_string()
        })?;

        let (life_tx, life_rx) = watch::channel(false);
        let (out_tx, mut out_rx) = mpsc::channel::<Message>(64);
        let (ev_tx, ev_rx) = mpsc::channel::<RpcEvent>(64);
        let dead = Arc::new(AtomicBool::new(false));
        let turn_active = Arc::new(AtomicBool::new(false));

        // From here on, Drop owns cleanup of the child process and private socket dir.
        let mut server = Server {
            bin,
            codex_home: target.home.clone(),
            work_dir: work_dir.clone(),
            socket_dir: socket_dir.clone(),
            sock_path: sock_path.clone(),
            listen_uri,
            thread_id: String::new(),
            child: StdMutex::new(Some(child)),
            tmux_started: AtomicBool::new(false),
            dead: dead.clone(),
            turn_active: turn_active.clone(),
            next_id: AtomicU64::new(1),
            out_tx,
            ev_rx: Mutex::new(ev_rx),
            rpc_lock: Mutex::new(()),
            life: life_tx,
            task: StdMutex::new(None),
        };

        let deadline = Instant::now() + STARTUP_TIMEOUT;
        let stream = loop {
            if *lane_life.borrow() {
                return Err(MSG_CANCELLED.to_string());
            }
            if server.exited() || Instant::now() >= deadline {
                return Err(MSG_START_FAILED.to_string());
            }
            if let Some((path, uid)) = checked_socket(&sock_path, &server.socket_dir)
                && let Ok(stream) = UnixStream::connect(&path).await
            {
                if stream.peer_cred().is_ok_and(|c| c.uid() != uid) {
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
            RPC_TIMEOUT,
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
                            if has_id {
                                let Some(id) = v["id"].as_u64() else {
                                    continue;
                                };
                                let error = v.get("error").is_some_and(|e| !e.is_null());
                                let ev = RpcEvent::Response {
                                    id,
                                    result: v.get("result").cloned(),
                                    error,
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
                                continue;
                            }
                            if !pump_turn_active.load(Ordering::SeqCst) {
                                continue;
                            }
                            match method {
                                Some("item/completed") => {
                                    let params = &v["params"];
                                    if let Some(text) = extract_agent_message(&params["item"]) {
                                        let ev = RpcEvent::ItemCompleted {
                                            thread_id: params["threadId"].as_str().unwrap_or_default().to_owned(),
                                            turn_id: params["turnId"].as_str().unwrap_or_default().to_owned(),
                                            text,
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
                                }
                                Some("turn/completed") => {
                                    let params = &v["params"];
                                    let turn_val = &params["turn"];
                                    let ev = RpcEvent::TurnCompleted {
                                        thread_id: params["threadId"].as_str().unwrap_or_default().to_owned(),
                                        turn_id: turn_val["id"].as_str().unwrap_or_default().to_owned(),
                                        completed: turn_val["status"] == "completed",
                                        fallback_text: extract_turn_fallback(turn_val),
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
                                _ => {}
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
                    "clientInfo": { "name": "hornhoof", "version": "0.3.3" },
                    "capabilities": { "experimentalApi": true },
                }),
                RPC_TIMEOUT,
            )
            .await
            .map_err(|_| MSG_START_FAILED.to_string())?;
        server
            .send_json(&json!({ "jsonrpc": "2.0", "method": "initialized" }))
            .await
            .map_err(|_| MSG_START_FAILED.to_string())?;

        // Start one persistent thread with read-only sandbox, never approvals, no tools/plugins.
        let mut cfg = json!({
            "cli_auth_credentials_store": "file",
            "sandbox_mode": "read-only",
            "approval_policy": "never",
            "web_search": "disabled",
            "features": {
                "shell_tool": false,
                "unified_exec": false,
                "plugins": false
            },
            "mcp_servers": {}
        });
        if let Some(effort) = prefs.effort.as_deref() {
            cfg["model_reasoning_effort"] = json!(effort);
        }
        let mut start_params = json!({
            "cwd": work_dir.to_string_lossy(),
            "sandbox": "read-only",
            "approvalPolicy": "never",
            "config": cfg,
        });
        if let Some(model) = prefs.model.as_deref() {
            start_params["model"] = json!(model);
        }
        let started = server
            .rpc_call("thread/start", start_params, RPC_TIMEOUT)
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
                RPC_TIMEOUT,
            )
            .await
            .map_err(|_| MSG_START_FAILED.to_string())?;
        server.thread_id = thread_id;
        Ok(server)
    }

    /// Runs one chat turn on this thread:
    /// 1. `thread/inject_items` (hidden developer role, once per turn)
    /// 2. `turn/start` (public user message only)
    /// 3. Captures `item/completed` (`agentMessage`) + `turn/completed` (`completed`)
    ///
    /// Never retries once `turn/start` is sent.
    async fn chat_turn(
        &self,
        developer_context: &str,
        public_message: &str,
        prefs: &Prefs,
        lane_life: &watch::Receiver<bool>,
    ) -> Result<String, String> {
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

        // 1. Inject isolated hidden developer context once per turn before turn/start.
        if !developer_context.trim().is_empty() {
            let inject_res = self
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
                    RPC_TIMEOUT,
                )
                .await;
            if inject_res.is_err() {
                if self.exited() {
                    self.dead.store(true, Ordering::SeqCst);
                }
                return Err(MSG_NO_REPLY.to_string());
            }
        }

        if pause::paused_since(pause_gen) || *lane_life.borrow() {
            return Err(MSG_CANCELLED.to_string());
        }

        struct ActiveTurnGuard<'a> {
            server: &'a Server,
            clean: bool,
        }
        impl Drop for ActiveTurnGuard<'_> {
            fn drop(&mut self) {
                self.server.turn_active.store(false, Ordering::SeqCst);
                if !self.clean {
                    // Abort socket on cancelled/timed-out in-flight turn so next turn never reads stale events.
                    self.server.dead.store(true, Ordering::SeqCst);
                    self.server.life.send_replace(true);
                }
            }
        }

        self.turn_active.store(true, Ordering::SeqCst);
        let mut guard = ActiveTurnGuard {
            server: self,
            clean: false,
        };

        // 2. Send public displayMessage ONLY to turn/start. Never retry after sending.
        let req_id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut turn_params = json!({
            "threadId": self.thread_id,
            "input": [
                { "type": "text", "text": public_message }
            ],
            "approvalPolicy": "never",
            "sandboxPolicy": {
                "type": "readOnly",
                "networkAccess": false
            }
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
        let wait = Duration::from_secs(app_core::deadlines::MODEL_SECS);
        let redactor = self.redactor();

        let outcome = timeout(wait, async {
            let mut active_turn_id: Option<String> = None;
            let mut buffered: Vec<(String, String)> = Vec::new();
            let mut answer = String::new();
            loop {
                tokio::select! {
                    _ = fired(&mut life_rx) => return Err(MSG_CANCELLED.to_string()),
                    _ = fired(&mut lane_life_rx) => return Err(MSG_CANCELLED.to_string()),
                    ev = ev_rx.recv() => match ev {
                        None => return Err(MSG_NO_REPLY.to_string()),
                        Some(RpcEvent::Response { id, result, error }) if id == req_id => {
                            if error {
                                guard.clean = true;
                                return Err(MSG_NO_REPLY.to_string());
                            }
                            let tid = result
                                .as_ref()
                                .and_then(|r| {
                                    r.get("turn")
                                        .and_then(|t| t.get("id"))
                                        .and_then(Value::as_str)
                                        .or_else(|| r.get("turnId").and_then(Value::as_str))
                                })
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned);
                            active_turn_id = tid;
                            for (item_tid, text) in buffered.drain(..) {
                                let matches = active_turn_id
                                    .as_deref()
                                    .is_none_or(|a| item_tid.is_empty() || item_tid == a);
                                if matches && !text.trim().is_empty() {
                                    let safe = redactor.scrub(&text);
                                    answer = safe;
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
                                if !text.trim().is_empty() {
                                    let safe = redactor.scrub(&text);
                                    answer = safe;
                                }
                            } else if buffered.len() < MAX_BUFFERED_ITEMS {
                                buffered.push((turn_id, text));
                            }
                        }
                        Some(RpcEvent::TurnCompleted { thread_id, turn_id, completed, fallback_text }) => {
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
                                return Err(MSG_NO_REPLY.to_string());
                            }
                            if answer.trim().is_empty()
                                && let Some(fb) = fallback_text.filter(|t| !t.trim().is_empty())
                            {
                                let safe = redactor.scrub(&fb);
                                answer = safe;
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
        })
        .await;

        match outcome {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(MSG_NO_REPLY.to_string()),
        }
    }
}

struct Live {
    server: Option<Arc<Server>>,
    pane: Option<Arc<Viewer>>,
}

struct Lane {
    agent: String,
    prefs: StdMutex<Prefs>,
    life: watch::Sender<bool>,
    busy: Mutex<()>,
    live: Mutex<Live>,
    last: StdMutex<Instant>,
}

impl Lane {
    fn new(agent: String, prefs: Prefs) -> Self {
        let (life, _) = watch::channel(false);
        Self {
            agent,
            prefs: StdMutex::new(prefs),
            life,
            busy: Mutex::new(()),
            live: Mutex::new(Live {
                server: None,
                pane: None,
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

    fn prefs_match(&self, model: &Setting, effort: &Setting) -> bool {
        self.prefs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .matches(model, effort)
    }

    fn update_prefs(&self, prefs: Prefs) {
        *self.prefs.lock().unwrap_or_else(|e| e.into_inner()) = prefs;
    }

    async fn open(&self, target: &Target) -> Result<Arc<Server>, StatusCode> {
        let mut live = self.live.lock().await;
        if *self.life.borrow() {
            return Err(StatusCode::CONFLICT);
        }
        if let Some(server) = &live.server
            && !server.exited()
        {
            return Ok(server.clone());
        }
        if let Some(old_pane) = live.pane.take() {
            old_pane.close().await;
        }
        if let Some(old_server) = live.server.take() {
            old_server.stop().await;
        }
        if pause::is_paused() {
            return Err(StatusCode::CONFLICT);
        }
        ensure_headroom().await?;
        let prefs = self.prefs();
        let lane_life = self.life.subscribe();
        let server = Server::launch(target, &prefs, &lane_life)
            .await
            .map_err(|_| StatusCode::BAD_GATEWAY)?;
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
        Ok(server)
    }

    async fn stop(&self) {
        self.life.send_replace(true);
        let _busy = self.busy.lock().await;
        let mut live = self.live.lock().await;
        if let Some(pane) = live.pane.take() {
            pane.close().await;
        }
        if let Some(server) = live.server.take() {
            server.stop().await;
        }
    }

    fn stop_sync(&self) {
        self.life.send_replace(true);
        if let Ok(mut live) = self.live.try_lock() {
            live.pane = None;
            if let Some(server) = live.server.take() {
                server.stop_sync();
            }
        }
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        self.life.send_replace(true);
        let live = self.live.get_mut();
        live.pane = None;
        if let Some(server) = live.server.take() {
            server.stop_sync();
        }
    }
}

async fn ensure_headroom() -> Result<(), StatusCode> {
    tokio::task::spawn_blocking(|| {
        app_platform::storage::Store::configured().ensure_headroom(LAUNCH_HEADROOM_BYTES)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map(|_| ())
    .map_err(|e| {
        if e.is_quota() {
            StatusCode::INSUFFICIENT_STORAGE
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    })
}

pub(super) struct Manager {
    lanes: StdMutex<HashMap<(String, String), Arc<Lane>>>,
    last_reap: StdMutex<Instant>,
}

impl Default for Manager {
    fn default() -> Self {
        Self {
            lanes: StdMutex::new(HashMap::new()),
            last_reap: StdMutex::new(Instant::now()),
        }
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        let lanes: Vec<Arc<Lane>> = self
            .lanes
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .map(|(_, lane)| lane)
            .collect();
        for lane in lanes {
            lane.stop_sync();
        }
    }
}

impl Manager {
    fn maybe_reap(&self) {
        let now = Instant::now();
        let should_reap = {
            let mut last = self.last_reap.lock().unwrap_or_else(|e| e.into_inner());
            if now.saturating_duration_since(*last) >= REAP_INTERVAL {
                *last = now;
                true
            } else {
                false
            }
        };
        if !should_reap {
            return;
        }
        let (expired_lanes, stale_panes) = self.collect_reapable(now);
        if expired_lanes.is_empty() && stale_panes.is_empty() {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                for (agent, pane) in stale_panes {
                    pane.close().await;
                    activity::report(Source::Terminal, &agent, ActivityState::Offline);
                }
                for lane in expired_lanes {
                    lane.stop().await;
                }
            });
        }
    }

    fn collect_reapable(&self, now: Instant) -> Reapable {
        let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        let expired_keys: Vec<(String, String)> = map
            .iter()
            .filter_map(|(key, lane)| {
                if now.saturating_duration_since(lane.last_used()) < IDLE_TTL {
                    return None;
                }
                if lane.is_busy() {
                    return None;
                }
                let live = lane.live.try_lock().ok()?;
                if live.pane.as_ref().is_some_and(|p| !p.stale(now)) {
                    return None;
                }
                Some(key.clone())
            })
            .collect();
        let mut expired_lanes = Vec::with_capacity(expired_keys.len());
        for key in expired_keys {
            if let Some(lane) = map.remove(&key) {
                expired_lanes.push(lane);
            }
        }
        let mut stale_panes = Vec::new();
        for lane in map.values() {
            if let Ok(mut live) = lane.live.try_lock()
                && live.pane.as_ref().is_some_and(|p| p.stale(now))
                && let Some(pane) = live.pane.take()
            {
                stale_panes.push((lane.agent.clone(), pane));
            }
        }
        (expired_lanes, stale_panes)
    }

    pub(super) fn forget(&self, profile_id: &str) {
        let removed: Vec<Arc<Lane>> = {
            let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
            let keys: Vec<(String, String)> = map
                .keys()
                .filter(|(p, _)| p == profile_id)
                .cloned()
                .collect();
            keys.into_iter().filter_map(|k| map.remove(&k)).collect()
        };
        for lane in &removed {
            lane.life.send_replace(true);
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                for lane in removed {
                    lane.stop().await;
                }
            });
        } else {
            for lane in removed {
                lane.stop_sync();
            }
        }
    }

    /// The employee's lanes of every profile end (the member was excluded from the crew).
    pub(super) fn forget_agent(&self, agent: &str) {
        self.forget_agent_outside(agent, None);
    }

    /// The employee's lanes of every profile but `keep` end (the assignment moved to another profile).
    pub(super) fn forget_agent_outside(&self, agent: &str, keep: Option<&str>) {
        let removed: Vec<Arc<Lane>> = {
            let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
            let keys: Vec<(String, String)> = map
                .keys()
                .filter(|(p, a)| a == agent && Some(p.as_str()) != keep)
                .cloned()
                .collect();
            keys.into_iter().filter_map(|k| map.remove(&k)).collect()
        };
        for lane in &removed {
            lane.life.send_replace(true);
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                for lane in removed {
                    lane.stop().await;
                }
            });
        } else {
            for lane in removed {
                lane.stop_sync();
            }
        }
    }

    pub(super) fn has_live_thread(&self, profile_id: &str, agent: &str) -> bool {
        let map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        let Some(lane) = map.get(&(profile_id.to_owned(), agent.to_owned())) else {
            return false;
        };
        if *lane.life.borrow() {
            return false;
        }
        lane.live
            .try_lock()
            .map(|l| l.server.as_ref().is_some_and(|s| !s.exited()))
            .unwrap_or(false)
    }

    fn select_or_insert(
        &self,
        profile_id: &str,
        agent: &str,
        prefs: Prefs,
        replace_if_different: Option<(&Setting, &Setting)>,
    ) -> Result<Selected, StatusCode> {
        let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        let key = (profile_id.to_owned(), agent.to_owned());
        if let Some(existing) = map.get(&key).cloned() {
            let alive = !*existing.life.borrow()
                && existing
                    .live
                    .try_lock()
                    .map(|l| l.server.as_ref().is_none_or(|s| !s.exited()))
                    .unwrap_or(true);
            let settings_changed =
                replace_if_different.is_some_and(|(m, e)| !existing.prefs_match(m, e));
            if alive && !settings_changed {
                existing.touch();
                return Ok((existing, None, false));
            }
            if existing.is_busy() {
                return Err(StatusCode::CONFLICT);
            }
            let old = map.remove(&key);
            let new_prefs = match replace_if_different {
                Some((m, e)) => existing.prefs().merged(m, e),
                None => existing.prefs().merged(
                    &Setting::from_model(prefs.model.as_deref()),
                    &Setting::from_effort(prefs.effort.as_deref()),
                ),
            };
            let fresh = Arc::new(Lane::new(agent.to_owned(), new_prefs));
            map.insert(key, fresh.clone());
            return Ok((fresh, old, true));
        }

        let mut evicted = None;
        if map.len() >= MAX_LANES {
            let now = Instant::now();
            let victim = map
                .iter()
                .filter_map(|(k, lane)| {
                    if lane.is_busy() {
                        return None;
                    }
                    let live = lane.live.try_lock().ok()?;
                    if live.pane.as_ref().is_some_and(|p| !p.stale(now)) {
                        return None;
                    }
                    Some((k.clone(), lane.last_used()))
                })
                .min_by_key(|(_, t)| *t)
                .map(|(k, _)| k);
            let Some(victim_key) = victim else {
                return Err(StatusCode::CONFLICT);
            };
            evicted = map.remove(&victim_key);
        }
        let fresh = Arc::new(Lane::new(agent.to_owned(), prefs));
        map.insert(key, fresh.clone());
        Ok((fresh, evicted, true))
    }

    pub(super) async fn reply(
        &self,
        target: &Target,
        developer_context: &str,
        public_message: &str,
        model: Setting,
        effort: Setting,
        turn: &Turn,
    ) -> Result<String, String> {
        if target.kind != "plan" {
            return Err("Codex profile required".into());
        }
        self.maybe_reap();
        let initial_prefs = Prefs::from_settings(&model, &effort);
        let (lane, old, _) = self
            .select_or_insert(&target.id, &turn.agent, initial_prefs, None)
            .map_err(|_| MSG_UNAVAILABLE.to_string())?;
        if let Some(old_lane) = old {
            old_lane.stop().await;
        }
        let Ok(_busy) = lane.busy.try_lock() else {
            return Err("Операция уже выполняется, повторите позже".into());
        };
        lane.touch();
        let effective = lane.prefs().merged(&model, &effort);
        lane.update_prefs(effective.clone());

        let server = lane.open(target).await.map_err(|status| match status {
            StatusCode::CONFLICT => MSG_CANCELLED.to_string(),
            _ => MSG_START_FAILED.to_string(),
        })?;
        let lane_life = lane.life.subscribe();
        let result = server
            .chat_turn(developer_context, public_message, &effective, &lane_life)
            .await;
        lane.touch();
        result
    }

    /// What the mirror shows for this work: the lane's own TUI, with the model and effort the
    /// lane really runs with. Looking never starts, restarts or changes anything.
    pub(super) fn pane(&self, profile: &str, agent: &str) -> Option<super::mirror::Pane> {
        let lane = self
            .lanes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(profile.to_owned(), agent.to_owned()))
            .cloned()?;
        if *lane.life.borrow() {
            return None;
        }
        let server = lane.live.try_lock().ok()?.server.clone()?;
        if server.exited() {
            return None;
        }
        let prefs = lane.prefs();
        Some(super::mirror::Pane {
            redactor: server.redactor(),
            life: lane.life.subscribe(),
            model: prefs.model,
            effort: prefs.effort,
            busy: lane.is_busy(),
            target: server,
        })
    }

    #[cfg(test)]
    pub(super) async fn reap(&self, now: Instant) {
        let (expired_lanes, stale_panes) = self.collect_reapable(now);
        for (agent, pane) in stale_panes {
            pane.close().await;
            activity::report(Source::Terminal, &agent, ActivityState::Offline);
        }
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
            map.get(&(profile.to_owned(), agent.to_owned())).cloned()
        };
        let Some(lane) = lane else {
            return false;
        };
        *lane.last.lock().unwrap_or_else(|e| e.into_inner()) =
            Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
        true
    }

    #[cfg(test)]
    pub(super) fn has_lane(&self, profile: &str, agent: &str) -> bool {
        self.lanes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&(profile.to_owned(), agent.to_owned()))
    }

    #[cfg(test)]
    pub(super) fn lane_count(&self) -> usize {
        self.lanes.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// Mirror matrix entry (real Codex, no login): the lane's server and TUI, and what keeps them up.
#[cfg(test)]
pub(super) async fn matrix_pane(
    home: &Path,
) -> Option<(Arc<dyn PaneTarget>, Box<dyn std::any::Any>)> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(home).ok()?;
    fs::set_permissions(home, fs::Permissions::from_mode(0o700)).ok()?;
    let target = Target {
        id: "main".into(),
        kind: "plan".into(),
        home: home.to_path_buf(),
    };
    let lane = Arc::new(Lane::new("mira".into(), Prefs::default()));
    let server = lane.open(&target).await.ok()?;
    Some((server, Box::new(lane)))
}

#[cfg(test)]
mod tests {
    use super::super::{Bridge, Shared, chat_reply};
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        extract::State,
    };
    use std::os::unix::fs::PermissionsExt;
    use tokio::net::UnixListener;
    use tokio_tungstenite::accept_async;

    /// The real Codex of the pinned release in an empty profile: the lane opens its app-server
    /// and its native TUI without any login and without asking a model. Run by hand:
    /// `source qa.env; cargo test -- --ignored real_codex`.
    #[tokio::test]
    #[ignore = "needs the real Codex CLI (HORNHOOF_CODEX_BIN)"]
    async fn real_codex_lane_brings_up_its_tui_without_a_login() {
        if std::env::var_os("HORNHOOF_CODEX_BIN").is_none() {
            return;
        }
        let home = std::env::temp_dir().join(format!("hh-real-codex-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
        let target = Target {
            id: "main".into(),
            kind: "plan".into(),
            home: home.clone(),
        };
        let lane = Lane::new("mira".into(), Prefs::default());
        let opened = lane.open(&target).await;
        let server = match opened {
            Ok(s) => s,
            // Without a login the real CLI may refuse to start a thread: that is "unavailable".
            Err(status) => {
                assert_eq!(status, StatusCode::BAD_GATEWAY);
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
        eprintln!("REAL CODEX SCREEN:\n{screen}");
        assert!(!screen.trim().is_empty(), "the TUI drew nothing");
        lane.stop().await;
        let _ = fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn an_excluded_member_loses_the_codex_lane_and_stays_refused() {
        let app: Shared = Arc::new(Bridge::default());
        let manager = &app.codex;
        manager
            .select_or_insert("p1", "zed-excluded", Prefs::default(), None)
            .unwrap();
        manager
            .select_or_insert("p1", "zed-kept", Prefs::default(), None)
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
                .select_or_insert(profile, agent, Prefs::default(), None)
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

    async fn run_mock_codex_server_cli() {
        let log_dir = PathBuf::from(std::env::var_os("HORNHOOF_CX_LOG_DIR").expect("log dir"));
        let cli_args: Vec<String> = (1..=24)
            .filter_map(|i| std::env::var(format!("HORNHOOF_CX_A{i}")).ok())
            .filter(|s| !s.is_empty())
            .collect();
        let sub = cli_args.first().map(String::as_str).unwrap_or("");
        match sub {
            "login" => {
                assert_eq!(cli_args.get(1).map(String::as_str), Some("status"));
                println!("Logged in using ChatGPT");
            }
            "exec" => {
                assert!(cli_args.iter().any(|a| a == "--ephemeral"));
                let _ = fs::write(log_dir.join("exec.used"), "1");
                println!(
                    r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"Standalone exec reply"}}}}"#
                );
            }
            "app-server" => {
                // Verify security flags and listen URI.
                assert!(cli_args.iter().any(|a| a == "sandbox_mode=\"read-only\""));
                assert!(cli_args.iter().any(|a| a == "approval_policy=\"never\""));
                assert!(cli_args.iter().any(|a| a == "web_search=\"disabled\""));
                assert!(cli_args.iter().any(|a| a == "features.shell_tool=false"));
                assert!(cli_args.iter().any(|a| a == "features.unified_exec=false"));
                assert!(cli_args.iter().any(|a| a == "features.plugins=false"));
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
                            assert_eq!(v["params"]["sandbox"], "read-only");
                            assert_eq!(v["params"]["approvalPolicy"], "never");
                            let _ = fs::write(
                                log_dir.join(format!("thread-{seq}.json")),
                                v["params"].to_string(),
                            );
                            let _ = ws
                                .send(Message::Text(
                                    json!({"jsonrpc":"2.0","id":id,"result":{"thread":{"id":thread_id}}})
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
                            let _ = ws
                                .send(Message::Text(
                                    json!({"jsonrpc":"2.0","id":id,"result":{}})
                                        .to_string()
                                        .into(),
                                ))
                                .await;
                        }
                        "turn/start" => {
                            turn_n += 1;
                            assert_eq!(v["params"]["threadId"], thread_id);
                            assert_eq!(v["params"]["approvalPolicy"], "never");
                            assert_eq!(v["params"]["sandboxPolicy"]["type"], "readOnly");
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
                        }
                        _ => {}
                    }
                }
            }
            other => panic!("unexpected mock codex subcommand: {other}"),
        }
    }

    #[tokio::test]
    async fn codex_app_server_lane_chat_tui_settings_change_and_idle_cleanup() {
        const SUB_MARKER: &str = "HORNHOOF_CODEX_LANE_TEST_CHILD";
        if std::env::var_os("HORNHOOF_CX_MOCK").is_some() {
            run_mock_codex_server_cli().await;
            return;
        }
        let Some(root) = std::env::var_os(SUB_MARKER).map(PathBuf::from) else {
            let dir = super::super::staging::Scratch::create(&std::env::temp_dir()).unwrap();
            let temp = &dir.0;
            let log_dir = temp.join("logs");
            fs::create_dir_all(&log_dir).unwrap();
            let exe = std::env::current_exe().unwrap();
            let test_name = std::thread::current().name().unwrap().to_string();

            let codex_bin = temp.join("codex");
            let mut env_exports = String::new();
            for i in 1..=24 {
                env_exports.push_str(&format!("export HORNHOOF_CX_A{i}=\"${{{i}-}}\"\n"));
            }
            let codex_script = format!(
                "#!/bin/sh\nset -eu\ncase \"${{1-}}\" in\n  login)\n    test \"${{2-}}\" = \"status\"\n    echo 'Logged in using ChatGPT'\n    exit 0\n    ;;\n  exec)\n    case \"$*\" in *--ephemeral*) ;; *) exit 9 ;; esac\n    cat >/dev/null\n    touch {log}/exec.used\n    echo '{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"Standalone exec reply\"}}}}'\n    exit 0\n    ;;\nesac\nexport HORNHOOF_CX_MOCK=1\nexport HORNHOOF_CX_LOG_DIR={log}\n{env_exports}exec {exe:?} --exact {test:?} --nocapture\n",
                log = format!("{:?}", log_dir.to_string_lossy()),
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
    printf '%%output %%0 \\033[32mlive codex frame\\033[0m sk-live-secret987654\n'
    while IFS= read -r line; do
      case "$line" in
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

            let out = std::process::Command::new(&exe)
                .arg("--exact")
                .arg(&test_name)
                .env_clear()
                .env(SUB_MARKER, temp)
                .env("HOME", temp)
                .env("TMPDIR", temp)
                .env("APP_DATA_DIR", temp.join("data"))
                .env("HORNHOOF_PRIVATE_DIR", temp.join("private"))
                .env("HORNHOOF_CODEX_BIN", &codex_bin)
                .env("HORNHOOF_TMUX_BIN", &tmux_bin)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "stdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(temp.join("passed").exists());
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

        // 1. The first work starts the lane: thread with the chosen model and effort, and the TUI.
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

        // 2. Viewing: the lane's actual model and effort, scrubbed frames, no restart.
        let ask = |v: Value| async { super::super::mirror::handle(&app, v).await };
        let att = ask(json!({"expectedProfile":"main","agentId":"mira","action":"attach","cols":100,"rows":32}))
            .await
            .unwrap();
        assert_eq!(att["kind"], "plan");
        assert_eq!(att["state"], "live");
        assert_eq!(att["write"], false);
        assert_eq!(att["model"], "gpt-5");
        assert_eq!(att["effort"], "high");
        let conn1 = att["connection"].as_str().unwrap().to_owned();
        let listed = super::super::profiles::list(&app.runtime).await.unwrap();
        assert_eq!(listed["profiles"][0]["calls"], 1);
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
        let det = ask(
            json!({"expectedProfile":"main","agentId":"mira","action":"detach","connection":conn3}),
        )
        .await
        .unwrap();
        assert_eq!(det["state"], "live");
        assert!(app.codex.has_live_thread("main", "mira"));

        // 4. Idle eviction stops the lane; the viewer is then told there is no lane.
        assert!(
            app.codex
                .age_lane_for_test("main", "mira", IDLE_TTL + Duration::from_secs(5))
                .await
        );
        app.codex.reap(Instant::now()).await;
        assert_eq!(app.codex.lane_count(), 0);
        assert!(log_dir.join("tmux.killed").exists());
        assert_eq!(
            ask(json!({"expectedProfile":"main","agentId":"mira","action":"attach"}))
                .await
                .unwrap()["state"],
            "no-lane"
        );

        // 5. Standalone no-agent chat preserves existing `exec --ephemeral` behavior.
        let solo = chat_reply(
            State(app.clone()),
            Body::from(
                json!({
                    "expectedProfile": "main",
                    "message": "Standalone consult"
                })
                .to_string(),
            ),
        )
        .await;
        assert!(solo.status().is_success());
        let solo_json: Value =
            serde_json::from_slice(&to_bytes(solo.into_body(), 65536).await.unwrap()).unwrap();
        assert_eq!(solo_json["reply"], "Standalone exec reply");
        assert!(log_dir.join("exec.used").exists());

        fs::write(root.join("passed"), []).unwrap();
    }
}
