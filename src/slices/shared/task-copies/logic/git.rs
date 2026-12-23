//! The only way this slice runs Git: the system `git` with arguments written in this slice, never a shell.
//! Hooks of the repository, fsmonitor and the `ext::` transport are off; Git never asks for a password
//! (a private repository uses the credentials Git already has on this machine, so only the runs that talk
//! to the remote read the machine's own Git config; local runs read the repository's config alone).
//! A task's copy is the CLI's to write, its `.git` included: Git over a copy goes only through
//! [`git_copy`], never by finding the repository from the copy (F65 G1). Output is bounded and any
//! `user:secret@` in it is masked before it reaches a response or a log.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MAX_OUTPUT: usize = 64 * 1024;
const LOCAL_TIMEOUT: Duration = Duration::from_secs(60);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(600);

/// What one `git` run returned.
#[derive(Debug)]
pub(super) struct Run {
    pub(super) code: Option<i32>,
    pub(super) out: String,
    pub(super) err: String,
}

impl Run {
    pub(super) fn ok(&self) -> bool {
        self.code == Some(0)
    }
    pub(super) fn line(&self) -> String {
        self.out.trim().to_owned()
    }
}

#[derive(Clone, Copy)]
pub(super) enum Reach {
    /// Works on local refs and files only.
    Local,
    /// Talks to the remote (`fetch`, `push`): a longer time limit.
    Network,
}

/// Which transports Git may use: production talks to `https` remotes only; the tests also reach a local bare repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Transports {
    Https,
    HttpsAndLocal,
}

/// Where Git finds the repository: always named, never searched for.
#[derive(Clone, Copy)]
enum Repo<'a> {
    /// No repository (`init`, `config --file`): the search stops at the folder itself.
    Outside,
    /// A mirror the server keeps, named as the git dir: one without HEAD is no repository, never one above.
    Mirror,
    /// A task's copy: the server's git dir for it, the mirror as the common dir, the copy as the work tree.
    Copy {
        git_dir: &'a Path,
        common_dir: &'a Path,
    },
}

/// `git -C <dir> <args>` in a folder that is no repository (`init`, `config --file`), with the fixed
/// safety settings; Git searches no folder above it. `args` come from this slice, never from a request.
pub(super) fn git(
    dir: &Path,
    transports: Transports,
    reach: Reach,
    args: &[&str],
) -> Result<Run, String> {
    run(dir, Repo::Outside, transports, reach, args)
}

/// Git on a mirror the server keeps (`--git-dir=<mirror>`): never in a task's copy, see [`git_copy`].
pub(super) fn git_mirror(
    mirror: &Path,
    transports: Transports,
    reach: Reach,
    args: &[&str],
) -> Result<Run, String> {
    run(mirror, Repo::Mirror, transports, reach, args)
}

/// The key for the server's own git, in its environment only; the machine's own helpers are not asked, and
/// the key is given to the host of `url` alone: a redirect to another one is given nothing.
/// An empty login is what a token alone goes with.
pub(super) fn with_key(command: &mut Command, url: &str, (login, key): &(String, String)) {
    let login = if login.is_empty() {
        "x-access-token"
    } else {
        login
    };
    // `scheme://host[:port]` of the address; a path on this computer is its own.
    let host = url.find("://").map_or(url, |at| {
        url[at + 3..]
            .find('/')
            .map_or(url, |path| &url[..at + 3 + path])
    });
    let helper = r#"!f() { test "$1" = get && printf "username=%s\npassword=%s\n" "$SHIP_LOGIN" "$SHIP_KEY"; }; f"#;
    command
        .env(
            "GIT_CONFIG_PARAMETERS",
            format!("'credential.helper=' 'credential.{host}.helper={helper}'"),
        )
        .env("SHIP_LOGIN", login)
        .env("SHIP_KEY", key);
}

