//! Official `opencode serve` child in a private temporary directory.
//! The child sees only the gateway token, never the upstream key.
//! Dropping a Session kills the process and removes the directory, so
//! cancel, failure and timeout all clean up the same way.
use super::super::super::TempDir;
use super::super::lane::opencode::{AGENT_PROMPT, plugin_installed, reply_of};
use super::super::vault_line::VaultLine;
use super::Dir;
use super::endpoint::{Endpoint, Protocol};
use super::filters::{ARCHIVE, Secret, reply_within_bounds, wipe};
use super::gateway::{ClientModel, Gateway, Upstream};
use super::hex;
use super::store::Checkpoints;
use super::terminal;
use app_platform::processes::{MARK, end_marked};
use reqwest::{Client, Method, redirect::Policy};
use serde_json::{Map, Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::AsyncReadExt,
    process::{Child, ChildStdout, Command},
    sync::watch,
    time::{sleep, timeout},
};

pub(super) type Result<T> = std::result::Result<T, String>;

/// In the session folder: the work folder of `serve` and the TUI, and the
/// saved session handed to `import` (removed right after).
const WORKSPACE: &str = "workspace";
const RESTORE: &str = "restore.json";

// The shell shows the crew member's display name. Never use a routing ID as a name.
const SESSION_TITLE: &str = "Hornhoof";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReplyError {
    Missing,
    TooLarge,
}

fn bad(m: &str) -> String {
    m.to_string()
}

pub(super) fn session_rules() -> Value {
    json!([{"permission":"*","pattern":"*","action":"allow"}])
}

pub(super) fn config(m: &ClientModel) -> Value {
    let sdk = if m.protocol == Protocol::Anthropic {
        "@ai-sdk/anthropic"
    } else {
        "@ai-sdk/openai-compatible"
    };
    let model = format!("project/{}", m.id);
    let mut models = Map::new();
    models.insert(
        m.id.clone(),
        json!({
            "name": m.id,
            "limit": {"context": m.limits.context, "output": m.limits.output},
        }),
    );
    json!({
        "model": model, "small_model": model,
        "enabled_providers": ["project"], "default_agent": "orchestrator",
        "share": "disabled", "autoupdate": false,
        "permission": {"*": "allow"},
        "provider": {"project": {"npm": sdk, "name": "Project",
            // An agent has no time limit for thinking: OpenCode's 5 minutes for the headers and between chunks go.
            "options": {"baseURL": m.url, "apiKey": m.key,
                "headerTimeout": false, "chunkTimeout": false}, "models": models}},
        "agent": {"orchestrator": {"mode": "primary", "prompt": AGENT_PROMPT, "tools": {"*": true},
            "permission": {"*": "allow"}}}
    })
}

pub(super) struct Session {
    pub(super) bin: PathBuf,
    /// A2: what this session's commands take from the vault with; its token dies with the session.
    vault: Option<VaultLine>,
    pub(super) id: String,
    pub(super) address: String,
    pub(super) folder: String,
    /// The session folder, `name` in the store's `work`, which removes it when the session ends.
    own: Dir,
    work: Dir,
    name: String,
    /// A short folder of its own for the tmux socket and config when the socket does not fit in the
    /// session folder ([`sockets_for`]); removed when the session is dropped. The config and the
    /// workspace stay in the session folder.
    sockets: Option<TempDir>,
    password: Secret,
    http: Client,
    /// The config `serve` and `import` get in `OPENCODE_CONFIG_CONTENT`: it wins over the workspace's own.
    config: Secret,
    child: Mutex<Option<Child>>,
    /// The line's mark, which the server and the TUI are started with; empty for a trial or a probe.
    tag: String,
    tmux_started: AtomicBool,
    /// Opened with no checkpoint to restore: it knows nothing of the earlier turns, until its first prompt.
    unprimed: AtomicBool,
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

impl Drop for Session {
    fn drop(&mut self) {
        self.stop_sync();
    }
}

impl terminal::PaneTarget for Session {
    fn dir(&self) -> &Dir {
        self.sockets.as_deref().unwrap_or(&self.own)
    }

