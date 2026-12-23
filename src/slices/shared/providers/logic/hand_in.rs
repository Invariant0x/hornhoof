//! Decision B, the lane's side (F91): after the executor's work turn the task's branch of the agent's
//! clone goes to shared/task-copies as a bundle. The server never runs Git in the clone: the bundle is
//! made by Git entered into the copy, with no system or
//! global config, hooks and fsmonitor off, and written to its standard output; the lane puts those bytes
//! in the outbox task-copies lends to the work turn (`open_outbox`), and asks it to take them at the
//! commit the bundle names (`accept_work`). Without the boundary nothing is made and nothing is asked:
//! the work stays in the clone, and removing the copy keeps it. The one exception: in a container Git of
//! an agent assigned there runs as its CLI does, with no boundary of its own.

use super::super::super::{Dir, Lent};
use super::super::task_copy::{self, Copies};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Where Git is taken from: a fixed place, never `PATH` (looked up through the platform's resources).
pub(super) const GIT: [&str; 2] = ["/usr/bin/git", "/bin/git"];
/// The home Git gets inside the boundary: a folder of the lane's own (or, with no lane, of the hand-in's
/// own: `hand-in-<token>`), not the CLI's, not the profile's; empty when Git comes, gone when it ends.
pub(in super::super) const HOME: &str = "hand-in";
/// The largest bundle handed in (the work of one task); task-copies takes no larger (its MAX_BUNDLE, A3).
#[cfg(not(test))]
pub(super) const MAX_BUNDLE: u64 = 256 << 20;
#[cfg(test)]
pub(super) const MAX_BUNDLE: u64 = 1 << 20;
/// How long Git may take to make the bundle.
const TIMEOUT: Duration = Duration::from_secs(120);

/// What task-copies answered for the commit handed in.
#[derive(Debug)]
pub(in super::super) struct HandedIn {
    pub(super) outcome: String,
    pub(super) commit: String,
}

/// Whether a chat body is a turn on a task: only that turn hands in.
pub(in super::super) fn due(body: &Value) -> bool {
    body["taskId"].is_string()
}

/// Git's arguments: the task's branch only (in the ship's own repository the base beside it, which has no
/// other way there), to standard output, nothing the clone could make run.
fn args(task: &str, base: Option<&str>) -> Vec<String> {
    let branch = format!("refs/heads/task-{task}");
    let base = base.map(|base| format!("refs/heads/{base}"));
    [
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "bundle",
        "create",
        "--quiet",
        "-",
        branch.as_str(),
    ]
    .into_iter()
    .chain(base.as_deref())
    .map(str::to_owned)
    .collect()
}

/// In the copy of a task of the ship's own repository: what stands in for it, the copy's `origin`.
pub(super) const ORIGIN: &str = ".git/origin.git";

/// Git's arguments bringing the base the turn pushed into its `origin` into the copy's base, forward only.
/// Taken from the clone's own record of the push (`origin/<base>`): `origin` itself is written anew by any
/// opening of the copy, a turn torn before its hand-in and begun again included.
pub(super) fn pushed(base: &str) -> Vec<String> {
    let spec = format!("refs/remotes/origin/{base}:refs/heads/{base}");
    [
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "fetch",
        "--quiet",
        "--no-tags",
        "--update-head-ok",
        ".",
        spec.as_str(),
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Hands the work of `agent`'s turn on `task` in: the outbox, the bundle, and task-copies' answer for its
/// commit.
pub(in super::super) async fn run(
    copy: &Lent,
    place: &Dir,
    home: &str,
    agent: &str,
    task: &str,
    copies: &Copies,
) -> Result<HandedIn, &'static str> {
    // H1: Git's home is made empty for this hand-in and goes with it, whatever the answer.
    if place.exists(home) {
        place.remove_dir_all(home).map_err(|_| "storage")?;
    }
    place.create_dir_all(home, 0o700).map_err(|_| "storage")?;
    let done = within(copy, place, home, agent, task, copies).await;
    let _ = place.remove_dir_all(home);
    done
}

async fn within(
    copy: &Lent,
    place: &Dir,
    home: &str,
    agent: &str,
    task: &str,
    copies: &Copies,
) -> Result<HandedIn, &'static str> {
    let git = super::super::super::resources()
        .program(None, &GIT)
        .ok()
        .flatten()
        .ok_or("git_unavailable")?;
    let home = place.join(home).map_err(|_| "storage")?;
    let (bundle, outbox) = bundle_in(copy, &home, &git, agent, task, copies).await?;
    let commit = head_of(&bundle, task).ok_or("bundle_failed")?;
    let call = copies.call;
    outbox
        .write(format!("task-{task}.bundle"), &bundle, 0o600)
        .map_err(|_| "storage")?;
    let (who, what, at) = (agent.to_owned(), task.to_owned(), commit.clone());
    let answer = blocking(move || task_copy::accept_work(call, &who, &what, &at)).await?;
    // Only task-copies' own answers say the work reached the repository; anything else does not.
    let outcome = answer["outcome"]
        .as_str()
        .filter(|o| matches!(*o, "taken" | "unchanged"))
        .ok_or("copies_unavailable")?;
    Ok(HandedIn {
        outcome: outcome.to_owned(),
        commit,
    })
}

/// The line into the copy, the outbox lent to the work turn, then the bundle Git makes.
async fn bundle_in(
    copy: &Lent,
    home: &Path,
    git: &Path,
    agent: &str,
    task: &str,
    copies: &Copies,
) -> Result<(Vec<u8>, Lent), &'static str> {
    let call = copies.call;
    let (who, what) = (agent.to_owned(), task.to_owned());
    let (have, base) = blocking(move || Ok(task_copy::mirrored(call, &who, &what))).await?;
    if let Some(base) = &base {
        // What the turn pushed into the base of its `origin` (the ship's own repository inside the copy)
        // is the copy's base too, when it continues it; a push that does not is left there.
        let (program, line) = line_of(copy.enter(git, &pushed(base)))?;
        let _ = bundled(&program, &line, home, Vec::new(), MAX_BUNDLE).await;
    }
    let (program, mut line) = line_of(copy.enter(git, &args(task, base.as_deref())))?;
    // Git's arguments end the line. The history before what the mirror has stays out of the bundle; that
    // head's own change goes again, so a branch with nothing new still makes one that names it (`unchanged`).
    line.extend(have.map(|commit| format!("^{commit}^@")));
    let open = copies.open;
    let (who, what) = (agent.to_owned(), task.to_owned());
    let outbox = blocking(move || task_copy::outbox(open, &who, &what)).await?;
    let bundle = bundled(&program, &line, home, Vec::new(), MAX_BUNDLE).await?;
    Ok((bundle, outbox))
}

