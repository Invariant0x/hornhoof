//! The helper on the line: one JSON object a line, as `computer-access/contract/helper.json` says. It carries out
//! run, in and stop as the person it runs under, and ends what it started when the line ends or `access off` is said.
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most of an output in one line.
const PIECE: usize = 128 * 1024;
const ALIVE_EVERY: Duration = Duration::from_secs(5);
const SILENCE: Duration = Duration::from_secs(30);

#[derive(Clone)]
struct Out(Arc<Mutex<Box<dyn Write + Send>>>);

impl Out {
    fn send(&self, line: Value) {
        if let Ok(mut out) = self.0.lock() {
            // A line that does not go is a lost line: the reading side ends the talk.
            let _ = writeln!(out, "{line}").and_then(|()| out.flush());
        }
    }

    fn done(&self, id: &str, end: Result<i32, String>) {
        self.send(match end {
            Ok(code) => json!({"t": "done", "id": id, "code": code}),
            Err(error) => json!({"t": "done", "id": id, "error": error}),
        });
    }

    fn piece(&self, id: &str, data: &[u8], err: bool) {
        let mut line = json!({"t": "out", "id": id, "data": BASE64.encode(data)});
        if err {
            line["err"] = true.into();
        }
        self.send(line);
    }
}

struct Work {
    home: PathBuf,
    out: Out,
    /// The commands that run, by their id.
    running: Arc<Mutex<HashMap<String, u32>>>,
    /// Every command that was started: what it left behind stands in its group.
    started: Vec<u32>,
    /// The inputs that are open, by the id of the command; `None` closes one, and nothing else does.
    inputs: HashMap<String, Sender<Option<Vec<u8>>>>,
}

