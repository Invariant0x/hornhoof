//! Bounded disk usage measurement and controlled retention cleanup.
//!
//! Safety invariants:
//! - Never follows symlinks during measurement or cleanup.
//! - Never reads file contents, logs file paths, or deletes anything inside
//!   `HORNHOOF_PRIVATE_DIR`.
//! - Only deletes identified expendable stale temp files created by `Store`
//!   itself (`.<name>.tmp-<pid>-<counter>`) and explicitly allowlisted old
//!   rotated diagnostics/cache under `APP_DATA_DIR` after an age threshold.
//! - Never deletes secrets, tasks, assignments, user content, backups,
//!   conversations, leases, or active CLI data.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

/// Maximum directory entries inspected by one bounded retention cleanup pass.
/// Cleanup only: usage measurement must see every file and is bounded by
/// `MEASURE_TIME_BUDGET` instead of an entry count.
pub(super) const MAX_WALK_ENTRIES: usize = 50_000;

/// Wall-clock budget for one usage measurement walk. Only exceeding it makes the
/// walk no answer; a tree that can be measured exactly is never an error because
/// of its file count.
const MEASURE_TIME_BUDGET: Duration = Duration::from_secs(20);

#[cfg(test)]
thread_local! {
    /// Stands for a disk too slow for the budget, on the test's own thread.
    pub(super) static TEST_BUDGET: std::cell::Cell<Option<Duration>> =
        const { std::cell::Cell::new(None) };
}

fn measure_deadline() -> Instant {
    #[cfg(test)]
    if let Some(budget) = TEST_BUDGET.get() {
        return Instant::now() + budget;
    }
    Instant::now() + MEASURE_TIME_BUDGET
}

/// Maximum directory nesting traversed during bounded usage/cleanup walks.
const MAX_WALK_DEPTH: usize = 64;

/// Default age after which a `Store` temp file (`.<name>.tmp-<pid>-<n>`) is
/// treated as stale and eligible for retention cleanup (10 minutes).
pub(super) const DEFAULT_STALE_TEMP_AGE: Duration = Duration::from_secs(10 * 60);

/// Default age after which rotated diagnostic files in `diagnostics/` or
/// `logs/` become eligible for retention cleanup (14 days).
pub(super) const DEFAULT_ROTATED_DIAGNOSTICS_AGE: Duration = Duration::from_secs(14 * 24 * 3600);

/// Default age after which expendable cache files in `cache/` become eligible
/// for retention cleanup (7 days).
pub(super) const DEFAULT_CACHE_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

/// Top-level or nested directory names whose contents must never be purged.
const PROTECTED_DIRS: &[&str] = &[
    "state",
    "provider",
    "providers",
    "secrets",
    "secret",
    "keys",
    "key",
    "vault",
    "tasks",
    "task",
    "assignments",
    "assignment",
    "backups",
    "backup",
    "saves",
    "save",
    "snapshots",
    "snapshot",
    "checkpoints",
    "checkpoint",
    "conversations",
    "conversation",
    "leases",
    "lease",
    "cli",
    "codex",
    "claude",
    "opencode",
    "kimi",
    "antigravity",
    "profiles",
    "users",
    "user",
    "membership",
    "machines",
    "inbox",
    "mailbox",
    "documents",
    "uploads",
    "attachments",
    "staging",
    "work",
    "active",
    "schedules",
    "schedule",
    "operations",
    "operation",
    "goals",
    "goal",
    "team-log",
    "credentials",
    "credential",
    "auth",
    "tokens",
    "token",
    "sessions",
    "session",
];

/// Top-level or nested directory names where even Store `.tmp-*` cleanup
/// refuses to descend, protecting arbitrary CLI/user/secret/staging trees
/// inside the data volume. Git working copies and mirrors belong to the slice
/// that holds them.
const TEMP_CLEANUP_EXCLUDED_DIRS: &[&str] = &[
    "git",
    "provider",
    "providers",
    "secrets",
    "secret",
    "keys",
    "key",
    "vault",
    "tasks",
    "task",
    "assignments",
    "assignment",
    "backups",
    "backup",
    "conversations",
    "conversation",
    "leases",
    "lease",
    "cli",
    "codex",
    "claude",
    "opencode",
    "kimi",
    "antigravity",
    "profiles",
    "users",
    "user",
    "membership",
    "machines",
    "mailbox",
    "documents",
    "uploads",
    "attachments",
    "staging",
    "work",
    "active",
    "schedules",
    "schedule",
    "operations",
    "operation",
    "goals",
    "goal",
    "credentials",
    "credential",
    "auth",
    "tokens",
    "token",
    "sessions",
    "session",
];

