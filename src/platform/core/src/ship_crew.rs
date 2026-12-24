//! Process-wide ship crew survival facts shared via contracts without
//! cross-slice imports.
//!
//! - `directions/ship/ark` publishes [`CrewSummary`] (active/sleeping counts,
//!   first sleeping candidate id, distance, and `lost_ids` of deceased/exiled
//!   crew members).
//! - `directions/ship/awakening` publishes [`HandbookSnapshot`] (current shared
//!   crew handbook edition and guidance text).
//! - `directions/ship/routines` reads `lost_ids` so lost or exiled crew members
//!   leave the deck immediately without deleting real user accounts.
//! - Game automation no longer suspends work tasks or watches on deck;
//!   manual owner pause goes through `app_core::pause` (F75).

use std::collections::BTreeSet;
use std::sync::RwLock;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishes_and_reads_crew_summary_and_handbook() {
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

        // Reset shared statics for sibling tests
        publish_summary(CrewSummary::default());
        publish_handbook(1, HandbookSnapshot::default().summary);
    }
}
