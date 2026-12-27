//! Verified backup and restore of Hornhoof Docker volumes.
//! Archives stream directly between the verified Hornhoof image and host files
//! with SHA-256 integrity checks and owner-only permissions.

use crate::docker::{self, Docker, LABEL, SERVICE_RUN};
use crate::integrity;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MANIFEST_FILE: &str = "backup.json";
const PRIVATE_SAFETY_MANIFEST: &str = "private-safety.json";
pub const DATA_ARCHIVE: &str = "data.tar";
pub const PRIVATE_ARCHIVE: &str = "private.tar";
const BACKUP_FORMAT: u32 = 1;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const KEEP_AUTO_BACKUPS: usize = 3;
/// Stands in the safety snapshot of a restore that has not ended.
const UNFINISHED: &str = "unfinished";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupManifest {
    pub format: u32,
    pub version: String,
    pub instance: String,
    pub created_unix: u64,
    pub data_volume: String,
    pub private_volume: String,
    pub data_sha256: String,
    pub data_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_sha256: Option<String>,
    #[serde(default)]
    pub private_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct PrivateSafetyManifest {
    format: u32,
    version: String,
    instance: String,
    created_unix: u64,
    private_volume: String,
    private_sha256: String,
    private_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafetySnapshot {
    Full(PathBuf),
    PrivateOnly(PathBuf),
}

impl SafetySnapshot {
    pub fn path(&self) -> &Path {
        match self {
            Self::Full(p) | Self::PrivateOnly(p) => p,
        }
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(unix)]
fn create_private_dir(path: &Path) -> crate::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(format!(
                "Backup directory {} must not be a symlink.",
                path.display()
            ));
        }
        Ok(meta) if meta.is_dir() => return Ok(()),
        Ok(_) => {
            return Err(format!(
                "Backup path {} exists and is not a directory.",
                path.display()
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Cannot inspect {}: {e}", path.display())),
    }
    fs::create_dir_all(path).map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("Cannot secure {}: {e}", path.display()))?;
    Ok(())
}

#[cfg(not(unix))]
fn create_private_dir(path: &Path) -> crate::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Backup directory {} must not be a symlink.",
                path.display()
            ));
        }
        if meta.is_dir() {
            return Ok(());
        }
        return Err(format!(
            "Backup path {} exists and is not a directory.",
            path.display()
        ));
    }
    fs::create_dir_all(path).map_err(|e| format!("Cannot create {}: {e}", path.display()))
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> crate::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("Cannot create {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn create_private_file(path: &Path) -> crate::Result<File> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("Cannot create {}: {e}", path.display()))
}

fn check_real_dir_opt(path: &Path) -> crate::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!(
            "Backup directory {} must not be a symlink.",
            path.display()
        )),
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(format!(
            "Backup path {} exists and is not a directory.",
            path.display()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("Cannot inspect {}: {e}", path.display())),
    }
}

pub(crate) fn existing_backup_root_in(
    base: &Path,
    instance: &str,
) -> crate::Result<Option<PathBuf>> {
    if !check_real_dir_opt(base)? {
        return Ok(None);
    }
    let backups = base.join("backups");
    if !check_real_dir_opt(&backups)? {
        return Ok(None);
    }
    let root = backups.join(instance);
    if !check_real_dir_opt(&root)? {
        return Ok(None);
    }
    Ok(Some(root))
}

pub fn default_backup_root(instance: &str) -> crate::Result<PathBuf> {
    let base = crate::host_os::app_data_dir()?;
    if let Some(root) = existing_backup_root_in(&base, instance)? {
        return Ok(root);
    }
    Ok(base.join("backups").join(instance))
}

fn ensure_backup_root_in(base: &Path, instance: &str) -> crate::Result<PathBuf> {
    create_private_dir(base)?;
    let backups = base.join("backups");
    create_private_dir(&backups)?;
    let root = backups.join(instance);
    create_private_dir(&root)?;
    drop_cut_off(&root);
    Ok(root)
}

/// A snapshot with an unfinished archive, or with archives and no manifest, is what a run that was cut off left:
/// it can restore nothing, and it goes before another one is written. The launcher's lock keeps a run at work away from here.
fn drop_cut_off(root: &Path) {
    for prefix in ["backup-", "pre-update-", "pre-restore-"] {
        for (_, path) in auto_snapshots(root, prefix) {
            let has = |name: &str| path.join(name).is_file();
            let ended = has(MANIFEST_FILE) || has(PRIVATE_SAFETY_MANIFEST);
            let cut_off = [DATA_ARCHIVE, PRIVATE_ARCHIVE]
                .iter()
                .any(|name| has(&format!("{name}.tmp")) || (has(name) && !ended));
            if cut_off {
                let _ = fs::remove_dir_all(path);
            }
        }
    }
}

fn ensure_backup_root(instance: &str) -> crate::Result<PathBuf> {
    let base = crate::host_os::app_data_dir()?;
    ensure_backup_root_in(&base, instance)
}

/// Validate an explicit backup destination before stopping a running container.
pub fn validate_target_dir(target_dir: &Path) -> crate::Result<()> {
    if check_real_dir_opt(target_dir)?
        && let Some(name) = [MANIFEST_FILE, DATA_ARCHIVE, PRIVATE_ARCHIVE]
            .into_iter()
            .find(|name| fs::symlink_metadata(target_dir.join(name)).is_ok())
    {
        return Err(format!(
            "Backup directory {} already contains {name}. Choose a new directory.",
            target_dir.display()
        ));
    }
    Ok(())
}

fn allocate_in_root(root: &Path, prefix: &str) -> crate::Result<PathBuf> {
    let ts = now_unix();
    for n in 0..100u32 {
        let candidate = root.join(format!("{prefix}-{ts}-{n}"));
        if fs::symlink_metadata(&candidate).is_err() {
            create_private_dir(&candidate)?;
            return Ok(candidate);
        }
    }
    Err("Cannot find an available backup directory name.".into())
}

pub fn allocate_backup_dir(instance: &str, prefix: &str) -> crate::Result<PathBuf> {
    let root = ensure_backup_root(instance)?;
    allocate_in_root(&root, prefix)
}

