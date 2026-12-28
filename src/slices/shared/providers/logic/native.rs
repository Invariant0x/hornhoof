//! Native Rust process boundaries for the official Kimi 2.10 and Antigravity CLIs.
//! No legacy bridge, no custom IPC, and no diagnostics leave this module.
use super::{
    client_api::node,
    clients::Client,
    profiles::Target,
    session::{grant_of, private_dir},
    staging::{Scratch, Verified},
};
use reqwest::Url;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::mpsc,
    task::JoinHandle,
    time::timeout,
};

const MISSING: &str = "Provider client unavailable";
const SIGNIN: &str = "Sign-in was not confirmed";
/// The provider did not take the code the person pasted.
pub(super) const REFUSED: &str = "The provider did not take the code";
const SLOW: &str = "The provider client did not answer";

pub(super) fn handles(kind: &str) -> bool {
    matches!(kind, "kimi" | "antigravity")
}

fn there(path: PathBuf) -> Result<PathBuf, String> {
    if path.is_absolute() && path.is_file() {
        Ok(path)
    } else {
        Err(MISSING.into())
    }
}

fn command(kind: &str, home: &Path, work: &Path) -> Result<Command, String> {
    private_dir(home)?;
    if kind == "antigravity" {
        let (dir, rel) = grant_of(home).ok_or(MISSING)?;
        super::places::prepare_antigravity_home(&dir, &rel)?;
    }
    let mut cmd = match kind {
        "kimi" => {
            let mut node = Command::new(there(node())?);
            node.arg(there(Client::Kimi.installed())?);
            node
        }
        "antigravity" => Command::new(there(Client::Antigravity.installed())?),
        _ => return Err(MISSING.into()),
    };
    cmd.env_clear()
        .env("HOME", home)
        .env("KIMI_CODE_HOME", home)
        .env("TMPDIR", work)
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .env("BROWSER", "/usr/bin/false")
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .env("LANG", "C.UTF-8")
        .env("PATH", app_platform::processes::search_path())
        .current_dir(work)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Ok(cmd)
}

pub(super) async fn signed_in(t: &Target) -> Result<bool, String> {
    verified(&t.kind, &t.home).await
}
async fn verified(kind: &str, home: &Path) -> Result<bool, String> {
    if !home.try_exists().map_err(|_| SIGNIN)? {
        return Ok(false);
    }
    if kind == "kimi" {
        // Kimi 2.10 has no login --status. Require the same credential
        // container V2 archives after a successful login, never read it.
        // The home is built from a provider grant; no link is followed on the way.
        let Some((grant, rel)) = super::staging::granted(home) else {
            return Ok(false);
        };
        let dir = rel.join("credentials");
        if !grant.stat(&dir).is_ok_and(|s| s.is_dir()) {
            return Ok(false);
        }
        return Ok(grant.list(&dir).map_err(|_| SIGNIN)?.iter().any(|entry| {
            entry.kind == super::super::Kind::File
                && grant
                    .stat(dir.join(&entry.name))
                    .is_ok_and(|s| s.is_file() && s.len > 0)
        }));
    }
    let mut cmd = command(kind, home, home)?;
    // A client of hundreds of megabytes starts in seconds on a busy computer.
    let code = timeout(
        super::places::CLIENT_START,
        cmd.args(["login", "--status"])
            .stdout(Stdio::null())
            .status(),
    )
    .await
    .map_err(|_| SLOW)?
    .map_err(|_| SIGNIN)?;
    match code.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(SIGNIN.into()),
    }
}

fn site(kind: &str, raw: &str) -> bool {
    if raw.len() > 8192
        || !raw.starts_with("https://")
        || raw.contains('\\')
        || raw.chars().any(char::is_whitespace)
    {
        return false;
    }
    let authority = raw
        .trim_start_matches("https://")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if authority.contains(['@', ':']) || url.fragment().is_some() || url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    match kind {
        "kimi" => ["kimi.com", "kimi.ai"].iter().any(|&domain| {
            host == domain
                || host
                    .strip_suffix(domain)
                    .is_some_and(|s| s.ends_with('.') && s.len() > 1)
        }),
        "antigravity" => {
            host == "accounts.google.com"
                && matches!(url.path(), "/o/oauth2/auth" | "/o/oauth2/v2/auth")
                && url.query().is_some()
        }
        _ => false,
    }
}