/// The hand-in as the turn's answer says it (`handIn` of `contract/chat-response.json`): `taken` or
/// `unchanged` at the commit, or `refused` with the reason. Never a refusal that reads as work taken.
pub(in super::super) fn answer(done: Result<HandedIn, &'static str>) -> Value {
    match done {
        Ok(h) => json!({ "outcome": h.outcome, "commit": h.commit }),
        Err(reason) => json!({ "outcome": "refused", "reason": reason }),
    }
}

/// An operation of task-copies off the async workers: it may wait for a Git step of its own.
async fn blocking<T: Send + 'static>(
    step: impl FnOnce() -> Result<T, &'static str> + Send + 'static,
) -> Result<T, &'static str> {
    tokio::task::spawn_blocking(step)
        .await
        .map_err(|_| "copies_unavailable")?
}

/// Runs the line and keeps what Git wrote: the bundle, at most `limit` bytes ([`MAX_BUNDLE`]), within
/// [`TIMEOUT`]; past the limit the program is ended and nothing is kept. N3: the bundle is held in memory
/// (at most 256 MiB, the hand-in of one turn at a time per lane) before it goes to the outbox; a stream
/// into the outbox would spare that, at the price of a partial file left on a failure.
pub(super) async fn bundled(
    program: &Path,
    line: &[String],
    home: &Path,
    input: Vec<u8>,
    limit: u64,
) -> Result<Vec<u8>, &'static str> {
    let mut child = tokio::process::Command::new(program)
        .args(line)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "bundle_failed")?;
    let mut stdin = child.stdin.take().ok_or("bundle_failed")?;
    // Written beside the reading; dropped at its end, so that Git sees the end of its input.
    tokio::spawn(async move { stdin.write_all(&input).await });
    let mut out = child.stdout.take().ok_or("bundle_failed")?;
    let read = tokio::time::timeout(TIMEOUT, async {
        let mut bytes = Vec::new();
        (&mut out)
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .await
            .map(|_| bytes)
    })
    .await;
    drop(out);
    let bytes = match read {
        Ok(Ok(bytes)) if u64::try_from(bytes.len()).is_ok_and(|n| n <= limit) => bytes,
        Ok(Ok(_)) => {
            let _ = child.kill().await;
            return Err("bundle_too_large");
        }
        _ => {
            let _ = child.kill().await;
            return Err("bundle_failed");
        }
    };
    match tokio::time::timeout(TIMEOUT, child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(bytes),
        _ => {
            let _ = child.kill().await;
            Err("bundle_failed")
        }
    }
}

/// The commit a bundle names for the task's branch `refs/heads/task-<task>`: exactly one line of its
/// header (v2 or v3; capabilities and prerequisites aside). Anything else names none.
pub(super) fn head_of(bundle: &[u8], task: &str) -> Option<String> {
    let end = bundle.windows(2).position(|w| w == b"\n\n")?;
    let header = std::str::from_utf8(&bundle[..end]).ok()?;
    let mut lines = header.lines();
    if !matches!(lines.next()?, "# v2 git bundle" | "# v3 git bundle") {
        return None;
    }
    let branch = format!("refs/heads/task-{task}");
    let mut found = None;
    for line in lines {
        if line.starts_with('@') || line.starts_with('-') {
            continue;
        }
        let (oid, name) = line.split_once(' ')?;
        if name != branch {
            continue;
        }
        let full = oid.len() == 40
            && oid
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if found.is_some() || !full {
            return None;
        }
        found = Some(oid.to_owned());
    }
    found
}

/// An entry line (`Lent::enter`) as the program and its arguments; a piece that is not text is
/// `unsafe_path`, as for the CLI's own entry.
pub(super) fn line_of(
    line: io::Result<Vec<OsString>>,
) -> Result<(PathBuf, Vec<String>), &'static str> {
    let mut pieces = line
        .map_err(|_| "unsafe_path")?
        .into_iter()
        .map(|piece| piece.into_string().map_err(|_| "unsafe_path"));
    let program = pieces.next().ok_or("unsafe_path")??;
    Ok((PathBuf::from(program), pieces.collect::<Result<_, _>>()?))
}

#[cfg(test)]
#[path = "../tests/hand_in_tests.rs"]
mod tests;
