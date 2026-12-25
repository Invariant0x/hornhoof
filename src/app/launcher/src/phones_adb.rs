//! F70: phones on a Mac. The ship only borrows the ADB server of the computer and never starts one
//! (shared/phones), so the installation asks launchd to look at login and every half a minute whether a server
//! listens on 127.0.0.1:5037, and to run `adb start-server` when none does. adb is not asked while something
//! listens: `start-server` of another version would kill that server. A Mac with no adb gets Google's
//! platform-tools in Hornhoof's own folder (the owner's permission of 22 December, decisions/FEATURES.md).

use sha2::{Digest, Sha256};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What this works on; the real computer, or a test's stand-ins.
pub struct Computer<'a> {
    pub home: &'a Path,
    pub launchctl: &'a Path,
    /// The places the phones slice trusts an adb on macOS.
    pub adb: &'a [&'a str],
    /// The archive of platform-tools and its SHA-256.
    pub tools: (&'a str, &'a str),
}

/// A debug build is what the tests run, in a made-up home: it registers nothing with the computer's launchd.
const LAUNCHCTL: &str = if cfg!(debug_assertions) {
    "/usr/bin/true"
} else {
    "/bin/launchctl"
};
const ADB: [&str; 2] = ["/opt/homebrew/bin/adb", "/usr/local/bin/adb"];
/// A fixed version, since "latest" cannot be checked: 37.0.3, the stable channel of Google's list
/// https://dl.google.com/android/repository/repository2-3.xml. The list gives SHA-1
/// d48920e2650321710b4d15d3acd9e277d59cd55b; the SHA-256 is of the archive that matches it.
const TOOLS: (&str, &str) = (
    "https://dl.google.com/android/repository/platform-tools_r37.0.3-darwin.zip",
    "df21339b9371fef9b19264404338dc686f59a88a1dce634b963da344909001d6",
);
/// `$0` is the adb.
const WHEN_NONE_LISTENS: &str = r#"/usr/bin/nc -z 127.0.0.1 5037 || exec "$0" start-server"#;
const LICENCE: &str = "https://developer.android.com/studio/terms";

/// After an installation on a Mac: says in one line how it is with phones. Never fails it.
pub fn after_install(instance: &str) {
    if let Some(home) = mac_home() {
        println!("{}", install(&real(&home), instance));
    }
}

/// After a removal on a Mac.
pub fn after_remove(instance: &str) {
    if let Some(home) = mac_home()
        && let Err(e) = remove(&real(&home), instance)
    {
        eprintln!("Warning: {e}");
    }
}

fn mac_home() -> Option<PathBuf> {
    cfg!(target_os = "macos")
        .then(|| std::env::var_os("HOME").map(PathBuf::from))
        .flatten()
        .filter(|home| home.is_absolute())
}

fn real(home: &Path) -> Computer<'_> {
    Computer {
        home,
        launchctl: Path::new(LAUNCHCTL),
        adb: &ADB,
        tools: TOOLS,
    }
}

fn label(instance: &str) -> String {
    format!("app.hornhoof.{instance}.adb")
}

fn plist_path(computer: &Computer, instance: &str) -> PathBuf {
    computer
        .home
        .join("Library/LaunchAgents")
        .join(format!("{}.plist", label(instance)))
}

/// Where this installation keeps the platform-tools it downloaded.
fn own_folder(computer: &Computer, instance: &str) -> PathBuf {
    computer
        .home
        .join("Library/Application Support/Hornhoof Trading")
        .join(format!("adb-{instance}"))
}

/// The adb of the downloaded platform-tools, fetched when it is not there yet. The folder appears only whole:
/// with no network, no room or another checksum nothing is left of it.
fn own_adb(computer: &Computer, instance: &str) -> Option<String> {
    let folder = own_folder(computer, instance);
    let adb = folder.join("platform-tools/adb");
    if !adb.is_file() {
        println!("Phones: installing Google's platform-tools under Google's licence, {LICENCE}");
        let part = folder.join("part");
        let _ = std::fs::remove_dir_all(&part);
        let fetched = fetch(computer.tools, &part).and_then(|()| {
            let tools = folder.join("platform-tools");
            let _ = std::fs::remove_dir_all(&tools);
            std::fs::rename(part.join("platform-tools"), tools).ok()
        });
        let _ = std::fs::remove_dir_all(&part);
        if fetched.is_none() {
            // Only when nothing is in it.
            let _ = std::fs::remove_dir(&folder);
        }
    }
    adb.is_file().then(|| adb.to_string_lossy().into_owned())
}