/// Substrings that disqualify any filename or subdirectory from
/// diagnostics/cache deletion even if placed inside an allowlisted directory.
const PROTECTED_NAME_KEYWORDS: &[&str] = &[
    "secret",
    "key",
    "token",
    "credential",
    "password",
    "passwd",
    "oauth",
    "cookie",
    "sealed",
    "backup",
    "restore",
    "save",
    "state",
    "snapshot",
    "checkpoint",
    "task",
    "assignment",
    "schedule",
    "operation",
    "conversation",
    "lease",
    "vault",
    "session",
    "profile",
    "codex",
    "claude",
    "opencode",
    "auth",
    "private",
    "ship",
    "project",
    "owner",
    "membership",
    "machine",
    "inbox",
    "team-log",
    "mailbox",
    "staging",
    "user",
    "document",
    "upload",
    "attachment",
];

/// File extensions that must never be deleted by diagnostics/cache retention.
const PROTECTED_EXTENSIONS: &[&str] = &[
    ".pem", ".key", ".p12", ".pfx", ".env", ".db", ".sqlite", ".sqlite3", ".sql",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionPolicy {
    pub stale_temp_max_age: Duration,
    pub rotated_diagnostics_max_age: Duration,
    pub cache_max_age: Duration,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            stale_temp_max_age: DEFAULT_STALE_TEMP_AGE,
            rotated_diagnostics_max_age: DEFAULT_ROTATED_DIAGNOSTICS_AGE,
            cache_max_age: DEFAULT_CACHE_AGE,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanupReport {
    pub removed_temp_files: u64,
    pub removed_diagnostics_files: u64,
    pub removed_cache_files: u64,
    pub freed_bytes: u64,
    pub skipped_entries: u64,
    pub scan_truncated: bool,
}

impl CleanupReport {
    pub(super) fn removed_any(&self) -> bool {
        self.removed_temp_files > 0
            || self.removed_diagnostics_files > 0
            || self.removed_cache_files > 0
    }
}

#[cfg(unix)]
pub(super) type InodeId = (u64, u64);
#[cfg(not(unix))]
pub(super) type InodeId = ();

pub(super) struct UsageSnapshot {
    pub(super) bytes: u64,
    pub(super) entries: usize,
    /// The walk ran out of time: it counts nothing and is no answer.
    pub(super) unfinished: bool,
    pub(super) seen_inodes: HashSet<InodeId>,
}

pub(super) struct PrivateUsageSnapshot {
    pub(super) bytes: u64,
    pub(super) entries: usize,
    pub(super) unfinished: bool,
    pub(super) unreadable: bool,
}

/// Measures logical byte usage of `root` without following symlinks and with a
/// wall-clock budget instead of an entry cap. Hard-linked files are counted once on
/// Unix via `(dev, ino)` deduplication.
pub(super) fn measure_dir_usage(root: &Path) -> io::Result<UsageSnapshot> {
    let mut total: u64 = 0;
    let mut entries: usize = 0;
    let mut unfinished = false;
    let mut seen_inodes: HashSet<InodeId> = HashSet::new();
    let deadline = measure_deadline();

    match fs::symlink_metadata(root) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "Каталог хранилища игры недоступен: символические ссылки запрещены",
            ));
        }
        Ok(m) if !m.is_dir() => {
            return Err(io::Error::other(
                "Каталог хранилища игры недоступен: путь не является каталогом",
            ));
        }
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Ok(UsageSnapshot {
                bytes: 0,
                entries: 0,
                unfinished: false,
                seen_inodes,
            });
        }
        Err(e) => return Err(e),
    }

    let mut stack: Vec<(PathBuf, usize, Option<InodeId>)> = vec![(root.to_path_buf(), 0, None)];
    while let Some((dir, depth, expected_id)) = stack.pop() {
        if depth > 0 && !verify_dir_identity(&dir, expected_id) {
            continue;
        }
        let rd = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if depth == 0 && e.kind() != ErrorKind::NotFound => return Err(e),
            Err(_) => continue,
        };
        for entry in rd {
            if entries.is_multiple_of(1024) && Instant::now() >= deadline {
                unfinished = true;
                stack.clear();
                break;
            }
            entries += 1;
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if depth < MAX_WALK_DEPTH {
                    stack.push((path, depth + 1, Some(inode_id(&meta))));
                }
                continue;
            }
            if meta.is_file() && record_inode(&mut seen_inodes, &meta) {
                total = total.saturating_add(meta.len());
            }
        }
    }

    if unfinished {
        total = 0;
    }

    Ok(UsageSnapshot {
        bytes: total,
        entries,
        unfinished,
        seen_inodes,
    })
}

