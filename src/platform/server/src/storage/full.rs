//! What is short at the limit of space, the ship's own share or the computer's disk, and what is worth
//! removing for it.

use std::sync::Mutex;

use app_core::storage_pressure::bytes_over_ok;

use super::MaintenanceInfo;
use super::pressure::over_of;

/// What is short when the last check left more used than the level allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Full {
    /// The ship's own share: bytes used of it and its whole.
    Share { used: u64, quota: u64 },
    /// The computer's disk, with this many bytes left: the ship is within its share.
    Computer { free: u64 },
}

static FULL: Mutex<Option<Full>> = Mutex::new(None);

/// `None` while there is room. Said to the agents, who decide what of theirs goes.
pub fn full() -> Option<Full> {
    *FULL.lock().unwrap_or_else(|e| e.into_inner())
}

fn full_of(info: &MaintenanceInfo) -> Option<Full> {
    let (over, used) = (over_of(info), info.total_used_bytes);
    if !over.complete || over.bytes == 0 {
        return None;
    }
    Some(match info.physical_free_bytes {
        Some(free) if within_share(info) => Full::Computer { free },
        _ => Full::Share {
            used,
            quota: info.quota_bytes,
        },
    })
}

pub(super) fn tell(info: &MaintenanceInfo) {
    *FULL.lock().unwrap_or_else(|e| e.into_inner()) = full_of(info);
}

fn within_share(info: &MaintenanceInfo) -> bool {
    bytes_over_ok(info.quota_bytes, info.total_used_bytes) == 0
}

/// A ship within its share is short only because of its neighbours on the disk. What it would have to fetch
/// again it then gives up only while the disk has less than this left, not for every byte they take.
const COMPUTER_LOW: u64 = 1 << 30;

/// Of `left` bytes still to free, how many are worth fetching again for.
pub(super) fn worth_fetching_again(info: &MaintenanceInfo, left: u64) -> u64 {
    match info.physical_free_bytes {
        Some(free) if within_share(info) => left.min(COMPUTER_LOW.saturating_sub(free)),
        _ => left,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_short_is_the_share_or_the_computers_disk() {
        let gib = 1 << 30;
        let none = std::env::temp_dir().join("hh-full-none");
        let base = super::super::Store::new(none, 10 * gib);
        let base = base.maintenance_info().unwrap();
        let disk = |used: u64, free: u64| MaintenanceInfo {
            total_used_bytes: used,
            physical_free_bytes: Some(free),
            incomplete: false,
            ..base.clone()
        };
        let own = disk(9 * gib, 20 * gib);
        let share = Full::Share {
            used: 9 * gib,
            quota: 10 * gib,
        };
        assert_eq!(full_of(&own), Some(share));
        assert_eq!(worth_fetching_again(&own, gib), gib);
        // A neighbour filled the disk: the ship is within its share.
        let beside = disk(4 * gib, gib / 2);
        assert_eq!(full_of(&beside), Some(Full::Computer { free: gib / 2 }));
        assert_eq!(worth_fetching_again(&beside, 4 * gib), gib / 2);
        assert_eq!(full_of(&disk(4 * gib, 20 * gib)), None);
    }
}