/// Downloads the archive into `into`, holds it to its checksum and unpacks it there.
fn fetch((url, sha256): (&str, &str), into: &Path) -> Option<()> {
    std::fs::create_dir_all(into).ok()?;
    let archive = into.join("platform-tools.zip");
    let ran = |command: &mut Command| command.status().is_ok_and(|status| status.success());
    let got = ran(Command::new("/usr/bin/curl")
        .args(["-fsL", "--proto", "=https,file", "--max-time", "600", "-o"])
        .arg(&archive)
        .arg(url));
    let sum: String = Sha256::digest(std::fs::read(&archive).ok()?)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    (got && sum == sha256
        && ran(Command::new("/usr/bin/unzip")
            .arg("-q")
            .arg(&archive)
            .arg("-d")
            .arg(into)))
    .then_some(())
}

fn plist(instance: &str, adb: &str) -> String {
    let adb = adb.replace('&', "&amp;").replace('<', "&lt;");
    let label = label(instance);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>ProgramArguments</key>
  <array>
    <string>/bin/sh</string>
    <string>-c</string>
    <string>{WHEN_NONE_LISTENS}</string>
    <string>{adb}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>StartInterval</key>
  <integer>30</integer>
  <key>AbandonProcessGroup</key>
  <true/>
</dict>
</plist>
"#
    )
}

/// The user's own launchd domain: the owner of the home folder.
fn domain(computer: &Computer) -> std::io::Result<String> {
    Ok(format!("gui/{}", std::fs::metadata(computer.home)?.uid()))
}

fn launchctl(computer: &Computer, args: &[&str]) -> bool {
    Command::new(computer.launchctl)
        .args(args)
        .output()
        .is_ok_and(|out| out.status.success())
}

pub fn install(computer: &Computer, instance: &str) -> String {
    let found = computer.adb.iter().find(|path| Path::new(path).is_file());
    let Some(adb) = found
        .map(|path| (*path).to_owned())
        .or_else(|| own_adb(computer, instance))
    else {
        return "Phones are not available on this computer: no ADB was found. Everything else is installed."
            .into();
    };
    let path = plist_path(computer, instance);
    let started = domain(computer).and_then(|domain| {
        std::fs::create_dir_all(computer.home.join("Library/LaunchAgents"))?;
        std::fs::write(&path, plist(instance, &adb))?;
        // What an earlier installation loaded goes first; there may be nothing to unload.
        launchctl(
            computer,
            &["bootout", &format!("{domain}/{}", label(instance))],
        );
        Ok(launchctl(
            computer,
            &["bootstrap", &domain, &path.to_string_lossy()],
        ))
    });
    match started {
        Ok(true) => "Phones: ADB starts when you log in and again if it stops.".into(),
        Ok(false) => {
            "Phones: ADB could not be started now; it will start at your next login.".into()
        }
        Err(e) => {
            format!("Phones are not available on this computer: {e}. Everything else is installed.")
        }
    }
}

pub fn remove(computer: &Computer, instance: &str) -> Result<(), String> {
    let tools = own_folder(computer, instance);
    if tools.exists() {
        std::fs::remove_dir_all(&tools)
            .map_err(|e| format!("Cannot remove {}: {e}", tools.display()))?;
    }
    let path = plist_path(computer, instance);
    if !path.exists() {
        return Ok(());
    }
    let cannot = |e: std::io::Error| format!("Cannot remove {}: {e}", path.display());
    let domain = domain(computer).map_err(cannot)?;
    // Not loaded is as good as unloaded.
    launchctl(
        computer,
        &["bootout", &format!("{domain}/{}", label(instance))],
    );
    std::fs::remove_file(&path).map_err(cannot)
}

#[cfg(test)]
#[path = "phones_adb_tests.rs"]
mod tests;