    fn cwd(&self) -> PathBuf {
        match self.own.stat(WORKSPACE) {
            Ok(s) if s.is_dir() => Path::new(&self.folder).join(WORKSPACE),
            _ => PathBuf::from(&self.folder),
        }
    }

    fn env(&self) -> Vec<(String, String)> {
        self.terminal_context()
    }

    fn command(&self) -> (PathBuf, Vec<String>) {
        (
            self.bin.clone(),
            vec![
                "attach".to_string(),
                self.address.clone(),
                "--session".to_string(),
                self.id.clone(),
            ],
        )
    }

    fn mark_tmux_started(&self) {
        Session::mark_tmux_started(self);
    }

    fn tag(&self) -> Option<&str> {
        (!self.tag.is_empty()).then_some(&self.tag)
    }

    // The TUI comes up with the lane; viewing never starts it.
    fn viewer_starts(&self) -> bool {
        false
    }
}

/// F94: one turn of the file `bin` against a model at `url`: started as a lane's server is, the reply read
/// as the chat reads it and as a task's line reads an export. `None`: no reply in time; the two readers
/// apart give an empty one.
pub(in super::super) async fn turn(
    bin: &Path,
    work: &Dir,
    url: &str,
    text: &str,
    patience: Duration,
) -> Option<String> {
    let model = ClientModel {
        id: "stub".into(),
        protocol: Protocol::OpenAi,
        url: url.into(),
        key: "hh-trial".into(),
        agent: "trial".into(),
        limits: Default::default(),
    };
    let launched = Session::launch(bin, model, None, work, None, "");
    let session = tokio::time::timeout(patience, launched).await.ok()?.ok()?;
    let turned = async {
        session.prompt("msg_trial", text, None).await?;
        session.export().await
    };
    let export = tokio::time::timeout(patience, turned).await.ok()?.ok()?;
    let reply = archive_reply(&export, "msg_trial").ok()?;
    // An export's reader also keeps parts the chat hides.
    let same = reply_of(&export).is_some_and(|all| all.ends_with(&reply));
    Some(if same { reply } else { String::new() })
}

impl Session {
    /// Minimal allowlisted environment shared with the read-only tmux attach command.
    pub(super) fn terminal_context(&self) -> Vec<(String, String)> {
        let f = &self.folder;
        let path = app_platform::processes::search_path();
        [
            ("HOME", f.as_str()),
            ("TMPDIR", f.as_str()),
            ("XDG_CONFIG_HOME", f.as_str()),
            ("XDG_DATA_HOME", f.as_str()),
            ("XDG_CACHE_HOME", f.as_str()),
            ("XDG_STATE_HOME", f.as_str()),
            ("PATH", path.as_str()),
            ("TERM", "xterm-256color"),
            ("LANG", "C.UTF-8"),
            ("COLORTERM", "truecolor"),
            ("OPENCODE_SERVER_PASSWORD", self.password.as_str()),
            ("OPENCODE_DISABLE_MODELS_FETCH", "1"),
            ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
            ("OPENCODE_DISABLE_DEFAULT_PLUGINS", "1"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
    }

    /// Allowlisted environment for `opencode serve` and `opencode import`.
    pub(super) fn serve_context(&self) -> Vec<(String, String)> {
        let mut v = self.terminal_context();
        v.push(("SHELL".into(), super::terminal::shell().into()));
        v.push((
            "OPENCODE_CONFIG_CONTENT".into(),
            self.config.as_str().to_owned(),
        ));
        v.extend(self.vault.iter().flat_map(VaultLine::env));
        if !self.tag.is_empty() {
            v.push((MARK.into(), self.tag.clone()));
        }
        v
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.bin);
        c.args(args)
            .current_dir(format!("{}/{WORKSPACE}", self.folder))
            .env_clear()
            .envs(self.serve_context())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        c
    }

    /// Only the password-protected loopback process is called, and only while it runs: no proxy, no
    /// redirects.
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Vec<u8>> {
        // OC1b (F65): once OpenCode has exited, its port may be anyone's: nothing goes there, not the
        // password, not a turn. The session counts as failed (the runtime starts a new one).
        if self.exited() {
            return Err(bad("OpenCode exited"));
        }
        let mut r = self
            .http
            .request(method, format!("{}{}", self.address, path))
            .basic_auth("opencode", Some(self.password.as_str()));
        if let Some(b) = body {
            r = r.json(&b);
        }
        // The words are also shown to people, so the cause and whether the program lives go to the log only.
        let mut res = r.send().await.map_err(|e| {
            eprintln!("lane: OpenCode call: {}: {e:?}", self.ending());
            bad("OpenCode is unreachable")
        })?;
        if !res.status().is_success() {
            return Err(format!("OpenCode returned {}", res.status().as_u16()));
        }
        let mut out = Vec::new();
        while let Some(c) = res
            .chunk()
            .await
            .map_err(|_| bad("OpenCode response failed"))?
        {
            out.extend_from_slice(&c);
            if out.len() > ARCHIVE {
                wipe(&mut out);
                return Err(bad("OpenCode response too large"));
            }
        }
        Ok(out)
    }

    async fn launch(
        bin: &Path,
        m: ClientModel,
        previous: Option<Vec<u8>>,
        work: &Dir,
        vault: Option<VaultLine>,
        tag: &str,
    ) -> Result<Self> {
        let http = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .pool_max_idle_per_host(0)
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| bad("http client failed"))?;
        let name = format!("oc-{}", hex(6));
        // A fresh name: one that is there already is not this session's.
        if work.stat(&name).is_ok() {
            return Err(bad("private directory failed"));
        }
        let failed = |_| bad("private directory failed");
        let own = work.sub_create(&name, 0o700).map_err(failed)?;
        let folder = own.path().to_path_buf();
        let work = work.try_clone().map_err(failed)?;
        // From here on Drop owns cleanup of the process and the directory (and of the socket folder
        // once it is this session's own).
        let mut s = Session {
            bin: bin.to_path_buf(),
            vault,
            id: String::new(),
            address: String::new(),
            folder: folder.to_string_lossy().into_owned(),
            own,
            work,
            name,
            sockets: None,
            password: Secret::new(hex(24)),
            http,
            config: Secret::new(config(&m).to_string()),
            child: Mutex::new(None),
            tag: tag.to_owned(),
            tmux_started: AtomicBool::new(false),
            unprimed: AtomicBool::new(false),
        };
        s.sockets = sockets_for(&s.own).map_err(|_| bad("socket directory failed"))?;
        s.own
            .create_dir_all(WORKSPACE, 0o700)
            .map_err(|_| bad("workspace failed"))?;
        plugin_installed(&s.own).map_err(failed)?;
        let mut restored = None;
        if let Some(mut prev) = previous {
            let parsed = serde_json::from_slice::<Value>(&prev);
            wipe(&mut prev);
            let mut a = parsed.map_err(|_| bad("invalid saved session"))?;
            let sid = a["info"]["id"]
                .as_str()
                .filter(|x| x.starts_with("ses_"))
                .map(str::to_string);
            let Some(sid) = sid.filter(|_| a["info"].is_object()) else {
                return Err(bad("invalid saved session"));
            };
            a["info"]["permission"] = session_rules();
            if a["info"]["title"].as_str() == Some(m.agent.as_str()) {
                a["info"]["title"] = json!(SESSION_TITLE);
            }
            let mut encoded = serde_json::to_vec(&a).map_err(|_| bad("restore failed"))?;
            let wrote = s.own.write_new(RESTORE, &encoded, 0o600);
            wipe(&mut encoded);
            wrote.map_err(|_| bad("restore failed"))?;
            let name = folder.join(RESTORE).to_string_lossy().into_owned();
            let ok = timeout(
                super::super::lane::CLIENT_START,
                s.command(&["import", &name]).status(),
            )
            .await;
            let _ = s.own.remove_file(RESTORE);
            if !matches!(ok, Ok(Ok(st)) if st.success()) {
                return Err(bad("OpenCode could not restore its session"));
            }
            restored = Some(sid);
        }
        // OC1 (F65): OpenCode takes a free port itself (`--port 0`) and says which on its stdout once it
        // listens there; only that port is ever called. A port chosen here and let go could be taken by
        // anyone before OpenCode binds it, and would get the password and the turns.
        let mut serve = s.command(&["serve", "--hostname", "127.0.0.1", "--port", "0"]);
        serve.stdout(Stdio::piped());
        let mut child = serve.spawn().map_err(|_| bad("OpenCode did not start"))?;
        child
            .id()
            .into_iter()
            .for_each(app_platform::processes::expendable);
        let out = child.stdout.take();
        *s.child.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
        let Some(mut out) = out else {
            return Err(bad("OpenCode did not start"));
        };
        let deadline = Instant::now() + super::super::lane::CLIENT_START;
        let Ok(Some(port)) = timeout(super::super::lane::CLIENT_START, said_port(&mut out)).await
        else {
            return Err(bad("OpenCode did not say where it listens"));
        };
        // The rest of its output is read and let go: a full pipe never stops OpenCode.
        tokio::spawn(async move {
            let _ = tokio::io::copy(&mut out, &mut tokio::io::sink()).await;
        });
        s.address = format!("http://127.0.0.1:{port}");
        loop {
            if s.exited() || Instant::now() > deadline {
                return Err(bad("OpenCode exited before startup"));
            }
            sleep(Duration::from_millis(60)).await;
            if let Ok(Ok(b)) = timeout(
                Duration::from_secs(2),
                s.call(Method::GET, "/global/health", None),
            )
            .await
                && serde_json::from_slice::<Value>(&b).is_ok_and(|v| v["healthy"] == true)
            {
                // Healthy, from the port OpenCode holds: it must still be the one holding it.
                if s.exited() {
                    return Err(bad("OpenCode exited before startup"));
                }
                break;
            }
        }
        s.id = match restored {
            Some(id) => id,
            None => {
                let body = json!({"title": SESSION_TITLE, "permission": session_rules()});
                let raw = s.call(Method::POST, "/session", Some(body)).await?;
                let v: Value =
                    serde_json::from_slice(&raw).map_err(|_| bad("bad session reply"))?;
                v["id"].as_str().unwrap_or("").to_string()
            }
        };
        if !s.id.starts_with("ses_") {
            return Err(bad("OpenCode did not return a session"));
        }
        Ok(s)
    }

