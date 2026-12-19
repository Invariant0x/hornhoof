//! Read-only viewer of a private tmux session. The only input to tmux is a
//! fixed command form generated here; user text and raw shell never reach it.
use super::filters::{CAPTURE_MAX, FRAME, Redactor};
use axum::http::StatusCode;
use rand_core::{OsRng, RngCore};
use serde::Serialize;
use std::{
    collections::VecDeque,
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex as Std,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant as StdInstant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{Mutex, mpsc, watch},
    task::JoinHandle,
    time::{Instant, sleep, sleep_until, timeout},
};

pub(in super::super) type Result<T> = std::result::Result<T, StatusCode>;
pub(in super::super) const VIEWER_IDLE_TTL: Duration = Duration::from_secs(15);
const NAME: &str = "orchestrator";
const FRESH_FIRST_FRAME_WAIT: Duration = Duration::from_millis(1600);
const RESUME_FIRST_FRAME_WAIT: Duration = Duration::from_millis(350);
const FIRST_FRAME_POLL: Duration = Duration::from_millis(80);
const MAX_CAPTURE_ATTEMPTS: u8 = 20;

/// Transport-independent specification for a private read-only tmux pane.
pub(in super::super) trait PaneTarget: Send + Sync {
    fn dir(&self) -> &Path;
    fn cwd(&self) -> PathBuf;
    fn env(&self) -> Vec<(String, String)>;
    fn command(&self) -> (PathBuf, Vec<String>);
    fn mark_tmux_started(&self);
    /// TERM inside the pane.
    fn term(&self) -> &str {
        "tmux-256color"
    }
    /// A viewer may start the pane when its tmux session is missing. A native lane is started
    /// with the work and never by viewing: a missing session means the lane has ended.
    fn viewer_starts(&self) -> bool {
        true
    }
}

/// tmux session name inside every private socket.
pub(in super::super) const SESSION: &str = NAME;
/// Scrollback lines kept for every pane.
pub(in super::super) const HISTORY_LIMIT: u32 = 10_000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(in super::super) struct Packet {
    pub(in super::super) connection_id: String,
    pub(in super::super) cursor: i64,
    pub(in super::super) data: String,
    pub(in super::super) closed: bool,
    pub(in super::super) write: bool,
}

struct State {
    cursor: i64,
    previous: String,
    staged: String,
    more: VecDeque<String>,
    rx: mpsc::Receiver<String>,
    seen_visible: bool,
    capture_attempts: u8,
}

pub(in super::super) struct Viewer {
    id: String,
    dims: (u16, u16),
    target: Arc<dyn PaneTarget>,
    redactor: Redactor,
    state: Mutex<State>,
    stdin: Mutex<Option<ChildStdin>>,
    child: Std<Option<Child>>,
    ended: Arc<AtomicBool>,
    last_active: Std<StdInstant>,
    closed: watch::Sender<bool>,
    life: watch::Receiver<bool>,
    task: JoinHandle<()>,
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::SeqCst);
        self.closed.send_replace(true);
        self.task.abort();
        if let Some(mut c) = self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = c.start_kill();
            let deadline = StdInstant::now() + Duration::from_millis(500);
            loop {
                match c.try_wait() {
                    Ok(Some(_)) | Err(_) => break,
                    Ok(None) if StdInstant::now() >= deadline => break,
                    Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        }
    }
}

fn is_executable_file(p: &Path) -> bool {
    p.is_absolute()
        && p.is_file()
        && std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

fn tmux_bin() -> Result<PathBuf> {
    if let Some(raw) = std::env::var_os("HORNHOOF_TMUX_BIN").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(raw);
        return if is_executable_file(&p) {
            Ok(p)
        } else {
            Err(StatusCode::BAD_GATEWAY)
        };
    }
    for candidate in [
        "/usr/bin/tmux",
        "/usr/local/bin/tmux",
        "/opt/homebrew/bin/tmux",
    ] {
        let p = PathBuf::from(candidate);
        if is_executable_file(&p) {
            return Ok(p);
        }
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join("tmux"))
        .find(|p| is_executable_file(p))
        .ok_or(StatusCode::BAD_GATEWAY)
}

