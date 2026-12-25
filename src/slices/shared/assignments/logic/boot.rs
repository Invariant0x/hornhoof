//! F76: when a crew member is excluded, every unfinished task of theirs goes to the orchestrator.
//!
//! One reconcile every 2 s and at startup: reads the crew and assignments records and rewrites the tasks
//! of excluded members through this slice's own document rule. The letter about each of them is one of
//! the letters `due` names for task-turns. Every step is idempotent, so a restart or a repeated
//! exclusion changes nothing twice.

use app_core::clock::now_ms;
use std::time::Duration;

use super::document::reconcile;
use super::operations::first_officer;

const KEY: &str = "shared/assignments";
const CREW: &str = "shared/crew";
const TICK: Duration = Duration::from_secs(2);

static REPORTED: std::sync::Mutex<Reported> = std::sync::Mutex::new(Reported::new());

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    tokio::spawn(async {
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let _ = tokio::task::spawn_blocking(step).await;
        }
    });
}

/// The kinds of failure of the handoff commit that were already written to the log: one line per kind,
/// not one per tick (the reconcile runs every 2 s). A success clears the list, so a fault that comes back is logged again.
pub(super) struct Reported(std::collections::BTreeSet<String>);

type Committed = Result<Option<u64>, (axum::http::StatusCode, String)>;

impl Reported {
    pub(super) const fn new() -> Self {
        Self(std::collections::BTreeSet::new())
    }
    /// The log line for a failure of a kind not reported yet, `None` otherwise.
    pub(super) fn note(&mut self, result: &Committed) -> Option<String> {
        match result {
            Ok(_) => {
                self.0.clear();
                None
            }
            Err((status, message)) => {
                let line = format!("handoff commit refused ({}): {message}", status.as_u16());
                self.0.insert(line.clone()).then_some(line)
            }
        }
    }
}

fn step() {
    let excluded = app_core::exclusion::excluded();
    if excluded.is_empty() {
        return;
    }
    let Some(records) = app_platform::documents::read_records(&[CREW]) else {
        return;
    };
    let crew = records.values.get(CREW).cloned().unwrap_or_default();
    // Nobody to receive them: the tasks stay in the queue for reassignment.
    let committed = first_officer(&crew).map(|(to, name)| {
        let actor =
            app_platform::documents::crew_principal(&to, if name.is_empty() { &to } else { &name });
        let now = now_ms().max(1);
        app_platform::documents::commit_as(KEY, &actor, |old| reconcile(old, &excluded, &to, now))
    });
    if let Some(committed) = &committed {
        let line = REPORTED
            .lock()
            .ok()
            .and_then(|mut reported| reported.note(committed));
        if let Some(line) = line {
            eprintln!("{line}");
        }
    }
}

#[cfg(test)]
#[path = "../tests/boot_tests.rs"]
mod tests;
