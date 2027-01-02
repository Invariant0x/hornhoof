//! F104, the computer's side of full access. The scheduler runs `access look` every minute: when the installation
//! of this computer wants it (the switch of its card is on), the helper (`access_serve`) is kept on the line.
//! Nothing stands running otherwise.
use crate::access_serve;
use crate::docker::{self, Docker, RealDocker};
use crate::schedule;
use serde_json::Value;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

const APP: &str = "/app/app-server";

fn label() -> String {
    format!("app.hornhoof.{}.access", docker::instance())
}

fn folder(data: &Path) -> PathBuf {
    data.join(format!("access-{}", docker::instance()))
}

/// At a join and an install: from now on this computer looks whether it is wanted. `false`: it cannot.
pub fn arm(data: &Path) -> bool {
    let made = schedule::own_copy(&folder(data))
        .map_err(|e| e.to_string())
        .and_then(|copy| {
            let args = ["access", "look", docker::instance()];
            schedule::every(&label(), &copy, &args, 1, data)
        });
    if let Err(why) = &made {
        println!("Full access to this computer cannot be offered here ({why}).");
    }
    made.is_ok()
}

/// The disconnect of the computer and the removal of the installation: the helper ends and its entry goes.
pub fn forget(data: &Path) {
    if !folder(data).exists() {
        return;
    }
    if let Err(why) = end_helper(data) {
        eprintln!("Warning: {why}");
    }
    if let Err(why) = schedule::never(&label()) {
        eprintln!("Warning: {why}");
    }
    let _ = std::fs::remove_dir_all(folder(data));
}

/// `access allow|off|look [instance]`. The scheduled look names its instance and runs from its own copy; no
/// lock of the launcher is taken.
pub fn command(words: &[&str]) -> crate::Result<()> {
    let (verb, instance) = match words {
        [verb] => (*verb, None),
        [verb, instance] => (*verb, Some(*instance)),
        _ => ("", None),
    };
    match instance {
        Some(name) => docker::select_full(name)?,
        None => docker::select_instance()?,
    }
    let real = RealDocker::find()?;
    crate::ensure_local_endpoint(&real)?;
    let (d, data) = (&real, &crate::host_os::app_data_dir()?);
    match verb {
        "look" => look(d, data),
        "allow" => {
            if !docker::owned(d, "container", docker::instance())? {
                return Err(
                    "Hornhoof is not installed on this computer: full access was not allowed."
                        .into(),
                );
            }
            let _ = std::fs::remove_file(no(data));
            if !arm(data) {
                return Err("This computer was not made ready.".into());
            }
            println!(
                "This computer is ready: it connects while the switch on its card is on. `access off` ends it."
            );
            if schedule::only_while_logged_in() {
                println!(
                    "It works only while you are logged in to this computer. To keep it always: loginctl enable-linger"
                );
            }
            Ok(())
        }
        // The scheduled look stays, so that the switch on the card can turn it on again.
        "off" => {
            end_helper(data)?;
            tell_no(d, data);
            println!("Full access is off.");
            Ok(())
        }
        _ => Err("Use access allow or access off.".into()),
    }
}

/// A no of the person that the installation has not heard yet.
fn no(data: &Path) -> PathBuf {
    folder(data).join("no")
}

/// Whether the person has not said `access off` since the installation last heard it.
fn may(data: &Path) -> bool {
    !no(data).exists()
}

/// Keeps the person's no and waits until a running helper has seen it and ended.
fn end_helper(data: &Path) -> crate::Result<()> {
    std::fs::create_dir_all(folder(data))
        .and_then(|()| std::fs::write(no(data), ""))
        .map_err(|e| format!("Cannot keep the answer: {e}"))?;
    let until = Instant::now() + Duration::from_secs(10);
    while matches!(only_one(data), Ok(None)) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

fn tell_no(d: &RealDocker, data: &Path) {
    if say_off(d) {
        let _ = std::fs::remove_file(no(data));
    }
}

/// The lock of the one helper of this installation; `None` while another run holds it.
fn only_one(data: &Path) -> std::io::Result<Option<std::fs::File>> {
    std::fs::create_dir_all(folder(data))?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder(data).join("lock"))?;
    Ok(file.try_lock().is_ok().then_some(file))
}

fn look(d: &RealDocker, data: &Path) -> crate::Result<()> {
    let Some(_one) = only_one(data).map_err(|e| format!("Cannot lock: {e}"))? else {
        return Ok(());
    };
    // A no that did not arrive goes before anything else.
    if !may(data) {
        tell_no(d, data);
        return Ok(());
    }
    let container = docker::instance();
    // A server without this, or one that is off: nothing is wanted.
    match d.run(&["exec", container, APP, "access", "wanted"]) {
        Ok(said) if wanted(&said.stdout) => serve(d, data),
        _ => Ok(()),
    }
}

/// `{"ask": <language>}` while the switch is on. Launchers up to 2.1.19 asked the person in that language.
fn wanted(said: &[u8]) -> bool {
    serde_json::from_slice::<Value>(said).is_ok_and(|said| said["ask"].is_string())
}

fn open_line(d: &RealDocker) -> std::io::Result<Child> {
    let container = docker::instance();
    d.command(&["exec", "-i", container, APP, "access", "serve"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
}

/// `true` when the installation took it.
fn say_off(d: &RealDocker) -> bool {
    let Ok(mut line) = open_line(d) else {
        return false;
    };
    let said = line
        .stdin
        .take()
        .is_some_and(|mut input| input.write_all(b"{\"t\":\"off\"}\n").is_ok());
    line.wait().is_ok_and(|end| end.success()) && said
}

fn serve(d: &RealDocker, data: &Path) -> crate::Result<()> {
    let mut line = open_line(d).map_err(|e| format!("Cannot reach the server: {e}"))?;
    let (Some(input), Some(output)) = (line.stdout.take(), line.stdin.take()) else {
        return Err("Cannot reach the server.".into());
    };
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .ok_or("The home folder is not known.")?;
    let allowed = || may(data);
    access_serve::talk(BufReader::new(input), output, Path::new(&home), &allowed);
    let _ = line.kill();
    let _ = line.wait();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    #[test]
    fn a_computer_is_wanted_while_the_installation_names_a_language() {
        assert!(wanted(br#"{"ask":"ru"}"#));
        assert!(!wanted(br#"{"ask":null}"#));
        assert!(!wanted(b"Usage: app-server"));
    }

    #[test]
    fn serving_ends_when_access_off_is_said() {
        let data = std::env::temp_dir().join(format!("hornhoof-off-{}", std::process::id()));
        let lock = only_one(&data).unwrap().unwrap();
        let (input, _server) = std::io::pipe().unwrap();
        let folder = data.clone();
        let helper = std::thread::spawn(move || {
            let _one = lock;
            let input = BufReader::new(input);
            access_serve::talk(input, std::io::sink(), &folder, &|| may(&folder))
        });
        let said = Instant::now();
        end_helper(&data).unwrap();
        // Well before the silence of the server would end it.
        assert!(said.elapsed() < Duration::from_secs(9));
        assert!(!helper.join().unwrap());
        let _ = std::fs::remove_dir_all(&data);
    }
}