// Bounded line reader handles either stdout or stderr and continues to
// drain after the initial challenge so a sign-in cannot block on a full pipe.
// At the end it says whether the client told that the code was refused.
async fn challenge(
    stream: impl AsyncRead + Unpin,
    kimi: bool,
    tx: mpsc::Sender<(String, Option<String>)>,
) -> bool {
    let mut reader = BufReader::new(stream.take(128 * 1024));
    let mut line = String::new();
    let mut link = None;
    let mut sent = false;
    let mut refused = false;
    while let Ok(n) = reader.read_line(&mut line).await {
        if n == 0 {
            break;
        }
        // OAuth's own word for a code that is wrong, used or too old.
        refused |= line.contains("invalid_grant");
        if !sent {
            let text = line.trim();
            if kimi {
                if let Some((_, url)) = text.split_once("Opening browser for Kimi device login: ") {
                    link = site("kimi", url).then(|| url.to_owned())
                }
                if let Some((_, code)) = text.split_once("enter code: ")
                    && super::login::code_ok(code)
                    && let Some(url) = link.take()
                {
                    let _ = tx.send((url, Some(code.to_owned()))).await;
                    sent = true;
                }
            } else if let Some(url) = text.split_whitespace().find(|s| site("antigravity", s)) {
                let _ = tx.send((url.to_owned(), None)).await;
                sent = true;
            }
        }
        line.clear();
    }
    refused
}

pub(super) struct Login {
    child: Child,
    said: [JoinHandle<bool>; 2],
    stage: Verified,
    kind: String,
}
pub(super) async fn login(target: &Target) -> Result<(String, Option<String>, Login), String> {
    let base = target.home.parent().ok_or(SIGNIN)?;
    private_dir(base)?;
    let fresh = Scratch::create(base)?;
    let home = fresh.0.join("home");
    let kimi = target.kind == "kimi";
    let mut cmd = command(&target.kind, &home, &home)?;
    if kimi {
        cmd.args(["login", "--region", "global"]);
    } else {
        cmd.args(["login", "--no-browser"]).stdin(Stdio::piped());
    }
    let mut child = cmd.stderr(Stdio::piped()).spawn().map_err(|_| MISSING)?;
    let (tx, mut rx) = mpsc::channel(2);
    let said = [
        tokio::spawn(challenge(
            child.stdout.take().ok_or(SIGNIN)?,
            kimi,
            tx.clone(),
        )),
        tokio::spawn(challenge(child.stderr.take().ok_or(SIGNIN)?, kimi, tx)),
    ];
    let (url, code) = timeout(Duration::from_secs(120), rx.recv())
        .await
        .map_err(|_| SIGNIN)?
        .ok_or(SIGNIN)?;
    Ok((
        url,
        code,
        Login {
            child,
            said,
            stage: Verified {
                fresh,
                target: target.home.clone(),
            },
            kind: target.kind.clone(),
        },
    ))
}

impl Login {
    pub(super) async fn finish(
        mut self,
        channel: Option<mpsc::Receiver<String>>,
    ) -> Result<Verified, String> {
        if let Some(mut codes) = channel {
            let code = codes.recv().await.ok_or(SIGNIN)?;
            let mut stdin = self.child.stdin.take().ok_or(SIGNIN)?;
            stdin.write_all(code.as_bytes()).await.map_err(|_| SIGNIN)?;
            stdin.write_all(b"\n").await.map_err(|_| SIGNIN)?;
            stdin.shutdown().await.map_err(|_| SIGNIN)?;
        }
        if !self.child.wait().await.map_err(|_| SIGNIN)?.success() {
            for said in self.said {
                // A process the client left behind may hold the pipe: the end is not waited for long.
                if matches!(timeout(Duration::from_secs(2), said).await, Ok(Ok(true))) {
                    return Err(REFUSED.into());
                }
            }
            return Err(SIGNIN.into());
        }
        // Antigravity's own exit 0 is its word, as Codex's is; Kimi's check only looks for the file it leaves.
        if self.kind == "kimi" && !verified(&self.kind, &self.stage.fresh.0.join("home")).await? {
            return Err(SIGNIN.into());
        }
        Ok(self.stage)
    }
}

pub(super) async fn query_antigravity(target: &Target, models: bool) -> Option<Value> {
    const LIMIT: usize = 256 * 1024;
    if target.kind != "antigravity" {
        return None;
    }
    let work = Scratch::temporary().ok()?;
    let mut cmd = command(&target.kind, &target.home, &work.0).ok()?;
    if models {
        cmd.arg("models");
    } else {
        cmd.args(["--print=/usage", "--output-format", "json"]);
    }
    let bytes = timeout(Duration::from_secs(45), async {
        let mut child = cmd.spawn().ok()?;
        let mut out = Vec::new();
        child
            .stdout
            .take()?
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut out)
            .await
            .ok()?;
        if out.len() > LIMIT {
            return None;
        }
        child.wait().await.ok()?.success().then_some(out)
    })
    .await
    .ok()??;
    if models {
        let raw = String::from_utf8(bytes).ok()?;
        let value = json!({"models": super::options::antigravity(&raw)});
        value["models"]
            .as_array()
            .is_some_and(|list| !list.is_empty())
            .then_some(value)
    } else {
        super::antigravity::usage(&bytes)
    }
}

#[cfg(test)]
#[path = "../tests/native_tests.rs"]
mod tests;
