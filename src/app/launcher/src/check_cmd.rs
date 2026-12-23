//! F07 10b: `hornhoof-launcher check <taskId>`. What an earlier check left is taken away first, then the check of
//! the task is run (the server issues it, the launcher runs it in docker, the server takes its receipt) and the
//! owner is told what came of it in one line of this file: nothing the project printed, nothing docker said.
use crate::check_flow::{Check, Clock, Done, run as check, sweep};
use crate::docker::{self, Docker};
use std::time::{Duration, Instant};

/// The most of the project's archive the launcher lets through: the server's own limit.
const ARCHIVE_CAP: u64 = 256 * 1024 * 1024;
/// The longest the holder may take to unpack the archive.
const HOLD_WAIT: Duration = Duration::from_secs(120);
/// How often a running check is looked at.
const PAUSE: Duration = Duration::from_millis(100);

/// The clock of a real check.
pub(crate) struct Real(Instant);

impl Real {
    pub(crate) fn new() -> Self {
        Self(Instant::now())
    }
}

impl Clock for Real {
    fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }

    fn pause(&self) {
        std::thread::sleep(PAUSE);
    }
}

/// The line for the owner about a check that was run.
pub fn line(task: &str, done: &Done) -> String {
    let what = match done.result {
        "passed" => "has passed",
        "failed" => "has failed",
        "timeout" => "did not end in its time (timeout)",
        _ => "could not be run to its end (error)",
    };
    let taken = if done.handed {
        "The server has the result."
    } else {
        "The server did not take the result: run the check again."
    };
    format!("The check of task {task} {what}. {taken}")
}

/// Runs the check of a task, as the owner asks for it: what an earlier check left is taken away first, then the
/// check is run and said. `Err` is a check that was not run, or whose result the server did not take.
pub fn run(d: &dyn Docker, image_id: &str, task: &str) -> crate::Result<()> {
    let clock = Real::new();
    let with = Check {
        d,
        instance: docker::instance(),
        image_id,
        clock: &clock,
        hold_wait: HOLD_WAIT,
        archive_cap: ARCHIVE_CAP,
    };
    for note in sweep(&with) {
        println!("{note}");
    }
    let done = check(&with, task)?;
    for note in &done.notes {
        println!("{note}");
    }
    let said = line(task, &done);
    if done.handed {
        println!("{said}");
        Ok(())
    } else {
        Err(said)
    }
}

#[cfg(test)]
#[path = "check_cmd_tests.rs"]
mod tests;