/// Measures actual occupied bytes inside `HORNHOOF_PRIVATE_DIR` without ever
/// opening/reading file contents, following symlinks, logging paths, or
/// modifying/deleting anything.
pub(super) fn measure_private_usage(
    root: &Path,
    already_counted: Option<&HashSet<InodeId>>,
    exclude_dir: Option<&Path>,
) -> PrivateUsageSnapshot {
    let mut total: u64 = 0;
    let mut entries: usize = 0;
    let mut unfinished = false;
    let mut unreadable = false;
    let mut local_inodes: HashSet<InodeId> = HashSet::new();
    let deadline = measure_deadline();
    let exclude_dir_id = exclude_dir.and_then(non_symlink_dir_id);

    match fs::symlink_metadata(root) {
        Ok(m) if m.file_type().is_symlink() => {
            // Never follow a symlinked private directory.
            return PrivateUsageSnapshot {
                bytes: 0,
                entries: 0,
                unfinished: false,
                unreadable: true,
            };
        }
        Ok(m) if m.is_file() => {
            // Single file pointed to by env var: account its size, never read.
            let id = inode_id(&m);
            let seen_before = already_counted.is_some_and(|s| s.contains(&id));
            return PrivateUsageSnapshot {
                bytes: if seen_before { 0 } else { m.len() },
                entries: 1,
                unfinished: false,
                unreadable: false,
            };
        }
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            return PrivateUsageSnapshot {
                bytes: 0,
                entries: 0,
                unfinished: false,
                unreadable: true,
            };
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return PrivateUsageSnapshot {
                bytes: 0,
                entries: 0,
                unfinished: false,
                unreadable: false,
            };
        }
        Err(_) => {
            return PrivateUsageSnapshot {
                bytes: 0,
                entries: 0,
                unfinished: false,
                unreadable: true,
            };
        }
    }

    let mut stack: Vec<(PathBuf, usize, Option<InodeId>)> = vec![(root.to_path_buf(), 0, None)];
    while let Some((dir, depth, expected_id)) = stack.pop() {
        if depth > 0 && !verify_dir_identity(&dir, expected_id) {
            continue;
        }
        let rd = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) => {
                unreadable = depth == 0 && e.kind() != ErrorKind::NotFound;
                continue;
            }
        };
        for entry in rd {
            if entries.is_multiple_of(1024) && Instant::now() >= deadline {
                unfinished = true;
                stack.clear();
                break;
            }
            entries += 1;
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let dir_id = inode_id(&meta);
                if matches_excluded_dir(&path, dir_id, exclude_dir, exclude_dir_id) {
                    continue;
                }
                if depth < MAX_WALK_DEPTH {
                    stack.push((path, depth + 1, Some(dir_id)));
                }
                continue;
            }
            if meta.is_file() {
                let id = inode_id(&meta);
                let seen_before = already_counted.is_some_and(|s| s.contains(&id));
                if !seen_before && record_inode(&mut local_inodes, &meta) {
                    total = total.saturating_add(meta.len());
                }
            }
        }
    }

    if unfinished {
        total = 0;
    }

    PrivateUsageSnapshot {
        bytes: total,
        entries,
        unfinished,
        unreadable,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WalkZone {
    Root,
    StoreSubdir,
    Diagnostics,
    Cache,
}

/// The pass with `MAX_WALK_ENTRIES` that removes everything eligible.
#[cfg(test)]
pub(super) fn run_controlled_cleanup(
    data_dir: &Path,
    exclude_private: Option<&Path>,
    policy: &RetentionPolicy,
    now: SystemTime,
) -> io::Result<CleanupReport> {
    run_controlled_cleanup_with_cap(data_dir, exclude_private, policy, now, MAX_WALK_ENTRIES)
}

struct CleanupCtx<'a> {
    data_dir: &'a Path,
    exclude_private: Option<&'a Path>,
    exclude_priv_id: Option<InodeId>,
    policy: &'a RetentionPolicy,
    now: SystemTime,
    entries_seen: usize,
    maybe_empty_cache_dirs: Vec<(PathBuf, InodeId)>,
    /// The eligible files, removed once the whole walk is over, so that age alone decides which go first.
    eligible: Vec<Eligible>,
    report: CleanupReport,
}

