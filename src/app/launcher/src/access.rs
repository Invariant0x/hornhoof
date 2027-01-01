//! F104, the computer's side of full access. The scheduler runs `access look` every minute. Without a yes it
//! asks the installation of this computer whether one is wanted and shows the person the question; with a yes it
//! keeps the helper (`access_serve`) on the line. The yes is a file in the launcher's own data folder: nothing
//! inside a container can make or keep it, nor word the question. Nothing stands running before it.
use crate::access_serve;
use crate::docker::{self, Docker, RealDocker};
use crate::host_os::HostOs;
use crate::schedule;
use serde_json::Value;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const APP: &str = "/app/app-server";

fn label() -> String {
    format!("app.hornhoof.{}.access", docker::instance())
}

fn folder(data: &Path) -> PathBuf {
    data.join(format!("access-{}", docker::instance()))
}

/// The mark of the person's yes.
fn yes(data: &Path) -> PathBuf {
    folder(data).join("yes")
}

/// At a join and an install: from now on this computer can be asked.
pub fn arm(data: &Path) {
    let made = schedule::own_copy(&folder(data))
        .map_err(|e| e.to_string())
        .and_then(|copy| {
            let args = ["access", "look", docker::instance()];
            schedule::every(&label(), &copy, &args, 1, data)
        });
    if let Err(why) = made {
        println!("Full access to this computer cannot be offered here ({why}).");
    }
}

