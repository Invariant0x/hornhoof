use super::super::Dir;
use super::{
    claude, native,
    profiles::Target,
    runtime::{self, Runtime},
};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;
use tokio::time::timeout;

const DEFAULT_BIN: &str = "/usr/local/bin/codex";
/// The first start of the program after an update reads all of it from disk: 25 seconds was too short for that on
/// a loaded computer, and the sign-in answered that the provider is unavailable.
const CLI_TIMEOUT: Duration = Duration::from_secs(90);

const MSG_NOT_INSTALLED: &str = "Codex CLI is not installed";
const MSG_PREPARE: &str = "Could not prepare the provider's folder";
const MSG_TIMEOUT: &str = "Codex CLI did not answer in time";
const MSG_RUN: &str = "Could not start Codex CLI";
/// A private folder (mode 0700) at `path`, made when it is missing. `path` is built from a provider grant
/// ([`grant_of`]); any other path is refused, and so is a link or a file standing there.
pub(super) fn private_dir(path: &Path) -> Result<(), String> {
    let (dir, rel) = grant_of(path).ok_or(MSG_PREPARE)?;
    private_in(&dir, &rel)
}

/// [`private_dir`] for `rel` inside a held folder: made when missing (mode 0700, no link followed), a folder
/// and closed to others afterwards.
pub(super) fn private_in(dir: &Dir, rel: &Path) -> Result<(), String> {
    dir.create_dir_all(rel, 0o700)
        .map_err(|_| MSG_PREPARE.to_string())?;
    let stat = dir.stat(rel).map_err(|_| MSG_PREPARE.to_string())?;
    if !stat.is_dir() {
        return Err(MSG_PREPARE.into());
    }
    if stat.mode & 0o777 != 0o700 {
        dir.set_mode(rel, 0o700)
            .map_err(|_| MSG_PREPARE.to_string())?;
    }
    Ok(())
}

/// The held folder a profile home (or a folder beside it) lives in, and its name there: a provider grant
/// (`staging::granted`). In tests also the slice's own [`RIGS`] scratch folder, where the lane tests keep
/// their stand-in homes; the server itself has only the grants.
pub(super) fn grant_of(path: &Path) -> Option<(Dir, PathBuf)> {
    super::staging::granted(path).or_else(|| rig_of(path))
}

#[cfg(not(test))]
fn rig_of(_: &Path) -> Option<(Dir, PathBuf)> {
    None
}

/// The scratch folder of the lane tests' stand-in homes (`resources().scratch(RIGS)`).
#[cfg(test)]
pub(super) const RIGS: &str = "lane-rigs";

/// A fresh, empty folder `name` in the [`RIGS`] scratch folder, for a test's stand-in profile home: the lane and
/// the CLI commands reach it only through [`grant_of`], as a granted home in the server.
#[cfg(test)]
pub(super) fn rig_root(name: &str) -> PathBuf {
    let rigs = super::super::resources().scratch(RIGS).unwrap();
    let _ = rigs.remove_dir_all(name);
    rigs.create_dir_all(name, 0o700).unwrap();
    rigs.join(name).unwrap()
}

#[cfg(test)]
fn rig_of(path: &Path) -> Option<(Dir, PathBuf)> {
    let rigs = super::super::resources().scratch(RIGS).ok()?;
    let rel = path.strip_prefix(rigs.path()).ok()?.to_path_buf();
    Some((rigs, rel))
}

/// `HORNHOOF_CODEX_BIN` when the host grants and sets it, else the installed place.
pub(super) fn codex_bin() -> PathBuf {
    super::super::resources()
        .env_path("HORNHOOF_CODEX_BIN")
        .ok()
        .flatten()
        .or_else(|| super::clients::downloaded(super::clients::Client::Codex))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_BIN))
}

pub(super) fn codex_bin_path() -> Result<PathBuf, String> {
    let bin = codex_bin();
    if !bin.is_file() {
        return Err(MSG_NOT_INSTALLED.to_string());
    }
    Ok(bin)
}

/// An empty working folder for the CLI, where a Codex line without a task talks: beside the lanes' folders
/// ([`super::lane::lanes_root`]), on the ship's volume.
pub(super) fn codex_work_dir() -> Result<PathBuf, String> {
    let failed = |_| MSG_PREPARE.to_string();
    let root = super::lane::lanes_root().map_err(failed)?;
    private_in(&root, Path::new("mira-empty"))?;
    root.join("mira-empty").map_err(failed)
}

/// The arguments of the app-server that reads the limits and signs in. Without plugins: it would fetch over a
/// hundred megabytes of them into the home of every subscription.
pub(super) const APP_SERVER: [&str; 5] = [
    "app-server",
    "-c",
    "cli_auth_credentials_store=\"file\"",
    "-c",
    "features.plugins=false",
];

/// A CLI command with the profile's isolated CODEX_HOME.
fn cli_in(home: &Path) -> Result<Command, String> {
    let bin = codex_bin_path()?;
    private_dir(home)?;
    cli_of(&bin, home)
}

/// The CLI in the file `bin` over the existing folder `home` (F94: a downloaded one is tried before it
/// is in use).
pub(super) fn cli_of(bin: &Path, home: &Path) -> Result<Command, String> {
    // The CLI's temporary files go to the slice's own private scratch folder.
    let temp = super::super::resources()
        .scratch("codex-temp")
        .map_err(|_| MSG_PREPARE.to_string())?
        .path()
        .to_path_buf();
    let work = codex_work_dir()?;

    let mut cmd = Command::new(bin);
    cmd.env_clear()
        .env("HOME", home)
        .env("CODEX_HOME", home)
        .env("NO_COLOR", "1")
        .env("RUST_LOG", "error")
        .env("TMPDIR", temp)
        .env("PATH", app_platform::processes::search_path())
        .current_dir(work)
        .kill_on_drop(true);
    Ok(cmd)
}

/// A CLI command for the active profile.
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

/// Ok(true): signed in through ChatGPT; Ok(false): not signed in; Err: CLI missing or unavailable.
pub(super) async fn signed_in(target: &Target, runtime: &Runtime) -> Result<bool, String> {
    if runtime::keeps(&target.kind) {
        return runtime.connected(target).await;
    }
    if native::handles(&target.kind) {
        return native::signed_in(target).await;
    }
    if target.kind == "claude" {
        return claude::Client::installed().signed_in(&target.home).await;
    }
    let out = run(target, &["login", "status"]).await?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&out.stderr).to_lowercase());
    if out.status.success() {
        return Ok(text.contains("chatgpt"));
    }
    // «No» closes the profile until the owner signs in again, so only the CLI's own words say it: a
    // check that was killed or broke says nothing.
    if out.status.code().is_some() && text.contains("not logged in") {
        return Ok(false);
    }
    Err(MSG_RUN.to_string())
}