/// The helper container that writes a volume to stdout. `without_caches` leaves out every folder marked
/// with CACHEDIR.TAG: it holds what can be fetched again (the tar is the server image's GNU one).
fn export_args<'a>(mount: &'a str, image_id: &'a str, without_caches: bool) -> Vec<&'a str> {
    let mut args = SERVICE_RUN.to_vec();
    args.extend([
        "-v",
        mount,
        "--entrypoint",
        "/bin/tar",
        image_id,
        "-cf",
        "-",
    ]);
    if without_caches {
        args.push("--exclude-caches-all");
    }
    args.extend(["-C", "/volume", "."]);
    args
}

fn export_volume(
    d: &dyn Docker,
    image_id: &str,
    volume: &str,
    dest: &Path,
    without_caches: bool,
) -> crate::Result<(String, u64)> {
    let tmp = dest.with_extension("tar.tmp");
    let _ = fs::remove_file(&tmp);
    let file = create_private_file(&tmp)?;
    let sync_handle = file
        .try_clone()
        .map_err(|e| format!("Cannot duplicate handle for {}: {e}", tmp.display()))?;
    let mount = format!("{volume}:/volume:ro");
    let args = export_args(&mount, image_id, without_caches);
    if let Err(e) = docker::exec_to_file(d, &args, file) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed to archive volume {volume}: {e}"));
    }
    if let Err(e) = sync_handle.sync_all() {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Cannot sync {}: {e}", tmp.display()));
    }
    drop(sync_handle);
    fs::rename(&tmp, dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Cannot finalize {}: {e}", dest.display())
    })?;
    integrity::hash_regular_file(dest, &dest.display().to_string())
}

// A stage left by a run that was cut off is not data: it goes, also when an archive took it along.
macro_rules! drop_stages {
    () => {
        r#"drop_stages() {
    find "$1" -mindepth 1 -maxdepth 1 -name '.hh-restore-stage.*' -exec sh -c 'chmod -R u+w -- "$@"; rm -rf -- "$@"' sh {} +
}
"#
    };
}

// All that could refuse to be removed or moved is made writable before the first removal; links are not
// followed. A file of another user cannot be made writable and need not be. A folder of another user that
// holds something cannot be emptied: the restore is refused before the old data loses anything.
macro_rules! check {
    () => {
        r#"find /data -mindepth 1 -maxdepth 1 ! -name ".hh-restore-stage.$$" ! -type l -exec chmod -R u+rwX -- {} + || true
blocked=$(find /data -mindepth 1 -name ".hh-restore-stage.$$" -prune -o -type d ! -empty -exec sh -c 'for d; do [ -r "$d" ] && [ -w "$d" ] && [ -x "$d" ] || printf "%s\n" "$d"; done' sh {} + 2>/dev/null || true)
if [ -n "$blocked" ]; then
    printf '%s\nRestore refused, the old data is kept: a folder of another user, named above, cannot be removed.\n' "$blocked" >&2
    exit 1
fi
"#
    };
}

/// The check on its own, asked of every volume before a restore replaces any of them.
const CHECK_SCRIPT: &str = concat!("set -eu\n", drop_stages!(), "drop_stages /data\n", check!());

const RESTORE_SCRIPT: &str = concat!(
    r#"set -eu
stage="/data/.hh-restore-stage.$$"
"#,
    drop_stages!(),
    r#"trap 'chmod -R u+w -- "$stage" 2>/dev/null || true; rm -rf -- "$stage"' EXIT
drop_stages /data
mkdir -p -- "$stage"
tar -xf - -C "$stage"
drop_stages "$stage"
find "$stage" -mindepth 1 -maxdepth 1 -type d -exec chmod u+w -- {} +
"#,
    check!(),
    r#"find /data -mindepth 1 -maxdepth 1 ! -name ".hh-restore-stage.$$" -exec rm -rf -- {} +
find "$stage" -mindepth 1 -maxdepth 1 -exec sh -c 'mv -f -- "$@" /data/' sh {} +
rmdir -- "$stage""#
);

/// `docker run` of a shell script over one volume, mounted at /data.
fn script_args<'a>(mount: &'a str, image_id: &'a str, script: &'a str) -> Vec<&'a str> {
    let own = [
        "-i",
        "--tmpfs",
        "/tmp:rw,nosuid,nodev,noexec,size=16m",
        "-v",
        mount,
        "--entrypoint",
        "/bin/sh",
        image_id,
        "-c",
        script,
    ];
    [&SERVICE_RUN[..], &own[..]].concat()
}

/// Refuse a restore while everything still stands: each of `volumes`, which it is about to replace, must
/// let go of its old content.
pub fn check_volumes(
    d: &dyn Docker,
    image_id: &str,
    volumes: [Option<&str>; 2],
) -> crate::Result<()> {
    for volume in volumes.into_iter().flatten() {
        let mount = format!("{volume}:/data");
        docker::exec(d, &script_args(&mount, image_id, CHECK_SCRIPT))
            .map_err(|e| format!("Cannot restore volume {volume}: {e}"))?;
    }
    Ok(())
}

fn import_volume(d: &dyn Docker, image_id: &str, volume: &str, src: &Path) -> crate::Result<()> {
    let file = File::open(src).map_err(|e| format!("Cannot open {}: {e}", src.display()))?;
    // /data: the image's folder there is the server user's, so Docker gives that owner to a volume still empty.
    let mount = format!("{volume}:/data");
    // Stage extraction into a temporary directory inside the volume so existing data
    // is never deleted if tar extraction fails (e.g. ENOSPC or truncated stream).
    let args = script_args(&mount, image_id, RESTORE_SCRIPT);
    docker::exec_from_file(d, &args, file)
        .map(|_| ())
        .map_err(|e| format!("Failed to restore volume {volume}: {e}"))
}

