//! Native TUI lanes (F66). One lane per (profile, employee, kind): the CLI's own interactive
//! TUI runs in a tmux session on the lane's private socket and *the same process* does the
//! work. A work message is pasted into that TUI; the answer and its end are read from the
//! CLI's own session journal, never asked from the model again. Viewing (see
//! `runtime/terminal.rs`) only attaches read-only to the same tmux session.
use super::{
    profiles::Target,
    runtime::{
        filters::Redactor,
        terminal::{self, PaneTarget},
    },
    session::private_dir,
};
use app_core::{
    activity::{self, Source, State},
    pause,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(super) const COLS: u16 = 120;
pub(super) const ROWS: u16 = 36;
const MISSING: &str = "Claude Code CLI недоступен";
const FAILED: &str = "Claude не вернул ответ";
const LIMIT: &str = "Временно исчерпан лимит Claude";
const BUSY: &str = "Операция уже выполняется, повторите позже";
const PAUSED: &str = "Операция приостановлена";
/// The CLI must show the pasted message in its journal within this time, or the paste was not taken.
const ACCEPT: Duration = Duration::from_secs(45);
/// A whole reply.
const TURN: Duration = Duration::from_secs(900);
/// With no final marker in the journal, a text block that stays last this long ends the reply.
const QUIET: Duration = Duration::from_secs(8);
/// The first screen of the CLI must appear within this time.
const READY: Duration = Duration::from_secs(45);
/// ... and stand unchanged this long before the lane takes work.
const STILL: Duration = Duration::from_millis(700);
const POLL: Duration = Duration::from_millis(150);
const SETTLE: Duration = Duration::from_millis(300);
const KIMI_AGENT: &str = "---\nname: hornhoof-chat\ndescription: Text response only\ntools: []\nsubagents: []\n---\nReply without tools. Never run a shell or open files.";
const CAP: usize = 4 * 1024 * 1024;
const LANES: usize = 64;

/// Which CLI the lane runs; decides the command line, the first-start dialogs and the journal format.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Cli {
    Claude,
    Kimi,
    Antigravity,
}

impl Cli {
    pub(super) fn of(kind: &str) -> Option<Self> {
        match kind {
            "claude" => Some(Cli::Claude),
            "kimi" => Some(Cli::Kimi),
            "antigravity" => Some(Cli::Antigravity),
            _ => None,
        }
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Kimi => "kimi",
            Cli::Antigravity => "antigravity",
        }
    }
    /// Screen text that means the CLI cannot work here (not signed in).
    fn unavailable(self) -> &'static [&'static str] {
        match self {
            Cli::Claude => &["Select login method", "Choose the text style"],
            Cli::Kimi => &["run /login or /provider", "not set, run /login"],
            Cli::Antigravity => &["not signed in", "Select login method"],
        }
    }
    /// Dialogs the lane answers with Enter on the default (accept the empty work folder).
    fn accept(self) -> &'static [&'static str] {
        match self {
            Cli::Kimi => &["Trust this project?"],
            _ => &[],
        }
    }
}

enum Ready {
    Yes,
    No,
    /// The CLI shows its sign-in screen: it is not usable on this machine.
    Unavailable,
}

/// One journal record as the lane needs it.
#[derive(Debug, PartialEq)]
pub(super) enum Record {
    /// A message of the person (a pasted work message). Tool results and meta lines are not.
    User,
    Assistant {
        /// Text blocks only; thinking and tool calls are never shown.
        text: String,
        message: Option<String>,
        /// `end_turn`, `max_tokens`, ... Absent while the reply is still being written.
        stop: Option<String>,
        /// The CLI wrote this as its own error line (rate limit, API error).
        error: bool,
    },
}

/// Parses one line of Claude Code's session journal
/// (`$CLAUDE_CONFIG_DIR/projects/<cwd>/<session-id>.jsonl`).
/// Verified against real Claude Code: no (the real CLI cannot be run here); written from the
/// documented journal shape and covered by the stand-in tests.
pub(super) fn claude_record(line: &str) -> Option<Record> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v["isSidechain"] == true {
        return None;
    }
    let blocks = |content: &Value| -> (String, bool) {
        match content {
            Value::String(s) => (s.clone(), false),
            Value::Array(list) => {
                let mut text = String::new();
                let mut other = false;
                for b in list {
                    match b["type"].as_str() {
                        Some("text") => text.push_str(b["text"].as_str().unwrap_or_default()),
                        Some("tool_result") => other = true,
                        _ => {}
                    }
                }
                (text, other)
            }
            _ => (String::new(), false),
        }
    };
    match v["type"].as_str()? {
        "user" => {
            if v["isMeta"] == true || v["toolUseResult"].is_object() {
                return None;
            }
            let (_, tool) = blocks(&v["message"]["content"]);
            (!tool).then_some(Record::User)
        }
        "assistant" => {
            let m = &v["message"];
            let (text, _) = blocks(&m["content"]);
            Some(Record::Assistant {
                text,
                message: m["id"].as_str().map(str::to_owned),
                stop: m["stop_reason"].as_str().map(str::to_owned),
                error: v["isApiErrorMessage"] == true || v["error"].is_string(),
            })
        }
        _ => None,
    }
}