fn tmux_paths(t: &dyn PaneTarget) -> Result<(PathBuf, PathBuf, PathBuf)> {
    let dir = t.dir();
    let sock = dir.join("tmux.sock");
    if std::fs::symlink_metadata(&sock).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(StatusCode::BAD_GATEWAY);
    }
    let conf = dir.join("tmux.conf");
    if std::fs::symlink_metadata(&conf).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(StatusCode::BAD_GATEWAY);
    }
    Ok((sock, conf, t.cwd()))
}

fn tmux(t: &dyn PaneTarget) -> Result<Command> {
    let (sock, conf, cwd) = tmux_paths(t)?;
    let mut c = Command::new(tmux_bin()?);
    c.arg("-u").arg("-S").arg(sock).arg("-f").arg(conf);
    c.current_dir(cwd)
        .env_clear()
        .envs(t.env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    Ok(c)
}

fn tmux_sync(t: &dyn PaneTarget) -> Result<std::process::Command> {
    let (sock, conf, cwd) = tmux_paths(t)?;
    let mut c = std::process::Command::new(tmux_bin()?);
    c.arg("-u").arg("-S").arg(sock).arg("-f").arg(conf);
    c.current_dir(cwd)
        .env_clear()
        .envs(t.env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(c)
}

async fn ok(c: &mut Command) -> bool {
    matches!(timeout(Duration::from_secs(5), c.status()).await, Ok(Ok(st)) if st.success())
}

pub(super) fn size(cols: u16, rows: u16) -> (u16, u16) {
    let (c, r) = (
        if cols == 0 { 110 } else { cols },
        if rows == 0 { 36 } else { rows },
    );
    (c.clamp(2, 500), r.clamp(2, 200))
}

async fn fired(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() || rx.changed().await.is_err() {
            return;
        }
    }
}

fn unescape(src: &[u8], out: &mut Vec<u8>) {
    let oct = |b: u8| (b'0'..=b'7').contains(&b);
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'\\'
            && i + 3 < src.len()
            && oct(src[i + 1])
            && oct(src[i + 2])
            && oct(src[i + 3])
        {
            let v = ((src[i + 1] - b'0') as u32) << 6
                | ((src[i + 2] - b'0') as u32) << 3
                | (src[i + 3] - b'0') as u32;
            out.push((v & 0xff) as u8);
            i += 4;
        } else {
            out.push(src[i]);
            i += 1;
        }
    }
}

/// Takes the valid UTF-8 prefix; an incomplete tail stays for the next line.
fn take_text(buf: &mut Vec<u8>) -> String {
    let mut out = String::new();
    loop {
        match std::str::from_utf8(buf) {
            Ok(s) => {
                out.push_str(s);
                buf.clear();
                return out;
            }
            Err(e) => {
                let n = e.valid_up_to();
                out.push_str(std::str::from_utf8(&buf[..n]).unwrap_or(""));
                match e.error_len() {
                    None => {
                        buf.drain(..n);
                        return out;
                    }
                    Some(l) => {
                        out.push('\u{FFFD}');
                        buf.drain(..n + l);
                    }
                }
            }
        }
    }
}

fn frames(mut d: &str) -> Vec<String> {
    let mut v = Vec::new();
    while !d.is_empty() {
        let mut n = d.len().min(FRAME);
        while !d.is_char_boundary(n) {
            n -= 1;
        }
        v.push(d[..n].to_string());
        d = &d[n..];
    }
    v
}

