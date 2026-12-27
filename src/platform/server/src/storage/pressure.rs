//! Logical storage quota pressure: classification, room made at the limit and a background monitor.
//!
//! Exposes no paths or file names. The monitor runs on real server time, not game time.

use std::io;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use tokio::sync::watch;

use super::full::{self, Full};
use super::{StorageHeadroom, Store};
use app_core::storage_pressure::{LEVEL_CRITICAL, LEVEL_OK, bytes_over_ok, classify_usage};

/// Background check period.
const MONITOR_PERIOD: Duration = Duration::from_secs(60);

/// What is still over the threshold after the monitor's cleanup: for a slice keeping copies it can fetch again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverLimit {
    /// Counted bytes over the threshold, a lower bound; 0 when below it or unproven.
    pub bytes: u64,
    /// `false` before the first measure and after a partial or failed one.
    pub complete: bool,
    /// What is short while something is over: said to the agents, who decide what of theirs goes.
    pub short: Option<Full>,
}

impl OverLimit {
    const UNKNOWN: Self = Self {
        bytes: 0,
        complete: false,
        short: None,
    };
}

fn signal() -> &'static watch::Sender<OverLimit> {
    static SIGNAL: OnceLock<watch::Sender<OverLimit>> = OnceLock::new();
    SIGNAL.get_or_init(|| watch::channel(OverLimit::UNKNOWN).0)
}

/// Receiver of this number. The monitor publishes after every check, unchanged or not. It starts before the
/// slices, so read the first value with `borrow_and_update`.
pub fn over_limit() -> watch::Receiver<OverLimit> {
    signal().subscribe()
}

/// `checked` is `None` when the measure failed.
fn publish(to: &watch::Sender<OverLimit>, checked: Option<OverLimit>) {
    // `send_replace` keeps the value even with no receivers yet.
    to.send_replace(checked.unwrap_or(OverLimit::UNKNOWN));
}

/// The quota, or less when the disk itself holds less: what is used and what is still free. A neighbour who
/// filled the disk is room to be made just as much as the quota.
fn limit_of(info: &StorageHeadroom) -> u64 {
    info.physical_free_bytes.map_or(info.quota_bytes, |free| {
        info.quota_bytes
            .min(info.total_used_bytes.saturating_add(free))
    })
}

pub(super) fn over_of(info: &StorageHeadroom) -> OverLimit {
    let bytes = bytes_over_ok(limit_of(info), info.total_used_bytes);
    let complete = !info.incomplete;
    OverLimit {
        bytes,
        complete,
        short: (complete && bytes > 0).then(|| full::short_of(info)),
    }
}

pub(super) fn level_of(info: &StorageHeadroom) -> &'static str {
    if info.incomplete || info.available_bytes == 0 {
        LEVEL_CRITICAL
    } else {
        classify_usage(limit_of(info), info.total_used_bytes)
    }
}

/// The bytes to free for the level to be `ok` again; none by a partial measure, which does not tell.
fn needed_for_ok(info: &StorageHeadroom) -> u64 {
    if info.incomplete {
        return 0;
    }
    let limit = limit_of(info);
    let over = bytes_over_ok(limit, info.total_used_bytes);
    if info.available_bytes > 0 {
        return over;
    }
    // No room for the next write: its reserve has to fit again too.
    let taken = info
        .total_used_bytes
        .saturating_add(info.atomic_write_reserve_bytes);
    over.max(taken.saturating_sub(limit).saturating_add(1))
}

impl Store {
    /// What is used over the `ok` level, measured now: for one about to add something big, who cannot wait
    /// for the monitor.
    pub fn over_now(&self) -> io::Result<OverLimit> {
        self.headroom().map(|info| over_of(&info))
    }

    /// Measures; at warning or critical what can be fetched again goes until the level is `ok`, and it measures
    /// again. What is used and free then, and how much was freed.
    pub(super) fn check(&self) -> io::Result<(StorageHeadroom, u64)> {
        let info = self.headroom()?;
        if level_of(&info) == LEVEL_OK {
            return Ok((info, 0));
        }
        let need = full::worth_fetching_again(&info, needed_for_ok(&info));
        let roots = [Some(self.dir.as_path()), self.private_dir.as_deref()];
        let roots: Vec<_> = roots.into_iter().flatten().collect();
        let freed = super::room::make(&roots, need);
        if freed == 0 {
            return Ok((info, 0));
        }
        Ok((self.headroom()?, freed))
    }
}

impl super::SliceStore {
    pub fn over_now(&self) -> io::Result<OverLimit> {
        self.store.over_now()
    }
}

/// How long the monitor rests after a check. A check walks every file, so a large ship rests longer:
/// counting takes about a tenth of a processor at most.
fn rest_after(delay: Duration, took: Duration) -> Duration {
    delay.max(took.saturating_mul(10))
}

