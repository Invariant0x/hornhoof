//! Per-root write serialization and the last finished usage measurement, shared across
//! independent [`Store`](super::Store) handles within the same process.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use super::usage::{self, inode_id};

/// Default minimum reserve kept for one atomic replacement write in headroom
/// calculations (4 MiB on production quotas, scaled down for tiny quotas).
pub(super) const DEFAULT_MIN_ATOMIC_RESERVE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub(super) struct AccountingState {
    // What the last walk counted, with the private folder it was of.
    last: Option<(Option<PathBuf>, MeasuredTotals)>,
    // Set only when an actual operation could not fit. Shared by stores of this root.
    pub(super) pending_bytes: u64,
    // Who waits for that room and what holds it, when the one who asked told.
    pub(super) waits: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct MeasuredTotals {
    pub(super) data_bytes: u64,
    pub(super) private_bytes: u64,
    /// The count is partial: the private folder cannot be read, or nothing has been walked yet.
    pub(super) incomplete: bool,
}

impl MeasuredTotals {
    pub(super) fn total_bytes(&self) -> u64 {
        self.data_bytes.saturating_add(self.private_bytes)
    }

    pub(super) fn atomic_write_reserve(&self, quota_bytes: u64) -> u64 {
        DEFAULT_MIN_ATOMIC_RESERVE_BYTES.min(quota_bytes / 10)
    }
}

#[derive(Default)]
pub(super) struct RootCoordinator {
    state: Mutex<AccountingState>,
}

impl RootCoordinator {
    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, AccountingState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Walks with no lock held, so that no write waits for it. The lock is taken only to keep what it counted.
    pub(super) fn measure(
        &self,
        data_dir: &Path,
        private_dir: Option<&Path>,
    ) -> io::Result<MeasuredTotals> {
        let mut seen = HashSet::new();
        let data_bytes = usage::measure(data_dir, &mut seen, None)?;
        // Inside the data folder it is counted already; around it, that folder is left out.
        let private = match private_dir {
            Some(path) if path.is_symlink() || !paths_overlap_within(data_dir, path) => {
                let data = fs::symlink_metadata(data_dir).ok();
                usage::measure(path, &mut seen, data.map(|meta| inode_id(&meta)))
            }
            _ => Ok(0),
        };
        let totals = MeasuredTotals {
            data_bytes,
            incomplete: private.is_err(),
            private_bytes: private.unwrap_or(0),
        };
        self.lock().last = Some((private_dir.map(normalize_root_key), totals));
        Ok(totals)
    }

    /// What the last walk counted, with no walk now.
    pub(super) fn last(&self, private_dir: Option<&Path>) -> MeasuredTotals {
        let key = private_dir.map(normalize_root_key);
        let none = MeasuredTotals {
            data_bytes: 0,
            private_bytes: 0,
            incomplete: true,
        };
        let state = self.lock();
        let last = state.last.as_ref().filter(|(of, _)| *of == key);
        last.map_or(none, |(_, totals)| *totals)
    }
}

/// One for a root, whoever opened it and by whatever path: a server has a few of them.
pub(super) fn coordinator_for(dir: &Path) -> Arc<RootCoordinator> {
    static ROOTS: LazyLock<Mutex<HashMap<PathBuf, Arc<RootCoordinator>>>> =
        LazyLock::new(Mutex::default);
    let key = normalize_root_key(dir);
    let mut roots = ROOTS.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(roots.entry(key).or_default())
}

/// The same for every path to one folder, through a link too, and whether it is there yet or not.
pub(super) fn normalize_root_key(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    crate::system::canonicalize_existing_prefix(&path)
}

/// Returns true if `candidate` is the same directory as `root` or strictly
/// inside `root` (after resolving existing ancestors).
fn paths_overlap_within(root: &Path, candidate: &Path) -> bool {
    let r = normalize_root_key(root);
    let c = normalize_root_key(candidate);
    c == r || c.starts_with(&r)
}

pub(super) fn is_space_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded
    )
}