/// Parses one line of Kimi Code's `wire.jsonl` (`<home>/sessions/**/agents/main/wire.jsonl`).
/// Format taken from the CLI's own code and its context-recovery note: `context.append_message`
/// carries the person's messages, `context.append_loop_event` carries `step.begin`,
/// `content.part` (text or think), `tool.call`, `tool.result` and `step.end` with a
/// `finishReason`. Verified against a live session: no.
pub(super) fn kimi_record(line: &str) -> Option<Record> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        "context.append_message" => (v["message"]["role"] == "user").then_some(Record::User),
        "context.append_loop_event" => {
            let e = &v["event"];
            match e["type"].as_str()? {
                "content.part" if e["part"]["type"] == "text" => Some(Record::Assistant {
                    text: e["part"]["text"].as_str().unwrap_or_default().to_owned(),
                    message: e["stepUuid"].as_str().map(str::to_owned),
                    stop: None,
                    error: false,
                }),
                "step.end" => {
                    let reason = e["finishReason"].as_str().unwrap_or("end_turn");
                    Some(Record::Assistant {
                        text: String::new(),
                        message: e["uuid"].as_str().map(str::to_owned),
                        stop: Some(reason.to_owned()),
                        error: matches!(reason, "error" | "interrupted"),
                    })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Parses one line of an Antigravity conversation journal, read as JSON lines with a role or
/// type of user and assistant/model and a text or content field. The real format of its
/// conversation store is not known: this adapter is a stand-in shape, covered by a stand-in
/// test only, and stays marked as not verified.
pub(super) fn antigravity_record(line: &str) -> Option<Record> {
    let v: Value = serde_json::from_str(line).ok()?;
    let role = v["role"].as_str().or(v["type"].as_str())?;
    let text = ["text", "content"]
        .iter()
        .find_map(|k| v[*k].as_str().or(v["message"][*k].as_str()))
        .unwrap_or_default()
        .to_owned();
    match role {
        "user" => Some(Record::User),
        "assistant" | "model" => Some(Record::Assistant {
            text,
            message: v["id"].as_str().map(str::to_owned),
            stop: v["stop_reason"]
                .as_str()
                .or(v["finish_reason"].as_str())
                .map(str::to_owned)
                .or_else(|| (v["done"] == true).then(|| "end_turn".to_owned())),
            error: v["error"].is_string(),
        }),
        _ => None,
    }
}

/// Where a reply stands after the records read so far.
#[derive(Debug, PartialEq)]
pub(super) enum Progress {
    /// The pasted message is not in the journal yet.
    Waiting,
    Writing {
        text: String,
        /// A text block was seen and nothing followed it yet.
        tail_is_text: bool,
    },
    Done(Result<String, &'static str>),
}

/// Folds the records after our paste into a reply. A reply is complete when an assistant
/// record carries a final `stop_reason` (anything but `tool_use`).
pub(super) fn fold(records: &[Record]) -> Progress {
    let Some(first) = records.iter().position(|r| *r == Record::User) else {
        return Progress::Waiting;
    };
    let mut parts: Vec<(Option<String>, String)> = Vec::new();
    let mut tail_is_text = false;
    for r in &records[first + 1..] {
        let Record::Assistant {
            text,
            message,
            stop,
            error,
        } = r
        else {
            continue;
        };
        if *error {
            let lower = text.to_lowercase();
            let limit = ["limit", "429", "overloaded", "quota"]
                .iter()
                .any(|k| lower.contains(k));
            return Progress::Done(Err(if limit { LIMIT } else { FAILED }));
        }
        if !text.trim().is_empty() {
            // One API message may be written as several lines; the same text twice is one text.
            let seen = parts.iter().any(|(m, t)| m == message && t == text);
            if !seen {
                parts.push((message.clone(), text.clone()));
            }
            tail_is_text = true;
        } else if stop.is_none() {
            tail_is_text = false;
        }
        if matches!(stop.as_deref(), Some(s) if s != "tool_use") {
            let answer = parts
                .iter()
                .map(|(_, t)| t.trim())
                .collect::<Vec<_>>()
                .join("\n\n");
            return Progress::Done(if answer.is_empty() {
                Err(FAILED)
            } else {
                Ok(answer)
            });
        }
    }
    Progress::Writing {
        text: parts
            .iter()
            .map(|(_, t)| t.trim())
            .collect::<Vec<_>>()
            .join("\n\n"),
        tail_is_text,
    }
}

/// Everything a lane needs to start; built by the caller from the profile and the request.
pub(super) struct Spec {
    pub cli: Cli,
    pub bin: PathBuf,
    /// Arguments before the lane's own (Kimi: the script that node runs).
    pub lead: Vec<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub(super) struct NativeLane {
    cli: Cli,
    /// The employee, for the operations watch.
    agent: String,
    dir: PathBuf,
    work: PathBuf,
    home: PathBuf,
    bin: PathBuf,
    lead: Vec<String>,
    session: String,
    model: Option<String>,
    effort: Option<String>,
    redactor: Redactor,
    started: AtomicBool,
    revoked: AtomicBool,
    busy: AtomicBool,
    /// Offset of a reply that was started and abandoned; a new message waits until it ends.
    abandoned: Mutex<Option<u64>>,
    turn: tokio::sync::Mutex<()>,
    last: Mutex<Instant>,
    journal: Mutex<Option<PathBuf>>,
    /// The start of the message being asked, to find a journal that is named by the CLI itself.
    needle: Mutex<Option<String>>,
    since: std::time::SystemTime,
    /// Turns true when the lane ends, so every viewer of it stops.
    life: tokio::sync::watch::Sender<bool>,
}

fn uuid() -> String {
    use rand_core::{OsRng, RngCore};
    let mut b = [0u8; 16];
    OsRng.fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

fn short(profile: &str, agent: &str, cli: Cli) -> String {
    use ring::digest::{SHA256, digest};
    let d = digest(
        &SHA256,
        format!("{profile}\0{agent}\0{}", cli.name()).as_bytes(),
    );
    d.as_ref()[..6].iter().map(|b| format!("{b:02x}")).collect()
}

impl PaneTarget for NativeLane {
    fn dir(&self) -> &Path {
        &self.dir
    }
    fn cwd(&self) -> PathBuf {
        self.work.clone()
    }
    fn env(&self) -> Vec<(String, String)> {
        let home = self.home.to_string_lossy().into_owned();
        let mut v: Vec<(&str, String)> = vec![
            ("HOME", home.clone()),
            ("TMPDIR", self.work.to_string_lossy().into_owned()),
            ("PATH", "/usr/local/bin:/usr/bin:/bin".into()),
            ("TERM", "xterm-256color".into()),
            ("COLORTERM", "truecolor".into()),
            ("LANG", "C.UTF-8".into()),
            ("BROWSER", "/usr/bin/false".into()),
        ];
        match self.cli {
            Cli::Claude => {
                v.push(("CLAUDE_CONFIG_DIR", home));
                v.push(("DISABLE_AUTOUPDATER", "1".into()));
                v.push(("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()));
            }
            Cli::Kimi => {
                v.push(("KIMI_CODE_HOME", home));
                // The `node` that runs the CLI lives beside its binary.
                if let Some(dir) = self.bin.parent() {
                    v.retain(|(k, _)| *k != "PATH");
                    v.push(("PATH", format!("{}:/usr/bin:/bin", dir.display())));
                }
            }
            Cli::Antigravity => {
                v.push(("AGY_CLI_DISABLE_AUTO_UPDATE", "true".into()));
            }
        }
        v.into_iter().map(|(k, x)| (k.to_owned(), x)).collect()
    }
    fn command(&self) -> (PathBuf, Vec<String>) {
        let mut a: Vec<String> = self.lead.clone();
        match self.cli {
            Cli::Kimi => {
                a.push("--plan".into());
                if let Some(m) = &self.model {
                    a.extend(["-m".into(), m.clone()]);
                }
                a.extend([
                    "--agent-file".into(),
                    self.work.join("chat.md").to_string_lossy().into_owned(),
                    "--skills-dir".into(),
                    self.work.join("empty").to_string_lossy().into_owned(),
                ]);
            }
            Cli::Antigravity => {
                a.extend(["--mode".into(), "plan".into(), "--sandbox".into()]);
                if let Some(m) = &self.model {
                    a.extend(["--model".into(), m.clone()]);
                }
                if let Some(e) = &self.effort {
                    a.extend(["--effort".into(), e.clone()]);
                }
            }
            Cli::Claude => {
                for x in [
                    "--session-id",
                    self.session.as_str(),
                    "--permission-mode",
                    "plan",
                    "--tools",
                    "",
                    "--disallowedTools",
                    "mcp__*",
                    "--strict-mcp-config",
                    "--mcp-config",
                    r#"{"mcpServers":{}}"#,
                    "--restricted",
                    "--disable-slash-commands",
                    "--no-chrome",
                    "--settings",
                    r#"{"disableAllHooks":true,"autoMemoryEnabled":false}"#,
                ] {
                    a.push(x.to_owned());
                }
                if let Some(m) = &self.model {
                    a.extend(["--model".into(), m.clone()]);
                }
                if let Some(e) = &self.effort {
                    a.extend(["--effort".into(), e.clone()]);
                }
            }
        }
        (self.bin.clone(), a)
    }
    fn mark_tmux_started(&self) {
        self.started.store(true, Ordering::SeqCst);
    }
    fn term(&self) -> &str {
        "xterm-256color"
    }
    fn viewer_starts(&self) -> bool {
        false
    }
}

impl Drop for NativeLane {
    fn drop(&mut self) {
        if self.started.load(Ordering::SeqCst) {
            terminal::kill_server_sync(self);
        }
    }
}

/// Marks the profile's config as set up for the interactive TUI: onboarding done and this
/// lane's empty work folder trusted, so no dialog stands between the TUI and the first paste.
/// Other keys of the file are kept. Verified on real Claude Code: no.
fn prepare_claude_config(home: &Path, work: &Path) -> Result<(), String> {
    let path = home.join(".claude.json");
    let mut doc = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    let obj = doc.as_object_mut().ok_or(FAILED)?;
    obj.insert("hasCompletedOnboarding".into(), true.into());
    obj.entry("theme").or_insert_with(|| "dark".into());
    let projects = obj
        .entry("projects")
        .or_insert_with(|| serde_json::json!({}));
    if !projects.is_object() {
        *projects = serde_json::json!({});
    }
    // The CLI trusts the folder it finds itself in, which is the real path (macOS: /var is /private/var).
    let key = std::fs::canonicalize(work)
        .unwrap_or_else(|_| work.to_path_buf())
        .to_string_lossy()
        .into_owned();
    let entry = projects
        .as_object_mut()
        .ok_or(FAILED)?
        .entry(key)
        .or_insert_with(|| serde_json::json!({}));
    if let Some(e) = entry.as_object_mut() {
        e.insert("hasTrustDialogAccepted".into(), true.into());
    }
    let tmp = home.join(".claude.json.hornhoof");
    let bytes = serde_json::to_vec(&doc).map_err(|_| FAILED)?;
    let _ = std::fs::remove_file(&tmp);
    // Created private from the first byte; the profile's config can hold tokens.
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| std::io::Write::write_all(&mut f, &bytes))
        .map_err(|_| FAILED)?;
    std::fs::rename(&tmp, &path).map_err(|_| FAILED.to_owned())
}

impl NativeLane {
    pub(super) fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }
    pub(super) fn effort(&self) -> Option<&str> {
        self.effort.as_deref()
    }
    #[cfg(test)]
    pub(super) fn session(&self) -> &str {
        &self.session
    }
    pub(super) fn life(&self) -> tokio::sync::watch::Receiver<bool> {
        self.life.subscribe()
    }
    pub(super) fn busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }
    pub(super) fn revoked(&self) -> bool {
        self.revoked.load(Ordering::SeqCst)
    }
    pub(super) fn redactor(&self) -> Redactor {
        self.redactor.clone()
    }
    pub(super) fn idle_for(&self) -> Duration {
        self.last.lock().map(|t| t.elapsed()).unwrap_or_default()
    }
    fn touch(&self) {
        if let Ok(mut t) = self.last.lock() {
            *t = Instant::now();
        }
    }

    /// Starts the CLI's TUI in a fresh tmux session on the lane's private socket. Any older
    /// tmux server left on that socket (an earlier run of this server) is closed first, so the
    /// lane is always exactly one process with one session id.
    async fn start(
        profile: &str,
        agent: &str,
        target: &Target,
        spec: Spec,
    ) -> Result<Arc<Self>, String> {
        if !spec.bin.is_absolute() || !spec.bin.is_file() {
            return Err(MISSING.into());
        }
        let root = std::env::temp_dir().join("hornhoof-lanes");
        private_dir(&root)?;
        let dir = root.join(short(profile, agent, spec.cli));
        private_dir(&dir)?;
        let work = dir.join("work");
        private_dir(&work)?;
        private_dir(&target.home)?;
        match spec.cli {
            Cli::Claude => prepare_claude_config(&target.home, &work)?,
            Cli::Kimi => {
                // A text-only agent and an empty skills folder, as the earlier one-shot run used.
                std::fs::write(work.join("chat.md"), KIMI_AGENT).map_err(|_| FAILED)?;
                private_dir(&work.join("empty"))?;
            }
            Cli::Antigravity => {}
        }
        let redactor = Redactor::with_token_scrub(&[
            &dir.to_string_lossy(),
            &work.to_string_lossy(),
            &target.home.to_string_lossy(),
        ]);
        let lane = Arc::new(NativeLane {
            cli: spec.cli,
            agent: agent.to_owned(),
            dir: dir.clone(),
            work,
            home: target.home.clone(),
            bin: spec.bin,
            lead: spec.lead,
            session: uuid(),
            model: spec.model,
            effort: spec.effort,
            redactor,
            started: AtomicBool::new(false),
            revoked: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            abandoned: Mutex::new(None),
            turn: tokio::sync::Mutex::new(()),
            last: Mutex::new(Instant::now()),
            journal: Mutex::new(None),
            needle: Mutex::new(None),
            since: std::time::SystemTime::now(),
            life: tokio::sync::watch::channel(false).0,
        });
        terminal::kill_server(lane.as_ref()).await;
        terminal::start(lane.as_ref(), COLS, ROWS)
            .await
            .map_err(|_| MISSING.to_string())?;
        match lane.wait_ready().await {
            Ready::Yes => {}
            Ready::Unavailable | Ready::No => {
                lane.stop().await;
                return Err(MISSING.into());
            }
        }
        Ok(lane)
    }

    /// The TUI takes input once its first screen is drawn and stops changing. Pasting earlier
    /// would go to a terminal that is not reading yet. A trust question about the empty work
    /// folder is answered with Enter; a sign-in screen means the CLI cannot work here.
    async fn wait_ready(&self) -> Ready {
        let deadline = Instant::now() + READY;
        let mut last = String::new();
        let mut since = Instant::now();
        let mut answered = false;
        while Instant::now() < deadline {
            if !terminal::session_alive(self).await {
                return Ready::No;
            }
            let screen =
                terminal::run(self, &["capture-pane", "-p", "-t", terminal::SESSION], None)
                    .await
                    .map(|b| String::from_utf8_lossy(&b).trim().to_owned())
                    .unwrap_or_default();
            if self.cli.unavailable().iter().any(|m| screen.contains(m)) {
                return Ready::Unavailable;
            }
            if !answered && self.cli.accept().iter().any(|m| screen.contains(m)) {
                answered = true;
                let _ = terminal::run(self, &["send-keys", "-t", terminal::SESSION, "Enter"], None)
                    .await;
                last.clear();
                since = Instant::now();
            } else if screen != last {
                last = screen;
                since = Instant::now();
            } else if !last.is_empty() && since.elapsed() >= STILL {
                return Ready::Yes;
            }
            tokio::time::sleep(POLL).await;
        }
        Ready::No
    }

    #[cfg(test)]
    /// Process id of the CLI in the lane's pane (what a viewer sees, and what does the work).
    pub(super) async fn pid(&self) -> Option<u32> {
        let out = terminal::run(
            self,
            &[
                "display-message",
                "-p",
                "-t",
                terminal::SESSION,
                "#{pane_pid}",
            ],
            None,
        )
        .await?;
        String::from_utf8_lossy(&out).trim().parse().ok()
    }

    pub(super) async fn alive(&self) -> bool {
        !self.revoked() && terminal::session_alive(self).await
    }

    /// Closes the lane: the CLI process and its tmux server end. Work in flight is lost.
    pub(super) async fn stop(&self) {
        self.revoked.store(true, Ordering::SeqCst);
        self.life.send_replace(true);
        terminal::kill_server(self).await;
    }

    fn journal_path(&self) -> Option<PathBuf> {
        if let Some(p) = self.journal.lock().ok()?.clone() {
            return Some(p);
        }
        let found = match self.cli {
            // The folder name is the CLI's own encoding of its working directory: look the
            // session id up instead of re-deriving that encoding.
            Cli::Claude => {
                let name = format!("{}.jsonl", self.session);
                std::fs::read_dir(self.home.join("projects"))
                    .ok()?
                    .filter_map(Result::ok)
                    .map(|d| d.path().join(&name))
                    .find(|p| p.is_file())?
            }
            // These CLIs name their own session: it is the new journal that holds our message.
            Cli::Kimi => self.locate("sessions", Some("wire.jsonl"))?,
            Cli::Antigravity => self.locate(".gemini/antigravity-cli", None)?,
        };
        *self.journal.lock().ok()? = Some(found.clone());
        Some(found)
    }

    /// A `.jsonl` file under `root` written since the lane started that holds the message being
    /// asked (its first line, as JSON text).
    fn locate(&self, root: &str, name: Option<&str>) -> Option<PathBuf> {
        let needle = self.needle.lock().ok()?.clone()?;
        let mut stack = vec![(self.home.join(root), 0u8)];
        while let Some((dir, depth)) = stack.pop() {
            for entry in std::fs::read_dir(&dir).ok()?.filter_map(Result::ok) {
                let path = entry.path();
                let meta = entry.metadata().ok()?;
                if meta.is_dir() && depth < 8 {
                    stack.push((path, depth + 1));
                } else if meta.is_file()
                    && path.extension().is_some_and(|e| e == "jsonl")
                    && name.is_none_or(|n| path.file_name().is_some_and(|f| f == n))
                    && meta.modified().is_ok_and(|m| m >= self.since)
                    && meta.len() < CAP as u64
                    && std::fs::read_to_string(&path).is_ok_and(|t| t.contains(&needle))
                {
                    return Some(path);
                }
            }
        }
        None
    }

    fn journal_len(&self) -> u64 {
        self.journal_path()
            .and_then(|p| std::fs::metadata(p).ok())
            .map_or(0, |m| m.len())
    }

    /// Complete records after `from` and the offset after the last complete line.
    fn read_from(&self, from: u64) -> (Vec<Record>, u64) {
        let Some(path) = self.journal_path() else {
            return (vec![], from);
        };
        let Ok(mut f) = std::fs::File::open(path) else {
            return (vec![], from);
        };
        if f.seek(SeekFrom::Start(from)).is_err() {
            return (vec![], from);
        }
        let mut buf = Vec::new();
        if f.take(CAP as u64).read_to_end(&mut buf).is_err() {
            return (vec![], from);
        }
        let Some(end) = buf.iter().rposition(|b| *b == b'\n') else {
            return (vec![], from);
        };
        let records = buf[..end]
            .split(|b| *b == b'\n')
            .filter_map(|l| std::str::from_utf8(l).ok())
            .filter_map(|l| match self.cli {
                Cli::Claude => claude_record(l),
                Cli::Kimi => kimi_record(l),
                Cli::Antigravity => antigravity_record(l),
            })
            .collect();
        (records, from + end as u64 + 1)
    }

    /// Waits until a reply that an earlier request abandoned has ended in the journal.
    async fn settle(&self) -> Result<(), String> {
        let Some(from) = *self.abandoned.lock().map_err(|_| FAILED)? else {
            return Ok(());
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let (records, _) = self.read_from(from);
            let ended = records.iter().any(|r| {
                matches!(r, Record::Assistant { stop: Some(s), .. } if s != "tool_use")
                    || matches!(r, Record::Assistant { error: true, .. })
            });
            if ended {
                *self.abandoned.lock().map_err(|_| FAILED)? = None;
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(BUSY.into());
            }
            tokio::time::sleep(POLL).await;
        }
    }

    async fn paste(&self, text: &str) -> Result<(), String> {
        let buffer = format!("hh-{}", &self.session[..8]);
        let ok = terminal::run(
            self,
            &["load-buffer", "-b", &buffer, "-"],
            Some(text.as_bytes()),
        )
        .await
        .is_some();
        // -p: bracketed paste, so the TUI takes newlines as text; -r: keep them as line feeds (tmux
        // would turn them into carriage returns); -d: drop the buffer afterwards.
        let ok = ok
            && terminal::run(
                self,
                &[
                    "paste-buffer",
                    "-p",
                    "-r",
                    "-d",
                    "-b",
                    &buffer,
                    "-t",
                    terminal::SESSION,
                ],
                None,
            )
            .await
            .is_some();
        if !ok {
            return Err(FAILED.into());
        }
        tokio::time::sleep(SETTLE).await;
        terminal::run(self, &["send-keys", "-t", terminal::SESSION, "Enter"], None)
            .await
            .map(|_| ())
            .ok_or_else(|| FAILED.to_owned())
    }

    /// Hands one work message to the TUI and returns the reply the CLI wrote to its journal.
    /// The model is asked once, by the lane's own CLI; nothing here re-asks it.
    pub(super) async fn ask(&self, text: &str) -> Result<String, String> {
        let result = self.turn_of(text).await;
        // The operations watch hears of a turn that failed, and of one that worked again. A busy
        // lane and a pause are neither.
        match &result {
            Ok(_) => activity::report(Source::Terminal, &self.agent, State::Recovered),
            Err(e) if e == BUSY || e == PAUSED => {}
            Err(_) => activity::report(Source::Terminal, &self.agent, State::Failure),
        }
        result
    }

    async fn turn_of(&self, text: &str) -> Result<String, String> {
        let Ok(_turn) = self.turn.try_lock() else {
            return Err(BUSY.into());
        };
        if self.revoked() || !terminal::session_alive(self).await {
            return Err(MISSING.into());
        }
        self.settle().await?;
        self.busy.store(true, Ordering::SeqCst);
        let _busy = Busy(&self.busy);
        self.touch();
        self.remember_needle(text);
        let start = self.journal_len();
        let mut abandon = Abandon {
            lane: self,
            from: start,
            armed: true,
        };
        self.paste(text).await?;
        self.read_reply(start, &mut abandon).await
    }

    /// The start of the message being asked, to find a journal that is named by the CLI itself.
    fn remember_needle(&self, text: &str) {
        let Ok(mut n) = self.needle.lock() else {
            return;
        };
        let line = text
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or_default();
        let snippet: String = line.chars().take(60).collect();
        let quoted = serde_json::to_string(&snippet).unwrap_or_default();
        *n = Some(quoted.trim_matches('"').to_owned());
    }

    /// Follows the CLI's journal from `start` until the reply is complete. A reply that ends the
    /// wait (done, or given up on) disarms `abandon`; one cut short leaves it armed.
    async fn read_reply(&self, start: u64, abandon: &mut Abandon<'_>) -> Result<String, String> {
        let began = Instant::now();
        let mut offset = start;
        let mut all: Vec<Record> = Vec::new();
        let mut last_change = Instant::now();
        loop {
            let (records, next) = self.read_from(offset);
            if next != offset {
                offset = next;
                all.extend(records);
                last_change = Instant::now();
            }
            match fold(&all) {
                Progress::Done(result) => {
                    abandon.armed = false;
                    self.touch();
                    return result.map_err(str::to_owned);
                }
                Progress::Writing { text, tail_is_text } => {
                    // Some CLI versions leave `stop_reason` empty on the last line.
                    if tail_is_text && last_change.elapsed() >= QUIET && !text.trim().is_empty() {
                        abandon.armed = false;
                        self.touch();
                        return Ok(text);
                    }
                }
                Progress::Waiting => {
                    if began.elapsed() >= ACCEPT {
                        abandon.armed = false;
                        return Err(FAILED.into());
                    }
                }
            }
            if pause::is_paused() {
                // Interrupt the CLI; the reply is abandoned and the next message waits for it.
                let _ = terminal::run(
                    self,
                    &["send-keys", "-t", terminal::SESSION, "Escape"],
                    None,
                )
                .await;
                // The reply may have been finished just before the interrupt: a finished reply is
                // returned so the caller keeps it under the letter's request id, and a repeat
                // after the resume does not pay again.
                tokio::time::sleep(POLL).await;
                let (records, _) = self.read_from(offset);
                all.extend(records);
                if let Progress::Done(Ok(reply)) = fold(&all) {
                    abandon.armed = false;
                    return Ok(reply);
                }
                return Err(PAUSED.into());
            }
            if began.elapsed() >= TURN || self.revoked() || !terminal::session_alive(self).await {
                return Err(FAILED.into());
            }
            self.touch();
            tokio::time::sleep(POLL).await;
        }
    }
}

/// Clears the lane's busy flag however the turn ends.
struct Busy<'a>(&'a AtomicBool);
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A request that ended early (dropped, paused, timed out) leaves its reply running in the TUI.
struct Abandon<'a> {
    lane: &'a NativeLane,
    from: u64,
    armed: bool,
}
impl Drop for Abandon<'_> {
    fn drop(&mut self) {
        if self.armed
            && let Ok(mut a) = self.lane.abandoned.lock()
        {
            *a = Some(self.from);
        }
    }
}

/// Why a lane is not there any more; a viewer is told the truth, never a stale screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum End {
    /// The profile changed, was removed, signed in again or forgotten.
    Revoked,
    /// The lane ended by itself (idle, CLI exited).
    Stopped,
    /// The CLI is not installed or shows its sign-in screen.
    Unavailable,
}

pub(super) enum Status {
    /// No work has started a lane.
    None,
    Live(Arc<NativeLane>),
    Ended(End),
}

type Key = (String, String, Cli);

/// Lanes of this server, by (profile, employee, CLI).
#[derive(Default, Clone)]
pub(super) struct Lanes {
    map: Arc<tokio::sync::Mutex<HashMap<Key, Arc<NativeLane>>>>,
    ended: Arc<Mutex<HashMap<Key, End>>>,
}

/// A lane nobody works with or looks at this long ends; one with a reply running never does.
const IDLE: Duration = Duration::from_secs(30 * 60);

impl Lanes {
    fn mark(&self, key: Key, end: End) {
        if let Ok(mut m) = self.ended.lock() {
            m.insert(key, end);
        }
    }

    /// The live lane for this work, started if there is none. A lane that runs with another
    /// model or effort than the request names keeps running as it is: a lane never restarts for
    /// a different setting while it lives, only when it has ended.
    pub(super) async fn ensure(
        &self,
        target: &Target,
        agent: &str,
        spec: Spec,
    ) -> Result<(Arc<NativeLane>, bool), String> {
        let key = (target.id.clone(), agent.to_owned(), spec.cli);
        let mut map = self.map.lock().await;
        if let Some(existing) = map.get(&key).cloned() {
            if existing.alive().await {
                return Ok((existing, false));
            }
            map.remove(&key);
            self.mark(key.clone(), End::Stopped);
            // It ended by itself (the CLI exited or its session is gone): not an idle end.
            activity::report(Source::Terminal, agent, State::Offline);
        }
        if map.len() >= LANES {
            let mut idle = None;
            for (k, l) in map.iter() {
                if !l.busy()
                    && idle
                        .as_ref()
                        .is_none_or(|(_, t): &(_, Duration)| l.idle_for() > *t)
                {
                    idle = Some((k.clone(), l.idle_for()));
                }
            }
            let Some((k, _)) = idle else {
                return Err(BUSY.into());
            };
            if let Some(l) = map.remove(&k) {
                l.stop().await;
                self.mark(k, End::Stopped);
            }
        }
        match NativeLane::start(&target.id, agent, target, spec).await {
            Ok(lane) => {
                if let Ok(mut m) = self.ended.lock() {
                    m.remove(&key);
                }
                map.insert(key, lane.clone());
                activity::report(Source::Terminal, agent, State::Recovered);
                Ok((lane, true))
            }
            Err(e) => {
                self.mark(key, End::Unavailable);
                activity::report(Source::Terminal, agent, State::Failure);
                Err(e)
            }
        }
    }

    #[cfg(test)]
    pub(super) async fn get(
        &self,
        profile: &str,
        agent: &str,
        cli: Cli,
    ) -> Option<Arc<NativeLane>> {
        self.map
            .lock()
            .await
            .get(&(profile.to_owned(), agent.to_owned(), cli))
            .cloned()
    }

    /// What a viewer is told about this work's lane.
    pub(super) async fn status(&self, profile: &str, agent: &str, cli: Cli) -> Status {
        let key = (profile.to_owned(), agent.to_owned(), cli);
        let found = self.map.lock().await.get(&key).cloned();
        if let Some(lane) = found {
            if lane.alive().await {
                return Status::Live(lane);
            }
            // Only the dead lane itself is removed; one a newer request replaced stays.
            let mut map = self.map.lock().await;
            if map.get(&key).is_some_and(|l| Arc::ptr_eq(l, &lane)) {
                map.remove(&key);
                self.mark(key.clone(), End::Stopped);
                activity::report(Source::Terminal, agent, State::Offline);
            }
        }
        match self.ended.lock().ok().and_then(|m| m.get(&key).copied()) {
            Some(end) => Status::Ended(end),
            None => Status::None,
        }
    }

    /// Ends lanes nobody has used for a long time, except those with a reply running.
    pub(super) async fn reap(&self) {
        let gone: Vec<_> = {
            let mut map = self.map.lock().await;
            let keys: Vec<_> = map
                .iter()
                .filter(|(_, l)| !l.busy() && l.idle_for() >= IDLE)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter()
                .filter_map(|k| map.remove(&k).map(|l| (k, l)))
                .collect()
        };
        for (k, lane) in gone {
            lane.stop().await;
            self.mark(k, End::Stopped);
        }
    }

    /// `revoke_profile` from code that cannot await (profile changes are made synchronously).
    pub(super) fn revoke_profile_later(&self, profile: &str) {
        let (lanes, profile) = (self.clone(), profile.to_owned());
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move { lanes.revoke_profile(&profile).await });
        }
    }

    /// Every lane of a profile ends (profile changed, removed, signed in again, forgotten).
    pub(super) async fn revoke_profile(&self, profile: &str) {
        self.revoke(|(p, _, _)| p == profile).await;
        if let Ok(mut m) = self.ended.lock() {
            for (k, v) in m.iter_mut() {
                if k.0 == profile {
                    *v = End::Revoked;
                }
            }
        }
    }

    /// The employee's lanes end (stopped, removed from the crew).
    /// Every lane of members excluded from the crew ends, whatever the profile.
    pub(super) async fn revoke_excluded(&self) {
        let out = app_core::exclusion::excluded();
        if !out.is_empty() {
            self.revoke(|(_, a, _)| out.contains(a)).await;
        }
    }

    pub(super) async fn revoke_agent(&self, profile: &str, agent: &str, cli: Cli) {
        self.revoke(|(p, a, c)| p == profile && a == agent && *c == cli)
            .await;
    }

    /// The lines of an agent on every profile but `keep` end at once (its assignment moved or was removed).
    pub(super) async fn revoke_agent_outside(&self, agent: &str, keep: Option<&str>) {
        self.revoke(|(p, a, _)| a == agent && keep != Some(p.as_str()))
            .await;
    }

    async fn revoke(&self, pick: impl Fn(&Key) -> bool) {
        let gone: Vec<_> = {
            let mut map = self.map.lock().await;
            let keys: Vec<_> = map.keys().filter(|k| pick(k)).cloned().collect();
            keys.into_iter()
                .filter_map(|k| map.remove(&k).map(|l| (k, l)))
                .collect()
        };
        for (k, lane) in gone {
            lane.stop().await;
            self.mark(k, End::Revoked);
        }
    }
}

#[cfg(test)]
#[path = "../tests/lane_tests.rs"]
mod tests;
