//! Official Claude CLI adapter. Only the CLI handles subscription credentials.
//! A cancelled login cannot replace a working profile.
use super::session::private_dir;
use super::staging::{Scratch, Verified};
use serde_json::Value;
use std::{
    env,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdin, Command},
    sync::mpsc,
    time::timeout,
};

const MISSING: &str = "Claude Code CLI недоступен";
const DIRECTORY: &str = "Не удалось подготовить профиль Claude";
const SIGNIN: &str = "Не удалось подтвердить вход в Claude";
const CAP: u64 = 2 * 1024 * 1024;
const START: Duration = Duration::from_secs(28);
const STATUS: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub(super) struct Client {
    binary: PathBuf,
}

impl Client {
    pub(super) fn installed() -> Self {
        let binary = env::var_os("HORNHOOF_CLAUDE_BIN")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/usr/local/bin/claude"));
        Self { binary }
    }

    pub(super) fn binary(&self) -> &Path {
        &self.binary
    }

    fn command(&self, home: &Path, work: &Path) -> Result<Command, String> {
        if !self.binary.is_absolute() || !self.binary.is_file() {
            return Err(MISSING.into());
        }
        private_dir(home)?;
        let mut command = Command::new(&self.binary);
        command
            .env_clear()
            .env("HOME", home)
            .env("CLAUDE_CONFIG_DIR", home)
            .env("TMPDIR", work)
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("TERM", "dumb")
            .env("NO_COLOR", "1")
            .env("BROWSER", "/usr/bin/false")
            .env("DISABLE_AUTOUPDATER", "1")
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .current_dir(work)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        Ok(command)
    }

    pub(super) async fn signed_in(&self, home: &Path) -> Result<bool, String> {
        if !home.try_exists().map_err(|_| DIRECTORY)? {
            return Ok(false);
        }
        let work = Scratch::create(&env::temp_dir())?;
        let mut cmd = self.command(home, &work.0)?;
        cmd.args(["auth", "status", "--json"]);
        let (ok, output) = timeout(STATUS, execute(cmd, None))
            .await
            .map_err(|_| SIGNIN)?
            .map_err(|_| SIGNIN)?;
        let data: Value = serde_json::from_slice(&output).map_err(|_| SIGNIN)?;
        if data["loggedIn"] == false {
            return Ok(false);
        }
        Ok(ok && data["loggedIn"] == true && data["authMethod"] == "claude.ai")
    }

    pub(super) async fn login(self, target: &Path) -> Result<(String, Login), String> {
        let base = target.parent().ok_or(DIRECTORY)?;
        private_dir(base)?;
        let fresh = Scratch::create(base)?;
        let home = fresh.0.join("home");
        let work = fresh.0.join("work");
        private_dir(&work)?;
        let mut cmd = self.command(&home, &work)?;
        let mut child = cmd
            .args(["auth", "login", "--claudeai"])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| MISSING)?;
        let input = child.stdin.take().ok_or(SIGNIN)?;
        let (tx, mut rx) = mpsc::channel(2);
        // The pinned client writes part of its sign-in dialogue to stderr.
        // Consume both streams, but release only a recognised browser URL.
        tokio::spawn(observe(child.stdout.take().ok_or(SIGNIN)?, tx.clone()));
        tokio::spawn(observe(child.stderr.take().ok_or(SIGNIN)?, tx));
        let url = timeout(START, rx.recv())
            .await
            .map_err(|_| SIGNIN)?
            .ok_or(SIGNIN)?;
        Ok((
            url,
            Login {
                child,
                input,
                client: self,
                stage: Verified {
                    fresh,
                    target: target.to_owned(),
                },
            },
        ))
    }
}

pub(super) struct Login {
    child: Child,
    input: ChildStdin,
    client: Client,
    stage: Verified,
}