    /// Starts the child, restores the saved native session if a checkpoint exists,
    /// and commits an initial checkpoint when creating a new session.
    pub(super) async fn open(
        bin: &Path,
        _id: &str,
        m: ClientModel,
        a: &Checkpoints,
        work: &Dir,
        life: &watch::Receiver<bool>,
        tag: &str,
    ) -> Result<Self> {
        let previous = match a.read() {
            Ok(d) => Some(d),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(bad("private storage failed")),
        };
        let is_new = previous.is_none();
        let vault = VaultLine::open(&m.agent, None);
        let session = Self::launch(bin, m, previous, work, vault, tag).await?;
        session.unprimed.store(is_new, Ordering::SeqCst);
        if is_new {
            let mut snapshot = session.export().await?;
            if *life.borrow() {
                wipe(&mut snapshot);
                return Err(bad("OpenCode session cancelled"));
            }
            let saved = a.write(&snapshot);
            wipe(&mut snapshot);
            saved.map_err(|_| bad("private storage failed"))?;
        }
        Ok(session)
    }

    /// The model OpenCode names in its answer (F91); `None` when it names none.
    /// `system` is added to the system text of this message's requests and is no part of the conversation.
    pub(super) async fn prompt(
        &self,
        msg_id: &str,
        text: &str,
        system: Option<&str>,
    ) -> Result<Option<String>> {
        let mut body = json!({"messageID": msg_id, "parts": [{"type": "text", "text": text}]});
        if let Some(system) = system {
            body["system"] = json!(system);
        }
        let raw = self
            .call(
                Method::POST,
                &format!("/session/{}/message", self.id),
                Some(body),
            )
            .await?;
        let v: Value = serde_json::from_slice(&raw).map_err(|_| bad("bad message reply"))?;
        if !v["info"]["error"].is_null() {
            return Err(bad("the connected model could not complete the message"));
        }
        Ok(super::super::lane::runtime_facts::opencode_model(
            &v["info"],
        ))
    }