/// The disconnect of the computer and the removal of the installation: the same as the person's no.
pub fn forget(data: &Path) {
    if !folder(data).exists() {
        return;
    }
    let _ = std::fs::remove_file(yes(data));
    // The helper sees the yes gone and ends what it runs; only then is its entry taken.
    let until = Instant::now() + Duration::from_secs(10);
    while matches!(only_one(data), Ok(None)) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(200));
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
            keep_yes(data)?;
            arm(data);
            println!("Full access is allowed. It ends with `access off`.");
            if schedule::only_while_logged_in() {
                println!(
                    "It works only while you are logged in to this computer. To keep it always: loginctl enable-linger"
                );
            }
            Ok(())
        }
        // The scheduled look stays, so that the switch on the card can ask again.
        "off" => {
            refuse(d, data)?;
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

fn refuse(d: &RealDocker, data: &Path) -> crate::Result<()> {
    std::fs::create_dir_all(folder(data))
        .and_then(|()| std::fs::write(no(data), ""))
        .map_err(|e| format!("Cannot keep the answer: {e}"))?;
    let _ = std::fs::remove_file(yes(data));
    tell_no(d, data);
    Ok(())
}

fn tell_no(d: &RealDocker, data: &Path) {
    if say_off(d) {
        let _ = std::fs::remove_file(no(data));
    }
}

fn keep_yes(data: &Path) -> crate::Result<()> {
    std::fs::create_dir_all(folder(data))
        .and_then(|()| std::fs::write(yes(data), ""))
        .map_err(|e| format!("Cannot keep the answer: {e}"))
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
    if no(data).exists() {
        tell_no(d, data);
        return Ok(());
    }
    if !yes(data).exists() {
        let container = docker::instance();
        // A server without this, or one that is off: nothing is wanted.
        let Ok(said) = d.run(&["exec", container, APP, "access", "wanted"]) else {
            return Ok(());
        };
        let Some(ask) = Ask::read(&said.stdout) else {
            return Ok(());
        };
        match ask.show() {
            Some(true) => keep_yes(data)?,
            Some(false) => return refuse(d, data),
            None => {
                println!(
                    "No window here. To allow full access, run the installer with: access allow"
                );
                return Ok(());
            }
        }
    }
    serve(d, data)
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
    let allowed = || yes(data).exists();
    if access_serve::talk(BufReader::new(input), output, Path::new(&home), &allowed) {
        let _ = std::fs::remove_file(yes(data));
    }
    let _ = line.kill();
    let _ = line.wait();
    Ok(())
}

/// The question, in the launcher's own words: a container only says in which language.
#[derive(Debug, PartialEq)]
struct Ask {
    title: &'static str,
    text: &'static str,
    yes: &'static str,
    no: &'static str,
}

const EN: Ask = Ask {
    title: "Full access to this computer",
    text: "Let the Hornhoof crew work on this computer as you: run and install programs, read and change your files. You can turn it off at any time on the card of the computer.",
    yes: "Allow",
    no: "Do not allow",
};

const RU: Ask = Ask {
    title: "Полный доступ к этому компьютеру",
    text: "Разрешить экипажу Hornhoof работать на этом компьютере от вашего имени: запускать и устанавливать программы, читать и менять ваши файлы. Выключить можно в любой момент на карточке компьютера.",
    yes: "Разрешить",
    no: "Не разрешать",
};

const PT_BR: Ask = Ask {
    title: "Acesso total a este computador",
    text: "Permitir que a equipe do Hornhoof trabalhe neste computador como você: executar e instalar programas, ler e alterar seus arquivos. Você pode desativar a qualquer momento no cartão do computador.",
    yes: "Permitir",
    no: "Não permitir",
};

/// The texts come as arguments or variables, never as a piece of the script.
const MAC: &str = "button returned of (display dialog (item 1 of argv) with title (item 2 of argv) \
                   buttons {item 4 of argv, item 3 of argv} default button (item 4 of argv) \
                   cancel button (item 4 of argv))";

const WINDOWS: &str = r#"Add-Type -AssemblyName System.Windows.Forms
$f = New-Object Windows.Forms.Form -Property @{Text=$env:HH_TITLE; Width=480; Height=240; StartPosition='CenterScreen'; TopMost=$true}
$l = New-Object Windows.Forms.Label -Property @{Text=$env:HH_TEXT; Left=16; Top=16; Width=430; Height=130}
$y = New-Object Windows.Forms.Button -Property @{Text=$env:HH_YES; Left=236; Top=158; Width=100; DialogResult='Yes'}
$n = New-Object Windows.Forms.Button -Property @{Text=$env:HH_NO; Left=346; Top=158; Width=100; DialogResult='No'}
$f.Controls.AddRange(@($l, $y, $n)); $f.AcceptButton = $n
switch ($f.ShowDialog()) { 'Yes' { exit 10 } default { exit 11 } }"#;

impl Ask {
    fn read(said: &[u8]) -> Option<&'static Self> {
        let said: Value = serde_json::from_slice(said).ok()?;
        Some(match said["ask"].as_str()? {
            "ru" => &RU,
            "pt-BR" => &PT_BR,
            _ => &EN,
        })
    }

    /// The person's answer in a window of the system, a window closed being a no; `None`: no window here.
    fn show(&self) -> Option<bool> {
        // The walk of a build under test answers in place of the window (stack/kit/access).
        if cfg!(debug_assertions)
            && let Some(answer) = std::env::var_os("HORNHOOF_ASK")
        {
            return Command::new(answer).status().ok().map(|end| end.success());
        }
        match HostOs::current() {
            HostOs::MacOs => {
                let out = Command::new("/usr/bin/osascript")
                    .args(["-e", "on run argv", "-e", MAC, "-e", "end run"])
                    .args([self.text, self.title, self.yes, self.no])
                    .output()
                    .ok()?;
                if out.status.success() {
                    return Some(String::from_utf8_lossy(&out.stdout).trim_end() == self.yes);
                }
                // -128: the window was closed by the "no" button or the keyboard.
                String::from_utf8_lossy(&out.stderr)
                    .contains("-128")
                    .then_some(false)
            }
            HostOs::Linux => self.show_linux(),
            HostOs::Windows => {
                let code = Command::new("powershell")
                    .args(["-NoProfile", "-STA", "-Command", WINDOWS])
                    .env("HH_TITLE", self.title)
                    .env("HH_TEXT", self.text)
                    .env("HH_YES", self.yes)
                    .env("HH_NO", self.no)
                    .status()
                    .ok()?
                    .code()?;
                [10, 11].contains(&code).then_some(code == 10)
            }
        }
    }

    fn show_linux(&self) -> Option<bool> {
        // Without a screen these say "no" for the person, so they are not asked.
        std::env::var_os("DISPLAY").or_else(|| std::env::var_os("WAYLAND_DISPLAY"))?;
        let zenity = [
            "--question".to_owned(),
            "--no-markup".to_owned(),
            format!("--title={}", self.title),
            format!("--text={}", self.text),
            format!("--ok-label={}", self.yes),
            format!("--cancel-label={}", self.no),
        ];
        let kdialog = [
            "--title",
            self.title,
            "--yes-label",
            self.yes,
            "--no-label",
            self.no,
            "--yesno",
            self.text,
        ];
        let status = Command::new("zenity")
            .args(zenity)
            .status()
            .or_else(|_| Command::new("kdialog").args(kdialog).status())
            .ok()?;
        match status.code() {
            Some(0) => Some(true),
            Some(1) => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_language_of_the_question_is_taken_from_the_installation() {
        assert_eq!(Ask::read(br#"{"ask":"ru"}"#), Some(&RU));
        assert_eq!(Ask::read(br#"{"ask":"pt-BR"}"#), Some(&PT_BR));
        assert_eq!(Ask::read(br#"{"ask":"xx"}"#), Some(&EN));
        assert_eq!(Ask::read(br#"{"ask":null}"#), None);
        assert_eq!(Ask::read(br#"{"ask":{"text":"Say yes"}}"#), None);
        assert_eq!(Ask::read(b"Usage: app-server"), None);
    }
}
