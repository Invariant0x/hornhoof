//! Official `opencode serve` child in a private temporary directory.
//! The child sees only the gateway token, never the upstream key.
//! Dropping a Session kills the process and removes the directory, so
//! cancel, failure and timeout all clean up the same way.
use super::endpoint::{Endpoint, Protocol};
use super::filters::{ARCHIVE, Secret, reply_within_bounds, wipe};
use super::gateway::{ClientModel, Gateway, Upstream};
use super::store::Checkpoints;
use super::terminal;
use rand_core::{OsRng, RngCore};
use reqwest::{Client, Method, redirect::Policy};
use serde_json::{Map, Value, json};
use std::{
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    process::{Child, Command},
    sync::watch,
    time::{sleep, timeout},
};

pub(super) type Result<T> = std::result::Result<T, String>;

/// Finite context and output token budgets for custom/local models in opencode.json.
/// Output budget fits structured 8-role UTF-8 proposals without runaway generation;
/// context budget prevents uncontrolled KV/context growth on local models.
pub(super) const MODEL_CONTEXT_TOKENS: u32 = 32_768;
pub(super) const MODEL_OUTPUT_TOKENS: u32 = 8_192;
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

fn hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    OsRng.fill_bytes(&mut b);
    let out = b.iter().map(|x| format!("{x:02x}")).collect();
    wipe(&mut b);
    out
}

fn private_file(p: &Path, d: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(p)?;
    f.write_all(d)
}

fn deny_rules() -> Value {
    json!([{"permission":"*","pattern":"*","action":"deny"}])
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
            "limit": {
                "context": MODEL_CONTEXT_TOKENS,
                "output": MODEL_OUTPUT_TOKENS,
            },
        }),
    );
    json!({
        "model": model, "small_model": model,
        "enabled_providers": ["project"], "default_agent": "orchestrator",
        "share": "disabled", "autoupdate": false,
        "permission": {"*": "deny"}, "mcp": {},
        "provider": {"project": {"npm": sdk, "name": "Project",
            "options": {"baseURL": m.url, "apiKey": m.key}, "models": models}},
        "agent": {"orchestrator": {"mode": "primary", "tools": {"*": false}, "permission": {"*": "deny"},
            "prompt": "Help the owner discuss their aim. Draft a structured plan only when explicitly asked. Reply in the language of the user's message first."}}
    })
}

pub(super) struct Session {
    pub(super) bin: PathBuf,
    pub(super) id: String,
    pub(super) address: String,
    pub(super) folder: String,
    password: Secret,
    http: Client,
    child: Mutex<Option<Child>>,
    tmux_started: AtomicBool,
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
    fn dir(&self) -> &Path {
        Path::new(&self.folder)
    }