impl Login {
    pub(super) async fn finish(
        mut self,
        mut code: mpsc::Receiver<String>,
    ) -> Result<Verified, String> {
        let status = tokio::select! {
            exit=self.child.wait()=>exit,
            value=code.recv()=>{
                let value=value.ok_or(SIGNIN)?;
                self.input.write_all(value.as_bytes()).await.map_err(|_|SIGNIN)?;
                self.input.write_all(b"\n").await.map_err(|_|SIGNIN)?;
                self.input.flush().await.map_err(|_|SIGNIN)?;
                self.child.wait().await
            }
        }
        .map_err(|_| SIGNIN)?;
        let home = self.stage.fresh.0.join("home");
        if !status.success() || !self.client.signed_in(&home).await? {
            return Err(SIGNIN.into());
        }
        Ok(self.stage)
    }
}

async fn execute(mut cmd: Command, input: Option<&str>) -> std::io::Result<(bool, Vec<u8>)> {
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn()?;
    let mut out = child
        .stdout
        .take()
        .ok_or(ErrorKind::BrokenPipe)?
        .take(CAP + 1);
    let mut result = Vec::new();
    let mut stdin = child.stdin.take();
    let send = async move {
        if let (Some(data), Some(mut writer)) = (input, stdin.take()) {
            writer.write_all(data.as_bytes()).await?;
            writer.shutdown().await?;
        }
        Ok::<_, std::io::Error>(())
    };
    tokio::try_join!(send, out.read_to_end(&mut result))?;
    if result.len() as u64 > CAP {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok((child.wait().await?.success(), result))
}

pub(super) fn options(body: &Value) -> Result<(Option<&str>, Option<&str>), String> {
    let model = match body.get("model").and_then(Value::as_str) {
        None => None,
        Some("claude-opus" | "opus") => Some("opus"),
        Some("claude-sonnet" | "sonnet") => Some("sonnet"),
        Some("claude-haiku" | "haiku") => Some("haiku"),
        _ => return Err("Недопустимая модель профиля Claude".into()),
    };
    let effort = match body.get("effort").and_then(Value::as_str) {
        None | Some("auto") => None,
        Some(level @ ("low" | "medium" | "high")) if model != Some("haiku") => Some(level),
        Some("xhigh") if model == Some("opus") => Some("xhigh"),
        _ => return Err("Уровень рассуждения недоступен для этой модели Claude".into()),
    };
    Ok((model, effort))
}

const AUTH_PREFIX: &str = "https://claude.ai/oauth/authorize?";
fn verification_link(candidate: &str) -> bool {
    candidate.strip_prefix(AUTH_PREFIX).is_some_and(|opaque| {
        opaque.len() == 45
            && opaque
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    })
}

async fn observe(mut stream: impl AsyncRead + Unpin, notify: mpsc::Sender<String>) {
    let mut buf = [0u8; 2048];
    let mut buffer = Vec::new();
    let mut sent = false;
    while let Ok(n) = stream.read(&mut buf).await {
        if sent || buffer.len() >= 32768 {
            if n == 0 {
                break;
            }
            continue;
        }
        buffer.extend_from_slice(&buf[..n]);
        let raw = String::from_utf8_lossy(&buffer);
        if let Some((_, suffix)) = raw.split_once(AUTH_PREFIX)
            && let Some(end) = suffix
                .find(|c: char| c.is_whitespace() || c.is_control())
                .or_else(|| (n == 0).then_some(suffix.len()))
        {
            let link = format!("{}{}", AUTH_PREFIX, &suffix[..end]);
            if verification_link(&link) {
                let _ = notify.send(link).await;
            }
            sent = true;
        }
        if n == 0 {
            break;
        }
    }
}

pub(super) fn confirmation(code: &str) -> bool {
    if !(4..=2048).contains(&code.len())
        || !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-=.~+#/".contains(&b))
    {
        return false;
    }
    let Some((secret, state)) = code.split_once('#') else {
        return true;
    };
    !secret.is_empty() && !state.is_empty() && !state.contains('#')
}

#[cfg(test)]
#[path = "../tests/claude_tests.rs"]
mod tests;
