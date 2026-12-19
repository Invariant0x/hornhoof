//! F76: when a crew member is excluded, every unfinished task of theirs goes to the orchestrator.
//!
//! One reconcile every 2 s and at startup: reads the crew and assignments records, rewrites the tasks
//! of excluded members through this slice's own document rule, then publishes the handoffs for the
//! inbox. Every step is idempotent, so a restart or a repeated exclusion changes nothing twice.

use std::time::Duration;

use super::document::{orchestrator, pending, reconcile};

const KEY: &str = "workspace/assignments";
const CREW: &str = "workspace/crew";
const TICK: Duration = Duration::from_secs(2);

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

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
        .max(1)
}

fn step() {
    let excluded = app_core::exclusion::excluded();
    if excluded.is_empty() {
        return;
    }
    let Some(records) = app_platform::documents::read_records(&[CREW, KEY]) else {
        return;
    };
    let Some(board) = records.values.get(KEY) else {
        return;
    };
    let crew = records.values.get(CREW).cloned().unwrap_or_default();
    let (to, name) = orchestrator(&crew, &excluded);
    let actor =
        app_platform::documents::crew_principal(&to, if name.is_empty() { &to } else { &name });
    let now = now_ms();
    let committed =
        app_platform::documents::commit_as(KEY, &actor, |old| reconcile(old, &excluded, &to, now));
    let board = if matches!(committed, Ok(Some(_))) {
        app_platform::documents::read_records(&[KEY]).and_then(|r| r.values.get(KEY).cloned())
    } else {
        Some(board.clone())
    };
    if let Some(board) = board {
        app_core::exclusion::publish_handoffs(pending(&board));
    }
}