struct Eligible {
    path: PathBuf,
    meta: Metadata,
    bucket: CleanupBucket,
}

type RootCandidate = (u8, String, PathBuf, usize, WalkZone, Option<InodeId>);

fn classify_child_zone(zone: WalkZone, name: &str, lower: &str) -> Option<WalkZone> {
    match zone {
        WalkZone::Root => {
            if lower == "diagnostics" || lower == "logs" {
                Some(WalkZone::Diagnostics)
            } else if lower == "cache" {
                Some(WalkZone::Cache)
            } else if name.starts_with('.') || TEMP_CLEANUP_EXCLUDED_DIRS.contains(&lower) {
                None
            } else {
                Some(WalkZone::StoreSubdir)
            }
        }
        WalkZone::StoreSubdir => {
            if name.starts_with('.') || TEMP_CLEANUP_EXCLUDED_DIRS.contains(&lower) {
                None
            } else {
                Some(WalkZone::StoreSubdir)
            }
        }
        WalkZone::Diagnostics => {
            if name.starts_with('.') || PROTECTED_DIRS.contains(&lower) || has_protected_name(name)
            {
                None
            } else {
                Some(WalkZone::Diagnostics)
            }
        }
        WalkZone::Cache => {
            if name.starts_with('.') || PROTECTED_DIRS.contains(&lower) || has_protected_name(name)
            {
                None
            } else {
                Some(WalkZone::Cache)
            }
        }
    }
}

fn root_dir_priority(zone: WalkZone, lower: &str) -> u8 {
    // Visit compact critical Store dirs (stale .tmp-*) first, then diagnostics/logs,
    // then cache, then all remaining StoreSubdir/bulk trees.
    match zone {
        WalkZone::StoreSubdir if matches!(lower, "state" | "inbox" | "team-log") => 3,
        WalkZone::Diagnostics => 2,
        WalkZone::Cache => 1,
        WalkZone::Root | WalkZone::StoreSubdir => 0,
    }
}

fn classify_cleanup_file(
    zone: WalkZone,
    name: &str,
    meta: &Metadata,
    policy: &RetentionPolicy,
    now: SystemTime,
) -> Option<CleanupBucket> {
    if is_store_temp_name(name) {
        return is_old_enough(meta, now, policy.stale_temp_max_age).then_some(CleanupBucket::Temp);
    }
    match zone {
        WalkZone::Diagnostics
            if is_rotated_diagnostic_name(name)
                && is_old_enough(meta, now, policy.rotated_diagnostics_max_age) =>
        {
            Some(CleanupBucket::Diagnostics)
        }
        WalkZone::Cache
            if is_expendable_cache_name(name) && is_old_enough(meta, now, policy.cache_max_age) =>
        {
            Some(CleanupBucket::Cache)
        }
        _ => None,
    }
}

