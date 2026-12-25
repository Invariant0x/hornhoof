//! "Run this every N minutes" for the user of this computer, and its taking away: launchd on a Mac, cron on
//! Linux, the task scheduler on Windows.
use crate::host_os::HostOs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A debug build is what the tests run: it registers nothing with the computer.
fn tool(real: &'static str) -> &'static str {
    if cfg!(debug_assertions) {
        "/usr/bin/true"
    } else {
        real
    }
}

/// Runs `program args…` every `minutes`. `data` is the folder of application data the run must see.
pub fn every(
    label: &str,
    program: &Path,
    args: &[&str],
    minutes: u32,
    data: &Path,
) -> Result<(), String> {
    let program = program.to_string_lossy();
    let done = match HostOs::current() {
        HostOs::MacOs => {
            let all: Vec<&str> = std::iter::once(&*program)
                .chain(args.iter().copied())
                .collect();
            launchd_load(
                &home()?,
                Path::new(tool("/bin/launchctl")),
                label,
                &all,
                minutes * 60,
            )
        }
        HostOs::Linux => {
            let quoted = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
            // Cron has no environment of the person: the data folder is found by what the line says.
            let base = data.parent().unwrap_or(data).to_string_lossy();
            let line = format!(
                "*/{minutes} * * * * XDG_DATA_HOME={} {} {} # {label}",
                quoted(&base),
                quoted(&program),
                args.join(" "),
            )
            .replace('%', r"\%");
            crontab(label, Some(&line)).map(|()| true)
        }
        HostOs::Windows => {
            let run = format!("conhost.exe --headless \"{program}\" {}", args.join(" "));
            let minutes = minutes.to_string();
            quiet(Command::new(tool("schtasks")).args([
                "/create", "/f", "/sc", "minute", "/mo", &minutes, "/tn", label, "/tr", &run,
            ]))
        }
    };
    match done {
        Ok(true) => Ok(()),
        Ok(false) => Err("the scheduler did not take it".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Takes it away; one that is not there is taken away already.
pub fn never(label: &str) -> Result<(), String> {
    match HostOs::current() {
        HostOs::MacOs => launchd_unload(&home()?, Path::new(tool("/bin/launchctl")), label),
        HostOs::Linux => crontab(label, None),
        HostOs::Windows => {
            quiet(Command::new(tool("schtasks")).args(["/delete", "/f", "/tn", label])).map(drop)
        }
    }
    .map_err(|e| format!("Cannot take {label} out of the schedule: {e}"))
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .ok_or_else(|| "Set HOME to an absolute path first.".to_string())
}

fn quiet(command: &mut Command) -> std::io::Result<bool> {
    command.output().map(|out| out.status.success())
}

/// The table of the person without the line of `label`, and with `line`; nothing of another is touched.
fn crontab(label: &str, line: Option<&str>) -> std::io::Result<()> {
    let program = tool("crontab");
    let listed = Command::new(program).arg("-l").output()?;
    let said = String::from_utf8_lossy(&listed.stderr).to_lowercase();
    if !listed.status.success() && !said.contains("no crontab") {
        // A table that cannot be read is not written over.
        return Err(std::io::Error::other("the crontab cannot be read"));
    }
    let now = String::from_utf8_lossy(&listed.stdout);
    let mark = format!("# {label}");
    let mut next: String = now
        .lines()
        .filter(|old| !old.ends_with(&mark))
        .chain(line)
        .flat_map(|line| [line, "\n"])
        .collect();
    if next.is_empty() {
        next.push('\n');
    }
    let mut child = Command::new(program)
        .arg("-")
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut input) = child.stdin.take() {
        // A stand-in that reads nothing is no failure; the status says.
        let _ = input.write_all(next.as_bytes());
    }
    match child.wait()?.success() {
        true => Ok(()),
        false => Err(std::io::Error::other("the crontab cannot be written")),
    }
}

#[cfg(unix)]
fn launch_domain(home: &Path) -> std::io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    // The user's own launchd domain: the owner of the home folder.
    Ok(format!("gui/{}", std::fs::metadata(home)?.uid()))
}

#[cfg(not(unix))]
fn launch_domain(_: &Path) -> std::io::Result<String> {
    Err(std::io::ErrorKind::Unsupported.into())
}

fn agent_path(home: &Path, label: &str) -> PathBuf {
    home.join("Library/LaunchAgents")
        .join(format!("{label}.plist"))
}

fn plist(label: &str, args: &[&str], seconds: u32) -> String {
    let args: String = args
        .iter()
        .map(|arg| {
            let arg = arg.replace('&', "&amp;").replace('<', "&lt;");
            format!("    <string>{arg}</string>\n")
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>ProgramArguments</key>
  <array>
{args}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>StartInterval</key>
  <integer>{seconds}</integer>
  <key>AbandonProcessGroup</key>
  <true/>
</dict>
</plist>
"#
    )
}

fn launchctl(program: &Path, args: &[&str]) -> bool {
    quiet(Command::new(program).args(args)).unwrap_or(false)
}

/// Writes the agent of `label` and loads it; `false`: written, but launchd would not take it now.
pub fn launchd_load(
    home: &Path,
    program: &Path,
    label: &str,
    args: &[&str],
    seconds: u32,
) -> std::io::Result<bool> {
    let domain = launch_domain(home)?;
    let path = agent_path(home, label);
    std::fs::create_dir_all(home.join("Library/LaunchAgents"))?;
    std::fs::write(&path, plist(label, args, seconds))?;
    // What an earlier installation loaded goes first; there may be nothing to unload.
    launchctl(program, &["bootout", &format!("{domain}/{label}")]);
    Ok(launchctl(
        program,
        &["bootstrap", &domain, &path.to_string_lossy()],
    ))
}

pub fn launchd_unload(home: &Path, program: &Path, label: &str) -> std::io::Result<()> {
    let path = agent_path(home, label);
    if !path.exists() {
        return Ok(());
    }
    let domain = launch_domain(home)?;
    // The file first: a run that unloads its own agent is ended by launchd there.
    std::fs::remove_file(&path)?;
    launchctl(program, &["bootout", &format!("{domain}/{label}")]);
    Ok(())
}
