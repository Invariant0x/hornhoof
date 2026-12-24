//! Read-only viewer of a private tmux session. The only input to tmux is a
//! fixed command form generated here; user text and raw shell never reach it.
use super::filters::{CAPTURE_MAX, FRAME, Redactor};
use axum::http::StatusCode;
use rand_core::{OsRng, RngCore};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    io,
    path::PathBuf,
    process::Stdio,
    sync::{
        Arc, LazyLock, Mutex as Std,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant as StdInstant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, Command},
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
    /// The pane's private folder: its tmux socket and config. A granted folder, never a bare path.
    fn dir(&self) -> &super::Dir;
    fn cwd(&self) -> PathBuf;
    fn env(&self) -> Vec<(String, String)>;
    fn command(&self) -> (PathBuf, Vec<String>);
    fn mark_tmux_started(&self);
    /// The mark of the line (`app_platform::processes`) that the pane's program is started with.
    fn tag(&self) -> Option<&str> {
        None
    }
    /// TERM inside the pane.
    fn term(&self) -> &str {
        "tmux-256color"
    }
    /// A viewer may start the pane when its tmux session is missing. A native lane is started
    /// with the work and never by viewing: a missing session means the lane has ended.
    fn viewer_starts(&self) -> bool {
        true
    }
    /// The pane takes keystrokes. A pane that is view only (a Codex task line's while its server does not
    /// itself hold the mode, K1) refuses every one in [`keys`], whoever sends it.
    fn typing(&self) -> bool {
        true
    }
}

/// When each pane was last looked at through a view, by its private folder.
static LOOKED: LazyLock<Std<HashMap<PathBuf, StdInstant>>> = LazyLock::new(Default::default);

fn look_at(t: &dyn PaneTarget) {
    let mut looked = LOOKED.lock().unwrap_or_else(|e| e.into_inner());
    looked.retain(|_, at| at.elapsed() < VIEWER_IDLE_TTL);
    looked.insert(t.dir().path().to_owned(), StdInstant::now());
}

/// A person has this pane open: a view of it was read or typed into just now.
pub(in super::super) fn watched(t: &dyn PaneTarget) -> bool {
    let looked = LOOKED.lock().unwrap_or_else(|e| e.into_inner());
    let at = looked.get(t.dir().path());
    at.is_some_and(|at| at.elapsed() < VIEWER_IDLE_TTL)
}

