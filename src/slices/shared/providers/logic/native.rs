//! Native Rust process boundaries for the official Kimi 2.10 and Antigravity CLIs.
//! No legacy bridge, no custom IPC, and no diagnostics leave this module.
use super::{
    profiles::Target,
    session::private_dir,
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
    time::timeout,
};

const MISSING: &str = "Provider client unavailable";
const SIGNIN: &str = "Sign-in was not confirmed";
const FAILED: &str = "Provider did not return a reply";
const CAP: u64 = 2 * 1024 * 1024;

/// What a native TUI lane of Kimi or Antigravity runs: the CLI binary (Kimi: node and the script
/// it runs) and the model and effort the request names. A task's OpenCode lane (the hook-up) runs the
/// runtime's OpenCode (`HORNHOOF_OPENCODE_BIN`, else the installed one) and the model of its gateway,
/// never one the request names.
pub(super) fn lane_spec(cli: super::lane::Cli, body: &Value) -> Result<super::lane::Spec, String> {
    use super::lane::Cli;
    // "Auto" or nothing chosen: no flag, the CLI's own choice (V1).
    let (model, chosen_effort) = super::lane::assignment::choice(body);
    let (bin, lead, effort) = match cli {
        Cli::Kimi => (
            binary("HORNHOOF_NODE_BIN", "/usr/local/bin/node")?,
            vec![
                binary("HORNHOOF_KIMI_JS", "/opt/hornhoof/kimi/main.mjs")?
                    .to_string_lossy()
                    .into_owned(),
            ],
            None,
        ),
        Cli::Antigravity => (
            binary("HORNHOOF_ANTIGRAVITY_BIN", "/usr/local/bin/antigravity")?,
            vec![],
            chosen_effort,
        ),
        Cli::OpenCode => {
            return Ok(super::lane::Spec {
                cli,
                bin: super::runtime::opencode_bin().map_err(|_| MISSING)?,
                lead: vec![],
                model: None,
                effort: None,
            });
        }
        Cli::Claude => return Err(MISSING.into()),
    };
    Ok(super::lane::Spec {
        cli,
        bin,
        lead,
        model,
        effort,
    })
}

pub(super) fn handles(kind: &str) -> bool {
    matches!(kind, "kimi" | "antigravity")
}

fn binary(key: &str, default: &str) -> Result<PathBuf, String> {
    let path = super::super::resources()
        .env_path(key)
        .ok()
        .flatten()
        .or_else(|| {
            let client = match key {
                "HORNHOOF_KIMI_JS" => super::clients::Client::Kimi,
                "HORNHOOF_ANTIGRAVITY_BIN" => super::clients::Client::Antigravity,
                _ => return None,
            };
            super::clients::downloaded(client)
        })
        .unwrap_or_else(|| default.into());
    if path.is_absolute() && path.is_file() {
        Ok(path)
    } else {
        Err(MISSING.into())
    }
}

// Verified against target/reference/pinned-help.txt: Kimi 2.10 prompt mode only
// supports `-p, --prompt <prompt>` and has no stdin/file prompt option. This
// 4-line static ESM bootstrap is an entrypoint into the mandatory official Kimi
// CLI only (no JS business logic, no custom IPC, no legacy bridge): it reads
// stdin into in-process `process.argv` so plaintext prompts never appear in OS
// argv, process env, or disk logs. No user text is interpreted as JavaScript.
const KIMI_STDIN: &str = r#"import {readFileSync} from "node:fs";
import {pathToFileURL} from "node:url";
process.argv.push("--prompt",readFileSync(0,"utf8"));
await import(pathToFileURL(process.argv[1]).href);"#;