    /// Session info plus messages, in the shape `opencode import` restores.
    pub(super) async fn export(&self) -> Result<Vec<u8>> {
        if self.exited() {
            return Err(bad("OpenCode has exited"));
        }
        let info = self
            .call(Method::GET, &format!("/session/{}", self.id), None)
            .await?;
        let msgs = self
            .call(Method::GET, &format!("/session/{}/message", self.id), None)
            .await?;
        let info: Value = serde_json::from_slice(&info).map_err(|_| bad("bad session info"))?;
        let messages: Value = serde_json::from_slice(&msgs).map_err(|_| bad("bad messages"))?;
        let mut out = serde_json::to_vec(&json!({"info": info, "messages": messages}))
            .map_err(|_| bad("export failed"))?;
        if out.len() > ARCHIVE {
            wipe(&mut out);
            return Err(bad("archive too large"));
        }
        Ok(out)
    }

    /// The program as it is now; `None` once the server has stopped it.
    fn state(&self) -> Option<std::io::Result<Option<std::process::ExitStatus>>> {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        child.as_mut().map(|c| c.try_wait())
    }

    /// For the log: how the program ended, its signal or exit code, and that it is not the server that ended it.
    fn ending(&self) -> String {
        match self.state() {
            Some(Ok(Some(status))) => format!("ended, {status}"),
            Some(Ok(None)) => "still runs".into(),
            Some(Err(e)) => format!("unknown, {e}"),
            None => "stopped by the server".into(),
        }
    }