fn scan_cleanup_subtree(
    ctx: &mut CleanupCtx<'_>,
    start: (PathBuf, usize, WalkZone, Option<InodeId>),
    subtree_cap: usize,
    mut root_prioritized: Option<&mut Vec<RootCandidate>>,
) {
    let mut stack = vec![start];
    while let Some((dir, depth, zone, expected_id)) = stack.pop() {
        if !verify_dir_identity(&dir, expected_id) {
            ctx.report.skipped_entries += 1;
            continue;
        }
        let rd = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => {
                ctx.report.skipped_entries += 1;
                continue;
            }
        };

        for entry in rd {
            if ctx.entries_seen >= subtree_cap {
                ctx.report.scan_truncated = true;
                stack.clear();
                break;
            }
            ctx.entries_seen += 1;
            let entry = match entry {
                Ok(e) => e,
                Err(_) => {
                    ctx.report.skipped_entries += 1;
                    continue;
                }
            };
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(_) => {
                    ctx.report.skipped_entries += 1;
                    continue;
                }
            };
            if meta.file_type().is_symlink() {
                ctx.report.skipped_entries += 1;
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                ctx.report.skipped_entries += 1;
                continue;
            };

            if meta.is_dir() {
                let dir_id = inode_id(&meta);
                if matches_excluded_dir(&path, dir_id, ctx.exclude_private, ctx.exclude_priv_id) {
                    ctx.report.skipped_entries += 1;
                    continue;
                }
                if depth >= MAX_WALK_DEPTH {
                    ctx.report.scan_truncated = true;
                    continue;
                }
                let lower = name.to_ascii_lowercase();
                let Some(nz) = classify_child_zone(zone, &name, &lower) else {
                    ctx.report.skipped_entries += 1;
                    continue;
                };
                if zone == WalkZone::Cache
                    && nz == WalkZone::Cache
                    && is_old_enough(&meta, ctx.now, ctx.policy.cache_max_age)
                {
                    ctx.maybe_empty_cache_dirs.push((path.clone(), dir_id));
                }
                if let Some(ref mut roots) = root_prioritized
                    && zone == WalkZone::Root
                {
                    let priority = root_dir_priority(nz, &lower);
                    roots.push((priority, lower, path, depth + 1, nz, Some(dir_id)));
                } else {
                    stack.push((path, depth + 1, nz, Some(dir_id)));
                }
                continue;
            }

            if !meta.is_file() || !is_single_link(&meta) {
                ctx.report.skipped_entries += 1;
                continue;
            }
            let Some(bucket) = classify_cleanup_file(zone, &name, &meta, ctx.policy, ctx.now)
            else {
                continue;
            };
            ctx.eligible.push(Eligible { path, meta, bucket });
        }
    }
}

/// Removes the eligible files from the oldest (by modification time, then path) until `need` bytes are free, or
/// all of them when the need is unknown. A file that cannot be removed frees nothing, so the next one is taken.
fn remove_oldest(ctx: &mut CleanupCtx<'_>, need: Option<u64>) {
    let mut eligible = std::mem::take(&mut ctx.eligible);
    eligible
        .sort_by(|a, b| (a.meta.modified().ok(), &a.path).cmp(&(b.meta.modified().ok(), &b.path)));
    for Eligible { path, meta, bucket } in eligible {
        if need.is_some_and(|need| ctx.report.freed_bytes >= need) {
            break;
        }
        if has_no_symlink_under(ctx.data_dir, &path) && safe_unlink_regular(&path, &meta) {
            ctx.report.freed_bytes = ctx.report.freed_bytes.saturating_add(meta.len());
            match bucket {
                CleanupBucket::Temp => ctx.report.removed_temp_files += 1,
                CleanupBucket::Diagnostics => ctx.report.removed_diagnostics_files += 1,
                CleanupBucket::Cache => ctx.report.removed_cache_files += 1,
            }
        } else {
            ctx.report.skipped_entries += 1;
        }
    }
}

/// The pass with a chosen entry budget that removes everything eligible.
#[cfg(test)]
pub(super) fn run_controlled_cleanup_with_cap(
    data_dir: &Path,
    exclude_private: Option<&Path>,
    policy: &RetentionPolicy,
    now: SystemTime,
    max_entries: usize,
) -> io::Result<CleanupReport> {
    run_bounded_cleanup(data_dir, exclude_private, policy, now, max_entries, None)
}