/// Returns true if the ANSI-encoded terminal text contains any visible
/// non-whitespace character outside CSI/OSC/DCS/ESC control sequences.
pub(super) fn has_visible_text(raw: &str) -> bool {
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == 0x1b {
            i += 1;
            if i >= b.len() {
                break;
            }
            match b[i] {
                b'[' => {
                    i += 1;
                    while i < b.len() && (0x20..=0x3f).contains(&b[i]) {
                        i += 1;
                    }
                    if i < b.len() && (0x40..=0x7e).contains(&b[i]) {
                        i += 1;
                    }
                }
                b']' | b'P' | b'X' | b'^' | b'_' => {
                    let osc = b[i] == b']';
                    i += 1;
                    while i < b.len() {
                        if osc && b[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if b[i] == 0x1b && i + 1 < b.len() && b[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                b'(' | b')' | b'*' | b'+' => {
                    i = (i + 2).min(b.len());
                }
                _ => {
                    i += 1;
                }
            }
            continue;
        }
        let Some(ch) = raw[i..].chars().next() else {
            break;
        };
        i += ch.len_utf8();
        if !ch.is_whitespace() && !ch.is_control() {
            return true;
        }
    }
    false
}

async fn pump(
    out: ChildStdout,
    tx: mpsc::Sender<String>,
    r: Redactor,
    mut life: watch::Receiver<bool>,
    mut closed: watch::Receiver<bool>,
    ended: Arc<AtomicBool>,
) {
    let mut rd = BufReader::with_capacity(65536, out);
    let (mut line, mut pend) = (Vec::new(), Vec::new());
    'run: loop {
        line.clear();
        let n = tokio::select! {
            _ = fired(&mut life) => break,
            _ = fired(&mut closed) => break,
            n = rd.read_until(b'\n', &mut line) => n,
        };
        if !matches!(n, Ok(k) if k > 0) || line.len() > 1 << 20 {
            break;
        }
        let body = line
            .strip_suffix(b"\n")
            .unwrap_or(&line)
            .strip_suffix(b"\r")
            .unwrap_or_else(|| line.strip_suffix(b"\n").unwrap_or(&line));
        let Some(rest) = body.strip_prefix(b"%output ") else {
            continue;
        };
        let Some(sp) = rest.iter().position(|&b| b == b' ') else {
            continue;
        };
        unescape(&rest[sp + 1..], &mut pend);
        let text = take_text(&mut pend);
        if text.is_empty() {
            continue;
        }
        for f in frames(&r.scrub_screen(&text)) {
            let sent = tokio::select! {
                _ = fired(&mut life) => break 'run,
                _ = fired(&mut closed) => break 'run,
                res = tx.send(f) => res,
            };
            if sent.is_err() {
                break 'run;
            }
        }
    }
    ended.store(true, Ordering::SeqCst);
}

pub(in super::super) async fn start(t: &dyn PaneTarget, cols: u16, rows: u16) -> Result<()> {
    let conf = format!(
        "set -g status off\nset -g prefix None\nunbind -a\nset -g escape-time 0\nset -g default-shell /bin/false\nset -g history-limit {HISTORY_LIMIT}\nset -g default-terminal {}\nset -g remain-on-exit off\n",
        t.term()
    );
    let conf_path = t.dir().join("tmux.conf");
    if let Ok(meta) = std::fs::symlink_metadata(&conf_path)
        && meta.file_type().is_symlink()
    {
        return Err(StatusCode::BAD_GATEWAY);
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&conf_path)
        .and_then(|mut f| f.write_all(conf.as_bytes()))
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    t.mark_tmux_started();
    let (cs, rs) = (cols.to_string(), rows.to_string());
    let (program, args) = t.command();
    let mut c = tmux(t)?;
    c.args([
        "new-session",
        "-d",
        "-s",
        NAME,
        "-x",
        cs.as_str(),
        "-y",
        rs.as_str(),
    ]);
    c.arg(program).args(args);
    if ok(&mut c).await {
        Ok(())
    } else {
        Err(StatusCode::BAD_GATEWAY)
    }
}

async fn capture_pane(t: &dyn PaneTarget, r: &Redactor) -> Option<String> {
    capture(t, r, false).await
}

/// The pane as a stream of bytes that rebuilds it: with `history`, the console's scrollback comes
/// first (so a terminal that reads it keeps those lines in its own scrollback), then the screen.
async fn capture(t: &dyn PaneTarget, r: &Redactor, history: bool) -> Option<String> {
    let mut c = tmux(t).ok()?;
    let start = format!("-{HISTORY_LIMIT}");
    c.args(["capture-pane", "-p", "-e", "-t", NAME]);
    if history {
        c.args(["-J", "-S", start.as_str()]);
    }
    c.stdout(Stdio::piped());
    let o = timeout(Duration::from_secs(5), c.output())
        .await
        .ok()?
        .ok()?;
    let max = if history {
        HISTORY_CAPTURE_MAX
    } else {
        CAPTURE_MAX
    };
    if !o.status.success() || o.stdout.len() > max {
        return None;
    }
    let text = String::from_utf8_lossy(&o.stdout).replace('\n', "\r\n");
    Some(r.scrub_screen(&text))
}

const HISTORY_CAPTURE_MAX: usize = 8 << 20;

/// Facts of the pane the viewer shows: window size, lines of history, cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in super::super) struct Facts {
    pub cols: u16,
    pub rows: u16,
    pub history: u32,
    pub cursor: (u16, u16),
    pub cursor_visible: bool,
}

pub(in super::super) async fn facts(t: &dyn PaneTarget) -> Option<Facts> {
    let out = run(
        t,
        &[
            "display-message",
            "-p",
            "-t",
            NAME,
            "#{window_width} #{window_height} #{history_size} #{cursor_x} #{cursor_y} #{cursor_flag}",
        ],
        None,
    )
    .await?;
    let text = String::from_utf8_lossy(&out);
    let n: Vec<u32> = text
        .split_whitespace()
        .filter_map(|x| x.parse().ok())
        .collect();
    let [cols, rows, history, cx, cy, flag] = n[..] else {
        return None;
    };
    Some(Facts {
        cols: u16::try_from(cols).ok()?,
        rows: u16::try_from(rows).ok()?,
        history,
        cursor: (u16::try_from(cx).ok()?, u16::try_from(cy).ok()?),
        cursor_visible: flag == 1,
    })
}

impl Viewer {
    pub(in super::super) async fn attach(
        t: Arc<dyn PaneTarget>,
        cols: u16,
        rows: u16,
        r: Redactor,
        mut life: watch::Receiver<bool>,
    ) -> Result<Self> {
        let (cols, rows) = size(cols, rows);
        if *life.borrow() {
            return Err(StatusCode::NOT_FOUND);
        }
        let mut has = tmux(t.as_ref())?;
        has.args(["has-session", "-t", NAME]);
        let fresh_tmux = !ok(&mut has).await;
        if fresh_tmux {
            if !t.viewer_starts() {
                return Err(StatusCode::NOT_FOUND);
            }
            start(t.as_ref(), cols, rows).await?;
        } else {
            t.mark_tmux_started();
        }
        let mut c = tmux(t.as_ref())?;
        c.args(["-C", "attach", "-r", "-t", NAME])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = c.spawn().map_err(|_| StatusCode::BAD_GATEWAY)?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill().await;
            return Err(StatusCode::BAD_GATEWAY);
        };
        let hello = format!("refresh-client -C {cols}x{rows}\n");
        if stdin.write_all(hello.as_bytes()).await.is_err() {
            let _ = child.kill().await;
            return Err(StatusCode::BAD_GATEWAY);
        }
        let _ = stdin.flush().await;
        // tmux takes the client's size a moment later, and under load not at all the first time:
        // ask again until the window has it, so the first capture is of the size that was asked.
        for attempt in 0..30 {
            // No readable facts (a tmux that cannot report): nothing to wait for.
            if facts(t.as_ref())
                .await
                .is_none_or(|f| (f.cols, f.rows) == (cols, rows))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            if attempt % 6 == 5 {
                let _ = stdin.write_all(hello.as_bytes()).await;
                let _ = stdin.flush().await;
            }
        }

        let (tx, mut rx) = mpsc::channel(64);
        let ended = Arc::new(AtomicBool::new(false));
        let (closed_tx, closed_rx) = watch::channel(false);
        let task = tokio::spawn(pump(
            stdout,
            tx,
            r.clone(),
            life.clone(),
            closed_rx,
            ended.clone(),
        ));

        let mut initial = VecDeque::new();
        let mut seen_visible = false;
        let mut capture_ok = false;

        if let Some(text) = capture(t.as_ref(), &r, true).await {
            capture_ok = true;
            if has_visible_text(&text) {
                let at = facts(t.as_ref()).await.map(|f| {
                    format!(
                        "\x1b[{};{}H{}",
                        f.cursor.1 + 1,
                        f.cursor.0 + 1,
                        if f.cursor_visible {
                            "\x1b[?25h"
                        } else {
                            "\x1b[?25l"
                        }
                    )
                });
                initial.extend(frames(&format!(
                    "\x1b[H\x1b[2J\x1b[3J{}{}",
                    text.strip_suffix("\r\n").unwrap_or(&text),
                    at.unwrap_or_default()
                )));
                seen_visible = true;
            }
        }

        if !seen_visible {
            let wait = if fresh_tmux {
                FRESH_FIRST_FRAME_WAIT
            } else {
                RESUME_FIRST_FRAME_WAIT
            };
            let deadline = Instant::now() + wait;
            let mut next_poll = Instant::now() + FIRST_FRAME_POLL;
            while Instant::now() < deadline {
                tokio::select! {
                    _ = fired(&mut life) => {
                        closed_tx.send_replace(true);
                        task.abort();
                        let _ = child.kill().await;
                        return Err(StatusCode::NOT_FOUND);
                    }
                    msg = rx.recv() => match msg {
                        Some(chunk) => {
                            let visible = has_visible_text(&chunk);
                            initial.push_back(chunk);
                            if visible {
                                seen_visible = true;
                                break;
                            }
                        }
                        None => break,
                    },
                    _ = sleep_until(next_poll.min(deadline)) => {
                        if let Some(text) = capture_pane(t.as_ref(), &r).await {
                            capture_ok = true;
                            if has_visible_text(&text) {
                                let mut full = VecDeque::from(frames(&format!("\x1b[H\x1b[2J{text}")));
                                full.append(&mut initial);
                                initial = full;
                                seen_visible = true;
                                break;
                            }
                        }
                        if ended.load(Ordering::SeqCst) {
                            break;
                        }
                        next_poll = Instant::now() + FIRST_FRAME_POLL;
                    }
                }
            }
        }

        if *life.borrow() {
            closed_tx.send_replace(true);
            task.abort();
            let _ = child.kill().await;
            return Err(StatusCode::NOT_FOUND);
        }
        if !capture_ok && !seen_visible && initial.is_empty() {
            closed_tx.send_replace(true);
            task.abort();
            let _ = child.kill().await;
            return Err(StatusCode::BAD_GATEWAY);
        }

        let mut id = [0u8; 16];
        OsRng.fill_bytes(&mut id);
        Ok(Viewer {
            id: id.iter().map(|b| format!("{b:02x}")).collect(),
            dims: (cols, rows),
            target: t,
            redactor: r,
            state: Mutex::new(State {
                cursor: 0,
                previous: String::new(),
                staged: String::new(),
                more: initial,
                rx,
                seen_visible,
                capture_attempts: 0,
            }),
            stdin: Mutex::new(Some(stdin)),
            child: Std::new(Some(child)),
            ended,
            last_active: Std::new(StdInstant::now()),
            closed: closed_tx,
            life,
            task,
        })
    }

    pub(in super::super) fn id(&self) -> &str {
        &self.id
    }

    pub(in super::super) fn dimensions(&self) -> (u16, u16) {
        self.dims
    }

    pub(in super::super) fn exited(&self) -> bool {
        self.ended.load(Ordering::SeqCst) || *self.closed.borrow()
    }

    pub(in super::super) fn touch(&self) {
        *self.last_active.lock().unwrap_or_else(|e| e.into_inner()) = StdInstant::now();
    }

    pub(in super::super) fn last_active(&self) -> StdInstant {
        *self.last_active.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    pub(in super::super) fn set_last_active_for_test(&self, at: StdInstant) {
        *self.last_active.lock().unwrap_or_else(|e| e.into_inner()) = at;
    }

    pub(in super::super) fn stale(&self, now: StdInstant) -> bool {
        if self.exited() {
            return true;
        }
        if self.state.try_lock().is_err() {
            return false;
        }
        now.saturating_duration_since(self.last_active()) >= VIEWER_IDLE_TTL
    }

    fn packet(&self, cursor: i64, data: String, closed: bool) -> Packet {
        Packet {
            connection_id: self.id.clone(),
            cursor,
            data,
            closed,
            write: false,
        }
    }

    /// Batches VT writes for one animation frame; overflow waits for the next cursor.
    /// Cancel-safe: staged output remains inside `State` if this future is dropped mid-poll.
    pub(in super::super) async fn read(&self, cursor: i64) -> Result<Packet> {
        self.touch();
        let Ok(mut g) = self.state.try_lock() else {
            return Err(StatusCode::CONFLICT);
        };
        let st = &mut *g;
        if cursor >= 0 && cursor + 1 == st.cursor {
            self.touch();
            return Ok(self.packet(st.cursor, st.previous.clone(), false));
        }
        if cursor != st.cursor {
            return Err(StatusCode::CONFLICT);
        }
        let mut life = self.life.clone();
        let mut closed_rx = self.closed.subscribe();
        if *life.borrow() || *closed_rx.borrow() {
            return Ok(self.packet(st.cursor, String::new(), true));
        }
        while let Some(front) = st.more.front() {
            if !st.staged.is_empty() && st.staged.len() + front.len() > FRAME {
                break;
            }
            if let Some(chunk) = st.more.pop_front() {
                st.staged.push_str(&chunk);
            }
            if st.staged.len() >= FRAME {
                break;
            }
        }
        let timer = sleep(Duration::from_millis(350));
        tokio::pin!(timer);
        if !st.staged.is_empty() {
            timer
                .as_mut()
                .reset(Instant::now() + Duration::from_millis(16));
        }
        while st.staged.len() < FRAME {
            tokio::select! {
                _ = fired(&mut life) => return Ok(self.packet(st.cursor, String::new(), true)),
                _ = fired(&mut closed_rx) => return Ok(self.packet(st.cursor, String::new(), true)),
                _ = &mut timer => break,
                f = st.rx.recv() => match f {
                    None if st.staged.is_empty() => {
                        self.touch();
                        return Ok(self.packet(st.cursor, String::new(), true));
                    }
                    None => break,
                    Some(line) => {
                        if !st.staged.is_empty() && st.staged.len() + line.len() > FRAME {
                            st.more.push_front(line);
                            break;
                        }
                        if st.staged.is_empty() {
                            timer.as_mut().reset(Instant::now() + Duration::from_millis(16));
                        }
                        st.staged.push_str(&line);
                    }
                },
            }
        }
        if st.staged.is_empty()
            && !st.seen_visible
            && st.capture_attempts < MAX_CAPTURE_ATTEMPTS
            && !self.exited()
        {
            st.capture_attempts += 1;
            let captured = tokio::select! {
                _ = fired(&mut life) => return Ok(self.packet(st.cursor, String::new(), true)),
                _ = fired(&mut closed_rx) => return Ok(self.packet(st.cursor, String::new(), true)),
                res = capture_pane(self.target.as_ref(), &self.redactor) => res,
            };
            if let Some(text) = captured
                && has_visible_text(&text)
            {
                st.seen_visible = true;
                let mut chunks = frames(&format!("\x1b[H\x1b[2J{text}")).into_iter();
                if let Some(first) = chunks.next() {
                    st.staged.push_str(&first);
                }
                for rest in chunks {
                    st.more.push_back(rest);
                }
            }
        }
        self.touch();
        if st.staged.is_empty() {
            return Ok(self.packet(st.cursor, String::new(), false));
        }
        let data = std::mem::take(&mut st.staged);
        if !st.seen_visible && has_visible_text(&data) {
            st.seen_visible = true;
        }
        st.cursor += 1;
        st.previous = data.clone();
        Ok(self.packet(st.cursor, data, false))
    }

    pub(in super::super) async fn resize(&self, cols: u16, rows: u16) -> Result<(u16, u16)> {
        self.touch();
        let (c, r) = size(cols, rows);
        if self.exited() || *self.life.borrow() {
            return Err(StatusCode::CONFLICT);
        }
        let mut g = self.stdin.lock().await;
        let Some(w) = g.as_mut() else {
            return Err(StatusCode::CONFLICT);
        };
        let cmd = format!("refresh-client -C {c}x{r}\n");
        w.write_all(cmd.as_bytes())
            .await
            .map_err(|_| StatusCode::CONFLICT)?;
        w.flush().await.map_err(|_| StatusCode::CONFLICT)?;
        self.touch();
        Ok((c, r))
    }

    /// Where the viewer's cursor stands, unless a read is in flight.
    pub(in super::super) fn cursor(&self) -> Option<i64> {
        self.state.try_lock().ok().map(|s| s.cursor)
    }

    /// A client whose cursor is lost gets the whole current screen (history, screen, cursor
    /// position) and the next cursor, as a reset it can apply at once, never an error.
    pub(in super::super) async fn resync(&self) -> Result<Packet> {
        self.touch();
        let mut g = self.state.lock().await;
        let st = &mut *g;
        if self.exited() || *self.life.borrow() {
            return Ok(self.packet(st.cursor, String::new(), true));
        }
        while st.rx.try_recv().is_ok() {}
        st.staged.clear();
        st.more.clear();
        let Some(text) = capture(self.target.as_ref(), &self.redactor, true).await else {
            return Err(StatusCode::BAD_GATEWAY);
        };
        let at = facts(self.target.as_ref()).await.map(|f| {
            format!(
                "\x1b[{};{}H{}",
                f.cursor.1 + 1,
                f.cursor.0 + 1,
                if f.cursor_visible {
                    "\x1b[?25h"
                } else {
                    "\x1b[?25l"
                }
            )
        });
        let mut chunks = frames(&format!(
            "\x1b[H\x1b[2J\x1b[3J{}{}",
            text.strip_suffix("\r\n").unwrap_or(&text),
            at.unwrap_or_default()
        ))
        .into_iter();
        let first = chunks.next().unwrap_or_default();
        st.more.extend(chunks);
        st.seen_visible = true;
        st.cursor += 1;
        st.previous = first.clone();
        Ok(self.packet(st.cursor, first, false))
    }

    /// Ends only this viewer; the tmux server and the pane keep running.
    pub(in super::super) async fn close(&self) {
        self.ended.store(true, Ordering::SeqCst);
        self.closed.send_replace(true);
        self.task.abort();
        self.stdin.lock().await.take();
        let child = self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut c) = child {
            let _ = c.kill().await;
        }
    }
}

