//! F07 10b: one check of a project, from the server's header to the server's receipt (the contract of
//! task-copies, `check-project.json`). The order is fixed: `check-project start` (the header, then the archive
//! as a stream, never kept by the launcher) → the volume of the run → the holder, which is given the archive on
//! its input and says `unpacked` → the check in the project's image, kept to its time → every container and the
//! volume taken away by ID → `check-project finish`, once. No line of what the project printed, or of what
//! docker said, reaches the owner: only the sentences of this file.
use crate::check_box::{
    CHECK_LABEL, HOLD_LABEL, INSTANCE_LABEL, Kind, audit, audit_volume, hold_args, plain_instance,
    plain_task, run_args, volume_create_args, volume_name,
};
use crate::check_head::{self, Head};
use crate::docker::{self, Docker, Piped};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc;
use std::time::Duration;

/// The server in the container of the instance.
const APP: &str = "/app/app-server";
/// The most of the first line that is read: 32 words of 256 characters of four bytes, and what stands round them.
const HEAD_CAP: u64 = 64 * 1024;
/// The one word the holder has, and the most that is read of its output.
const UNPACKED: &[u8] = b"unpacked\n";
const WORD_CAP: u64 = 64;
/// How many pauses the server's end, or a killed check's, is waited for.
const LOOKS: u32 = 60;

const NOT_RUN: &str = "The server's answer for a check was not as it must be; no check was run.";
const NOT_STARTED: &str = "The server could not be asked for a check; no check was run.";
const EXIT_OF_PROJECT: &str = "The project's check ended with exit {}.";
const NOT_HANDED: &str = "The result of the check could not be handed to the server; it will be asked for again when the check is run again.";
const KEPT_CONTAINER: &str = "A container of a check was not taken away ({}); it will be taken away the next time a check is run.";
const KEPT_VOLUME: &str = "The volume of a check was not taken away ({}); it will be taken away the next time a check is run.";
const NOT_LISTED: &str = "What an earlier check left could not be listed; it stays where it is.";

/// What the server's exit code says of a `start` that gave no run.
fn refusal(code: Option<i32>) -> &'static str {
    match code {
        Some(2) => "The server did not take the call for a check; no check was run.",
        Some(3) => {
            "The server refused a check for this task now (the card of the copy says why); no check was run."
        }
        Some(5) => "The server could not read or write its files for a check; no check was run.",
        Some(64 | 69) => "This server has no command for a check; no check was run.",
        _ => NOT_RUN,
    }
}

/// The time the launcher counts by, so that a test need not wait for it.
pub trait Clock {
    fn elapsed(&self) -> Duration;
    fn pause(&self);
}

/// What a check works with.
pub struct Check<'a> {
    pub d: &'a dyn Docker,
    pub instance: &'a str,
    /// The verified image of hornhoof by its ID: the holder's.
    pub image_id: &'a str,
    pub clock: &'a dyn Clock,
    /// The longest the holder may take to say `unpacked`.
    pub hold_wait: Duration,
    /// The most bytes of the archive the launcher lets through.
    pub archive_cap: u64,
}

/// A check that was run, whatever came of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Done {
    /// `passed`, `failed`, `timeout` or `error`: what was handed to the server.
    pub result: &'static str,
    /// Whether the server took it (`finish` said it was handled).
    pub handed: bool,
    /// What was left behind, as sentences for the owner.
    pub notes: Vec<String>,
}

/// What a check made, by the ID docker gave: all of it goes, whatever came of the check.
#[derive(Default)]
struct Made {
    volume: bool,
    hold: Option<String>,
    check: Option<String>,
    /// The code the project's own check ended with, when it failed: the one number the owner is told of it.
    exit: Option<i32>,
}