fn command(kind: &str, home: &Path, work: &Path, chat: bool) -> Result<Command, String> {
    private_dir(home)?;
    let mut cmd = match kind {
        "kimi" => {
            let mut node = Command::new(binary("HORNHOOF_NODE_BIN", "/usr/local/bin/node")?);
            if chat {
                node.args(["--input-type=module", "-e", KIMI_STDIN]);
            }
            node.arg(binary("HORNHOOF_KIMI_JS", "/opt/hornhoof/kimi/main.mjs")?);
            node
        }
        "antigravity" => Command::new(binary(
            "HORNHOOF_ANTIGRAVITY_BIN",
            "/usr/local/bin/antigravity",
        )?),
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
        .env("PATH", "/usr/bin:/bin")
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
    let mut cmd = command(kind, home, home, false)?;
    let code = timeout(
        Duration::from_secs(12),
        cmd.args(["login", "--status"])
            .stdout(Stdio::null())
            .status(),
    )
    .await
    .map_err(|_| SIGNIN)?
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
async fn challenge(
    stream: impl AsyncRead + Unpin,
    kimi: bool,
    tx: mpsc::Sender<(String, Option<String>)>,
) {
    let mut reader = BufReader::new(stream.take(128 * 1024));
    let mut line = String::new();
    let mut link = None;
    let mut sent = false;
    while let Ok(n) = reader.read_line(&mut line).await {
        if n == 0 {
            return;
        }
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
}

pub(super) struct Login {
    child: Child,
    stage: Verified,
    kind: String,
}
pub(super) async fn login(target: &Target) -> Result<(String, Option<String>, Login), String> {
    let base = target.home.parent().ok_or(SIGNIN)?;
    private_dir(base)?;
    let fresh = Scratch::create(base)?;
    let home = fresh.0.join("home");
    let kimi = target.kind == "kimi";
    let mut cmd = command(&target.kind, &home, &home, false)?;
    if kimi {
        cmd.args(["login", "--region", "global"]);
    } else {
        cmd.args(["login", "--no-browser"]).stdin(Stdio::piped());
    }
    let mut child = cmd.stderr(Stdio::piped()).spawn().map_err(|_| MISSING)?;
    let (tx, mut rx) = mpsc::channel(2);
    tokio::spawn(challenge(
        child.stdout.take().ok_or(SIGNIN)?,
        kimi,
        tx.clone(),
    ));
    tokio::spawn(challenge(child.stderr.take().ok_or(SIGNIN)?, kimi, tx));
    let (url, code) = timeout(Duration::from_secs(30), rx.recv())
        .await
        .map_err(|_| SIGNIN)?
        .ok_or(SIGNIN)?;
    Ok((
        url,
        code,
        Login {
            child,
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
        if !self.child.wait().await.map_err(|_| SIGNIN)?.success()
            || !verified(&self.kind, &self.stage.fresh.0.join("home")).await?
        {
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
    let mut cmd = command(&target.kind, &target.home, &work.0, false).ok()?;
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

pub(super) async fn records(
    mut cmd: Command,
    input: &str,
    mut consume: impl FnMut(Value),
) -> Result<bool, String> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| MISSING)?;
    let mut stdin = child.stdin.take().ok_or(FAILED)?;
    let mut stdout = BufReader::new(child.stdout.take().ok_or(FAILED)?.take(CAP + 1));
    // A turn: no clock ends it. Dropping this future kills the client.
    let future = async move {
        let send = async move {
            stdin.write_all(input.as_bytes()).await?;
            stdin.shutdown().await
        };
        let receive = async {
            let mut line = String::new();
            let mut bytes = 0;
            loop {
                let n = stdout.read_line(&mut line).await?;
                if n == 0 {
                    break;
                }
                bytes += n as u64;
                if bytes > CAP {
                    return Err(std::io::ErrorKind::InvalidData.into());
                }
                if !line.trim().is_empty() {
                    consume(serde_json::from_str(&line)?);
                }
                line.clear();
            }
            Ok::<_, std::io::Error>(())
        };
        tokio::try_join!(send, receive)?;
        child.wait().await
    };
    Ok(future.await.map_err(|_| FAILED)?.success())
}

#[cfg(test)]
#[path = "../tests/native_tests.rs"]
mod tests;