/// As if the person had left this pane longer than [`VIEWER_IDLE_TTL`] ago.
#[cfg(test)]
pub(in super::super) fn look_away_for_test(t: &dyn PaneTarget) {
    let mut looked = LOOKED.lock().unwrap_or_else(|e| e.into_inner());
    looked.remove(t.dir().path());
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

/// The longest unix socket path every platform takes: macOS `sun_path` holds 104 bytes with its
/// NUL (Linux 108).
pub(in super::super) const SOCKET_PATH_MAX: usize = 103;

/// Whether a socket `tail` bytes long below `dir` (its `/` counted: `"/tmux.sock".len()`) fits
/// [`SOCKET_PATH_MAX`] as a whole path.
pub(in super::super) fn socket_fits(dir: &super::Dir, tail: usize) -> bool {
    dir.path().as_os_str().len() + tail <= SOCKET_PATH_MAX
}

/// The slice's persistent folder `name` of private sockets up to `tail` bytes below it: the
/// scratch folder of the temp directory while the whole socket path fits [`SOCKET_PATH_MAX`], else
/// the short one of `/tmp` (`name` up to 16). A macOS `$TMPDIR` alone is 49 bytes. Either is this
/// user's own 0700 folder and never a link: the platform refuses any other.
pub(in super::super) fn socket_dir(name: &str, tail: usize) -> io::Result<super::Dir> {
    let granted = super::resources();
    let long = granted.scratch(name)?;
    if socket_fits(&long, tail) {
        return Ok(long);
    }
    let short = granted.scratch_short(name)?;
    if socket_fits(&short, tail) {
        Ok(short)
    } else {
        Err(io::ErrorKind::InvalidFilename.into())
    }
}

/// `HORNHOOF_TMUX_BIN` when it is set (and then only that: not executable is a refusal, no fallback), else
/// the usual places in order and then `PATH`. Looked up on every start: a tmux installed later is found.
fn tmux_bin() -> Result<PathBuf> {
    super::resources()
        .program(
            Some("HORNHOOF_TMUX_BIN"),
            &[
                "/usr/bin/tmux",
                "/usr/local/bin/tmux",
                "/opt/homebrew/bin/tmux",
                "tmux",
            ],
        )
        .ok()
        .flatten()
        .filter(|bin| bin.is_absolute())
        .ok_or(StatusCode::BAD_GATEWAY)
}

/// The socket and config of the pane's tmux, for its command line. Neither may be a link; a
/// missing one is fine (tmux makes the socket, `start` writes the config).
fn tmux_paths(t: &dyn PaneTarget) -> Result<(PathBuf, PathBuf, PathBuf)> {
    let dir = t.dir();
    let path = |name: &str| {
        if dir.stat(name).is_ok_and(|s| s.is_symlink()) {
            return Err(StatusCode::BAD_GATEWAY);
        }
        dir.join(name).map_err(|_| StatusCode::BAD_GATEWAY)
    };
    Ok((path("tmux.sock")?, path("tmux.conf")?, t.cwd()))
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

/// How a redraw of the whole console begins: home, clear, forget the history.
const REDRAW: &str = "\x1b[H\x1b[2J\x1b[3J";
/// The word of the answer that says where the cursor stands, before the screen itself.
const CURSOR: &str = "hh-cursor";

/// Asked of the view's own control client, so that tmux answers in the stream itself: what was printed before
/// the answer is in the picture, what comes after is not. A picture taken beside the stream is older or newer
/// than it, and output drawn twice moves the lines under every later redraw.
pub(in super::super) fn redraw_command() -> String {
    format!(
        "display-message -p -t {NAME} '{CURSOR} #{{cursor_y}} #{{cursor_x}} #{{cursor_flag}}' ; capture-pane -p -e -J -S -{HISTORY_LIMIT} -t {NAME}\n"
    )
}

/// The escape that puts the cursor where the control client said it stands.
fn cursor_at(said: &str) -> Option<String> {
    let mut n = said.strip_prefix(CURSOR)?.split_whitespace();
    let mut next = || n.next()?.parse::<u32>().ok();
    let (y, x, shown) = (next()?, next()?, next()?);
    let shown = if shown == 1 { 'h' } else { 'l' };
    Some(format!("\x1b[{};{}H\x1b[?25{shown}", y + 1, x + 1))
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

async fn pump<O: AsyncRead + Unpin>(
    out: O,
    tx: mpsc::Sender<String>,
    r: Redactor,
    mut life: watch::Receiver<bool>,
    mut closed: watch::Receiver<bool>,
    ended: Arc<AtomicBool>,
) {
    let mut rd = BufReader::with_capacity(65536, out);
    let (mut line, mut pend) = (Vec::new(), Vec::new());
    // The answer of a command being read: the words of its `%begin` and its lines.
    let mut block: Option<(Vec<u8>, Vec<u8>)> = None;
    let mut cursor = None;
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
        let text = if let Some((words, lines)) = &mut block {
            let ended = body.strip_prefix(b"%end ") == Some(words.as_slice());
            if !ended && body.strip_prefix(b"%error ") != Some(words.as_slice()) {
                if lines.len() + body.len() <= HISTORY_CAPTURE_MAX {
                    lines.extend_from_slice(body);
                    lines.extend_from_slice(b"\r\n");
                }
                continue;
            }
            let said = String::from_utf8_lossy(lines).into_owned();
            block = None;
            match cursor.take() {
                Some(at) if ended => {
                    let screen = said.strip_suffix("\r\n").unwrap_or(&said);
                    format!("{REDRAW}{}{at}", r.scrub_screen(screen))
                }
                _ => {
                    cursor = cursor_at(&said);
                    continue;
                }
            }
        } else if let Some(words) = body.strip_prefix(b"%begin ") {
            block = Some((words.to_vec(), Vec::new()));
            continue;
        } else {
            let Some(rest) = body.strip_prefix(b"%output ") else {
                continue;
            };
            let Some(sp) = rest.iter().position(|&b| b == b' ') else {
                continue;
            };
            unescape(&rest[sp + 1..], &mut pend);
            r.scrub_screen(&take_text(&mut pend))
        };
        for f in frames(&text) {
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
        "set -g status off\nset -g prefix None\nunbind -a\nset -g escape-time 0\nset -g default-shell /bin/false\nset -g history-limit {HISTORY_LIMIT}\nset -g default-terminal {}\nset -g remain-on-exit off\nset -s extended-keys on\n",
        t.term()
    );
    // Whole or not at all, 0600; a link in the config's place is refused.
    t.dir()
        .write("tmux.conf", conf.as_bytes(), 0o600)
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
    // tmux hands a single word to `default-shell`, which runs nothing here: `env` makes it two. It also
    // puts that shell in the pane's SHELL, and a client runs its own commands with SHELL.
    c.args(["/usr/bin/env", "SHELL=/bin/bash"]);
    // In the pane's program and what it starts, not in tmux or in a viewer of it.
    if let Some(tag) = t.tag() {
        c.arg(format!("{}={tag}", app_platform::processes::MARK));
    }
    c.arg(program).args(args);
    if ok(&mut c).await {
        Ok(())
    } else {
        Err(StatusCode::BAD_GATEWAY)
    }
}

/// The screen alone, for a console that has shown nothing yet.
async fn capture_pane(t: &dyn PaneTarget, r: &Redactor) -> Option<String> {
    let mut c = tmux(t).ok()?;
    c.args(["capture-pane", "-p", "-e", "-t", NAME])
        .stdout(Stdio::piped());
    let o = timeout(Duration::from_secs(5), c.output())
        .await
        .ok()?
        .ok()?;
    if !o.status.success() || o.stdout.len() > CAPTURE_MAX {
        return None;
    }
    let text = String::from_utf8_lossy(&o.stdout).replace('\n', "\r\n");
    Some(r.scrub_screen(&text))
}

/// The redraw asked for, when it comes: what the stream held before it is already in it.
async fn redrawn(rx: &mut mpsc::Receiver<String>) -> Option<String> {
    timeout(Duration::from_secs(5), async {
        loop {
            let chunk = rx.recv().await?;
            if chunk.starts_with(REDRAW) {
                return Some(chunk);
            }
        }
    })
    .await
    .ok()?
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

        // The whole console, history first, as the stream itself tells it.
        let asked = stdin.write_all(redraw_command().as_bytes()).await.is_ok()
            && stdin.flush().await.is_ok();
        if asked && let Some(screen) = redrawn(&mut rx).await {
            capture_ok = true;
            // A blank one is left out: it would wipe the screen a later look finds.
            if has_visible_text(&screen) {
                initial.push_back(screen);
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
        look_at(t.as_ref());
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

    /// Whether this view watches that very pane: the lane it was attached to, not one started
    /// since under the same profile and agent.
    pub(in super::super) fn watches(&self, t: &Arc<dyn PaneTarget>) -> bool {
        std::ptr::addr_eq(Arc::as_ptr(&self.target), Arc::as_ptr(t))
    }

    /// The owner's keystrokes, or with `paste` their pasted text, into the pane this view watches. Nothing of
    /// them is kept. `Err` says why they did not go (never what they were).
    pub(in super::super) async fn send(
        &self,
        bytes: &[u8],
        paste: bool,
    ) -> std::result::Result<(), String> {
        if self.exited() {
            return Err(format!(
                "view ended (ended={} closed={} life={})",
                self.ended.load(Ordering::SeqCst),
                *self.closed.borrow(),
                *self.life.borrow()
            ));
        }
        put_in(self.target.as_ref(), bytes, paste).await
    }

    pub(in super::super) fn touch(&self) {
        look_at(self.target.as_ref());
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
        // What waits in `more` is older than what comes next: it goes first.
        while st.staged.len() < FRAME && st.more.is_empty() {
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
        st.staged.clear();
        st.more.clear();
        let mut g = self.stdin.lock().await;
        let Some(w) = g.as_mut() else {
            return Ok(self.packet(st.cursor, String::new(), true));
        };
        if w.write_all(redraw_command().as_bytes()).await.is_err() || w.flush().await.is_err() {
            return Err(StatusCode::BAD_GATEWAY);
        }
        let Some(first) = redrawn(&mut st.rx).await else {
            return Err(StatusCode::BAD_GATEWAY);
        };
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

/// The commands of tmux that put input into a pane or its buffers.
const TYPING: [&str; 4] = ["paste-buffer", "send-keys", "load-buffer", "set-buffer"];

/// Runs one fixed tmux command form on the lane's socket and returns what it printed.
/// `input` goes to its stdin (used for `load-buffer -`). `None` when tmux failed or timed out, or when the
/// command would type into a view-only pane.
pub(in super::super) async fn run(
    t: &dyn PaneTarget,
    args: &[&str],
    input: Option<&[u8]>,
) -> Option<Vec<u8>> {
    // F65 CR1: a view-only pane takes no input by any command of tmux, not only through `keys`.
    if !t.typing() && args.iter().any(|a| TYPING.contains(a)) {
        return None;
    }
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

/// Exact bytes into the session's current pane, written by tmux as they are: one tmux command line
/// loads them from its stdin into a buffer of their own and pastes it with `paste-buffer -r` (no
/// bracketed paste for keys, no LF→CR). No key handling and no client: `send-keys` goes through the target
/// client, which for a command line is the best client of the session, that is a read-only view,
/// and tmux 3.6a refused the owner's Enter there (F66). Views stay read-only. The buffer is named
/// at random (nothing of the input) and goes with the paste, or after a paste that failed: nothing
/// of the input is kept. First the pane leaves any mode of tmux (copy, view: `copy-mode -q`), as a
/// terminal goes back to the program when typed into: tmux 3.6a held a paste in a mode (F66).
/// `Err` names the cause (the tmux client could not start, timed out, or tmux refused, with its
/// first line of error), never the bytes.
pub(in super::super) async fn keys(
    t: &dyn PaneTarget,
    bytes: &[u8],
) -> std::result::Result<(), String> {
    put_in(t, bytes, false).await
}

/// [`keys`], or with `paste` the same as a bracketed paste (`paste-buffer -p`): tmux puts `ESC[200~` and
/// `ESC[201~` round the bytes only when the program in the pane asked for them (`ESC[?2004h`). When it did not,
/// they go as plain text, line breaks included. The bytes are not looked at here: what is pasted has already
/// lost what would close the paste (`mirror::pasted`).
pub(in super::super) async fn put_in(
    t: &dyn PaneTarget,
    bytes: &[u8],
    paste: bool,
) -> std::result::Result<(), String> {
    if bytes.is_empty() {
        return Err("nothing to send".into());
    }
    if !t.typing() {
        return Err("the pane is view only".into());
    }
    let buffer = format!("hh-in-{:016x}", OsRng.next_u64());
    let mut c = tmux(t).map_err(|e| format!("no tmux for the lane ({e})"))?;
    c.args(["copy-mode", "-q", "-t", NAME, ";"])
        .args(["load-buffer", "-b", &buffer, "-", ";"])
        .args(["paste-buffer", "-d", "-r", "-b", &buffer, "-t", NAME])
        .args(paste.then_some("-p"))
        .stdin(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c
        .spawn()
        .map_err(|e| format!("tmux did not start: {e} (open fds: {})", open_fds()))?;
    let mut input = child.stdin.take();
    let sent = timeout(Duration::from_secs(5), async move {
        if let Some(w) = input.as_mut() {
            w.write_all(bytes)
                .await
                .map_err(|e| format!("tmux took no input: {e}"))?;
        }
        drop(input);
        child
            .wait_with_output()
            .await
            .map_err(|e| format!("tmux was lost: {e}"))
    })
    .await
    .map_err(|_| "tmux did not answer in 5 s".to_owned())
    .and_then(|out| out);
    let failed = match sent {
        Ok(out) if out.status.success() => return Ok(()),
        Ok(out) => format!(
            "tmux refused ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .next()
                .unwrap_or_default()
        ),
        Err(cause) => cause,
    };
    // Loaded but not pasted: the buffer would hold the input.
    let _ = run(t, &["delete-buffer", "-b", &buffer], None).await;
    Err(failed)
}

/// How many files this process holds open, for a failure report (0 when it cannot be counted).
fn open_fds() -> usize {
    super::resources().open_fds().unwrap_or(0)
}

/// Whether the lane's tmux session exists.
pub(in super::super) async fn session_alive(t: &dyn PaneTarget) -> bool {
    run(t, &["has-session", "-t", NAME], None).await.is_some()
}

/// [`session_alive`] for a caller that cannot wait.
pub(in super::super) fn session_alive_sync(t: &dyn PaneTarget) -> bool {
    tmux_sync(t).is_ok_and(|mut c| {
        c.args(["has-session", "-t", NAME])
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// Used when the room stops or machine goes offline: the whole tmux server is closed. Returns once
/// the socket no longer answers (within 2 s): tmux answers `kill-server` before its server has
/// gone, and a session started on the same socket meanwhile would land in the dying server and end
/// with it (a line started after a restart, while the old line's tmux still ran). The socket is
/// asked every 25 ms; `false` when it still answers after 2 s.
pub(in super::super) async fn kill_server(t: &dyn PaneTarget) -> bool {
    if let Ok(mut c) = tmux(t) {
        c.arg("kill-server");
        let _ = ok(&mut c).await;
    }
    let deadline = StdInstant::now() + Duration::from_secs(2);
    loop {
        if run(t, &["list-sessions"], None).await.is_none() {
            return true;
        }
        if StdInstant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// Ends the tmux server an earlier process left on the socket in `folder`.
pub(in super::super) fn kill_left(folder: &super::Dir) {
    let Ok(bin) = tmux_bin() else { return };
    let _ = std::process::Command::new(bin)
        .arg("-S")
        .arg(folder.path().join("tmux.sock"))
        .arg("kill-server")
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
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

    /// The whole socket path is counted, its `/` too: 103 bytes fit and bind on every platform,
    /// 104 do not fit (macOS refuses to bind them; Linux takes 108, so there only the count).
    #[test]
    fn a_socket_path_of_103_bytes_fits_and_binds_and_104_does_not_fit() {
        let dir = super::super::resources().temp_short("sk").unwrap();
        let below = dir.path().as_os_str().len() + "/".len();
        for (whole, fits) in [(SOCKET_PATH_MAX, true), (SOCKET_PATH_MAX + 1, false)] {
            let name = "s".repeat(whole - below);
            assert_eq!(socket_fits(&dir, "/".len() + name.len()), fits, "{whole}");
            let sock = dir.join(&name).unwrap();
            assert_eq!(sock.as_os_str().len(), whole);
            let bound = std::os::unix::net::UnixListener::bind(&sock);
            if fits {
                bound.unwrap();
            } else if cfg!(target_os = "macos") {
                assert!(bound.is_err(), "{whole}");
            }
        }
    }

    /// The scratch folder while the socket fits there, else the short one, else a refusal. Each is
    /// this user's own 0700 folder.
    #[test]
    fn a_socket_folder_is_the_scratch_one_while_the_socket_fits_else_the_short_one() {
        let name = format!("k{}", std::process::id());
        let long = socket_dir(&name, "/tmux.sock".len()).unwrap();
        let room = SOCKET_PATH_MAX - long.path().as_os_str().len();
        assert_eq!(socket_dir(&name, room).unwrap().path(), long.path());
        let short = socket_dir(&name, room + 1).unwrap();
        assert_ne!(short.path(), long.path());
        let past = SOCKET_PATH_MAX - short.path().as_os_str().len() + 1;
        assert!(socket_dir(&name, past).is_err());
        for dir in [&long, &short] {
            let own = dir.stat("").unwrap();
            assert!(own.is_dir());
            assert_eq!(own.mode & 0o777, 0o700);
        }
        std::fs::remove_dir(long.path()).unwrap();
        std::fs::remove_dir(short.path()).unwrap();
    }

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
        // Split a Cyrillic letter (0xD0 0x9F) and "🚀" (0xF0 0x9F 0x9A 0x80) across separate %output payloads.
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

    /// The picture of the screen takes its place in the stream: nothing printed before it is drawn after it.
    #[tokio::test]
    async fn a_redraw_is_told_in_the_stream_between_the_output_before_it_and_after() {
        let said = "%output %0 before\\015\\012\n%begin 1 2 1\nhh-cursor 2 4 1\n%end 1 2 1\n\
                    %begin 1 3 1\nМостик\n%end 9 9 9\n\n%end 1 3 1\n%output %0 after\n";
        let (tx, mut rx) = mpsc::channel(8);
        let (_life, life) = watch::channel(false);
        let (_closed, closed) = watch::channel(false);
        let ended = Arc::new(AtomicBool::new(false));
        pump(said.as_bytes(), tx, Redactor::new(&[]), life, closed, ended).await;
        let mut told = Vec::new();
        while let Some(chunk) = rx.recv().await {
            told.push(chunk);
        }
        let redraw = format!("{REDRAW}Мостик\r\n%end 9 9 9\r\n\x1b[3;5H\x1b[?25h");
        assert_eq!(told, ["before\r\n".to_owned(), redraw, "after".to_owned()]);
    }
}
