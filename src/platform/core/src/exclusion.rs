//! F76: excluding a crew member, shared between slices without cross-slice imports.
//!
//! The record of truth is the crew document (`shared/crew`, written by the crew slice): an excluded
//! member keeps its data and history and carries `excluded`. This module only mirrors what the crew
//! slice publishes, so every other slice can reconcile with it, again after a restart:
//!
//! - `shared/crew` publishes the excluded member ids ([`publish_excluded`]) at boot and on every
//!   exclusion.
//! - `shared/providers` refuses and stops live access of an excluded member ([`is_excluded`]).
//! - `shared/assignments` leaves the tasks of an excluded member as they are and asks the keeper of the
//!   board who takes them.
//!
//! Every step is idempotent: a repeated exclusion, a restart or a second reconcile never duplicates a
//! task or a completed step.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;

static EXCLUDED: RwLock<BTreeSet<String>> = RwLock::new(BTreeSet::new());
static MEMORY_RESETS: RwLock<BTreeMap<String, u64>> = RwLock::new(BTreeMap::new());

/// Last committed memory boundary for each agent in this installation. Rebuilt from the crew at boot. A mark
/// only moves on, so what is not published again stays.
pub fn publish_resets(resets: BTreeMap<String, u64>) {
    MEMORY_RESETS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .extend(resets);
}

pub fn memory_reset_at(agent: &str) -> u64 {
    MEMORY_RESETS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(agent)
        .copied()
        .unwrap_or(0)
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_publish_keeps_the_marks_made_before() {
        publish_resets([("qa-first".to_owned(), 5)].into());
        publish_resets([("qa-second".to_owned(), 7)].into());
        assert_eq!(memory_reset_at("qa-first"), 5);
        assert_eq!(memory_reset_at("qa-second"), 7);
    }

    #[test]
    fn exclusion_is_replaced_as_a_whole() {
        publish_excluded(BTreeSet::from(["qa-x".to_owned()]));
        assert!(is_excluded("qa-x") && !is_excluded("qa-y"));
        publish_excluded(BTreeSet::new());
    }
}