/// [`git_mirror`] talking to the remote with a key.
pub(super) fn git_mirror_keyed(
    mirror: &Path,
    transports: Transports,
    url: &str,
    key: &(String, String),
    args: &[&str],
) -> Result<Run, String> {
    let mut command = command(mirror, Repo::Mirror, transports, Reach::Network, args);
    with_key(&mut command, url, key);
    finish(command, NETWORK_TIMEOUT)
}

/// Git over a task's copy (F65 G1). The server names the git dir it keeps for the copy
/// (`<mirror>/worktrees/<task>`) and the copy as the work tree, so the copy's `.git` is never read and only
/// the mirror's config applies: a filter, diff driver, hook or include the CLI wrote in the copy is never
/// found. The mirror is also named as the common dir (`GIT_COMMON_DIR`, G1c), so the git dir's `commondir`
/// is never followed. Submodules are not entered (their `.git` is the CLI's too); local runs only.
pub(super) fn git_copy(
    git_dir: &Path,
    common_dir: &Path,
    work_tree: &Path,
    transports: Transports,
    args: &[&str],
) -> Result<Run, String> {
    run(
        work_tree,
        Repo::Copy {
            git_dir,
            common_dir,
        },
        transports,
        Reach::Local,
        args,
    )
}

/// `git` with the fixed safety settings, the repository named as `repo` says, stdin closed and its
/// output piped.
fn command(
    dir: &Path,
    repo: Repo<'_>,
    transports: Transports,
    reach: Reach,
    args: &[&str],
) -> Command {
    let local = match transports {
        Transports::Https => "protocol.file.allow=never",
        Transports::HttpsAndLocal => "protocol.file.allow=always",
    };
    let mut command = Command::new("git");
    command.arg("-C").arg(dir);
    match repo {
        Repo::Outside => {
            if let Some(parent) = dir.parent() {
                command.env("GIT_CEILING_DIRECTORIES", parent);
            }
        }
        Repo::Mirror => {
            command.arg(named("--git-dir=", dir));
        }
        Repo::Copy { git_dir, .. } => {
            command
                .arg(named("--git-dir=", git_dir))
                .arg(named("--work-tree=", dir))
                .args([
                    "-c",
                    "submodule.recurse=false",
                    "-c",
                    "diff.ignoreSubmodules=all",
                ]);
        }
    }
    if let Reach::Local = reach {
        // The machine's own config (and the drivers or templates it names) is for talking to the remote.
        command.env("GIT_CONFIG_GLOBAL", "/dev/null");
    }
    command
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "protocol.allow=never",
            "-c",
            "protocol.https.allow=always",
            "-c",
            local,
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "core.askPass=",
            "-c",
            "credential.interactive=false",
            "-c",
            "core.attributesFile=/dev/null",
        ])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("LC_ALL", "C")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_CONFIG_COUNT")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Repo::Copy { common_dir, .. } = repo {
        // G1c: the common dir is the mirror whatever the git dir's `commondir` says.
        command.env("GIT_COMMON_DIR", common_dir);
    }
    command
}

fn run(
    dir: &Path,
    repo: Repo<'_>,
    transports: Transports,
    reach: Reach,
    args: &[&str],
) -> Result<Run, String> {
    let limit = match reach {
        Reach::Local => LOCAL_TIMEOUT,
        Reach::Network => NETWORK_TIMEOUT,
    };
    finish(command(dir, repo, transports, reach, args), limit)
}

/// Runs `command` to its end or to `limit`. It runs in a process group of its own, and the whole group is
/// ended with it: a helper it started (`git-remote-https`) holds the output open for as long as it lives.
pub(super) fn finish(mut command: Command, limit: Duration) -> Result<Run, String> {
    let mut child = command
        .process_group(0)
        .spawn()
        .map_err(|_| "git is not available on this machine".to_owned())?;
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                // The shell's own `kill` takes a group; the standard library signals one process.
                let _ = Command::new("/bin/sh")
                    .args(["-c", "kill -s KILL -- \"-$1\"", "sh"])
                    .arg(child.id().to_string())
                    .status();
                let _ = child.wait();
                break None;
            }
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    let Some(status) = status else {
        return Err("git took too long and was stopped".into());
    };
    Ok(Run {
        code: status.code(),
        out: mask(&out),
        err: mask(&err),
    })
}