/// A container's ID as docker says it: 64 lowercase hex, and nothing else on the line.
fn id_of(said: &str) -> Option<String> {
    let id = said.trim();
    (id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .then(|| id.to_owned())
}

fn refs(list: &[String]) -> Vec<&str> {
    list.iter().map(String::as_str).collect()
}

/// The exit code of a process that goes on, looked for by pauses of the clock: `None` when it does not end.
fn code_of(with: &Check, process: &mut dyn Piped) -> Option<i32> {
    for look in 0..LOOKS {
        if look > 0 {
            with.clock.pause();
        }
        if let Ok(Some(code)) = process.try_wait() {
            return Some(code);
        }
    }
    None
}

/// Bytes from one end to the other, not more than `cap` of them. `None`: more, or one end failed.
fn carry(from: &mut dyn Read, to: &mut dyn Write, cap: u64) -> Option<u64> {
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut total = 0_u64;
    loop {
        let n = match from.read(&mut buffer) {
            Ok(0) => return Some(total),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        total += n as u64;
        if total > cap {
            return None;
        }
        to.write_all(&buffer[..n]).ok()?;
    }
}

/// How a check that ended says what came of it.
fn result_of(code: i32) -> &'static str {
    match code {
        0 => "passed",
        // Docker itself could not run it (125), the command is not executable (126) or not found (127), or
        // docker's own client was ended by a signal.
        125..=127 | i32::MIN..=-1 => "error",
        _ => "failed",
    }
}

/// What a check that ended with `code` came to. `docker start` ends with 1 also when the container could not be
/// started at all (no such program), which a failed check ends with too: the container's own record, asked by
/// its ID, tells them apart (only whether it has an error, never what it says).
fn ended(with: &Check, id: &str, code: i32, made: &mut Made) -> &'static str {
    let result = result_of(code);
    if result != "failed" {
        return result;
    }
    let said = docker::exec(
        with.d,
        &[
            "container",
            "inspect",
            "--format",
            "{{if .State.Error}}error{{else}}ok{{end}}",
            id,
        ],
    );
    if matches!(said.as_deref(), Ok("error")) {
        "error"
    } else {
        made.exit = Some(code);
        "failed"
    }
}

/// The volume, the holder and the archive in it: `None` when any of it failed.
fn unpack(
    with: &Check,
    head: &Head,
    deadline: Duration,
    from: &mut dyn Read,
    server: &mut dyn Piped,
    made: &mut Made,
) -> Option<Box<dyn Piped>> {
    let volume = volume_create_args(&head.run, with.instance).ok()?;
    audit_volume(&volume, with.instance).ok()?;
    docker::exec(with.d, &refs(&volume)).ok()?;
    made.volume = true;
    let hold = hold_args(&head.run, with.image_id, with.instance).ok()?;
    (audit(&hold, with.instance, with.image_id) == Ok(Kind::Hold)).then_some(())?;
    let id = id_of(&docker::exec(with.d, &refs(&hold)).ok()?)?;
    made.hold = Some(id.clone());
    let mut holder = with.d.spawn(&["start", "-a", "-i", &id]).ok()?;
    let mut input = holder.take_stdin()?;
    let output = holder.take_stdout()?;
    let (said, word) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = Vec::new();
        let _ = BufReader::new(output)
            .take(WORD_CAP)
            .read_until(b'\n', &mut line);
        let _ = said.send(line);
    });
    carry(from, &mut *input, with.archive_cap)?;
    drop(input);
    (code_of(with, server)? == 0).then_some(())?;
    // The holder is waited for as long as it may take and not past the term of the run.
    let started = with.clock.elapsed();
    let limit = with.hold_wait.min(deadline.saturating_sub(started));
    loop {
        match word.try_recv() {
            Ok(line) => return (line == UNPACKED).then_some(holder),
            Err(mpsc::TryRecvError::Disconnected) => return None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if with.clock.elapsed().saturating_sub(started) >= limit {
            return None;
        }
        with.clock.pause();
    }
}

/// The check, made and run to its end or its time.
fn check(with: &Check, head: &Head, deadline: Duration, made: &mut Made) -> &'static str {
    let Ok(list) = run_args(head, with.instance) else {
        return "error";
    };
    if audit(&list, with.instance, &head.image) != Ok(Kind::Run) {
        return "error";
    }
    let Some(id) = docker::exec(with.d, &refs(&list))
        .ok()
        .and_then(|s| id_of(&s))
    else {
        return "error";
    };
    made.check = Some(id.clone());
    let Ok(mut process) = with.d.spawn(&["start", "-a", &id]) else {
        return "error";
    };
    // What the project prints goes nowhere: the pipe is read to its end and thrown away.
    drop(process.take_stdin());
    if let Some(mut output) = process.take_stdout() {
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut output, &mut std::io::sink());
        });
    }
    loop {
        match process.try_wait() {
            Ok(Some(code)) => return ended(with, &id, code, made),
            Ok(None) => {}
            Err(_) => return "error",
        }
        if with.clock.elapsed() >= deadline {
            let _ = docker::exec(with.d, &["kill", &id]);
            let _ = code_of(with, &mut *process);
            return "timeout";
        }
        with.clock.pause();
    }
}

/// Takes away what a check made, by ID: the check, the holder, then the volume by its name. What was not taken
/// away is said, and stays for the next sweep.
fn tidy(with: &Check, head: &Head, made: &Made) -> Vec<String> {
    let mut notes = Vec::new();
    for id in made.check.iter().chain(made.hold.iter()) {
        if docker::exec(with.d, &["rm", "-f", "-v", id]).is_err() {
            notes.push(KEPT_CONTAINER.replacen("{}", id, 1));
        }
    }
    if made.volume {
        let name = volume_name(&head.run);
        if docker::exec(with.d, &["volume", "rm", "-f", &name]).is_err() {
            notes.push(KEPT_VOLUME.replacen("{}", &name, 1));
        }
    }
    notes
}