/// Talks until the line ends, falls silent or `allowed` says no. `true`: the ship turned it off.
pub fn talk(
    input: impl BufRead + Send + 'static,
    output: impl Write + Send + 'static,
    home: &Path,
    allowed: &dyn Fn() -> bool,
) -> bool {
    let out = Out(Arc::new(Mutex::new(Box::new(output))));
    let (os, shell) = match std::env::consts::OS {
        "windows" => ("windows", "powershell"),
        "macos" => ("macos", "bash"),
        _ => ("linux", "bash"),
    };
    let name = crate::host_os::machine_name().unwrap_or_else(|| "computer".into());
    out.send(json!({"t": "hello", "name": name, "os": os, "shell": shell}));
    let (lines, heard) = mpsc::channel();
    std::thread::spawn(move || {
        for line in input.lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    let mut work = Work {
        home: home.to_owned(),
        out,
        running: Arc::default(),
        started: Vec::new(),
        inputs: HashMap::new(),
    };
    let (mut last_heard, mut last_said) = (Instant::now(), Instant::now());
    let off = loop {
        match heard.recv_timeout(Duration::from_millis(500)) {
            Ok(line) => {
                last_heard = Instant::now();
                if work.take(&line) {
                    break true;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break false,
        }
        if !allowed() || last_heard.elapsed() > SILENCE {
            break false;
        }
        if last_said.elapsed() >= ALIVE_EVERY {
            work.out.send(json!({"t": "alive"}));
            last_said = Instant::now();
        }
    };
    work.end(off || !allowed());
    off
}

impl Work {
    /// One line of the server; `true` for `off`. What is not known is skipped.
    fn take(&mut self, line: &str) -> bool {
        let Ok(line) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        let word = |key: &str| line[key].as_str().unwrap_or_default();
        let id = word("id");
        match word("t") {
            "run" => self.run(id, word("command"), line["stdin"] == true),
            "in" => self.input(id, word("data"), line["more"] == true),
            "stop" => self.stop(id),
            "off" => return true,
            _ => {}
        }
        false
    }

    fn run(&mut self, id: &str, command: &str, with_input: bool) {
        let mut shell = shell(command);
        let input = if with_input {
            Stdio::piped
        } else {
            Stdio::null
        };
        shell
            .current_dir(&self.home)
            .stdin(input())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match shell.spawn() {
            Ok(child) => child,
            Err(e) => return self.out.done(id, Err(e.to_string())),
        };
        if let Some(input) = child.stdin.take() {
            self.inputs.insert(id.to_owned(), feed(input));
        }
        let (out, running, id) = (self.out.clone(), self.running.clone(), id.to_owned());
        self.started.push(child.id());
        if let Ok(mut running) = running.lock() {
            running.insert(id.clone(), child.id());
        }
        let over = Arc::new(Mutex::new(false));
        let (read_all, all_read) = mpsc::channel();
        let said = Said {
            out: out.clone(),
            over: over.clone(),
            id: id.clone(),
        };
        if let Some(read) = child.stdout.take() {
            said.clone().forward(read, false, read_all.clone());
        }
        if let Some(read) = child.stderr.take() {
            said.forward(read, true, read_all);
        }
        std::thread::spawn(move || {
            let code = child.wait().map(|status| status.code().unwrap_or(-1));
            // What it left running may hold the output open for good.
            let until = Instant::now() + Duration::from_secs(1);
            while all_read
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .is_ok()
            {}
            if let Ok(mut running) = running.lock() {
                running.remove(&id);
            }
            if let Ok(mut over) = over.lock() {
                *over = true;
            }
            out.done(&id, code.map_err(|e| e.to_string()));
        });
    }

    fn input(&mut self, id: &str, data: &str, more: bool) {
        let Some(coming) = self.inputs.get(id) else {
            return;
        };
        // Never half of a piece: a command that cannot be given its input is ended.
        let Ok(data) = BASE64.decode(data) else {
            return self.stop(id);
        };
        let _ = coming.send(Some(data));
        if !more {
            let _ = coming.send(None);
            self.inputs.remove(id);
        }
    }

    fn stop(&self, id: &str) {
        if let Some(pid) = self.running.lock().ok().and_then(|r| r.get(id).copied()) {
            kill_tree(pid);
        }
    }

    /// Ends what runs; turned off, also what earlier commands left behind.
    fn end(&self, turned_off: bool) {
        if let Ok(running) = self.running.lock() {
            running.values().for_each(|&pid| kill_tree(pid));
        }
        // Windows has no group to name once the command itself has ended.
        #[cfg(unix)]
        if turned_off {
            self.started
                .iter()
                .for_each(|&pid| kill(&[format!("-{pid}")]));
        }
        #[cfg(not(unix))]
        let _ = (turned_off, &self.started);
    }
}

/// Where the output of one command goes.
#[derive(Clone)]
struct Said {
    out: Out,
    over: Arc<Mutex<bool>>,
    id: String,
}

impl Said {
    fn forward(self, mut read: impl Read + Send + 'static, err: bool, read_all: Sender<()>) {
        std::thread::spawn(move || {
            let mut piece = vec![0; PIECE];
            while let Ok(n @ 1..) = read.read(&mut piece) {
                // Nothing of a command follows its `done`.
                let Ok(over) = self.over.lock() else { break };
                if !*over {
                    self.out.piece(&self.id, &piece[..n], err);
                }
            }
            let _ = read_all.send(());
        });
    }
}

/// Writes what comes to the input of a command, apart, so that one that does not read holds nobody up. It is
/// closed at `None`; a sender that is only dropped belongs to a command that was ended first.
fn feed(mut input: ChildStdin) -> Sender<Option<Vec<u8>>> {
    let (bytes, coming) = mpsc::channel::<Option<Vec<u8>>>();
    std::thread::spawn(move || {
        while let Ok(Some(data)) = coming.recv() {
            if input.write_all(&data).is_err() {
                break;
            }
        }
    });
    bytes
}

#[cfg(unix)]
fn shell(command: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut shell = Command::new("bash");
    // A group of its own: ending it ends what it started.
    shell.args(["-lc", command]).process_group(0);
    shell
}

#[cfg(windows)]
fn shell(command: &str) -> Command {
    // Windows PowerShell answers in the console's code page unless told. The command comes in a variable, so that
    // a `param` or `using` it begins with still stands first; its last line says how it ended, as `-Command` does.
    const RUN: &str = "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); \
        $c = $env:HORNHOOF_COMMAND + [char]10 + [char]10 + 'exit [int](-not $?)'; $env:HORNHOOF_COMMAND = $null; \
        . ([ScriptBlock]::Create($c))";
    let mut shell = Command::new("powershell");
    shell.args(["-NoProfile", "-NonInteractive", "-Command", RUN]);
    shell.env("HORNHOOF_COMMAND", command);
    shell
}

#[cfg(unix)]
fn kill(targets: &[String]) {
    // The shell's own `kill` names a group the same way everywhere.
    let script = format!("kill -s KILL -- {} 2>/dev/null", targets.join(" "));
    let _ = Command::new("/bin/sh").args(["-c", &script]).status();
}

/// The command's group, and every child of it, also one that left the group.
#[cfg(unix)]
fn kill_tree(root: u32) {
    let table = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid="])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let pairs: Vec<(u32, u32)> = table
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace().map(str::parse);
            Some((words.next()?.ok()?, words.next()?.ok()?))
        })
        .collect();
    let mut tree = vec![root];
    let mut at = 0;
    while let Some(&parent) = tree.get(at) {
        tree.extend(pairs.iter().filter(|p| p.1 == parent).map(|p| p.0));
        at += 1;
    }
    let mut targets = vec![format!("-{root}")];
    targets.extend(tree.iter().map(u32::to_string));
    kill(&targets);
}

#[cfg(windows)]
fn kill_tree(root: u32) {
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &root.to_string()])
        .output();
}

#[cfg(all(test, unix))]
#[path = "access_serve_tests.rs"]
mod tests;
