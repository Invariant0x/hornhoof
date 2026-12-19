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

/// Wall-clock budget for one usage measurement walk. Only exceeding it reports
/// `truncated`; a tree that can be measured exactly is never an error because
/// of its file count.
const MEASURE_TIME_BUDGET: Duration = Duration::from_secs(20);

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
/// inside the data volume.
const TEMP_CLEANUP_EXCLUDED_DIRS: &[&str] = &[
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
    pub(super) largest_managed_bytes: u64,
    pub(super) entries: usize,
    pub(super) truncated: bool,
    pub(super) seen_inodes: HashSet<InodeId>,
}

pub(super) struct PrivateUsageSnapshot {
    pub(super) bytes: u64,
    pub(super) entries: usize,
    pub(super) truncated: bool,
    pub(super) unreadable: bool,
}

/// Measures logical byte usage of `root` without following symlinks and with a
/// wall-clock budget instead of an entry cap. Hard-linked files are counted once on
/// Unix via `(dev, ino)` deduplication.
pub(super) fn measure_dir_usage(root: &Path) -> io::Result<UsageSnapshot> {
    let mut total: u64 = 0;
    let mut largest_managed: u64 = 0;
    let mut entries: usize = 0;
    let mut truncated = false;
    let mut seen_inodes: HashSet<InodeId> = HashSet::new();
    let deadline = Instant::now() + MEASURE_TIME_BUDGET;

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
                largest_managed_bytes: 0,
                entries: 0,
                truncated: false,
                seen_inodes,
            });
        }
        Err(e) => return Err(e),
    }

    let mut stack: Vec<(PathBuf, usize, bool, Option<InodeId>)> =
        vec![(root.to_path_buf(), 0, false, None)];
    while let Some((dir, depth, in_expendable_root, expected_id)) = stack.pop() {
        if depth > 0 && !verify_dir_identity(&dir, expected_id) {
            continue;
        }
        let rd = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        for entry in rd {
            if entries.is_multiple_of(1024) && Instant::now() >= deadline {
                truncated = true;
                stack.clear();
                break;
            }
            entries += 1;
            let entry = entry?;
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if depth < MAX_WALK_DEPTH {
                    let expendable = in_expendable_root
                        || (depth == 0
                            && entry
                                .file_name()
                                .to_str()
                                .is_some_and(|n| matches!(n, "cache" | "diagnostics" | "logs")));
                    stack.push((path, depth + 1, expendable, Some(inode_id(&meta))));
                } else {
                    truncated = true;
                }
                continue;
            }
            if meta.is_file() && record_inode(&mut seen_inodes, &meta) {
                let len = meta.len();
                total = total.saturating_add(len);
                let is_temp = entry.file_name().to_str().is_some_and(is_store_temp_name);
                if !in_expendable_root && !is_temp && len > largest_managed {
                    largest_managed = len;
                }
            }
        }
    }

    Ok(UsageSnapshot {
        bytes: total,
        largest_managed_bytes: largest_managed,
        entries,
        truncated,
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
    let mut truncated = false;
    let mut unreadable = false;
    let mut local_inodes: HashSet<InodeId> = HashSet::new();
    let deadline = Instant::now() + MEASURE_TIME_BUDGET;
    let exclude_dir_id = exclude_dir.and_then(non_symlink_dir_id);

    match fs::symlink_metadata(root) {
        Ok(m) if m.file_type().is_symlink() => {
            // Never follow a symlinked private directory.
            return PrivateUsageSnapshot {
                bytes: 0,
                entries: 0,
                truncated: false,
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
                truncated: false,
                unreadable: false,
            };
        }
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            return PrivateUsageSnapshot {
                bytes: 0,
                entries: 0,
                truncated: false,
                unreadable: true,
            };
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return PrivateUsageSnapshot {
                bytes: 0,
                entries: 0,
                truncated: false,
                unreadable: false,
            };
        }
        Err(_) => {
            return PrivateUsageSnapshot {
                bytes: 0,
                entries: 0,
                truncated: false,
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
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => {
                unreadable = true;
                continue;
            }
        };
        for entry in rd {
            if entries.is_multiple_of(1024) && Instant::now() >= deadline {
                truncated = true;
                stack.clear();
                break;
            }
            entries += 1;
            let entry = match entry {
                Ok(e) => e,
                Err(_) => {
                    unreadable = true;
                    continue;
                }
            };
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(_) => {
                    unreadable = true;
                    continue;
                }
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
                } else {
                    truncated = true;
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

    PrivateUsageSnapshot {
        bytes: total,
        entries,
        truncated,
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

/// Runs a controlled retention pass strictly inside `data_dir`.
pub(super) fn run_controlled_cleanup(
    data_dir: &Path,
    exclude_private: Option<&Path>,
    policy: &RetentionPolicy,
    now: SystemTime,
) -> io::Result<CleanupReport> {
    let mut report = CleanupReport::default();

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
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(report),
        Err(e) => return Err(e),
    };
    let root_id = inode_id(&root_meta);
    let exclude_priv_id = exclude_private
        .and_then(non_symlink_dir_id)
        .filter(|id| *id != root_id);

    let mut entries_seen: usize = 0;
    let mut stack: Vec<(PathBuf, usize, WalkZone, Option<InodeId>)> =
        vec![(data_dir.to_path_buf(), 0, WalkZone::Root, Some(root_id))];
    let mut maybe_empty_cache_dirs: Vec<(PathBuf, InodeId)> = Vec::new();
    let mut root_prioritized: Vec<(u8, PathBuf, usize, WalkZone, Option<InodeId>)> = Vec::new();

    while let Some((dir, depth, zone, expected_id)) = stack.pop() {
        if !verify_dir_identity(&dir, expected_id) {
            report.skipped_entries += 1;
            continue;
        }
        let rd = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => {
                report.skipped_entries += 1;
                continue;
            }
        };

        for entry in rd {
            if entries_seen >= MAX_WALK_ENTRIES {
                report.scan_truncated = true;
                stack.clear();
                break;
            }
            entries_seen += 1;
            let entry = match entry {
                Ok(e) => e,
                Err(_) => {
                    report.skipped_entries += 1;
                    continue;
                }
            };
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(_) => {
                    report.skipped_entries += 1;
                    continue;
                }
            };

            // Never follow or delete symlinks or symlink targets.
            if meta.file_type().is_symlink() {
                report.skipped_entries += 1;
                continue;
            }

            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                report.skipped_entries += 1;
                continue;
            };

            if meta.is_dir() {
                let dir_id = inode_id(&meta);
                if matches_excluded_dir(&path, dir_id, exclude_private, exclude_priv_id) {
                    report.skipped_entries += 1;
                    continue;
                }
                if depth >= MAX_WALK_DEPTH {
                    report.scan_truncated = true;
                    continue;
                }
                let lower = name.to_ascii_lowercase();
                let next_zone = match zone {
                    WalkZone::Root => {
                        if lower == "diagnostics" || lower == "logs" {
                            Some(WalkZone::Diagnostics)
                        } else if lower == "cache" {
                            Some(WalkZone::Cache)
                        } else if name.starts_with('.')
                            || TEMP_CLEANUP_EXCLUDED_DIRS.contains(&lower.as_str())
                        {
                            None
                        } else {
                            Some(WalkZone::StoreSubdir)
                        }
                    }
                    WalkZone::StoreSubdir => {
                        if name.starts_with('.')
                            || TEMP_CLEANUP_EXCLUDED_DIRS.contains(&lower.as_str())
                        {
                            None
                        } else {
                            Some(WalkZone::StoreSubdir)
                        }
                    }
                    WalkZone::Diagnostics => {
                        if name.starts_with('.')
                            || PROTECTED_DIRS.contains(&lower.as_str())
                            || has_protected_name(&name)
                        {
                            None
                        } else {
                            Some(WalkZone::Diagnostics)
                        }
                    }
                    WalkZone::Cache => {
                        if name.starts_with('.')
                            || PROTECTED_DIRS.contains(&lower.as_str())
                            || has_protected_name(&name)
                        {
                            None
                        } else {
                            if is_old_enough(&meta, now, policy.cache_max_age) {
                                maybe_empty_cache_dirs.push((path.clone(), dir_id));
                            }
                            Some(WalkZone::Cache)
                        }
                    }
                };
                if let Some(nz) = next_zone {
                    if zone == WalkZone::Root {
                        // On LIFO stack, higher priority is pushed later so cache/, diagnostics/,
                        // logs/, and state/ (.tmp-*) are reclaimed before large bulk/ trees can
                        // exhaust MAX_WALK_ENTRIES.
                        let priority = match nz {
                            WalkZone::Cache => 3,
                            WalkZone::Diagnostics => 2,
                            WalkZone::StoreSubdir if lower == "state" => 1,
                            WalkZone::Root | WalkZone::StoreSubdir => 0,
                        };
                        root_prioritized.push((priority, path, depth + 1, nz, Some(dir_id)));
                    } else {
                        stack.push((path, depth + 1, nz, Some(dir_id)));
                    }
                } else {
                    report.skipped_entries += 1;
                }
                continue;
            }

            if !meta.is_file() {
                report.skipped_entries += 1;
                continue;
            }

            // Skip hard-linked files (nlink > 1) because unlinking them does not
            // release underlying blocks and may touch shared references.
            if !is_single_link(&meta) {
                report.skipped_entries += 1;
                continue;
            }

            let candidate = if is_store_temp_name(&name) {
                if is_old_enough(&meta, now, policy.stale_temp_max_age) {
                    Some(CleanupBucket::Temp)
                } else {
                    None
                }
            } else {
                match zone {
                    WalkZone::Diagnostics => {
                        if is_rotated_diagnostic_name(&name)
                            && is_old_enough(&meta, now, policy.rotated_diagnostics_max_age)
                        {
                            Some(CleanupBucket::Diagnostics)
                        } else {
                            None
                        }
                    }
                    WalkZone::Cache => {
                        if is_expendable_cache_name(&name)
                            && is_old_enough(&meta, now, policy.cache_max_age)
                        {
                            Some(CleanupBucket::Cache)
                        } else {
                            None
                        }
                    }
                    WalkZone::Root | WalkZone::StoreSubdir => None,
                }
            };

            let Some(bucket) = candidate else {
                continue;
            };

            if has_no_symlink_under(data_dir, &path) && safe_unlink_regular(&path, &meta) {
                report.freed_bytes = report.freed_bytes.saturating_add(meta.len());
                match bucket {
                    CleanupBucket::Temp => report.removed_temp_files += 1,
                    CleanupBucket::Diagnostics => report.removed_diagnostics_files += 1,
                    CleanupBucket::Cache => report.removed_cache_files += 1,
                }
            } else {
                report.skipped_entries += 1;
            }
        }

        if zone == WalkZone::Root && !report.scan_truncated && !root_prioritized.is_empty() {
            root_prioritized.sort_by_key(|(prio, _, _, _, _)| *prio);
            for (_, path, next_depth, nz, id) in root_prioritized.drain(..) {
                stack.push((path, next_depth, nz, id));
            }
        }
    }

    // Remove nested cache subdirectories only if still real non-symlink dirs and completely empty.
    for (dir, expected_id) in maybe_empty_cache_dirs.into_iter().rev() {
        if has_no_symlink_under(data_dir, &dir) && verify_dir_identity(&dir, Some(expected_id)) {
            let _ = fs::remove_dir(&dir);
        }
    }

    Ok(report)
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
        assert!(!snap.truncated);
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
        assert!(!p.truncated && !p.unreadable);

        let _ = fs::remove_dir_all(&base);
    }
}