/// Runs the check of a task. `Err`: no run was issued (nothing was started, `finish` was not called).
pub fn run(with: &Check, task: &str) -> crate::Result<Done> {
    plain_task(task)?;
    let mut server = with
        .d
        .spawn(&["exec", with.instance, APP, "check-project", "start", task])
        .map_err(|_| NOT_STARTED.to_owned())?;
    drop(server.take_stdin());
    let Some(output) = server.take_stdout() else {
        return Err(NOT_STARTED.to_owned());
    };
    let mut reader = BufReader::new(output);
    let mut line = Vec::new();
    let read = reader.by_ref().take(HEAD_CAP).read_until(b'\n', &mut line);
    // A first line is one that ends in a line feed within the limit; the line feed is not part of it.
    let whole = read.is_ok() && line.pop() == Some(b'\n');
    let head = whole
        .then(|| std::str::from_utf8(&line).ok())
        .flatten()
        .and_then(|text| check_head::parse(text).ok());
    let Some(head) = head else {
        // No run was issued: what the server said goes by its code, and the stream is let go.
        drop(reader);
        let code = code_of(with, &mut *server);
        return Err(refusal(code.filter(|c| *c != 0)).to_owned());
    };
    // One term for it all: the server's run is good for the check's time and a margin from its issue, so the
    // unpacking, the check and the hand-in all fit in the time from the header; the margin is the hand-in's.
    let deadline = with.clock.elapsed() + Duration::from_secs(u64::from(head.timeout));
    let mut made = Made::default();
    let held = unpack(with, &head, deadline, &mut reader, &mut *server, &mut made);
    let result = if held.is_some() {
        check(with, &head, deadline, &mut made)
    } else {
        "error"
    };
    // The result is known: it is handed in before anything is taken away (a slow docker must not push it past
    // the run's expiry).
    let handed = docker::exec(
        with.d,
        &[
            "exec",
            with.instance,
            APP,
            "check-project",
            "finish",
            task,
            &head.run,
            &head.commit,
            result,
        ],
    )
    .is_ok();
    drop(held);
    drop(reader);
    let mut notes = tidy(with, &head, &made);
    if let (true, Some(code)) = (result == "failed", made.exit) {
        notes.insert(0, EXIT_OF_PROJECT.replacen("{}", &code.to_string(), 1));
    }
    if !handed {
        notes.push(NOT_HANDED.to_owned());
    }
    Ok(Done {
        result,
        handed,
        notes,
    })
}

/// Takes away what an earlier check left (containers by ID, volumes by name), before another is run. Only what
/// has the labels of a check of this instance, and only what is named as a check names its own.
pub fn sweep(with: &Check) -> Vec<String> {
    let mut notes = Vec::new();
    if plain_instance(with.instance).is_err() {
        return vec![NOT_LISTED.to_owned()];
    }
    let mine = format!("label={INSTANCE_LABEL}={}", with.instance);
    let mut ids: Vec<String> = Vec::new();
    for label in [CHECK_LABEL, HOLD_LABEL] {
        let kind = format!("label={label}");
        let listed = docker::exec(
            with.d,
            &[
                "ps",
                "-a",
                "--no-trunc",
                "--filter",
                &kind,
                "--filter",
                &mine,
                "--format",
                "{{.ID}}",
            ],
        );
        match listed {
            Ok(text) => {
                for id in text.lines().filter_map(id_of) {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
            Err(_) => notes.push(NOT_LISTED.to_owned()),
        }
    }
    for id in &ids {
        if docker::exec(with.d, &["rm", "-f", "-v", id]).is_err() {
            notes.push(KEPT_CONTAINER.replacen("{}", id, 1));
        }
    }
    let kind = format!("label={CHECK_LABEL}");
    match docker::exec(
        with.d,
        &["volume", "ls", "-q", "--filter", &kind, "--filter", &mine],
    ) {
        Ok(text) => {
            for name in text.lines().map(str::trim) {
                let own = name.strip_prefix("hornhoof-check-").is_some_and(|run| {
                    run.len() == 32 && run.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                });
                if own && docker::exec(with.d, &["volume", "rm", "-f", name]).is_err() {
                    notes.push(KEPT_VOLUME.replacen("{}", name, 1));
                }
            }
        }
        Err(_) => notes.push(NOT_LISTED.to_owned()),
    }
    notes
}

#[cfg(test)]
#[path = "check_fake.rs"]
mod fake;

#[cfg(test)]
#[path = "check_flow_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "check_e2e_tests.rs"]
mod e2e;
