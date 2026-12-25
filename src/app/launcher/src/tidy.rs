//! A computer the ship put out clears itself. At the join the installation keeps a copy of this program of
//! its own and asks the computer to run it every few minutes; once the node says that nothing of the ship is
//! left (`app-server machines gone`), everything of this installation goes, also its backups, which hold the
//! node's private folder, and its schedule entry last, so that a run cut off anywhere goes on at the next one. Each installation has its own entry and copy: up to several
//! stand on one computer, and the going of one takes nothing another needs.
use crate::docker::{self, Docker};
use crate::{backup, host_os, lifecycle, schedule, storage_cmd};
use std::path::{Path, PathBuf};

const EVERY_MINUTES: u32 = 5;
const APP: &str = "/app/app-server";

fn label() -> String {
    format!("app.hornhoof.{}.tidy", docker::instance())
}

fn folder(data: &Path) -> PathBuf {
    data.join(format!("tidy-{}", docker::instance()))
}

/// The mark of a clearing that has begun, with the image its container ran.
fn going(data: &Path) -> PathBuf {
    folder(data).join("going")
}

/// At a join. A computer that cannot be asked is told the line to run instead.
pub fn arm(data: &Path) {
    let name = if cfg!(windows) {
        "hornhoof-launcher.exe"
    } else {
        "hornhoof-launcher"
    };
    let copy = folder(data).join(name);
    let made = std::fs::create_dir_all(folder(data))
        .and_then(|()| {
            let _ = std::fs::remove_file(going(data));
            let own = std::env::current_exe()?;
            // Onto a new file: the old one may be running.
            let _ = std::fs::remove_file(&copy);
            std::fs::copy(own, &copy).map(drop)
        })
        .map_err(|e| e.to_string())
        .and_then(|()| {
            let args = ["tidy", docker::instance()];
            schedule::every(&label(), &copy, &args, EVERY_MINUTES, data)
        });
    let by_hand = format!("{} tidy {}", copy.display(), docker::instance());
    match made {
        Err(why) => println!(
            "This computer cannot clear itself when the ship disconnects it ({why}). Then run: {by_hand}"
        ),
        Ok(()) if schedule::only_while_logged_in() => println!(
            "After a disconnect this computer clears itself only while you are logged in to it: at your next login, or run: {by_hand}"
        ),
        Ok(()) => {}
    }
}

/// The node's own word, and nothing else: no answer is no.
fn node_says(d: &dyn Docker, word: &str) -> bool {
    d.run(&["exec", docker::instance(), APP, "machines", word])
        .is_ok_and(|out| out.status.success())
}

/// After a manual install, also one that failed: whether the entry is made. A node in a ship's fleet gets it,
/// also one joined before there were entries. One that had it keeps it while the node does not answer. A
/// person's own ship gets none, nor does a node the ship has put out: that one is being made into something
/// else by the person.
pub fn wanted(d: &dyn Docker, had: bool) -> bool {
    node_says(d, "joined") || (had && !node_says(d, "gone"))
}

/// Before a manual install or removal; whether there was an entry.
pub fn disarm(data: &Path) -> bool {
    let armed = folder(data).exists();
    if armed {
        if let Err(why) = schedule::never(&label()) {
            eprintln!("Warning: {why}");
        }
        let _ = std::fs::remove_dir_all(folder(data));
    }
    armed
}

/// The scheduled run. Without the node's word nothing is touched: a node that is off or does not answer stays.
pub fn run(
    d: &dyn Docker,
    data: &Path,
    after_remove: &dyn Fn(),
    unschedule: &dyn Fn(&str) -> Result<(), String>,
) -> crate::Result<()> {
    let going = going(data);
    let container = docker::instance();
    if !going.exists() {
        if !node_says(d, "gone") {
            return Ok(());
        }
        let image = ["container", "inspect", "--format", "{{.Image}}", container];
        let image = docker::exec(d, &image)?;
        std::fs::create_dir_all(folder(data))
            .and_then(|()| std::fs::write(&going, image.trim()))
            .map_err(|e| format!("Cannot write {}: {e}", going.display()))?;
    }
    // Only what carries our label and this name.
    lifecycle::remove(d, true, Some(docker::instance_short()))?;
    if !lifecycle::any_installed(d)? {
        // Gone with the container in an earlier run that was cut off: asked for again.
        if let Ok(image) = std::fs::read_to_string(&going) {
            let _ = d.run(&["image", "rm", image.trim()]);
        }
        storage_cmd::drop_kits(&data.join("kits"), None);
        // Only when nothing is in it.
        let _ = std::fs::remove_dir(data.join("kits"));
    }
    after_remove();
    forget(data)?;
    // The folders before the entry: launchd ends the run that takes its own entry away.
    leave(&folder(data));
    unschedule(&label())
}

/// The backups and the lock of this installation; another's stay.
fn forget(data: &Path) -> crate::Result<()> {
    if let Some(backups) = backup::existing_backup_root_in(data, docker::instance())? {
        std::fs::remove_dir_all(&backups)
            .map_err(|e| format!("Cannot delete {}: {e}", backups.display()))?;
    }
    let _ = std::fs::remove_dir(data.join("backups"));
    let _ = std::fs::remove_file(host_os::lock_file(data, docker::instance()));
    Ok(())
}

/// The tidy folder, and the application's folder when nothing else is in it.
#[cfg(unix)]
fn leave(folder: &Path) {
    let _ = std::fs::remove_dir_all(folder);
    if let Some(data) = folder.parent() {
        let _ = std::fs::remove_dir(data);
    }
}

/// Windows keeps a running program: the folder goes a few seconds after this one has ended.
#[cfg(windows)]
fn leave(folder: &Path) {
    use std::os::windows::process::CommandExt;
    // As cmd reads it: the quoting of `args` is not its own.
    let line = format!(
        "/c ping -n 6 127.0.0.1 >nul & rmdir /s /q \"{}\" & rmdir \"{}\"",
        folder.display(),
        folder.parent().unwrap_or(folder).display()
    );
    let _ = std::process::Command::new("cmd").raw_arg(line).spawn();
}

#[cfg(all(test, unix))]
#[path = "tidy_tests.rs"]
mod tests;
