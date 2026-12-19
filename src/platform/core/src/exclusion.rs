//! F76: excluding a crew member, shared between slices without cross-slice imports.
//!
//! The record of truth is the crew document (`workspace/crew`, written by the crew slice): an excluded
//! member keeps its data and history and carries `excluded`. This module only mirrors what the crew
//! slice publishes, so every other slice can reconcile with it, again after a restart:
//!
//! - `workspace/crew` publishes the excluded member ids ([`publish_excluded`]) at boot and on every
//!   exclusion.
//! - `workspace/providers` refuses and stops live access of an excluded member ([`is_excluded`]).
//! - `workspace/assignments` hands every unfinished task of an excluded member to the orchestrator: it
//!   keeps the task, its history, results and remaining co-assignees, sets the handed-off status and
//!   publishes one [`Handoff`] per task ([`publish_handoffs`]).
//! - `workspace/inbox` delivers each handoff once to the orchestrator's queue (its id is the letter id,
//!   so a repeat is a no-op, an offline recipient gets it later) and acknowledges it ([`acknowledge`]).
//!
//! Every step is idempotent: a repeated exclusion, a restart or a second reconcile never duplicates a
//! task, a letter or a completed step.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;

/// One unfinished task handed to the orchestrator because its assignee was excluded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handoff {
    /// Stable id: `handoff:<member>:<task>`. The inbox uses it as the letter id.
    pub id: String,
    pub task: String,
    pub title: String,
    /// The excluded member.
    pub from: String,
    /// The orchestrator's member id, the recipient of the letter.
    pub to: String,
    /// Assignees who stay on the task.
    pub remaining: Vec<String>,
    /// Plain progress the orchestrator needs (finished steps, last result), never secrets.
    pub progress: String,
}

static EXCLUDED: RwLock<BTreeSet<String>> = RwLock::new(BTreeSet::new());
static HANDOFFS: RwLock<BTreeMap<String, Handoff>> = RwLock::new(BTreeMap::new());
static DELIVERED: RwLock<BTreeSet<String>> = RwLock::new(BTreeSet::new());

/// The full set of excluded member ids (replaces the previous one).
pub fn publish_excluded(ids: BTreeSet<String>) {
    if let Ok(mut slot) = EXCLUDED.write() {
        *slot = ids;
    }
}

pub fn excluded() -> BTreeSet<String> {
    EXCLUDED.read().map(|s| s.clone()).unwrap_or_default()
}

pub fn is_excluded(member: &str) -> bool {
    EXCLUDED.read().is_ok_and(|s| s.contains(member))
}

/// Handoffs waiting for delivery; one already published or delivered keeps its first version.
pub fn publish_handoffs(items: Vec<Handoff>) {
    let delivered = DELIVERED.read().map(|d| d.clone()).unwrap_or_default();
    if let Ok(mut slot) = HANDOFFS.write() {
        for h in items {
            if !delivered.contains(&h.id) {
                slot.entry(h.id.clone()).or_insert(h);
            }
        }
    }
}

/// Handoffs not yet acknowledged by the inbox.
pub fn pending_handoffs() -> Vec<Handoff> {
    HANDOFFS
        .read()
        .map(|s| s.values().cloned().collect())
        .unwrap_or_default()
}

/// The inbox has the letter (new or already there): the handoff is done.
pub fn acknowledge(id: &str) {
    if let Ok(mut d) = DELIVERED.write() {
        d.insert(id.to_owned());
    }
    if let Ok(mut slot) = HANDOFFS.write() {
        slot.remove(id);
    }
}

pub fn handoff_id(member: &str, task: &str) -> String {
    format!("handoff:{member}:{task}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusion_and_handoffs_are_idempotent() {
        publish_excluded(BTreeSet::from(["qa-x".to_owned()]));
        assert!(is_excluded("qa-x") && !is_excluded("qa-y"));
        let h = Handoff {
            id: handoff_id("qa-x", "t-1"),
            task: "t-1".into(),
            title: "Report".into(),
            from: "qa-x".into(),
            to: "mira".into(),
            remaining: vec!["qa-z".into()],
            progress: "2 of 3 steps done".into(),
        };
        publish_handoffs(vec![h.clone(), h.clone()]);
        assert_eq!(
            pending_handoffs().iter().filter(|p| p.id == h.id).count(),
            1
        );
        acknowledge(&h.id);
        publish_handoffs(vec![h.clone()]);
        assert!(
            pending_handoffs().iter().all(|p| p.id != h.id),
            "a delivered handoff never comes back"
        );
        publish_excluded(BTreeSet::new());
    }
}
