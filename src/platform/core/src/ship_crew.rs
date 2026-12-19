//! Process-wide ship crew survival facts shared via contracts without
//! cross-slice imports.
//!
//! - `worlds/ship/ark` publishes [`CrewSummary`] (active/sleeping counts,
//!   first sleeping candidate id, distance, and `lost_ids` of deceased/exiled
//!   crew members).
//! - `worlds/ship/awakening` publishes [`HandbookSnapshot`] (current shared
//!   crew handbook edition and guidance text) and `tasks_suspended` (whether
//!   ship crew tasks are suspended due to zero active crew).
//! - `worlds/ship/routines` reads `lost_ids` and `tasks_suspended` so lost or
//!   exiled crew members leave the deck immediately without deleting real
//!   user accounts, and suspended crew tasks stop executing on deck.

use std::collections::BTreeSet;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrewSummary {
    pub initialized: bool,
    pub active_count: usize,
    pub sleeping_count: usize,
    pub first_sleeper_id: Option<String>,
    pub distance_covered_km: u64,
    pub lost_ids: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandbookSnapshot {
    pub edition: u64,
    pub summary: String,
}

impl Default for HandbookSnapshot {
    fn default() -> Self {
        Self {
            edition: 1,
            summary: "Shared Crew Handbook (Edition 1): Follow watch handover routines, respect protected core 01, and start at level 1 with fresh memory and neutral relations.".to_string(),
        }
    }
}

static SUMMARY: RwLock<Option<CrewSummary>> = RwLock::new(None);
static HANDBOOK: RwLock<Option<HandbookSnapshot>> = RwLock::new(None);
static TASKS_SUSPENDED: AtomicBool = AtomicBool::new(false);

pub fn publish_summary(summary: CrewSummary) {
    if let Ok(mut slot) = SUMMARY.write() {
        *slot = Some(summary);
    }
}

pub fn summary() -> Option<CrewSummary> {
    SUMMARY.read().ok().and_then(|slot| slot.clone())
}

pub fn lost_ids() -> BTreeSet<String> {
    SUMMARY
        .read()
        .ok()
        .and_then(|slot| slot.as_ref().map(|s| s.lost_ids.clone()))
        .unwrap_or_default()
}

pub fn publish_handbook(edition: u64, summary: String) {
    if let Ok(mut slot) = HANDBOOK.write() {
        *slot = Some(HandbookSnapshot { edition, summary });
    }
}

pub fn handbook() -> HandbookSnapshot {
    HANDBOOK
        .read()
        .ok()
        .and_then(|slot| slot.clone())
        .unwrap_or_default()
}

pub fn set_tasks_suspended(suspended: bool) {
    TASKS_SUSPENDED.store(suspended, Ordering::Release);
}

pub fn tasks_suspended() -> bool {
    TASKS_SUSPENDED.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishes_and_reads_crew_summary_handbook_and_suspension_flag() {
        publish_summary(CrewSummary {
            initialized: true,
            active_count: 0,
            sleeping_count: 5,
            first_sleeper_id: Some("cryo-01".into()),
            distance_covered_km: 1200,
            lost_ids: BTreeSet::from(["captain".into()]),
        });
        assert_eq!(lost_ids(), BTreeSet::from(["captain".to_string()]));
        assert_eq!(summary().unwrap().sleeping_count, 5);

        publish_handbook(3, "Edition 3 rules".into());
        let hb = handbook();
        assert_eq!(hb.edition, 3);
        assert_eq!(hb.summary, "Edition 3 rules");

        set_tasks_suspended(true);
        assert!(tasks_suspended());
        set_tasks_suspended(false);
        assert!(!tasks_suspended());

        // Reset shared statics for sibling tests
        publish_summary(CrewSummary::default());
        publish_handbook(1, HandbookSnapshot::default().summary);
    }
}