/// Background monitor: checks at once, then every 60 s or ten times what the last check took, backing off
/// (up to 5 min) while pressure persists and nothing can be freed. `/tmp` is seen to every 60 s whatever a
/// check takes. Disk work runs in `spawn_blocking`. Errors do not stop the loop; messages are printed only on
/// a state change, without paths.
pub fn start_pressure_monitor() -> tokio::task::JoinHandle<()> {
    const MAX_BACKOFF: Duration = Duration::from_secs(300);
    tokio::spawn(async {
        loop {
            let _ = tokio::task::spawn_blocking(super::room::tmp).await;
            tokio::time::sleep(MONITOR_PERIOD).await;
        }
    });
    tokio::spawn(async move {
        let store = Store::configured();
        let mut last_state: Option<&'static str> = None;
        let mut delay = MONITOR_PERIOD;
        loop {
            let worker = store.clone();
            let started = Instant::now();
            let outcome = tokio::task::spawn_blocking(move || worker.check()).await;
            let checked = match &outcome {
                Ok(Ok((info, _))) => Some(over_of(info)),
                _ => None,
            };
            let took = started.elapsed();
            publish(signal(), checked);
            let (state, steady_unreclaimable) = match &outcome {
                Ok(Ok((info, freed))) => {
                    let level = level_of(info);
                    (level, level != LEVEL_OK && *freed == 0)
                }
                _ => ("error", true),
            };
            if last_state != Some(state) {
                match outcome {
                    Ok(Ok((info, _))) => eprintln!(
                        "Storage: pressure level '{state}', {} of {} bytes used, {} available",
                        info.total_used_bytes, info.quota_bytes, info.available_bytes
                    ),
                    Ok(Err(e)) => eprintln!(
                        "Storage: could not check the pressure (error kind: {:?})",
                        e.kind()
                    ),
                    Err(_) => eprintln!("Storage: the pressure check was interrupted"),
                }
                last_state = Some(state);
                delay = MONITOR_PERIOD;
            } else if steady_unreclaimable {
                delay = (delay * 2).min(MAX_BACKOFF);
            } else {
                delay = MONITOR_PERIOD;
            }
            tokio::time::sleep(rest_after(delay, took)).await;
        }
    })
}

#[cfg(test)]
mod pressure_tests {
    use super::*;
    use app_core::storage_pressure::LEVEL_WARNING;

    fn measured(used: u64, unreadable: bool) -> StorageHeadroom {
        StorageHeadroom {
            quota_bytes: 100,
            data_used_bytes: used,
            private_used_bytes: 0,
            incomplete: unreadable,
            total_used_bytes: used,
            atomic_write_reserve_bytes: 0,
            available_bytes: 0,
            physical_free_bytes: None,
        }
    }

    #[test]
    fn with_no_room_or_by_a_partial_measure_it_is_critical() {
        let room = |used, unreadable| StorageHeadroom {
            available_bytes: 5,
            ..measured(used, unreadable)
        };
        assert_eq!(level_of(&room(84, false)), LEVEL_OK);
        assert_eq!(level_of(&room(94, false)), LEVEL_WARNING);
        assert_eq!(level_of(&room(0, true)), LEVEL_CRITICAL);
        assert_eq!(level_of(&measured(0, false)), LEVEL_CRITICAL);
    }

    #[test]
    fn a_partial_measure_gives_what_was_counted_over_the_threshold() {
        let over = |info| {
            let over = over_of(&info);
            (over.bytes, over.complete)
        };
        assert_eq!(over(measured(95, false)), (11, true));
        assert_eq!(over(measured(95, true)), (11, false));
        // `critical` alone proves no bytes.
        assert_eq!(over(measured(50, true)), (0, false));
        assert_eq!(over(measured(50, false)), (0, true));
    }

    #[test]
    fn a_disk_a_neighbour_filled_counts_as_the_limit() {
        // 100 allowed and 50 used, but the disk has 5 left: 55 is all there is, and 47 is its threshold.
        let short = StorageHeadroom {
            available_bytes: 5,
            physical_free_bytes: Some(5),
            ..measured(50, false)
        };
        assert_eq!(over_of(&short).bytes, 4);
        assert_eq!(needed_for_ok(&short), 4);
        // Nothing left at all.
        let full = StorageHeadroom {
            physical_free_bytes: Some(0),
            ..measured(50, false)
        };
        assert_eq!(over_of(&full).bytes, 8);
        assert_eq!(needed_for_ok(&full), 8);
        // A roomy disk changes nothing.
        let roomy = StorageHeadroom {
            available_bytes: 50,
            physical_free_bytes: Some(1000),
            ..measured(50, false)
        };
        assert_eq!(over_of(&roomy).bytes, 0);
    }

    #[test]
    fn every_check_wakes_the_reader_even_with_the_same_number() {
        let (to, reader) = watch::channel(OverLimit::UNKNOWN);
        drop(reader);
        let same = OverLimit {
            bytes: 7,
            complete: true,
            short: None,
        };
        // Nobody listens yet: the value is kept all the same.
        publish(&to, Some(same));
        let mut reader = to.subscribe();
        assert_eq!(*reader.borrow_and_update(), same);
        assert!(!reader.has_changed().unwrap());
        publish(&to, Some(same));
        assert!(reader.has_changed().unwrap());
        assert_eq!(*reader.borrow_and_update(), same);
        publish(&to, None);
        assert_eq!(*reader.borrow_and_update(), OverLimit::UNKNOWN);
    }

    #[test]
    fn a_long_walk_makes_the_next_one_wait() {
        let secs = Duration::from_secs;
        assert_eq!(rest_after(secs(60), secs(1)), secs(60));
        assert_eq!(rest_after(secs(60), secs(90)), secs(900));
        assert_eq!(rest_after(secs(300), secs(6)), secs(300));
    }

    #[test]
    fn before_the_first_check_nothing_is_known() {
        let first = *over_limit().borrow();
        assert_eq!(
            first,
            OverLimit {
                bytes: 0,
                complete: false,
                short: None
            }
        );
    }

    #[test]
    fn a_check_reports_what_its_own_cleanup_left_over_the_threshold() {
        let dir = std::env::temp_dir().join(format!("hh-over-limit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Nothing here may be removed, so all of the excess stays.
        std::fs::write(dir.join("kept.bin"), [b'k'; 900]).unwrap();
        let (left, freed) = Store::new(dir.clone(), 1000).check().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((left.total_used_bytes, freed), (900, 0));
        assert_eq!(
            over_of(&left),
            OverLimit {
                bytes: 51,
                complete: true,
                short: Some(Full::Share {
                    used: 900,
                    quota: 1000
                })
            }
        );
    }
}