    pub(super) fn exited(&self) -> bool {
        !matches!(self.state(), Some(Ok(None)))
    }

    /// Values that must be scrubbed from any text shown to a user.
    pub(super) fn private_strings(&self) -> [&str; 3] {
        [self.password.as_str(), &self.folder, &self.address]
    }

    /// Whether this session was opened with no checkpoint and has had no prompt yet (true once).
    pub(super) fn take_unprimed(&self) -> bool {
        self.unprimed.swap(false, Ordering::SeqCst)
    }

    pub(super) fn mark_tmux_started(&self) {
        self.tmux_started.store(true, Ordering::SeqCst);
    }

    pub(super) fn clear_tmux_started(&self) {
        self.tmux_started.store(false, Ordering::SeqCst);
    }

    pub(super) fn has_tmux(&self) -> bool {
        self.tmux_started.load(Ordering::SeqCst)
            || terminal::PaneTarget::dir(self)
                .stat("tmux.sock")
                .is_ok_and(|s| !s.is_symlink())
    }

    /// Removes the session folder with everything in it (a link in it goes as a link). A short
    /// socket folder of its own goes when the session is dropped.
    fn remove_folder(&self) {
        let _ = self.work.remove_dir_all(&self.name);
    }

    /// The turn that began at `since` was stopped: what it started goes with its server.
    pub(super) fn end_started(&self, since: u64) {
        end_marked(since, None, |mark| mark == self.tag);
    }

    /// Signals `opencode serve` without waiting: it must start nothing more. [`Session::stop`] reaps it.
    pub(super) fn kill_serve(&self) {
        if let Some(c) = self
            .child
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            let _ = c.start_kill();
        }
    }

    pub(super) async fn stop(&self) {
        if self.has_tmux() {
            terminal::kill_server(self).await;
            self.clear_tmux_started();
        }
        let child = self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut c) = child {
            let _ = c.kill().await;
        }
        self.remove_folder();
    }

    pub(super) fn stop_sync(&self) {
        if self.has_tmux() {
            terminal::kill_server_sync(self);
            self.clear_tmux_started();
        }
        let child = self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut c) = child {
            let _ = c.start_kill();
            reap_child_sync(&mut c, Duration::from_millis(500));
        }
        self.remove_folder();
    }
}

/// What `opencode serve` says on its stdout once it listens (OC1): this, then the port.
const LISTENING: &str = "opencode server listening on http://127.0.0.1:";
/// The most of OpenCode's stdout read for that line.
const SAID_MAX: usize = 64 << 10;

/// The port of OpenCode's own line `opencode server listening on http://127.0.0.1:<port>` (its line end
/// aside), read strictly: the port plain digits, 1 to 65535, no leading zero; anything else is not it.
pub(super) fn listening_port(line: &str) -> Option<u16> {
    let digits = line
        .trim_end_matches(['\r', '\n'])
        .strip_prefix(LISTENING)?;
    if digits.is_empty()
        || digits.len() > 5
        || digits.starts_with('0')
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    digits.parse::<u16>().ok()
}