/// Runs a controlled retention pass strictly inside `data_dir`, enforcing a total
/// entry budget `max_entries` split fairly across prioritized top-level subtrees so
/// one bloated directory cannot starve cleanup of `state/`, `inbox/`, `diagnostics/`,
/// or `cache/`. Of what the walk finds, the oldest files go first until `need` bytes
/// are free; `None` removes all of it.
pub(super) fn run_bounded_cleanup(
    data_dir: &Path,
    exclude_private: Option<&Path>,
    policy: &RetentionPolicy,
    now: SystemTime,
    max_entries: usize,
    need: Option<u64>,
) -> io::Result<CleanupReport> {
    let root_meta = match fs::symlink_metadata(data_dir) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "Каталог хранилища игры недоступен: символические ссылки запрещены",
            ));
        }
        Ok(m) if m.is_dir() => m,
        Ok(_) => {
            return Err(io::Error::other(
                "Каталог хранилища игры недоступен: путь не является каталогом",
            ));
        }
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(CleanupReport::default()),
        Err(e) => return Err(e),
    };
    let root_id = inode_id(&root_meta);
    let exclude_priv_id = exclude_private
        .and_then(non_symlink_dir_id)
        .filter(|id| *id != root_id);

    let mut ctx = CleanupCtx {
        data_dir,
        exclude_private,
        exclude_priv_id,
        policy,
        now,
        entries_seen: 0,
        maybe_empty_cache_dirs: Vec::new(),
        eligible: Vec::new(),
        report: CleanupReport::default(),
    };
    let mut root_prioritized: Vec<RootCandidate> = Vec::new();
    scan_cleanup_subtree(
        &mut ctx,
        (data_dir.to_path_buf(), 0, WalkZone::Root, Some(root_id)),
        max_entries,
        Some(&mut root_prioritized),
    );

    // Highest priority first; deterministic tie-break by lowercase name.
    root_prioritized.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut remaining_dirs = root_prioritized.len();
    for (_, _, path, depth, nz, id) in root_prioritized {
        if ctx.entries_seen >= max_entries {
            ctx.report.scan_truncated = true;
            break;
        }
        let remaining_budget = max_entries - ctx.entries_seen;
        let share = (remaining_budget / remaining_dirs).max(1);
        let subtree_cap = ctx.entries_seen.saturating_add(share).min(max_entries);
        remaining_dirs -= 1;
        scan_cleanup_subtree(&mut ctx, (path, depth, nz, id), subtree_cap, None);
    }

    remove_oldest(&mut ctx, need);

    // Remove nested cache subdirectories only if still real non-symlink dirs and completely empty.
    for (dir, expected_id) in ctx.maybe_empty_cache_dirs.into_iter().rev() {
        if has_no_symlink_under(data_dir, &dir) && verify_dir_identity(&dir, Some(expected_id)) {
            let _ = fs::remove_dir(&dir);
        }
    }

    Ok(ctx.report)
}

#[derive(Debug, Clone, Copy)]
enum CleanupBucket {
    Temp,
    Diagnostics,
    Cache,
}

/// Verifies `path` still refers to the exact same regular, non-symlink,
/// single-link file with unchanged mtime before unlinking it.
fn safe_unlink_regular(path: &Path, expected: &Metadata) -> bool {
    let Ok(current) = fs::symlink_metadata(path) else {
        return false;
    };
    if current.file_type().is_symlink() || !current.is_file() || !is_single_link(&current) {
        return false;
    }
    if current.len() != expected.len() {
        return false;
    }
    if current.modified().ok() != expected.modified().ok() {
        return false;
    }
    #[cfg(unix)]
    if current.dev() != expected.dev() || current.ino() != expected.ino() {
        return false;
    }
    fs::remove_file(path).is_ok()
}

fn is_old_enough(meta: &Metadata, now: SystemTime, max_age: Duration) -> bool {
    let Ok(modified) = meta.modified() else {
        return false;
    };
    // Clock skew (future mtime) fails safe and keeps the file.
    let Ok(age) = now.duration_since(modified) else {
        return false;
    };
    age >= max_age
}

fn is_single_link(meta: &Metadata) -> bool {
    #[cfg(unix)]
    {
        meta.nlink() == 1
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        true
    }
}

fn inode_id(meta: &Metadata) -> InodeId {
    #[cfg(unix)]
    {
        (meta.dev(), meta.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        ()
    }
}

fn non_symlink_dir_id(path: &Path) -> Option<InodeId> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return None;
    }
    Some(inode_id(&meta))
}

fn verify_dir_identity(dir: &Path, expected_id: Option<InodeId>) -> bool {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return false;
    }
    #[cfg(unix)]
    if let Some(expected) = expected_id
        && inode_id(&meta) != expected
    {
        return false;
    }
    #[cfg(not(unix))]
    let _ = expected_id;
    true
}

fn matches_excluded_dir(
    path: &Path,
    dir_id: InodeId,
    exclude_path: Option<&Path>,
    exclude_id: Option<InodeId>,
) -> bool {
    #[cfg(unix)]
    {
        let _ = (path, exclude_path);
        exclude_id.is_some_and(|id| id == dir_id)
    }
    #[cfg(not(unix))]
    {
        let _ = (dir_id, exclude_id);
        exclude_path.is_some_and(|ex| ex == path)
    }
}

