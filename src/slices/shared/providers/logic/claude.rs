//! Official Claude CLI adapter. Only the CLI handles subscription credentials.
//! A cancelled login cannot replace a working profile.
use super::lane::assignment;
use super::session::private_dir;
use super::setup_token::SignInPane;
use super::staging::{Scratch, Verified};
use serde_json::Value;
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::mpsc,
    time::timeout,
};

const MISSING: &str = "Claude Code CLI недоступен";
const DIRECTORY: &str = "Не удалось подготовить профиль Claude";
const SIGNIN: &str = "Не удалось подтвердить вход в Claude";
const CAP: u64 = 2 * 1024 * 1024;
const START: Duration = Duration::from_secs(28);
const STATUS: Duration = Duration::from_secs(15);

/// The file a profile's year-long token is kept in (0600), as V1 named it.
const TOKEN_FILE: &str = "claude-oauth-token";

/// The token of a profile that signed in with `setup-token` here or was imported from V1. Never consult the
/// host environment.
pub(super) fn imported_login(home: &Path) -> Option<(&'static str, String)> {
    let (dir, rel) = super::session::grant_of(home)?;
    let file = rel.join(TOKEN_FILE);
    let info = dir.stat(&file).ok()?;
    if !info.is_file() || info.mode & 0o077 != 0 || info.len > 8192 {
        return None;
    }
    let raw = dir.read_to_string(file).ok()?;
    let token = raw.trim();
    if token.is_empty() || !token.bytes().all(|c| c.is_ascii_graphic()) {
        return None;
    }
    Some(("CLAUDE_CODE_OAUTH_TOKEN", token.to_owned()))
}

/// What every start of Claude is told: not to update itself, and not to fetch the plugin marketplace, tens of
/// megabytes in every home that nobody here needs (an agent can still add one himself).
pub(super) const QUIET: [(&str, &str); 2] = [
    ("DISABLE_AUTOUPDATER", "1"),
    ("CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL", "1"),
];

#[derive(Clone)]
pub(super) struct Client {
    binary: PathBuf,
}

impl Client {
    pub(super) fn installed() -> Self {
        let binary = super::super::resources()
            .env_path("HORNHOOF_CLAUDE_BIN")
            .ok()
            .flatten()
            .or_else(|| super::clients::downloaded(super::clients::Client::Claude))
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
            .envs(QUIET)
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .current_dir(work)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some((key, value)) = imported_login(home) {
            command.env(key, value);
        }
        Ok(command)
    }

    pub(super) async fn signed_in(&self, home: &Path) -> Result<bool, String> {
        if !home.try_exists().map_err(|_| DIRECTORY)? {
            return Ok(false);
        }
        let work = Scratch::temporary()?;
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
        // Anything else that is not a whole answer is no «no»: it closes nothing.
        if !ok || data["loggedIn"] != true {
            return Err(SIGNIN.into());
        }
        Ok(data["authMethod"] == "claude.ai"
            || (data["authMethod"] == "oauth_token" && imported_login(home).is_some()))
    }

    /// Starts `claude setup-token` over a new, empty home and gives its sign-in link.
    pub(super) async fn login(self, target: &Path) -> Result<(String, Login), String> {
        let base = target.parent().ok_or(DIRECTORY)?;
        private_dir(base)?;
        let fresh = Scratch::create(base)?;
        let home = fresh.0.join("home");
        let work = fresh.0.join("work");
        private_dir(&home)?;
        private_dir(&work)?;
        if !self.binary.is_absolute() || !self.binary.is_file() {
            return Err(MISSING.into());
        }
        let pane = SignInPane::start(&self.binary, &home, &work)
            .await
            .ok_or(SIGNIN)?;
        let url = timeout(START, pane.link())
            .await
            .map_err(|_| SIGNIN)?
            .ok_or(SIGNIN)?;
        Ok((
            url,
            Login {
                pane,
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
    pane: SignInPane,
    client: Client,
    stage: Verified,
}

impl Login {
    /// Waits for the token, typing the code the owner pastes. The token goes into the new home as
    /// [`imported_login`] reads it, and the home is a sign-in only once the CLI says so.
    pub(super) async fn finish(self, mut code: mpsc::Receiver<String>) -> Result<Verified, String> {
        let token = tokio::select! {
            token = self.pane.token() => token,
            value = code.recv() => {
                self.pane.enter(&value.ok_or(SIGNIN)?).await.ok_or(SIGNIN)?;
                self.pane.token().await
            }
        }
        .ok_or(SIGNIN)?;
        let Self {
            pane,
            client,
            stage,
        } = self;
        drop(pane);
        let home = stage.fresh.0.join("home");
        keep(&home, &token).ok_or(DIRECTORY)?;
        if !client.signed_in(&home).await? {
            return Err(SIGNIN.into());
        }
        Ok(stage)
    }
}

/// Writes the token as the home's only sign-in: a credentials file beside it could win over it.
fn keep(home: &Path, token: &str) -> Option<()> {
    let (dir, rel) = super::session::grant_of(home)?;
    for file in [".credentials.json", ".credentials.json.sealed"] {
        match dir.remove_file(rel.join(file)) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    dir.write(rel.join(TOKEN_FILE), token.as_bytes(), 0o600)
        .ok()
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
        // "Auto" or nothing chosen: no `--model`, Claude Code's own choice (V1).
        None | Some("" | "auto") => None,
        // The models the assignment offers, and only they (`claude-opus` and `opus` are the same model).
        Some(name) => Some(
            assignment::CLAUDE_MODELS
                .into_iter()
                .find(|id| *id == assignment::claude_id(name))
                .ok_or("Недопустимая модель профиля Claude")?,
        ),
    };
    let effort = match body.get("effort").and_then(Value::as_str) {
        None | Some("" | "auto") => None,
        // Every level Claude Code's `--effort` takes, for every model: the CLI lowers a level a model
        // does not take itself (F46 v2, V1 `CLAUDE_ALIASES`).
        Some(level) => Some(
            assignment::CLAUDE_EFFORTS
                .into_iter()
                .find(|known| *known == level)
                .ok_or("Уровень рассуждения недоступен для этой модели Claude")?,
        ),
    };
    Ok((model, effort))
}

const AUTH_PREFIX: &str = "https://claude.ai/oauth/authorize?";

/// The only link shown to the owner: Claude's own authorize page with the opaque challenge of its CLI,
/// 44 characters from `setup-token` and 45 from `auth login` (measured on 2.1.341).
pub(super) fn verification_link(candidate: &str) -> bool {
    candidate.strip_prefix(AUTH_PREFIX).is_some_and(|opaque| {
        matches!(opaque.len(), 44 | 45)
            && opaque
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    })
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