/// Create a verified backup of the selected instance's owned volumes into `target_dir`.
/// Callers should stop the container first for a consistent snapshot.
pub fn create_in_dir(
    d: &dyn Docker,
    image_id: &str,
    instance: &str,
    target_dir: &Path,
) -> crate::Result<BackupManifest> {
    let data_volume = format!("{instance}-data");
    let private_volume = format!("{instance}-data-private");

    let has_data = docker::owned(d, "volume", &data_volume)?;
    if !has_data {
        return Err(format!(
            "Data volume {data_volume} does not exist. Nothing to back up."
        ));
    }
    let has_private = docker::owned(d, "volume", &private_volume)?;

    validate_target_dir(target_dir)?;
    create_private_dir(target_dir)?;

    let data_path = target_dir.join(DATA_ARCHIVE);
    let (data_sha256, data_bytes) = export_volume(d, image_id, &data_volume, &data_path, false)?;

    let private_path = target_dir.join(PRIVATE_ARCHIVE);
    let (private_sha256, private_bytes) = if has_private {
        match export_volume(d, image_id, &private_volume, &private_path, true) {
            Ok((hash, len)) => (Some(hash), len),
            Err(e) => {
                let _ = fs::remove_file(&data_path);
                return Err(e);
            }
        }
    } else {
        (None, 0)
    };

    let manifest = BackupManifest {
        format: BACKUP_FORMAT,
        version: env!("CARGO_PKG_VERSION").to_string(),
        instance: instance.to_string(),
        created_unix: now_unix(),
        data_volume,
        private_volume,
        data_sha256,
        data_bytes,
        private_sha256,
        private_bytes,
    };

    if let Err(e) = write_json_manifest(target_dir, MANIFEST_FILE, &manifest) {
        let _ = fs::remove_file(&data_path);
        if has_private {
            let _ = fs::remove_file(&private_path);
        }
        return Err(e);
    }

    Ok(manifest)
}

fn create_private_safety_in_dir(
    d: &dyn Docker,
    image_id: &str,
    instance: &str,
    target_dir: &Path,
) -> crate::Result<()> {
    let private_volume = format!("{instance}-data-private");
    if !docker::owned(d, "volume", &private_volume)? {
        return Err(format!(
            "Private volume {private_volume} does not exist. Nothing to snapshot."
        ));
    }
    create_private_dir(target_dir)?;
    let private_path = target_dir.join(PRIVATE_ARCHIVE);
    let (private_sha256, private_bytes) =
        export_volume(d, image_id, &private_volume, &private_path, true)?;
    let manifest = PrivateSafetyManifest {
        format: BACKUP_FORMAT,
        version: env!("CARGO_PKG_VERSION").to_string(),
        instance: instance.to_string(),
        created_unix: now_unix(),
        private_volume,
        private_sha256,
        private_bytes,
    };
    if let Err(e) = write_json_manifest(target_dir, PRIVATE_SAFETY_MANIFEST, &manifest) {
        let _ = fs::remove_file(&private_path);
        return Err(e);
    }
    Ok(())
}

fn write_json_manifest<T: Serialize>(
    target_dir: &Path,
    filename: &str,
    manifest: &T,
) -> crate::Result<()> {
    let tmp_manifest = target_dir.join(format!(".{filename}.tmp"));
    let _ = fs::remove_file(&tmp_manifest);
    let body = serde_json::to_vec_pretty(manifest)
        .map_err(|e| format!("Cannot serialize {filename}: {e}"))?;
    let write_res = (|| -> crate::Result<()> {
        let mut file = create_private_file(&tmp_manifest)?;
        file.write_all(&body)
            .and_then(|_| file.sync_all())
            .map_err(|e| format!("Cannot write {filename}: {e}"))?;
        drop(file);
        fs::rename(&tmp_manifest, target_dir.join(filename))
            .map_err(|e| format!("Cannot finalize {filename}: {e}"))
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_manifest);
    }
    write_res
}

fn read_json_manifest<T: DeserializeOwned>(dir: &Path, filename: &str) -> crate::Result<T> {
    let manifest_path = dir.join(filename);
    let meta = fs::symlink_metadata(&manifest_path)
        .map_err(|e| format!("Cannot access {}: {e}", manifest_path.display()))?;
    if !meta.is_file() {
        return Err(format!("{filename} must be a regular file."));
    }
    let file = File::open(&manifest_path)
        .map_err(|e| format!("Cannot open {}: {e}", manifest_path.display()))?;
    let mut raw = Vec::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("Cannot read {filename}: {e}"))?;
    if raw.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(format!("{filename} is too large."));
    }
    serde_json::from_slice(&raw).map_err(|e| format!("Invalid {filename}: {e}"))
}

fn verify_archive_entry(
    dir: &Path,
    archive: &str,
    expected_sha: &str,
    expected_bytes: u64,
    manifest_name: &str,
    kind: &str,
) -> crate::Result<PathBuf> {
    if !integrity::is_hex64(expected_sha) {
        return Err(format!("Invalid {kind}_sha256 in {manifest_name}."));
    }
    let path = dir.join(archive);
    let (actual_sha, actual_bytes) = integrity::hash_regular_file(&path, archive)?;
    if actual_bytes != expected_bytes || !actual_sha.eq_ignore_ascii_case(expected_sha) {
        return Err(format!(
            "Backup {archive} checksum mismatch. Restore aborted."
        ));
    }
    Ok(path)
}

/// Validate manifest structure, instance binding, regular files (no symlinks),
/// and SHA-256 checksums before touching any Docker resource.
pub fn verify_backup(dir: &Path, expected_instance: &str) -> crate::Result<BackupManifest> {
    let manifest: BackupManifest = read_json_manifest(dir, MANIFEST_FILE)?;

    if manifest.format != BACKUP_FORMAT {
        return Err(format!(
            "Unsupported backup format {}. Expected {BACKUP_FORMAT}.",
            manifest.format
        ));
    }
    if manifest.instance != expected_instance {
        return Err(format!(
            "Backup belongs to instance '{}', not '{}'. Select the matching instance before restoring.",
            manifest.instance, expected_instance
        ));
    }
    verify_archive_entry(
        dir,
        DATA_ARCHIVE,
        &manifest.data_sha256,
        manifest.data_bytes,
        MANIFEST_FILE,
        "data",
    )?;
    if let Some(expected_priv) = manifest.private_sha256.as_deref() {
        verify_archive_entry(
            dir,
            PRIVATE_ARCHIVE,
            expected_priv,
            manifest.private_bytes,
            MANIFEST_FILE,
            "private",
        )?;
    }

    Ok(manifest)
}

/// Restore verified backup archives into the instance's owned Docker volumes.
/// Callers must stop any running container before invoking this function.
pub fn restore_volumes(
    d: &dyn Docker,
    image_id: &str,
    instance: &str,
    dir: &Path,
) -> crate::Result<()> {
    let manifest = verify_backup(dir, instance)?;
    let data_volume = format!("{instance}-data");
    let private_volume = format!("{instance}-data-private");

    // Verify volume ownership before creating or writing anything.
    let has_data = docker::owned(d, "volume", &data_volume)?;
    let has_private = docker::owned(d, "volume", &private_volume)?;
    if !has_data {
        docker::exec(d, &["volume", "create", "--label", LABEL, &data_volume])?;
    }
    if manifest.private_sha256.is_some() && !has_private {
        docker::exec(d, &["volume", "create", "--label", LABEL, &private_volume])?;
    }

    import_volume(d, image_id, &data_volume, &dir.join(DATA_ARCHIVE))?;
    if manifest.private_sha256.is_some() {
        import_volume(d, image_id, &private_volume, &dir.join(PRIVATE_ARCHIVE))?;
    }
    Ok(())
}