fn named(flag: &str, path: &Path) -> OsString {
    let mut arg = OsString::from(flag);
    arg.push(path);
    arg
}

/// Reads a pipe to its end, keeping at most `MAX_OUTPUT` bytes.
fn drain(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        if let Some(mut pipe) = pipe {
            let mut buf = [0u8; 8192];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let room = MAX_OUTPUT.saturating_sub(kept.len());
                kept.extend_from_slice(&buf[..n.min(room)]);
            }
        }
        String::from_utf8_lossy(&kept).into_owned()
    })
}

/// Git on a mirror the server keeps, its output read whole within `limit` and at most `cap` bytes (F65 P3:
/// a Git that writes nothing and does not end never holds the caller). Git not done by then is ended and
/// the run is an error. Returns the output and whether Git ended well. Local runs only.
pub(super) fn git_mirror_capped(
    mirror: &Path,
    transports: Transports,
    args: &[&str],
    cap: u64,
    limit: Duration,
) -> Result<(Vec<u8>, bool), String> {
    let started = Instant::now();
    let mut command = command(mirror, Repo::Mirror, transports, Reach::Local, args);
    command.stdin(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|_| "git is not available on this machine".to_owned())?;
    let err = drain(child.stderr.take());
    let Some(out) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("git gave no output".into());
    };
    // Past the cap the reader lets go of the pipe, so a Git still writing ends on it.
    let got = read_within(out, cap, limit);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if got.is_some() && started.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let _ = err.join();
    let bytes = got.ok_or_else(|| "git took too long".to_owned())?;
    Ok((bytes, status.is_some_and(|s| s.success())))
}

/// What `out` gives up to its end or `cap` bytes, read on a thread of its own and waited for at most
/// `limit`: `None` when the time ran out first or the read failed. A reader left behind ends when its pipe
/// does (the caller ends the process that holds it).
pub(super) fn read_within(
    out: impl Read + Send + 'static,
    cap: u64,
    limit: Duration,
) -> Option<Vec<u8>> {
    let (sent, got) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = out.take(cap).read_to_end(&mut bytes).map(|_| bytes);
        let _ = sent.send(read.ok());
    });
    got.recv_timeout(limit).ok().flatten()
}

/// Git on a mirror the server keeps, its output handed to `read` as it comes, with no cap (a whole tree's
/// listing, the contents of its files); `input` goes to its stdin. Local runs only. Returns what `read`
/// made and whether Git ended well; a `read` that stops early ends Git.
pub(super) fn git_mirror_stream<T>(
    mirror: &Path,
    transports: Transports,
    args: &[&str],
    input: Vec<u8>,
    read: impl FnOnce(&mut dyn BufRead) -> T,
) -> Result<(T, bool), String> {
    let mut command = command(mirror, Repo::Mirror, transports, Reach::Local, args);
    command.stdin(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|_| "git is not available on this machine".to_owned())?;
    let stdin = child.stdin.take();
    let writer = std::thread::spawn(move || {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(&input);
        }
    });
    let err = drain(child.stderr.take());
    let got = match child.stdout.take() {
        Some(out) => read(&mut BufReader::new(out)),
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("git gave no output".into());
        }
    };
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < LOCAL_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let _ = writer.join();
    let _ = err.join();
    Ok((got, status.is_some_and(|s| s.success())))
}

/// `https://user:secret@host` → `https://…@host` wherever it appears.
pub(super) fn mask(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c.is_whitespace() || c == '/' || c == '\'' || c == '"')
            .unwrap_or(tail.len());
        match tail[..end].rfind('@') {
            Some(cred) => {
                out.push('…');
                out.push_str(&tail[cred..end]);
            }
            None => out.push_str(&tail[..end]),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}
