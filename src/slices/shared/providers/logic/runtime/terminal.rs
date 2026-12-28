//! Read-only viewer of a private tmux session. The only input to tmux is a
//! fixed command form generated here; user text and raw shell never reach it.
use axum::http::StatusCode;
use rand_core::{OsRng, RngCore};
use std::{
    collections::HashMap,
    path::PathBuf,
    process::Stdio,
    sync::{LazyLock, Mutex as Std},
    time::{Duration, Instant as StdInstant},
};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

pub(in super::super) type Result<T> = std::result::Result<T, StatusCode>;
pub(in super::super) const VIEWER_IDLE_TTL: Duration = Duration::from_secs(15);
const NAME: &str = "orchestrator";

/// The shell a client runs its commands with: the image's own (`bash` beside this file), and bash itself where
/// there is none.
pub(super) fn shell() -> &'static str {
    let own = "/usr/local/lib/hornhoof/bash";
    if std::path::Path::new(own).exists() {
        own
    } else {
        "/bin/bash"
    }
}

/// Transport-independent specification for a private read-only tmux pane.
pub(in super::super) trait PaneTarget: Send + Sync {
    /// The pane's private folder: its tmux socket and config. A granted folder, never a bare path.
    fn dir(&self) -> &super::Dir;
    fn cwd(&self) -> PathBuf;
    fn env(&self) -> Vec<(String, String)>;
    fn command(&self) -> (PathBuf, Vec<String>);
    /// Its tmux is about to start: for a pane that keeps whether there is one to end.
    fn mark_tmux_started(&self) {}
    /// The mark of the line (`app_platform::processes`) that the pane's program is started with.
    fn tag(&self) -> Option<&str> {
        None
    }
    /// TERM inside the pane.
    fn term(&self) -> &str {
        "tmux-256color"
    }
}

/// When each pane was last looked at through a view, by its private folder.
static LOOKED: LazyLock<Std<HashMap<PathBuf, StdInstant>>> = LazyLock::new(Default::default);

/// A person has this pane open: a view of it was read or typed into just now.
pub(in super::super) fn watched(t: &dyn PaneTarget) -> bool {
    let looked = LOOKED.lock().unwrap_or_else(|e| e.into_inner());
    let at = looked.get(t.dir().path());
    at.is_some_and(|at| at.elapsed() < VIEWER_IDLE_TTL)
}

/// tmux session name inside every private socket.
pub(in super::super) const SESSION: &str = NAME;
/// Scrollback lines kept for every pane.
pub(in super::super) const HISTORY_LIMIT: u32 = 10_000;

/// The longest unix socket path every platform takes: macOS `sun_path` holds 104 bytes with its
/// NUL (Linux 108).
pub(in super::super) const SOCKET_PATH_MAX: usize = 103;

/// Whether a socket `tail` bytes long below `dir` (its `/` counted: `"/tmux.sock".len()`) fits
/// [`SOCKET_PATH_MAX`] as a whole path.
pub(in super::super) fn socket_fits(dir: &super::Dir, tail: usize) -> bool {
    dir.path().as_os_str().len() + tail <= SOCKET_PATH_MAX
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
    let mut c = Command::from(tmux_sync(t)?);
    c.kill_on_drop(true);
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

async fn ok(c: &mut Command, limit: Duration) -> bool {
    matches!(timeout(limit, c.status()).await, Ok(Ok(st)) if st.success())
}

pub(in super::super) async fn start(t: &dyn PaneTarget, cols: u16, rows: u16) -> Result<()> {
    let conf = format!(
        "set -g status off\nset -g prefix None\nunbind -a\nset -g escape-time 0\nset -g default-shell /bin/false\nset -g history-limit {HISTORY_LIMIT}\nset -g default-terminal {}\nset -g remain-on-exit off\nset -s extended-keys on\n",
        t.term()
    );
    // Whole or not at all, 0600; a link in the config's place is refused.
    t.dir()
        .write("tmux.conf", conf.as_bytes(), 0o600)
        .map_err(|e| {
            eprintln!("lane: tmux.conf: {e}");
            StatusCode::BAD_GATEWAY
        })?;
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
    c.args(["/usr/bin/env", &format!("SHELL={}", shell())]);
    // In the pane's program and what it starts, not in tmux or in a viewer of it.
    if let Some(tag) = t.tag() {
        c.arg(format!("{}={tag}", app_platform::processes::MARK));
    }
    c.arg(program).args(args);
    // A start has the time of a start: a tmux that is slow to open the pane is not killed for it.
    if !ok(&mut c, super::super::places::CLIENT_START).await {
        return Err(StatusCode::BAD_GATEWAY);
    }
    // The pane's program only: tmux keeps the server's own number.
    let pane = ["display-message", "-p", "-t", NAME, "#{pane_pid}"];
    if let Some(out) = run(t, &pane, None).await
        && let Ok(pid) = String::from_utf8_lossy(&out).trim().parse()
    {
        app_platform::processes::expendable(pid);
    }
    Ok(())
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
    // No clock: a starved machine pastes late. A turn that is stopped or paused drops this wait ([`NativeLane`]).
    let sent = async move {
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
    }
    .await;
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

/// Whether tmux itself says no: one that did not answer in 5 s (a starved machine) has said nothing, and the
/// next look asks again.
async fn denies(t: &dyn PaneTarget, args: &[&str]) -> bool {
    let Ok(mut c) = tmux(t) else {
        return true;
    };
    c.args(args);
    match timeout(Duration::from_secs(5), c.status()).await {
        Ok(Ok(status)) => !status.success(),
        // Its folder is gone: no later look finds more.
        Ok(Err(error)) => error.kind() == std::io::ErrorKind::NotFound,
        Err(_) => false,
    }
}

/// Whether the lane's tmux session exists.
pub(in super::super) async fn session_alive(t: &dyn PaneTarget) -> bool {
    !denies(t, &["has-session", "-t", NAME]).await
}

/// Used when the room stops or machine goes offline: the whole tmux server is closed. Returns once
/// the socket no longer answers (within 2 s): tmux answers `kill-server` before its server has
/// gone, and a session started on the same socket meanwhile would land in the dying server and end
/// with it (a line started after a restart, while the old line's tmux still ran). The socket is
/// asked every 25 ms; `false` when it still answers after 2 s.
pub(in super::super) async fn kill_server(t: &dyn PaneTarget) -> bool {
    if let Ok(mut c) = tmux(t) {
        c.arg("kill-server");
        let _ = ok(&mut c, Duration::from_secs(5)).await;
    }
    let deadline = StdInstant::now() + Duration::from_secs(2);
    loop {
        if denies(t, &["list-sessions"]).await {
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
}