fn restore_private_safety(
    d: &dyn Docker,
    image_id: &str,
    instance: &str,
    dir: &Path,
) -> crate::Result<()> {
    let manifest: PrivateSafetyManifest = read_json_manifest(dir, PRIVATE_SAFETY_MANIFEST)?;
    if manifest.format != BACKUP_FORMAT {
        return Err(format!(
            "Unsupported safety snapshot format {}. Expected {BACKUP_FORMAT}.",
            manifest.format
        ));
    }
    if manifest.instance != instance {
        return Err(format!(
            "Safety snapshot belongs to instance '{}', not '{instance}'.",
            manifest.instance
        ));
    }
    let priv_path = verify_archive_entry(
        dir,
        PRIVATE_ARCHIVE,
        &manifest.private_sha256,
        manifest.private_bytes,
        PRIVATE_SAFETY_MANIFEST,
        "private",
    )?;
    let private_volume = format!("{instance}-data-private");
    if !docker::owned(d, "volume", &private_volume)? {
        docker::exec(d, &["volume", "create", "--label", LABEL, &private_volume])?;
    }
    import_volume(d, image_id, &private_volume, &priv_path)
}

pub fn restore_safety_snapshot(
    d: &dyn Docker,
    image_id: &str,
    instance: &str,
    snapshot: &SafetySnapshot,
) -> crate::Result<()> {
    match snapshot {
        SafetySnapshot::Full(dir) => restore_volumes(d, image_id, instance, dir),
        SafetySnapshot::PrivateOnly(dir) => restore_private_safety(d, image_id, instance, dir),
    }
}

fn parse_auto_backup_key(name: &str, prefix: &str) -> Option<(u64, u32, String)> {
    let rest = name.strip_prefix(prefix)?;
    let (ts_s, seq_s) = rest.rsplit_once('-')?;
    let ts = ts_s.parse::<u64>().ok()?;
    let seq = seq_s.parse::<u32>().ok()?;
    Some((ts, seq, name.to_string()))
}

/// The automatic snapshots `<prefix><unix>-<seq>` inside `root` with their place in time: real folders only,
/// so that nothing is ever done through a symlink.
fn auto_snapshots(root: &Path, prefix: &str) -> Vec<((u64, u32, String), PathBuf)> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let key = parse_auto_backup_key(&name, prefix)?;
            let path = e.path();
            let is_real_dir = fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
            is_real_dir.then_some((key, path))
        })
        .collect()
}

/// Keep only the newest automatic snapshots matching `<prefix><unix>-<seq>` inside `root`.
/// Manual backups (even if starting with the same prefix), symlinks and `spare` (what is being restored
/// from, however its path is written) are never removed.
pub fn prune_auto_backups(root: &Path, prefix: &str, keep: usize, spare: &[&Path]) {
    let mut dirs = auto_snapshots(root, prefix);
    if dirs.len() <= keep {
        return;
    }
    // Sort numerically descending by (unix_ts, seq) so multi-digit sequences
    // (e.g. -10 vs -9) always preserve the newest snapshots.
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    let spare: Vec<PathBuf> = spare
        .iter()
        .filter_map(|p| fs::canonicalize(p).ok())
        .collect();
    for (_, path) in dirs.into_iter().skip(keep) {
        if fs::canonicalize(&path).is_ok_and(|p| spare.contains(&p)) {
            continue;
        }
        let _ = fs::remove_dir_all(path);
    }
}

fn prune_pre_restore_backups_in(base: &Path, instance: &str, source: &Path) {
    let Ok(Some(root)) = existing_backup_root_in(base, instance) else {
        return;
    };
    // The first of the restores that never ended holds what was there before them all: it stays this once.
    let mut unended = auto_snapshots(&root, "pre-restore-");
    unended.retain(|(_, path)| path.join(UNFINISHED).is_file());
    unended.sort();
    for (_, path) in &unended {
        end_restore(path);
    }
    let mut spare = vec![source];
    spare.extend(unended.first().map(|(_, path)| path.as_path()));
    prune_auto_backups(&root, "pre-restore-", KEEP_AUTO_BACKUPS, &spare);
}

/// The restore that took this safety snapshot has ended: the data is whole, restored or put back.
pub fn end_restore(snapshot: &Path) {
    let _ = fs::remove_file(snapshot.join(UNFINISHED));
}

pub fn prune_pre_restore_backups(instance: &str, source: &Path) {
    if let Ok(base) = crate::host_os::app_data_dir() {
        prune_pre_restore_backups_in(&base, instance, source);
    }
}