/// Runs one fixed tmux command form on the lane's socket and returns what it printed.
/// `input` goes to its stdin (used for `load-buffer -`). `None` when tmux failed or timed out.
pub(in super::super) async fn run(
    t: &dyn PaneTarget,
    args: &[&str],
    input: Option<&[u8]>,
) -> Option<Vec<u8>> {
    let mut c = tmux(t).ok()?;
    c.args(args).stdout(Stdio::piped());
    if input.is_some() {
        c.stdin(Stdio::piped());
    }
    let mut child = c.spawn().ok()?;
    if let (Some(data), Some(mut w)) = (input, child.stdin.take()) {
        w.write_all(data).await.ok()?;
        w.shutdown().await.ok()?;
    }
    let out = timeout(Duration::from_secs(5), child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    out.status.success().then_some(out.stdout)
}

/// Whether the lane's tmux session exists.
pub(in super::super) async fn session_alive(t: &dyn PaneTarget) -> bool {
    run(t, &["has-session", "-t", NAME], None).await.is_some()
}

/// Used when the room stops or machine goes offline: the whole tmux server is closed.
pub(in super::super) async fn kill_server(t: &dyn PaneTarget) {
    if let Ok(mut c) = tmux(t) {
        c.arg("kill-server");
        let _ = ok(&mut c).await;
    }
}

/// Synchronous teardown for `Drop` on normal app exit (e.g. SIGTERM).
/// Targets only this session's exact tmux socket with a bounded wait.
pub(in super::super) fn kill_server_sync(t: &dyn PaneTarget) {
    let Ok(mut c) = tmux_sync(t) else {
        return;
    };
    c.arg("kill-server");
    let Ok(mut child) = c.spawn() else {
        return;
    };
    let deadline = StdInstant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) if StdInstant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_text_ignores_ansi_and_blank_screens() {
        assert!(!has_visible_text(""));
        assert!(!has_visible_text("\r\n\r\n   \t\r\n"));
        assert!(!has_visible_text(
            "\x1b[H\x1b[2J\x1b[?25l\x1b[?1049h\x1b[0m"
        ));
        assert!(!has_visible_text("\x1b]0;opencode\x07\x1b[H\x1b[2J\r\n"));
        assert!(has_visible_text("\x1b[36mМостик · pane\x1b[0m\r\n"));
        assert!(has_visible_text("\x1b[38;2;255;128;0mA\x1b[0m"));
    }

    #[test]
    fn split_utf8_cyrillic_and_large_frames_preserve_all_output() {
        let mut pend = Vec::new();
        // Split "П" (0xD0 0x9F) and "🚀" (0xF0 0x9F 0x9A 0x80) across separate %output payloads.
        unescape(br"\033[32m\320", &mut pend);
        let p1 = take_text(&mut pend);
        assert_eq!(p1, "\x1b[32m");
        assert_eq!(pend, vec![0xD0]);

        unescape(
            br"\237\321\200\320\270\320\262\320\265\321\202 \360\237",
            &mut pend,
        );
        let p2 = take_text(&mut pend);
        assert_eq!(p2, "Привет ");
        assert_eq!(pend, vec![0xF0, 0x9F]);

        unescape(br"\232\200\033[0m", &mut pend);
        let p3 = take_text(&mut pend);
        assert_eq!(p3, "🚀\x1b[0m");
        assert!(pend.is_empty());
        assert_eq!(format!("{p1}{p2}{p3}"), "\x1b[32mПривет 🚀\x1b[0m");

        // Large >26KB Cyrillic payload splits cleanly on UTF-8 boundaries <= FRAME.
        let big = "\x1b[36mПривет, капитан! \x1b[0m".repeat(1000);
        assert!(big.len() > FRAME);
        let parts = frames(&big);
        assert!(parts.len() >= 2);
        for part in &parts {
            assert!(part.len() <= FRAME);
        }
        assert_eq!(parts.concat(), big);
    }
}
