use super::{
    claude, native,
    profiles::Target,
    runtime::{self, Runtime},
};
use std::fs::DirBuilder;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;
use tokio::time::timeout;

const DEFAULT_BIN: &str = "/usr/local/bin/codex";
const CLI_TIMEOUT: Duration = Duration::from_secs(10);

const MSG_NOT_INSTALLED: &str = "Codex CLI не установлен";
const MSG_PREPARE: &str = "Не удалось подготовить каталог провайдера";
const MSG_TIMEOUT: &str = "Codex CLI не ответил вовремя";
const MSG_RUN: &str = "Не удалось запустить Codex CLI";
pub(super) fn private_dir(path: &Path) -> Result<(), String> {
    if let Ok(metadata) = std::fs::symlink_metadata(path) {
        if !metadata.is_dir() {
            return Err(MSG_PREPARE.into());
        }
        if metadata.permissions().mode() & 0o777 == 0o700 {
            return Ok(());
        }
    }
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|_| MSG_PREPARE.to_string())?;
    if !std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_dir()) {
        return Err(MSG_PREPARE.to_owned());
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
        .map_err(|_| MSG_PREPARE.to_string())
}

fn codex_bin() -> PathBuf {
    match std::env::var_os("HORNHOOF_CODEX_BIN") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => PathBuf::from(DEFAULT_BIN),
    }
}

pub(super) fn codex_bin_path() -> Result<PathBuf, String> {
    let bin = codex_bin();
    if !bin.is_file() {
        return Err(MSG_NOT_INSTALLED.to_string());
    }
    Ok(bin)
}

pub(super) fn codex_work_dir() -> Result<PathBuf, String> {
    let work = std::env::temp_dir().join("hornhoof-mira-empty");
    private_dir(&work)?;
    Ok(work)
}

/// Команда CLI с изолированным CODEX_HOME указанного профиля.
fn cli_in(home: &Path) -> Result<Command, String> {
    let bin = codex_bin_path()?;
    private_dir(home)?;
    let temp = std::env::temp_dir();
    let work = codex_work_dir()?;

    let mut cmd = Command::new(bin);
    cmd.env_clear()
        .env("HOME", home)
        .env("CODEX_HOME", home)
        .env("NO_COLOR", "1")
        .env("RUST_LOG", "error")
        .env("TMPDIR", temp)
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .current_dir(work)
        .kill_on_drop(true);
    Ok(cmd)
}

/// Команда CLI для активного профиля.
pub(super) fn cli(target: &Target) -> Result<Command, String> {
    if target.kind != "plan" {
        return Err("Codex profile required".into());
    }
    cli_in(&target.home)
}

async fn run(target: &Target, args: &[&str]) -> Result<std::process::Output, String> {
    let mut cmd = cli(target)?;
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match timeout(CLI_TIMEOUT, cmd.output()).await {
        Err(_) => Err(MSG_TIMEOUT.to_string()),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(MSG_NOT_INSTALLED.to_string())
        }
        Ok(Err(_)) => Err(MSG_RUN.to_string()),
        Ok(Ok(out)) => Ok(out),
    }
}

/// Ok(true) — вход выполнен через ChatGPT или API-ключ; Ok(false) — не
/// авторизован; Err — CLI не установлен или недоступен.
pub(super) async fn signed_in(target: &Target, runtime: &Runtime) -> Result<bool, String> {
    if runtime::handles(&target.kind) {
        return runtime.connected(target).await;
    }
    if native::handles(&target.kind) {
        return native::signed_in(target).await;
    }
    if target.kind == "claude" {
        return claude::Client::installed().signed_in(&target.home).await;
    }
    let out = run(target, &["login", "status"]).await?;
    if !out.status.success() {
        return Ok(false);
    }
    let mut text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&out.stderr).to_lowercase());
    Ok(text.contains("chatgpt"))
}

pub(super) async fn disconnect(target: &Target, runtime: &Runtime) -> Result<(), String> {
    if runtime::handles(&target.kind) {
        runtime
            .call(target, "setup", "forget", serde_json::json!({}))
            .await
            .map_err(|_| "OpenCode unavailable")?;
        return super::staging::disconnect(&target.home);
    }
    if native::handles(&target.kind) {
        return super::staging::disconnect(&target.home);
    }
    if target.kind == "claude" {
        return super::staging::disconnect(&target.home);
    }
    let out = run(target, &["logout"]).await?;
    if out.status.success() {
        return Ok(());
    }
    // Выход из уже неавторизованной сессии не считается ошибкой.
    if signed_in(target, runtime).await? {
        Err("Не удалось отключить подписку".to_string())
    } else {
        Ok(())
    }
}
