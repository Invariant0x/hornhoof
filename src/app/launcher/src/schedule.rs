//! "Run this every N minutes" for the user of this computer, and its taking away: launchd on a Mac, a systemd
//! user timer on Linux, the task scheduler on Windows. It runs while that user is logged in; no linger or
//! other system setting is changed, so on a Linux nobody is logged in to it goes on at the next login.
use crate::host_os::HostOs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A debug build is what the tests run: it registers nothing with the computer.
pub fn tool(real: &'static str) -> &'static str {
    if cfg!(debug_assertions) {
        "/usr/bin/true"
    } else {
        real
    }
}

/// This program copied into `folder`: the scheduled runs go on when the kit is gone.
pub fn own_copy(folder: &Path) -> std::io::Result<PathBuf> {
    let name = if cfg!(windows) {
        "hornhoof-launcher.exe"
    } else {
        "hornhoof-launcher"
    };
    std::fs::create_dir_all(folder)?;
    let (copy, own) = (folder.join(name), std::env::current_exe()?);
    if copy != own {
        // Windows lets a running program be renamed, not written over.
        let old = copy.with_extension("old");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&copy, &old);
        std::fs::copy(own, &copy)?;
        let _ = std::fs::remove_file(old);
    }
    Ok(copy)
}

/// Runs `program args…` every `minutes`. `data` is the folder of application data the run must see. It is
/// done only when the scheduler, asked afterwards, has it.
pub fn every(
    label: &str,
    program: &Path,
    args: &[&str],
    minutes: u32,
    data: &Path,
) -> Result<(), String> {
    let program = program.to_string_lossy();
    let all: Vec<&str> = std::iter::once(&*program)
        .chain(args.iter().copied())
        .collect();
    let done = match HostOs::current() {
        HostOs::MacOs => {
            let home = home()?;
            let ctl = Path::new(tool("/bin/launchctl"));
            launchd_load(&home, ctl, label, &all, minutes * 60).and_then(|loaded| {
                let service = format!("{}/{label}", launch_domain(&home)?);
                Ok(loaded && launchctl(ctl, &["print", &service]))
            })
        }
        HostOs::Linux => {
            // The user's systemd has no environment of the shell: the data folder is told to the unit.
            let base = data.parent().unwrap_or(data);
            systemd_load(&home()?, label, &all, minutes, base).and_then(|stands| {
                // 2.0.25 made a crontab entry instead.
                if stands {
                    uncron(label)?;
                }
                Ok(stands)
            })
        }
        HostOs::Windows => {
            // `schtasks` has no words for battery and for how long a run may take: the task is told as XML.
            let xml = task_xml(&program, args, minutes);
            let file = data.join(format!("{label}.xml"));
            // It reads the file as UTF-16.
            let bytes: Vec<u8> = std::iter::once(0xfeff)
                .chain(xml.encode_utf16())
                .flat_map(u16::to_le_bytes)
                .collect();
            std::fs::write(&file, bytes).and_then(|()| {
                let task = |args: &[&str]| quiet(Command::new(tool("schtasks")).args(args));
                let path = file.to_string_lossy();
                let made = task(&["/create", "/f", "/tn", label, "/xml", &path]);
                let _ = std::fs::remove_file(&file);
                Ok(made? && task(&["/query", "/tn", label])?)
            })
        }
    };
    match done {
        Ok(true) => Ok(()),
        Ok(false) => Err("the scheduler did not take it".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// A task of the person's own that runs every `minutes`, also on battery and for as long as its run takes.
fn task_xml(program: &str, args: &[&str], minutes: u32) -> String {
    let text = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;");
    let arguments = text(&format!("--headless \"{program}\" {}", args.join(" ")));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <TimeTrigger>
      <Repetition>
        <Interval>PT{minutes}M</Interval>
      </Repetition>
      <StartBoundary>2020-01-01T00:00:00</StartBoundary>
    </TimeTrigger>
  </Triggers>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
  </Settings>
  <Actions>
    <Exec>
      <Command>conhost.exe</Command>
      <Arguments>{arguments}</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// Whether an entry stops running once its person logs out: a Linux user without linger.
pub fn only_while_logged_in() -> bool {
    if !matches!(HostOs::current(), HostOs::Linux) {
        return false;
    }
    let user = std::env::var("USER").unwrap_or_default();
    let args = ["show-user", &user, "-p", "Linger", "--value"];
    !Command::new(tool("loginctl"))
        .args(args)
        .output()
        .is_ok_and(|out| out.stdout.starts_with(b"yes"))
}

/// Takes it away; one that is not there is taken away already.
pub fn never(label: &str) -> Result<(), String> {
    match HostOs::current() {
        HostOs::MacOs => launchd_unload(&home()?, Path::new(tool("/bin/launchctl")), label),
        HostOs::Linux => systemd_unload(&home()?, label).and_then(|()| uncron(label)),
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

fn unit_dir(home: &Path) -> PathBuf {
    home.join(".config/systemd/user")
}

/// One word of a unit file as systemd reads it.
fn unit_word(text: &str) -> String {
    let text = text
        .replace('\\', r"\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!("\"{text}\"")
}

fn systemctl(args: &[&str]) -> std::io::Result<bool> {
    quiet(Command::new(tool("systemctl")).arg("--user").args(args))
}

/// Writes the timer of `label` and its service and starts it; `false`: the user's systemd does not have it.
fn systemd_load(
    home: &Path,
    label: &str,
    args: &[&str],
    minutes: u32,
    base: &Path,
) -> std::io::Result<bool> {
    // What a command of full access left in the background stays when a run ends, as on a Mac.
    // Only `ExecStart` reads `$`.
    let start: Vec<String> = args
        .iter()
        .map(|arg| unit_word(&arg.replace('$', "$$")))
        .collect();
    let service = format!(
        "[Unit]\nDescription={label}\n\n[Service]\nType=oneshot\nKillMode=process\nEnvironment={}\nExecStart={}\n",
        unit_word(&format!("XDG_DATA_HOME={}", base.display())),
        start.join(" "),
    );
    let timer = format!(
        "[Unit]\nDescription={label}\n\n[Timer]\nOnActiveSec={minutes}min\nOnUnitActiveSec={minutes}min\nAccuracySec=1s\n\n\
         [Install]\nWantedBy=timers.target\n"
    );
    let dir = unit_dir(home);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(format!("{label}.service")), service)?;
    let name = format!("{label}.timer");
    std::fs::write(dir.join(&name), timer)?;
    Ok(systemctl(&["daemon-reload"])?
        && systemctl(&["enable", &name])?
        && systemctl(&["restart", &name])?
        && systemctl(&["is-active", &name])?)
}

fn systemd_unload(home: &Path, label: &str) -> std::io::Result<()> {
    let dir = unit_dir(home);
    let name = format!("{label}.timer");
    if !dir.join(&name).exists() {
        return Ok(());
    }
    // Where systemd does not answer nothing was started; the files go all the same.
    let _ = systemctl(&["disable", "--now", &name]);
    let _ = std::fs::remove_file(dir.join("timers.target.wants").join(&name));
    std::fs::remove_file(dir.join(&name))?;
    std::fs::remove_file(dir.join(format!("{label}.service")))?;
    let _ = systemctl(&["daemon-reload"]);
    Ok(())
}

/// Takes out the entry 2.0.25 made in the person's crontab; a table without it is not written, and nothing of
/// another line is touched.
fn uncron(label: &str) -> std::io::Result<()> {
    let program = tool("crontab");
    let listed = match Command::new(program).arg("-l").output() {
        Ok(listed) if listed.status.success() => listed,
        // No cron, no table, or one that cannot be read: not written over.
        _ => return Ok(()),
    };
    let now = String::from_utf8_lossy(&listed.stdout);
    let mark = format!("# {label}");
    if !now.lines().any(|line| line.ends_with(&mark)) {
        return Ok(());
    }
    let mut next: String = now
        .lines()
        .filter(|line| !line.ends_with(&mark))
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
        input.write_all(next.as_bytes())?;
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_linux_timer_is_two_files_of_the_user_and_both_go() {
        let home = std::env::temp_dir().join(format!("hornhoof-timer-{}", std::process::id()));
        let args = ["/a b/50% $HOME/launcher", "tidy", "hornhoof-node-1"];
        assert!(systemd_load(&home, "app.test.tidy", &args, 5, Path::new("/a b")).unwrap());
        let read = |name: &str| std::fs::read_to_string(unit_dir(&home).join(name)).unwrap();
        let service = read("app.test.tidy.service");
        assert!(
            service.contains("\nEnvironment=\"XDG_DATA_HOME=/a b\"\n"),
            "{service}"
        );
        let start = "\nExecStart=\"/a b/50%% $$HOME/launcher\" \"tidy\" \"hornhoof-node-1\"\n";
        assert!(service.contains(start), "{service}");
        let timer = read("app.test.tidy.timer");
        assert!(timer.contains("OnUnitActiveSec=5min"), "{timer}");
        assert!(timer.contains("WantedBy=timers.target"), "{timer}");
        systemd_unload(&home, "app.test.tidy").unwrap();
        assert_eq!(std::fs::read_dir(unit_dir(&home)).unwrap().count(), 0);
        std::fs::remove_dir_all(home).unwrap();
    }
}