fn create_auto_snapshot_in<F>(
    base: &Path,
    instance: &str,
    prefix: &str,
    write_snapshot: F,
) -> crate::Result<PathBuf>
where
    F: FnOnce(&Path) -> crate::Result<()>,
{
    // Verify base, backups, and backups/<instance> are NOT symlinks BEFORE any read_dir / pruning.
    let root = ensure_backup_root_in(base, instance)?;
    let match_prefix = format!("{prefix}-");
    // Pre-update snapshots are pruned here, the old ones BEFORE the new one is written, so the peak stays at
    // KEEP_AUTO_BACKUPS. Pre-restore ones only after a restore has succeeded: the tries cut off before it must
    // not push out the first good copy.
    let prunes = prefix == "pre-update";
    if prunes {
        let before = KEEP_AUTO_BACKUPS.saturating_sub(1);
        prune_auto_backups(&root, &match_prefix, before, &[]);
    }
    let dir = allocate_in_root(&root, prefix)?;
    if let Err(e) = write_snapshot(&dir) {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    if prunes {
        prune_auto_backups(&root, &match_prefix, KEEP_AUTO_BACKUPS, &[]);
    } else {
        let _ = fs::write(dir.join(UNFINISHED), "");
    }
    Ok(dir)
}

pub fn create_auto_pre_update(
    d: &dyn Docker,
    image_id: &str,
    instance: &str,
) -> crate::Result<PathBuf> {
    let base = crate::host_os::app_data_dir()?;
    create_auto_snapshot_in(&base, instance, "pre-update", |dir| {
        create_in_dir(d, image_id, instance, dir).map(|_| ())
    })
}

pub fn create_auto_pre_restore(
    d: &dyn Docker,
    image_id: &str,
    instance: &str,
) -> crate::Result<PathBuf> {
    let base = crate::host_os::app_data_dir()?;
    create_auto_snapshot_in(&base, instance, "pre-restore", |dir| {
        create_in_dir(d, image_id, instance, dir).map(|_| ())
    })
}

pub fn create_auto_pre_restore_private(
    d: &dyn Docker,
    image_id: &str,
    instance: &str,
) -> crate::Result<PathBuf> {
    let base = crate::host_os::app_data_dir()?;
    create_auto_snapshot_in(&base, instance, "pre-restore", |dir| {
        create_private_safety_in_dir(d, image_id, instance, dir)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir().join(format!(
                "hornhoof-backup-test-{}-{}-{}",
                std::process::id(),
                n,
                now_unix()
            ));
            fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_sample_backup(dir: &Path, instance: &str, data: &[u8], priv_data: Option<&[u8]>) {
        fs::write(dir.join(DATA_ARCHIVE), data).unwrap();
        let data_sha = integrity::hash_reader(Cursor::new(data)).unwrap();
        let (priv_sha, priv_bytes) = match priv_data {
            Some(bytes) => {
                fs::write(dir.join(PRIVATE_ARCHIVE), bytes).unwrap();
                (
                    Some(integrity::hash_reader(Cursor::new(bytes)).unwrap()),
                    bytes.len() as u64,
                )
            }
            None => (None, 0),
        };
        let manifest = BackupManifest {
            format: BACKUP_FORMAT,
            version: "0.3.3".into(),
            instance: instance.into(),
            created_unix: 1_700_000_000,
            data_volume: format!("{instance}-data"),
            private_volume: format!("{instance}-data-private"),
            data_sha256: data_sha,
            data_bytes: data.len() as u64,
            private_sha256: priv_sha,
            private_bytes: priv_bytes,
        };
        fs::write(
            dir.join(MANIFEST_FILE),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn verify_backup_accepts_valid_and_rejects_tampered_or_mismatched() {
        let t = TempDir::new();
        write_sample_backup(&t.0, "hornhoof-keel", b"data-tar-bytes", Some(b"priv-key"));
        let ok = verify_backup(&t.0, "hornhoof-keel").unwrap();
        assert_eq!(ok.data_bytes, 14);
        assert_eq!(ok.private_bytes, 8);

        // Wrong instance is refused.
        let err = verify_backup(&t.0, "hornhoof-other").unwrap_err();
        assert!(err.contains("belongs to instance"), "{err}");

        // Tampered private archive is rejected.
        fs::write(t.0.join(PRIVATE_ARCHIVE), b"priv-kez").unwrap();
        let err = verify_backup(&t.0, "hornhoof-keel").unwrap_err();
        assert!(err.contains("private.tar checksum mismatch"), "{err}");

        // Tampered data archive is rejected.
        write_sample_backup(&t.0, "hornhoof-keel", b"data-tar-bytes", Some(b"priv-key"));
        fs::write(t.0.join(DATA_ARCHIVE), b"corrupted").unwrap();
        let err = verify_backup(&t.0, "hornhoof-keel").unwrap_err();
        assert!(err.contains("data.tar checksum mismatch"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn verify_backup_rejects_symlinked_archives() {
        let t = TempDir::new();
        write_sample_backup(&t.0, "hornhoof-keel", b"hello", None);
        let outside = t.0.join("real.tar");
        fs::rename(t.0.join(DATA_ARCHIVE), &outside).unwrap();
        std::os::unix::fs::symlink(&outside, t.0.join(DATA_ARCHIVE)).unwrap();
        assert!(verify_backup(&t.0, "hornhoof-keel").is_err());
    }

    #[test]
    fn prune_auto_backups_only_removes_excess_matching_prefix() {
        let t = TempDir::new();
        for name in [
            "pre-update-100-0",
            "pre-update-200-0",
            "pre-update-300-0",
            "pre-update-400-0",
            "pre-restore-1000-2",
            "pre-restore-1000-9",
            "pre-restore-1000-10",
            "pre-restore-1000-11",
            "pre-restore-manual-keep",
            "pre-update-before-migration",
            "manual-keep",
        ] {
            fs::create_dir_all(t.0.join(name)).unwrap();
        }
        #[cfg(unix)]
        {
            let target = t.0.join("external-target");
            fs::create_dir_all(&target).unwrap();
            std::os::unix::fs::symlink(&target, t.0.join("pre-restore-1-0")).unwrap();
        }
        prune_auto_backups(&t.0, "pre-update-", 2, &[]);
        assert!(!t.0.join("pre-update-100-0").exists());
        assert!(!t.0.join("pre-update-200-0").exists());
        assert!(t.0.join("pre-update-300-0").exists());
        assert!(t.0.join("pre-update-400-0").exists());
        assert!(t.0.join("pre-update-before-migration").exists());
        assert!(t.0.join("manual-keep").exists());

        prune_auto_backups(&t.0, "pre-restore-", 2, &[]);
        assert!(!t.0.join("pre-restore-1000-2").exists());
        assert!(!t.0.join("pre-restore-1000-9").exists());
        assert!(t.0.join("pre-restore-1000-10").exists());
        assert!(t.0.join("pre-restore-1000-11").exists());
        assert!(t.0.join("pre-restore-manual-keep").exists());
        #[cfg(unix)]
        assert!(t.0.join("external-target").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn restore_script_preserves_existing_data_on_bad_tar_and_restores_dotfiles_on_good_tar() {
        use std::process::{Command, Stdio};
        let t = TempDir::new();
        let vol = t.0.join("vol");
        fs::create_dir_all(&vol).unwrap();
        fs::write(vol.join("existing.txt"), "keep-me").unwrap();

        let script = RESTORE_SCRIPT.replace("/data", vol.to_str().unwrap());

        // Negative: corrupt tar stream fails and leaves existing data intact with no leftover stage.
        let mut bad = Command::new("/bin/sh")
            .args(["-c", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        bad.stdin
            .take()
            .unwrap()
            .write_all(b"not-a-valid-tar")
            .unwrap();
        assert!(!bad.wait().unwrap().success());
        assert_eq!(
            fs::read_to_string(vol.join("existing.txt")).unwrap(),
            "keep-me"
        );
        assert!(fs::read_dir(&vol).unwrap().filter_map(Result::ok).all(|e| {
            !e.file_name()
                .to_string_lossy()
                .starts_with(".hh-restore-stage.")
        }));

        // Positive: valid tar replaces contents cleanly, including top-level dotfiles.
        let src = t.0.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join(".dotfile"), "secret").unwrap();
        fs::write(src.join("fresh.txt"), "restored").unwrap();
        let tar_out = Command::new("/usr/bin/tar")
            .args(["-cf", "-", "-C", src.to_str().unwrap(), "."])
            .output()
            .unwrap();
        assert!(tar_out.status.success());

        let mut good = Command::new("/bin/sh")
            .args(["-c", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        good.stdin
            .take()
            .unwrap()
            .write_all(&tar_out.stdout)
            .unwrap();
        assert!(good.wait().unwrap().success());
        assert!(!vol.join("existing.txt").exists());
        assert_eq!(fs::read_to_string(vol.join(".dotfile")).unwrap(), "secret");
        assert_eq!(
            fs::read_to_string(vol.join("fresh.txt")).unwrap(),
            "restored"
        );
        // Verify zero leftover staging directory after success.
        assert!(fs::read_dir(&vol).unwrap().filter_map(Result::ok).all(|e| {
            !e.file_name()
                .to_string_lossy()
                .starts_with(".hh-restore-stage.")
        }));
    }

    #[cfg(unix)]
    #[test]
    fn create_private_dir_rejects_symlink_and_secures_new_child() {
        use std::os::unix::fs::PermissionsExt;
        let t = TempDir::new();
        let target = t.0.join("external");
        fs::create_dir_all(&target).unwrap();
        for name in ["pre-update-100-0", "pre-update-200-0", "pre-update-300-0"] {
            fs::create_dir_all(target.join(name)).unwrap();
        }
        let link = t.0.join("backups");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        // Negative (R4-2): symlinked parent directory must be rejected before any pruning/creation,
        // leaving all 3 external folders untouched.
        assert!(create_private_dir(&link).is_err());
        for name in ["pre-update-100-0", "pre-update-200-0", "pre-update-300-0"] {
            assert!(target.join(name).is_dir());
        }

        // Positive: regular directory created with owner-only mode 0700.
        let real = t.0.join("real-backups");
        create_private_dir(&real).unwrap();
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    /// An archive of `src` as the export makes it.
    #[cfg(unix)]
    fn tar_of(src: &Path) -> Vec<u8> {
        let out = std::process::Command::new("/usr/bin/tar")
            .args(["-cf", "-", "-C", src.to_str().unwrap(), "."])
            .output()
            .unwrap();
        assert!(out.status.success());
        out.stdout
    }

    /// The restore script over the folder `vol`, with `path` before the usual `PATH`.
    #[cfg(unix)]
    fn restore_over(vol: &Path, archive: &[u8], path: Option<&Path>) -> bool {
        script_over(RESTORE_SCRIPT, vol, archive, path)
    }

    #[cfg(unix)]
    fn script_over(script: &str, vol: &Path, archive: &[u8], path: Option<&Path>) -> bool {
        use std::process::{Command, Stdio};
        let script = script.replace("/data", vol.to_str().unwrap());
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(path) = path {
            command.env("PATH", format!("{}:/usr/bin:/bin", path.display()));
        }
        let mut child = command.spawn().unwrap();
        // A script that stops early closes its input.
        let _ = child.stdin.take().unwrap().write_all(archive);
        child.wait().unwrap().success()
    }

    #[cfg(unix)]
    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// A folder with a file in it that nobody may write into, as a Go module cache is.
    #[cfg(unix)]
    fn locked_dir(path: &Path) {
        fs::create_dir_all(path).unwrap();
        fs::write(path.join("kept.txt"), "kept").unwrap();
        set_mode(path, 0o555);
    }

    // Not to be run as root, which no mode stops.
    #[cfg(unix)]
    #[test]
    fn restore_script_replaces_old_content_that_is_read_only_and_touches_nothing_outside() {
        let t = TempDir::new();
        let (vol, src, outside) = (t.0.join("vol"), t.0.join("src"), t.0.join("outside"));
        locked_dir(&vol.join("cache/mod"));
        locked_dir(&outside);
        std::os::unix::fs::symlink(&outside, vol.join("link")).unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("fresh.txt"), "restored").unwrap();

        assert!(restore_over(&vol, &tar_of(&src), None));
        assert!(!vol.join("cache").exists());
        assert!(fs::symlink_metadata(vol.join("link")).is_err());
        assert_eq!(
            fs::read_to_string(vol.join("fresh.txt")).unwrap(),
            "restored"
        );
        assert_eq!(mode_of(&outside), 0o555);
        set_mode(&outside, 0o755);
    }

    #[cfg(unix)]
    #[test]
    fn restore_script_moves_a_read_only_top_folder_of_the_archive() {
        let t = TempDir::new();
        let (vol, src) = (t.0.join("vol"), t.0.join("src"));
        fs::create_dir_all(&vol).unwrap();
        locked_dir(&src.join("locked"));

        let archive = tar_of(&src);
        set_mode(&src.join("locked"), 0o755);
        assert!(restore_over(&vol, &archive, None));
        assert_eq!(
            fs::read_to_string(vol.join("locked/kept.txt")).unwrap(),
            "kept"
        );
    }

    #[cfg(unix)]
    #[test]
    fn restore_script_fails_when_the_move_fails_and_leaves_no_stage() {
        let t = TempDir::new();
        let (vol, src, bin) = (t.0.join("vol"), t.0.join("src"), t.0.join("bin"));
        fs::create_dir_all(&vol).unwrap();
        locked_dir(&src.join("outer/locked"));
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("mv"), "#!/bin/sh\nexit 1\n").unwrap();
        set_mode(&bin.join("mv"), 0o755);

        let archive = tar_of(&src);
        set_mode(&src.join("outer/locked"), 0o755);
        assert!(!restore_over(&vol, &archive, Some(&bin)));
        assert_eq!(fs::read_dir(&vol).unwrap().count(), 0);
    }

    // A test cannot own a file as another user: `chmod` refuses it the way it would.
    #[cfg(unix)]
    #[test]
    fn restore_script_replaces_a_file_that_chmod_refuses() {
        let t = TempDir::new();
        let (vol, src, bin) = (t.0.join("vol"), t.0.join("src"), t.0.join("bin"));
        fs::create_dir_all(&vol).unwrap();
        fs::write(vol.join("foreign"), "old").unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("fresh.txt"), "restored").unwrap();
        fs::create_dir_all(&bin).unwrap();
        let chmod = "#!/bin/sh\nfor a; do case $a in */foreign) exit 1;; esac; done\nexec /bin/chmod \"$@\"\n";
        fs::write(bin.join("chmod"), chmod).unwrap();
        set_mode(&bin.join("chmod"), 0o755);

        assert!(restore_over(&vol, &tar_of(&src), Some(&bin)));
        assert!(!vol.join("foreign").exists());
        assert_eq!(
            fs::read_to_string(vol.join("fresh.txt")).unwrap(),
            "restored"
        );
    }

    // Not to be run as root, which no mode stops.
    #[cfg(unix)]
    #[test]
    fn restore_script_refuses_a_folder_it_cannot_empty_and_keeps_the_old_data() {
        let t = TempDir::new();
        let (vol, src, bin) = (t.0.join("vol"), t.0.join("src"), t.0.join("bin"));
        locked_dir(&vol.join("foreign"));
        fs::write(vol.join("own.txt"), "old").unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("fresh.txt"), "restored").unwrap();
        fs::create_dir_all(&bin).unwrap();
        let chmod = "#!/bin/sh\nfor a; do case $a in */foreign) exit 1;; esac; done\nexec /bin/chmod \"$@\"\n";
        fs::write(bin.join("chmod"), chmod).unwrap();
        set_mode(&bin.join("chmod"), 0o755);

        let restored = restore_over(&vol, &tar_of(&src), Some(&bin));
        set_mode(&vol.join("foreign"), 0o755);
        assert!(!restored);
        assert_eq!(
            fs::read_to_string(vol.join("foreign/kept.txt")).unwrap(),
            "kept"
        );
        assert_eq!(fs::read_to_string(vol.join("own.txt")).unwrap(), "old");
        assert_eq!(fs::read_dir(&vol).unwrap().count(), 2);
    }

    // Not to be run as root, which no mode stops.
    #[cfg(unix)]
    #[test]
    fn the_check_refuses_a_folder_it_cannot_empty_and_removes_no_data() {
        let t = TempDir::new();
        let (vol, bin) = (t.0.join("vol"), t.0.join("bin"));
        locked_dir(&vol.join("foreign"));
        locked_dir(&vol.join(".hh-restore-stage.999999/half"));
        fs::create_dir_all(&bin).unwrap();
        let chmod = "#!/bin/sh\nfor a; do case $a in */foreign) exit 1;; esac; done\nexec /bin/chmod \"$@\"\n";
        fs::write(bin.join("chmod"), chmod).unwrap();
        set_mode(&bin.join("chmod"), 0o755);

        assert!(!script_over(CHECK_SCRIPT, &vol, b"", Some(&bin)));
        assert!(vol.join("foreign/kept.txt").is_file());
        // A folder of our own that is only read-only is no reason to refuse.
        assert!(script_over(CHECK_SCRIPT, &vol, b"", None));
        assert!(vol.join("foreign/kept.txt").is_file());
        assert!(!vol.join(".hh-restore-stage.999999").exists());
    }

    #[cfg(unix)]
    #[test]
    fn restore_script_takes_no_stage_of_a_cut_off_run_for_data() {
        let t = TempDir::new();
        let (vol, src) = (t.0.join("vol"), t.0.join("src"));
        locked_dir(&vol.join(".hh-restore-stage.999999/half"));
        locked_dir(&src.join(".hh-restore-stage.1/half"));
        fs::write(src.join("fresh.txt"), "restored").unwrap();

        let archive = tar_of(&src);
        set_mode(&src.join(".hh-restore-stage.1/half"), 0o755);
        assert!(restore_over(&vol, &archive, None));
        let left: Vec<_> = fs::read_dir(&vol)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, [std::ffi::OsString::from("fresh.txt")]);
    }

    #[cfg(unix)]
    #[test]
    fn backup_root_and_prune_reject_symlink_on_base_and_parents_without_creating() {
        let t = TempDir::new();
        let ext = t.0.join("external");
        let ext_inst = ext.join("backups/hornhoof-keel");
        fs::create_dir_all(&ext_inst).unwrap();
        for name in [
            "pre-restore-100-0",
            "pre-restore-200-0",
            "pre-restore-300-0",
            "pre-restore-400-0",
        ] {
            fs::create_dir_all(ext_inst.join(name)).unwrap();
        }

        // Case 1: app_data_dir (base) itself is a symlink.
        let base_link = t.0.join("app-data-link");
        std::os::unix::fs::symlink(&ext, &base_link).unwrap();
        assert!(ensure_backup_root_in(&base_link, "hornhoof-keel").is_err());
        assert!(existing_backup_root_in(&base_link, "hornhoof-keel").is_err());
        prune_pre_restore_backups_in(&base_link, "hornhoof-keel", &t.0);
        assert!(ext_inst.join("pre-restore-100-0").is_dir());

        // Case 2: base is real, backups/ is a symlink.
        let base2 = t.0.join("app-data-2");
        fs::create_dir_all(&base2).unwrap();
        std::os::unix::fs::symlink(ext.join("backups"), base2.join("backups")).unwrap();
        assert!(ensure_backup_root_in(&base2, "hornhoof-keel").is_err());
        assert!(existing_backup_root_in(&base2, "hornhoof-keel").is_err());
        prune_pre_restore_backups_in(&base2, "hornhoof-keel", &t.0);
        assert!(ext_inst.join("pre-restore-100-0").is_dir());

        // Case 3: base and backups/ are real, backups/<instance> is a symlink.
        let base3 = t.0.join("app-data-3");
        fs::create_dir_all(base3.join("backups")).unwrap();
        std::os::unix::fs::symlink(&ext_inst, base3.join("backups/hornhoof-keel")).unwrap();
        assert!(ensure_backup_root_in(&base3, "hornhoof-keel").is_err());
        assert!(existing_backup_root_in(&base3, "hornhoof-keel").is_err());
        prune_pre_restore_backups_in(&base3, "hornhoof-keel", &t.0);
        assert!(ext_inst.join("pre-restore-100-0").is_dir());

        // Case 4: prune on a missing base does NOT create directories.
        let missing = t.0.join("missing-app-data");
        prune_pre_restore_backups_in(&missing, "hornhoof-keel", &t.0);
        assert!(!missing.exists());
    }

    #[test]
    fn create_auto_snapshot_bounds_peak_count_before_writing() {
        let t = TempDir::new();
        let root = ensure_backup_root_in(&t.0, "hornhoof-keel").unwrap();
        for name in ["pre-update-100-0", "pre-update-200-0", "pre-update-300-0"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        let mut observed_during_write = 0usize;
        let created = create_auto_snapshot_in(&t.0, "hornhoof-keel", "pre-update", |dir| {
            observed_during_write = fs::read_dir(&root)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().starts_with("pre-update-"))
                .count();
            fs::write(dir.join("marker"), "ok").unwrap();
            Ok(())
        })
        .unwrap();
        assert_eq!(observed_during_write, KEEP_AUTO_BACKUPS);
        assert!(created.join("marker").is_file());
        assert!(!root.join("pre-update-100-0").exists());
        assert!(root.join("pre-update-200-0").exists());
        assert!(root.join("pre-update-300-0").exists());
    }

    #[test]
    fn the_next_backup_takes_off_what_a_cut_off_run_left_and_no_finished_one() {
        let t = TempDir::new();
        let root = ensure_backup_root_in(&t.0, "hornhoof-keel").unwrap();
        let put = |folder: &str, file: &str| {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(file), "x").unwrap();
        };
        put("pre-update-100-0", DATA_ARCHIVE);
        put("pre-update-100-0", MANIFEST_FILE);
        put("pre-restore-150-0", PRIVATE_ARCHIVE);
        put("pre-restore-150-0", PRIVATE_SAFETY_MANIFEST);
        put("pre-update-200-0", "data.tar.tmp");
        // Cut off after the archive and before the manifest.
        put("pre-update-201-0", DATA_ARCHIVE);
        put("pre-update-202-0", PRIVATE_ARCHIVE);
        put("backup-300-0", "private.tar.tmp");
        put("kept-by-hand", "data.tar.tmp");
        create_auto_snapshot_in(&t.0, "hornhoof-keel", "pre-update", |_| Ok(())).unwrap();
        for cut_off in [
            "pre-update-200-0",
            "pre-update-201-0",
            "pre-update-202-0",
            "backup-300-0",
        ] {
            assert!(!root.join(cut_off).exists(), "{cut_off}");
        }
        assert!(root.join("pre-restore-150-0").exists());
        // The cut off one did not take the place of a finished one.
        assert!(root.join("pre-update-100-0").exists());
        assert!(root.join("kept-by-hand").exists());
    }

    /// A restore cut off again and again leaves one safety snapshot per try, the first good one among them.
    #[test]
    fn the_tries_of_a_restore_do_not_push_out_the_first_safety_snapshot() {
        let t = TempDir::new();
        let taken: Vec<PathBuf> = (0..=KEEP_AUTO_BACKUPS)
            .map(|_| {
                create_auto_snapshot_in(&t.0, "hornhoof-keel", "pre-restore", |_| Ok(())).unwrap()
            })
            .collect();
        assert!(taken.iter().all(|dir| dir.is_dir()));
        // Then one succeeds: the first of the cut ones stays beside the newest, and only until the next.
        prune_pre_restore_backups_in(&t.0, "hornhoof-keel", &t.0);
        assert!(taken[0].is_dir() && !taken[0].join(UNFINISHED).exists());
        prune_pre_restore_backups_in(&t.0, "hornhoof-keel", &t.0);
        assert!(!taken[0].exists());
    }

    #[cfg(unix)]
    #[test]
    fn validate_target_dir_rejects_symlink_file_and_existing_manifest() {
        let t = TempDir::new();
        let nonexist = t.0.join("new-dir");
        assert!(validate_target_dir(&nonexist).is_ok());

        let file = t.0.join("plain-file");
        fs::write(&file, "x").unwrap();
        assert!(validate_target_dir(&file).is_err());

        let target = t.0.join("target-dir");
        fs::create_dir_all(&target).unwrap();
        let link = t.0.join("link-dir");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(validate_target_dir(&link).is_err());

        // Dangling symlink at backup.json must still be rejected.
        std::os::unix::fs::symlink(t.0.join("missing.json"), target.join(MANIFEST_FILE)).unwrap();
        assert!(validate_target_dir(&target).is_err());

        // An archive of the person's own is not written over.
        let own = t.0.join("own-files");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join(DATA_ARCHIVE), "theirs").unwrap();
        assert!(validate_target_dir(&own).is_err());
    }
    #[test]
    fn only_the_private_volume_is_exported_without_its_caches() {
        let excluded = |without| export_args("v:/volume:ro", "image", without);
        let private = excluded(true);
        assert_eq!(
            private[private.len() - 4..],
            ["--exclude-caches-all", "-C", "/volume", "."]
        );
        assert!(!excluded(false).contains(&"--exclude-caches-all"));
    }

    /// GNU tar, as the server's image has it; a host without it (macOS) has nothing to check this with.
    fn gnu_tar() -> Option<&'static str> {
        ["tar", "gtar"].into_iter().find(|tar| {
            std::process::Command::new(tar)
                .arg("--version")
                .output()
                .is_ok_and(|out| out.stdout.windows(7).any(|w| w == b"GNU tar"))
        })
    }

    #[test]
    fn a_marked_cache_folder_is_left_out_and_an_unmarked_one_is_kept() {
        let Some(tar) = gnu_tar() else {
            eprintln!("skipped: no GNU tar on this host");
            return;
        };
        let tree = TempDir::new();
        fs::create_dir_all(tree.0.join("clients/claude")).unwrap();
        fs::write(tree.0.join("clients/claude/x"), "big").unwrap();
        let tag = tree.0.join("clients/CACHEDIR.TAG");
        fs::write(&tag, "Signature: 8a477f597d28d172789f06886806bc55\n").unwrap();
        fs::write(tree.0.join("profiles.json"), "{}").unwrap();
        let listed = || {
            let out = std::process::Command::new(tar)
                .args(["-cf", "-", "--exclude-caches-all", "-C"])
                .arg(&tree.0)
                .arg(".")
                .output()
                .unwrap();
            assert!(out.status.success());
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        // Names stand in the archive's headers.
        let marked = listed();
        assert!(marked.contains("profiles.json") && !marked.contains("clients"));
        fs::remove_file(tag).unwrap();
        assert!(listed().contains("clients/claude/x"));
    }
}
