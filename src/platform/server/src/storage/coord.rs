//! Per-root write serialization and the last finished usage measurement, shared across
//! independent [`Store`](super::Store) handles within the same process.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use super::retention::{
    CleanupReport, InodeId, MAX_WALK_ENTRIES, RetentionPolicy, measure_dir_usage,
    measure_private_usage, run_bounded_cleanup,
};

/// Default minimum reserve kept for one atomic replacement write in headroom
/// calculations (4 MiB on production quotas, scaled down for tiny quotas).
pub(super) const DEFAULT_MIN_ATOMIC_RESERVE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub(super) struct AccountingState {
    // The bytes of the last finished walks, the private one with the folder it was of.
    data: Option<u64>,
    private: Option<(PathBuf, u64)>,
    pub(super) last_cleanup: Option<CleanupReport>,
    // Set only when an actual operation could not fit. Shared by stores of this root.
    pub(super) pending_bytes: u64,
    // Who waits for that room and what holds it, when the one who asked told.
    pub(super) waits: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct MeasuredTotals {
    pub(super) data_bytes: u64,
    pub(super) private_bytes: u64,
    /// The count is partial: the private folder cannot be read, or no walk has finished yet.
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

pub(super) struct RootCoordinator {
    state: Mutex<AccountingState>,
}

impl RootCoordinator {
    fn new() -> Self {
        Self {
            state: Mutex::new(AccountingState::default()),
        }
    }

    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, AccountingState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Walks with no lock held, so that no write waits for it. The lock is taken only to keep a finished walk,
    /// or to read the last one, which answers for a walk that ran out of time.
    pub(super) fn measure(
        &self,
        data_dir: &Path,
        private_dir: Option<&Path>,
    ) -> io::Result<MeasuredTotals> {
        let walked = measure_dir_usage(data_dir)?;
        let data = {
            let mut state = self.lock();
            if !walked.unfinished {
                state.data = Some(walked.bytes);
            }
            state.data
        };
        let (private_bytes, private_partial) = match private_dir {
            None => (0, false),
            Some(path) => self.measure_private(data_dir, path, &walked.seen_inodes),
        };
        Ok(MeasuredTotals {
            data_bytes: data.unwrap_or(0),
            private_bytes,
            incomplete: data.is_none() || private_partial,
        })
    }

    /// What the last finished walks counted, with no walk now.
    pub(super) fn last(&self, private_dir: Option<&Path>) -> MeasuredTotals {
        let key = private_dir.map(normalize_root_key);
        let state = self.lock();
        let private = state
            .private
            .as_ref()
            .filter(|(of, _)| Some(of) == key.as_ref());
        MeasuredTotals {
            data_bytes: state.data.unwrap_or(0),
            private_bytes: private.map_or(0, |(_, bytes)| *bytes),
            incomplete: state.data.is_none(),
        }
    }

    /// The private folder's bytes, and whether that count is partial.
    fn measure_private(
        &self,
        data_dir: &Path,
        priv_path: &Path,
        seen_inodes: &HashSet<InodeId>,
    ) -> (u64, bool) {
        if fs::symlink_metadata(priv_path).is_ok_and(|m| m.file_type().is_symlink()) {
            return (0, true);
        }
        if paths_overlap_within(data_dir, priv_path) {
            return (0, false);
        }
        let walked = measure_private_usage(priv_path, Some(seen_inodes), Some(data_dir));
        if walked.unreadable {
            return (walked.bytes, true);
        }
        let key = normalize_root_key(priv_path);
        let mut state = self.lock();
        if !walked.unfinished {
            state.private = Some((key, walked.bytes));
            return (walked.bytes, false);
        }
        match &state.private {
            Some((of, bytes)) if *of == key => (*bytes, false),
            _ => (0, true),
        }
    }
}

impl AccountingState {
    pub(super) fn cleanup(
        &mut self,
        data_dir: &Path,
        private_dir: Option<&Path>,
        policy: &RetentionPolicy,
        now: SystemTime,
        need: Option<u64>,
    ) -> io::Result<CleanupReport> {
        let report =
            run_bounded_cleanup(data_dir, private_dir, policy, now, MAX_WALK_ENTRIES, need)?;
        self.last_cleanup = Some(report.clone());
        Ok(report)
    }
}

/// Upper bound for idle coordinator entries retained in `REGISTRY` after
/// dead/deleted roots are evicted, preventing unbounded memory growth across
/// ephemeral or rotated storage roots while keeping active roots warm.
const MAX_IDLE_COORDINATORS: usize = 64;

static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, Arc<RootCoordinator>>>> = OnceLock::new();

fn prune_registry(
    registry: &Mutex<HashMap<PathBuf, Arc<RootCoordinator>>>,
    key: PathBuf,
) -> Arc<RootCoordinator> {
    // Snapshot idle candidate paths without holding the global mutex during filesystem I/O.
    let idle_candidates: Vec<PathBuf> = {
        let map = registry.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = map.get(&key) {
            return Arc::clone(existing);
        }
        map.iter()
            .filter(|(_, coord)| Arc::strong_count(coord) == 1)
            .map(|(path, _)| path.clone())
            .collect()
    };

    let deleted: Vec<PathBuf> = idle_candidates
        .into_iter()
        .filter(|path| !path.exists())
        .collect();

    let mut map = registry.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = map.get(&key) {
        return Arc::clone(existing);
    }
    for path in deleted {
        if map.get(&path).is_some_and(|c| Arc::strong_count(c) == 1) {
            map.remove(&path);
        }
    }
    // Cap only idle entries; active roots currently held by callers are never evicted.
    let idle_count = map.values().filter(|c| Arc::strong_count(c) == 1).count();
    if idle_count > MAX_IDLE_COORDINATORS {
        let mut excess = idle_count - MAX_IDLE_COORDINATORS;
        map.retain(|_, coord| {
            if excess > 0 && Arc::strong_count(coord) == 1 {
                excess -= 1;
                false
            } else {
                true
            }
        });
    }
    let coord = Arc::new(RootCoordinator::new());
    map.insert(key, Arc::clone(&coord));
    coord
}

pub(super) fn coordinator_for(dir: &Path) -> Arc<RootCoordinator> {
    let key = normalize_root_key(dir);
    let registry = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let map = registry.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = map.get(&key) {
            return Arc::clone(existing);
        }
    }
    prune_registry(registry, key)
}

#[cfg(test)]
pub(super) fn registry_count_under(prefix: &Path) -> usize {
    let norm = normalize_root_key(prefix);
    let registry = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
    let map = registry.lock().unwrap_or_else(|e| e.into_inner());
    map.keys().filter(|k| k.starts_with(&norm)).count()
}

/// Canonicalizes the deepest existing ancestor so independent `Store` handles
/// (created before or after `dir` exists, or via symlinked OS temp prefixes
/// like `/var` -> `/private/var`) share the exact same coordinator lock.
pub(super) fn normalize_root_key(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    if let Ok(canon) = fs::canonicalize(&abs) {
        return canon;
    }
    // Resolve the deepest existing prefix before lexical cleaning so paths like
    // `symlink/../newdir` follow OS symlink resolution instead of popping the
    // symlink lexically.
    {
        let mut tail = Vec::new();
        let mut cursor = abs.as_path();
        loop {
            match fs::canonicalize(cursor) {
                Ok(mut base) => {
                    for comp in tail.into_iter().rev() {
                        base.push(comp);
                    }
                    return lexical_clean(&base);
                }
                Err(_) => match (cursor.file_name(), cursor.parent()) {
                    (Some(name), Some(parent)) if parent != cursor => {
                        tail.push(name.to_os_string());
                        cursor = parent;
                    }
                    _ => break,
                },
            }
        }
    }
    let cleaned = lexical_clean(&abs);
    let mut tail = Vec::new();
    let mut cursor = cleaned.as_path();
    loop {
        match fs::canonicalize(cursor) {
            Ok(mut base) => {
                for comp in tail.into_iter().rev() {
                    base.push(comp);
                }
                return base;
            }
            Err(_) => {
                if let Some(name) = cursor.file_name() {
                    tail.push(name.to_os_string());
                }
                match cursor.parent() {
                    Some(parent) if parent != cursor => cursor = parent,
                    _ => return cleaned,
                }
            }
        }
    }
}

fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Returns true if `candidate` is the same directory as `root` or strictly
/// inside `root` (after resolving existing ancestors).
fn paths_overlap_within(root: &Path, candidate: &Path) -> bool {
    let r = normalize_root_key(root);
    let c = normalize_root_key(candidate);
    c == r || c.starts_with(&r)
}

pub(super) fn is_space_error(err: &io::Error) -> bool {
    if err.kind() == ErrorKind::StorageFull {
        return true;
    }
    #[cfg(unix)]
    {
        // ENOSPC = 28 (Linux/macOS), EDQUOT = 122 (Linux) / 69 (macOS).
        if matches!(err.raw_os_error(), Some(28 | 122 | 69)) {
            return true;
        }
    }
    false
}