/// Ensures every path component from `root` down to `target` is a non-symlink
/// entry (with all intermediate components being real directories).
fn has_no_symlink_under(root: &Path, target: &Path) -> bool {
    let Ok(rel) = target.strip_prefix(root) else {
        return false;
    };
    let mut cursor = root.to_path_buf();
    let Ok(root_meta) = fs::symlink_metadata(&cursor) else {
        return false;
    };
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return false;
    }
    let mut comps = rel.components().peekable();
    while let Some(comp) = comps.next() {
        cursor.push(comp.as_os_str());
        let Ok(meta) = fs::symlink_metadata(&cursor) else {
            return false;
        };
        if meta.file_type().is_symlink() {
            return false;
        }
        if comps.peek().is_some() && !meta.is_dir() {
            return false;
        }
    }
    true
}

fn record_inode(seen: &mut HashSet<InodeId>, meta: &Metadata) -> bool {
    #[cfg(unix)]
    {
        // Only multi-link files can be double counted; do not track the rest
        // so memory stays small on very large trees.
        meta.nlink() <= 1 || seen.insert((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = (seen, meta);
        true
    }
}

/// Matches the exact temp filename pattern produced by `Store::write_json`:
/// `.<target_name>.tmp-<pid>-<counter>`.
pub(super) fn is_store_temp_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('.') else {
        return false;
    };
    let Some((stem, suffix)) = rest.rsplit_once(".tmp-") else {
        return false;
    };
    if stem.is_empty()
        || stem.starts_with('.')
        || stem.contains('/')
        || stem.contains('\\')
        || stem.chars().any(|c| c.is_control())
    {
        return false;
    }
    let Some((pid, counter)) = suffix.split_once('-') else {
        return false;
    };
    if pid.is_empty()
        || counter.is_empty()
        || !pid.bytes().all(|b| b.is_ascii_digit())
        || !counter.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    pid.parse::<u32>().is_ok() && counter.parse::<u64>().is_ok()
}

fn has_protected_name(name: &str) -> bool {
    if name.is_empty() || name.starts_with('.') {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    if PROTECTED_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        return true;
    }
    PROTECTED_NAME_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

/// Allowlist for old rotated diagnostic logs inside `diagnostics/` or `logs/`.
/// Active logs (`server.log`, `app.diag`) are intentionally excluded.
fn is_rotated_diagnostic_name(name: &str) -> bool {
    if has_protected_name(name) {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    for marker in [".log.", ".diag."] {
        if let Some((prefix, tail)) = lower.rsplit_once(marker) {
            if prefix.is_empty() || tail.is_empty() {
                continue;
            }
            if tail == "old" || tail == "gz" {
                return true;
            }
            let digits = tail.strip_suffix(".gz").unwrap_or(tail);
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

/// Allowlist for expendable cache entries inside `cache/`.
fn is_expendable_cache_name(name: &str) -> bool {
    !has_protected_name(name)
}

#[cfg(test)]
mod uncapped_measure_tests {
    use super::*;

    #[test]
    #[ignore = "creates a production-sized tree on disk"]
    fn measures_every_file_beyond_entry_cap_while_cleanup_stays_bounded() {
        let root = std::env::temp_dir().join(format!("hh-ret-big-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let files = MAX_WALK_ENTRIES + 1;
        let per_dir = 500;
        let mut made = 0;
        let mut d = 0;
        while made < files {
            let dir = root.join(format!("d{d}"));
            fs::create_dir_all(&dir).unwrap();
            let n = per_dir.min(files - made);
            for i in 0..n {
                fs::write(dir.join(format!("f{i}")), b"x").unwrap();
            }
            made += n;
            d += 1;
        }

        let snap = measure_dir_usage(&root).unwrap();
        assert_eq!(snap.bytes, files as u64);
        assert!(snap.entries > MAX_WALK_ENTRIES);

        let report =
            run_controlled_cleanup(&root, None, &RetentionPolicy::default(), SystemTime::now())
                .unwrap();
        assert!(report.scan_truncated);
        assert!(!report.removed_any());

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn hardlink_across_separate_roots_is_counted_once() {
        let base = std::env::temp_dir().join(format!("hh-ret-hl-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let data = base.join("data");
        let private = base.join("priv");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&private).unwrap();
        fs::write(data.join("a"), b"12345").unwrap();
        fs::hard_link(data.join("a"), private.join("b")).unwrap();
        fs::write(private.join("c"), b"abc").unwrap();

        let snap = measure_dir_usage(&data).unwrap();
        assert_eq!(snap.bytes, 5);
        let p = measure_private_usage(&private, Some(&snap.seen_inodes), Some(&data));
        assert_eq!(p.bytes, 3);
        assert!(!p.unreadable);

        let _ = fs::remove_dir_all(&base);
    }
}
