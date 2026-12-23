//! Per-root write serialization and cached quota accounting shared across
//! independent [`Store`](super::Store) handles within the same process.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use super::retention::{
    CleanupReport, InodeId, MAX_WALK_ENTRIES, RetentionPolicy, measure_dir_usage,
    measure_private_usage, run_bounded_cleanup,
};

/// Re-scan large trees at most once per interval on hot-path writes unless
/// pressure, mtime change, or explicit refresh forces an earlier scan.
pub(super) const HOT_PATH_RESCAN_INTERVAL: Duration = Duration::from_secs(5);

/// Trees up to this many entries are cheap enough to re-measure directly so
/// small/test directories immediately see external file additions.
pub(super) const SMALL_TREE_ENTRY_THRESHOLD: usize = 64;

/// Default minimum reserve kept for one atomic replacement write in headroom
/// calculations (4 MiB on production quotas, scaled down for tiny quotas).
pub(super) const DEFAULT_MIN_ATOMIC_RESERVE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub(super) struct AccountingState {
    data: Option<CachedDirUsage>,
    private: Option<CachedPrivateUsage>,
    pub(super) last_cleanup: Option<CleanupReport>,
    // Set only when an actual operation could not fit. Shared by stores of this root.
    pub(super) pending_bytes: u64,
    #[cfg(test)]
    pub(super) data_scan_count: u64,
    /// Test clock for this coordinator only (never global): `Some(t)` makes every
    /// interval check read `t`, so a test decides when time passes. Production
    /// always reads `Instant::now()`.
    #[cfg(test)]
    pub(super) test_now: Option<Instant>,
}

#[derive(Debug, Clone)]
struct CachedDirUsage {
    bytes: u64,
    entries: usize,
    root_mtime: Option<SystemTime>,
    measured_at: Instant,
    seen_inodes: HashSet<InodeId>,
}

#[derive(Debug, Clone)]
struct CachedPrivateUsage {
    path: PathBuf,
    bytes: u64,
    entries: usize,
    unreadable: bool,
    root_mtime: Option<SystemTime>,
    measured_at: Instant,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct MeasuredTotals {
    pub(super) data_bytes: u64,
    pub(super) private_bytes: u64,
    pub(super) private_unreadable: bool,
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
        self.state.lock().unwrap_or_else(|poisoned| {
            let mut guard = poisoned.into_inner();
            guard.invalidate();
            guard
        })
    }
}

impl AccountingState {
    /// Current time for rescan-interval decisions.
    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(t) = self.test_now {
            return t;
        }
        Instant::now()
    }

    pub(super) fn invalidate(&mut self) {
        self.data = None;
        self.private = None;
    }

    /// Returns current accounted bytes, using O(1) cached values on large trees
    /// during hot-path writes when `force_rescan` is false.
    pub(super) fn measure(
        &mut self,
        data_dir: &Path,
        private_dir: Option<&Path>,
        force_rescan: bool,
    ) -> io::Result<MeasuredTotals> {
        let now = self.now();
        let data_mtime = dir_mtime(data_dir);
        let need_data_scan = force_rescan
            || match &self.data {
                None => true,
                Some(cached) => {
                    cached.entries <= SMALL_TREE_ENTRY_THRESHOLD
                        || cached.root_mtime != data_mtime
                        || now.saturating_duration_since(cached.measured_at)
                            >= HOT_PATH_RESCAN_INTERVAL
                }
            };

        if need_data_scan {
            let snap = measure_dir_usage(data_dir)?;
            #[cfg(test)]
            {
                self.data_scan_count = self.data_scan_count.saturating_add(1);
            }
            let measured_at = self.now();
            match &mut self.data {
                // An unfinished walk is not an answer: the last finished one stands.
                Some(last) if snap.unfinished => {
                    (last.measured_at, last.root_mtime) = (measured_at, dir_mtime(data_dir));
                }
                _ => {
                    self.data = Some(CachedDirUsage {
                        bytes: snap.bytes,
                        entries: snap.entries,
                        root_mtime: dir_mtime(data_dir),
                        measured_at,
                        seen_inodes: snap.seen_inodes,
                    });
                }
            }
        }

        let data_bytes = {
            let d = self.data.as_ref().expect("data usage initialized");
            d.bytes
        };
        let (private_bytes, private_unreadable) = match private_dir {
            None => (0, false),
            Some(priv_path) => self.measure_private(data_dir, priv_path, force_rescan, now),
        };

        Ok(MeasuredTotals {
            data_bytes,
            private_bytes,
            private_unreadable,
        })
    }

    fn measure_private(
        &mut self,
        data_dir: &Path,
        priv_path: &Path,
        force_rescan: bool,
        now: Instant,
    ) -> (u64, bool) {
        if fs::symlink_metadata(priv_path).is_ok_and(|m| m.file_type().is_symlink()) {
            return (0, true);
        }
        if paths_overlap_within(data_dir, priv_path) {
            return (0, false);
        }
        let priv_key = normalize_root_key(priv_path);
        let priv_mtime = dir_mtime(priv_path);
        let need_priv_scan = force_rescan
            || match &self.private {
                None => true,
                Some(cached) => {
                    cached.path != priv_key
                        || cached.entries <= SMALL_TREE_ENTRY_THRESHOLD
                        || cached.root_mtime != priv_mtime
                        || now.saturating_duration_since(cached.measured_at)
                            >= HOT_PATH_RESCAN_INTERVAL
                }
            };
        if need_priv_scan {
            let seen_inodes = &self
                .data
                .as_ref()
                .expect("data usage initialized")
                .seen_inodes;
            let p = measure_private_usage(priv_path, Some(seen_inodes), Some(data_dir));
            let measured_at = self.now();
            match &mut self.private {
                Some(last) if p.unfinished && !p.unreadable && last.path == priv_key => {
                    (last.measured_at, last.root_mtime) = (measured_at, dir_mtime(priv_path));
                }
                _ => {
                    self.private = Some(CachedPrivateUsage {
                        path: priv_key,
                        bytes: p.bytes,
                        entries: p.entries,
                        unreadable: p.unreadable,
                        root_mtime: dir_mtime(priv_path),
                        measured_at,
                    });
                }
            }
        }
        let pc = self.private.as_ref().expect("private usage initialized");
        (pc.bytes, pc.unreadable)
    }

    /// Updates cached accounting in O(1) after an atomic replacement write
    /// without re-enumerating the directory tree.
    pub(super) fn record_write(
        &mut self,
        data_dir: &Path,
        old_file_bytes: u64,
        old_existed: bool,
        new_file_bytes: u64,
    ) {
        if let Some(cached) = self.data.as_mut() {
            cached.bytes = cached
                .bytes
                .saturating_sub(old_file_bytes)
                .saturating_add(new_file_bytes);
            if !old_existed {
                cached.entries = cached.entries.saturating_add(1);
            }
            cached.root_mtime = dir_mtime(data_dir);
        }
    }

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
        if report.removed_any() {
            self.data = None;
        }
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

fn dir_mtime(path: &Path) -> Option<SystemTime> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => m.modified().ok(),
        _ => None,
    }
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