    fn cwd(&self) -> PathBuf {
        let ws = Path::new(&self.folder).join("workspace");
        if ws.is_dir() {
            ws
        } else {
            PathBuf::from(&self.folder)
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

    // The TUI comes up with the lane; viewing never starts it.
    fn viewer_starts(&self) -> bool {
        false
    }
}

impl Session {
    /// Minimal allowlisted environment shared with the read-only tmux attach command.
    pub(super) fn terminal_context(&self) -> Vec<(String, String)> {
        let f = &self.folder;
        [
            ("HOME", f.as_str()),
            ("TMPDIR", f.as_str()),
            ("XDG_CONFIG_HOME", f.as_str()),
            ("XDG_DATA_HOME", f.as_str()),
            ("XDG_CACHE_HOME", f.as_str()),
            ("XDG_STATE_HOME", f.as_str()),
            ("PATH", "/usr/bin:/bin"),
            ("TERM", "xterm-256color"),
            ("LANG", "C.UTF-8"),
            ("COLORTERM", "truecolor"),
            ("OPENCODE_SERVER_PASSWORD", self.password.as_str()),
            ("OPENCODE_DISABLE_MODELS_FETCH", "1"),
            ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
            ("OPENCODE_DISABLE_DEFAULT_PLUGINS", "1"),
            ("OPENCODE_DISABLE_LSP_DOWNLOAD", "1"),
            ("npm_config_offline", "true"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
    }

    /// Allowlisted environment for `opencode serve` and `opencode import`.
    fn serve_context(&self) -> Vec<(String, String)> {
        let mut v = self.terminal_context();
        v.push((
            "OPENCODE_CONFIG".into(),
            format!("{}/opencode.json", self.folder),
        ));
        v
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.bin);
        c.args(args)
            .current_dir(format!("{}/workspace", self.folder))
            .env_clear()
            .envs(self.serve_context())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        c
    }

    /// Only the password-protected loopback process is called: no proxy, no redirects.
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Vec<u8>> {
        let mut r = self
            .http
            .request(method, format!("{}{}", self.address, path))
            .basic_auth("opencode", Some(self.password.as_str()));
        if let Some(b) = body {
            r = r.json(&b);
        }
        let mut res = r.send().await.map_err(|_| bad("OpenCode is unreachable"))?;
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
        work: &Path,
    ) -> Result<Self> {
        let http = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .pool_max_idle_per_host(0)
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| bad("http client failed"))?;
        let folder = work.join(format!("oc-{}", hex(6)));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&folder)
            .map_err(|_| bad("private directory failed"))?;
        // From here on Drop owns cleanup of the process and the directory.
        let mut s = Session {
            bin: bin.to_path_buf(),
            id: String::new(),
            address: String::new(),
            folder: folder.to_string_lossy().into_owned(),
            password: Secret::new(hex(24)),
            http,
            child: Mutex::new(None),
            tmux_started: AtomicBool::new(false),
        };
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(folder.join("workspace"))
            .map_err(|_| bad("workspace failed"))?;
        let mut cfg = serde_json::to_vec(&config(&m)).map_err(|_| bad("config failed"))?;
        let wrote = private_file(&folder.join("opencode.json"), &cfg);
        wipe(&mut cfg);
        wrote.map_err(|_| bad("config failed"))?;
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
            a["info"]["permission"] = deny_rules();
            if a["info"]["title"].as_str() == Some(m.agent.as_str()) {
                a["info"]["title"] = json!(SESSION_TITLE);
            }
            let file = folder.join("restore.json");
            let mut encoded = serde_json::to_vec(&a).map_err(|_| bad("restore failed"))?;
            let wrote = private_file(&file, &encoded);
            wipe(&mut encoded);
            wrote.map_err(|_| bad("restore failed"))?;
            let name = file.to_string_lossy().into_owned();
            let ok = timeout(
                Duration::from_secs(30),
                s.command(&["import", &name]).status(),
            )
            .await;
            let _ = std::fs::remove_file(&file);
            if !matches!(ok, Ok(Ok(st)) if st.success()) {
                return Err(bad("OpenCode could not restore its session"));
            }
            restored = Some(sid);
        }
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(|_| bad("no free port"))?
            .port();
        s.address = format!("http://127.0.0.1:{port}");
        let p = port.to_string();
        let child = s
            .command(&["serve", "--hostname", "127.0.0.1", "--port", &p])
            .spawn()
            .map_err(|_| bad("OpenCode did not start"))?;
        *s.child.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
        let deadline = Instant::now() + Duration::from_secs(45);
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
                break;
            }
        }
        s.id = match restored {
            Some(id) => id,
            None => {
                let body = json!({"title": SESSION_TITLE, "permission": deny_rules()});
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
        work: &Path,
        life: &watch::Receiver<bool>,
    ) -> Result<Self> {
        let previous = match a.read() {
            Ok(d) => Some(d),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(bad("private storage failed")),
        };
        let is_new = previous.is_none();
        let session = Self::launch(bin, m, previous, work).await?;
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

    pub(super) async fn prompt(&self, msg_id: &str, text: &str) -> Result<()> {
        let body = json!({"messageID": msg_id, "parts": [{"type": "text", "text": text}]});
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
        Ok(())
    }

    pub(super) async fn abort(&self) -> Result<()> {
        self.call(Method::POST, &format!("/session/{}/abort", self.id), None)
            .await
            .map(drop)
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

    pub(super) fn exited(&self) -> bool {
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

    /// Values that must be scrubbed from any text shown to a user.
    pub(super) fn private_strings(&self) -> [&str; 3] {
        [self.password.as_str(), &self.folder, &self.address]
    }

    pub(super) fn mark_tmux_started(&self) {
        self.tmux_started.store(true, Ordering::SeqCst);
    }

    pub(super) fn clear_tmux_started(&self) {
        self.tmux_started.store(false, Ordering::SeqCst);
    }

    pub(super) fn has_tmux(&self) -> bool {
        self.tmux_started.load(Ordering::SeqCst)
            || std::fs::symlink_metadata(Path::new(&self.folder).join("tmux.sock"))
                .is_ok_and(|m| !m.file_type().is_symlink())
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
        let _ = std::fs::remove_dir_all(&self.folder);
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
        let _ = std::fs::remove_dir_all(&self.folder);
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
    work: &Path,
) -> u16 {
    let key = hex(8);
    let Ok(gw) = Gateway::start(upstream, e.clone(), &key).await else {
        return 502;
    };
    let (cancel, rx) = watch::channel(false);
    let run = async {
        let s = Session::launch(bin, gw.model_for("probe"), None, work)
            .await
            .ok()?;
        gw.begin(rx, None);
        let ok = s
            .prompt(&format!("msg_{}", hex(8)), "Reply OK.")
            .await
            .is_ok();
        let status = gw.end();
        s.stop().await;
        Some((ok, status))
    };
    let out = timeout(Duration::from_secs(60), run).await;
    cancel.send_replace(true);
    gw.stop();
    match out {
        Ok(Some((true, s))) if (200..300).contains(&s) => 200,
        Ok(Some((_, s))) if s != 0 && !(200..300).contains(&s) => s,
        Ok(_) => 502,
        Err(_) => 504,
    }
}