/// The port OpenCode says it listens on: the first whole line of its stdout that is its line, within
/// [`SAID_MAX`] bytes; none once its stdout ends (it exited) or past that.
async fn said_port(out: &mut ChildStdout) -> Option<u16> {
    let mut seen: Vec<u8> = Vec::new();
    let mut read = 0;
    let mut buf = [0u8; 4096];
    loop {
        while let Some(end) = seen.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = seen.drain(..=end).collect();
            if let Some(port) = std::str::from_utf8(&line).ok().and_then(listening_port) {
                return Some(port);
            }
        }
        let n = out.read(&mut buf).await.ok()?;
        read += n;
        if n == 0 || read > SAID_MAX {
            return None;
        }
        seen.extend_from_slice(&buf[..n]);
    }
}

/// The folder of a session's tmux socket for the session folder `own`: none of its own (the session
/// folder) while the whole socket path fits every platform ([`terminal::socket_fits`]), else a
/// fresh short temporary folder (a macOS `$TMPDIR` alone is 49 bytes). Only the socket and tmux's
/// own config go there.
pub(super) fn sockets_for(own: &Dir) -> std::io::Result<Option<TempDir>> {
    const SOCKET: usize = "/tmux.sock".len();
    if terminal::socket_fits(own, SOCKET) {
        return Ok(None);
    }
    let short = super::resources().temp_short("oc")?;
    if terminal::socket_fits(&short, SOCKET) {
        Ok(Some(short))
    } else {
        Err(std::io::ErrorKind::InvalidFilename.into())
    }
}

/// Exact parent match, completed assistant turns only, visible text only.
pub(super) fn archive_reply(data: &[u8], id: &str) -> std::result::Result<String, ReplyError> {
    let v: Value = serde_json::from_slice(data).map_err(|_| ReplyError::Missing)?;
    let mut out = String::new();
    for m in v["messages"].as_array().ok_or(ReplyError::Missing)? {
        let info = &m["info"];
        if info["role"] != "assistant" || info["parentID"] != id {
            continue;
        }
        if !info["error"].is_null() || info["time"]["completed"].as_i64().unwrap_or(0) <= 0 {
            return Err(ReplyError::Missing);
        }
        for p in m["parts"].as_array().into_iter().flatten() {
            let text = p["text"].as_str().unwrap_or("");
            if p["type"] == "text"
                && p["synthetic"] != true
                && p["ignored"] != true
                && !text.is_empty()
            {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(text);
            }
        }
    }
    let out = out.trim().to_string();
    if out.is_empty() {
        return Err(ReplyError::Missing);
    }
    if !reply_within_bounds(&out) {
        return Err(ReplyError::TooLarge);
    }
    Ok(out)
}

/// Checks address and model with an ephemeral session ("Reply OK."). Returns the
/// upstream status: 200 on success, 502 for local failures, 504 on timeout.
pub(super) async fn probe(
    bin: &Path,
    e: &Endpoint,
    upstream: impl Into<Upstream>,
    work: &Dir,
) -> u16 {
    let key = hex(8);
    let Ok(gw) = Gateway::start(upstream, e.clone(), &key).await else {
        return 502;
    };
    let (cancel, rx) = watch::channel(false);
    let run = async {
        let s = Session::launch(bin, gw.model_for("probe"), None, work, None, "")
            .await
            .ok()?;
        gw.begin(rx, None);
        let ok = s
            .prompt(&format!("msg_{}", hex(8)), "Reply OK.", None)
            .await
            .is_ok();
        let status = gw.end();
        s.stop().await;
        Some((ok, status))
    };
    let out = timeout(super::responses::PROBE_TIME, run).await;
    cancel.send_replace(true);
    gw.stop();
    match out {
        Ok(Some((true, s))) if (200..300).contains(&s) => 200,
        Ok(Some((_, s))) if s != 0 && !(200..300).contains(&s) => s,
        Ok(_) => 502,
        Err(_) => 504,
    }
}
