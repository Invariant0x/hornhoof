//! Verified backup and restore of Hornhoof Docker volumes.
//! Archives stream directly between the verified Hornhoof image and host files
//! with SHA-256 integrity checks and owner-only permissions.

use crate::docker::{self, Docker, LABEL};
use crate::integrity;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MANIFEST_FILE: &str = "backup.json";
pub const DATA_ARCHIVE: &str = "data.tar";
pub const PRIVATE_ARCHIVE: &str = "private.tar";
const BACKUP_FORMAT: u32 = 1;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const KEEP_AUTO_BACKUPS: usize = 3;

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

pub fn default_backup_root(instance: &str) -> crate::Result<PathBuf> {
    Ok(crate::host_os::app_data_dir()?
        .join("backups")
        .join(instance))
}

fn ensure_backup_root(instance: &str) -> crate::Result<PathBuf> {
    let base = crate::host_os::app_data_dir()?;
    let backups = base.join("backups");
    create_private_dir(&backups)?;
    let root = backups.join(instance);
    create_private_dir(&root)?;
    Ok(root)
}

pub fn allocate_backup_dir(instance: &str, prefix: &str) -> crate::Result<PathBuf> {
    let root = ensure_backup_root(instance)?;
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

fn export_volume(
    d: &dyn Docker,
    image_id: &str,
    volume: &str,
    dest: &Path,
) -> crate::Result<(String, u64)> {
    let tmp = dest.with_extension("tar.tmp");
    let _ = fs::remove_file(&tmp);
    let file = create_private_file(&tmp)?;
    let sync_handle = file
        .try_clone()
        .map_err(|e| format!("Cannot duplicate handle for {}: {e}", tmp.display()))?;
    let mount = format!("{volume}:/volume:ro");
    let args = [
        "run",
        "--pull",
        "never",
        "--rm",
        "--network",
        "none",
        "--read-only",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--label",
        LABEL,
        "-v",
        &mount,
        "--entrypoint",
        "/bin/tar",
        image_id,
        "-cf",
        "-",
        "-C",
        "/volume",
        ".",
    ];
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

const RESTORE_SCRIPT: &str = r#"set -eu
stage="/volume/.hh-restore-stage.$$"
trap 'rm -rf -- "$stage"' EXIT
rm -rf -- "$stage"
mkdir -p -- "$stage"
tar -xf - -C "$stage"
find /volume -mindepth 1 -maxdepth 1 ! -name ".hh-restore-stage.$$" -exec rm -rf -- {} +
find "$stage" -mindepth 1 -maxdepth 1 -exec mv -f -- {} /volume/ \;
rmdir -- "$stage" 2>/dev/null || true"#;

fn import_volume(d: &dyn Docker, image_id: &str, volume: &str, src: &Path) -> crate::Result<()> {
    let file = File::open(src).map_err(|e| format!("Cannot open {}: {e}", src.display()))?;
    let mount = format!("{volume}:/volume");
    // Stage extraction into a temporary directory inside /volume so existing data
    // is never deleted if tar extraction fails (e.g. ENOSPC or truncated stream).
    let args = [
        "run",
        "--pull",
        "never",
        "--rm",
        "-i",
        "--network",
        "none",
        "--read-only",
        "--tmpfs",
        "/tmp:rw,nosuid,nodev,noexec,size=16m",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--label",
        LABEL,
        "-v",
        &mount,
        "--entrypoint",
        "/bin/sh",
        image_id,
        "-c",
        RESTORE_SCRIPT,
    ];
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

    if target_dir.join(MANIFEST_FILE).exists() {
        return Err(format!(
            "Backup directory {} already contains {MANIFEST_FILE}. Choose a new directory.",
            target_dir.display()
        ));
    }
    create_private_dir(target_dir)?;

    let data_path = target_dir.join(DATA_ARCHIVE);
    let (data_sha256, data_bytes) = export_volume(d, image_id, &data_volume, &data_path)?;

    let private_path = target_dir.join(PRIVATE_ARCHIVE);
    let (private_sha256, private_bytes) = if has_private {
        match export_volume(d, image_id, &private_volume, &private_path) {
            Ok((hash, len)) => (Some(hash), len),
            Err(e) => {
                let _ = fs::remove_file(&data_path);
                return Err(e);
            }
        }
    } else {
        let _ = fs::remove_file(&private_path);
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

    if let Err(e) = write_backup_manifest(target_dir, &manifest) {
        let _ = fs::remove_file(&data_path);
        if has_private {
            let _ = fs::remove_file(&private_path);
        }
        return Err(e);
    }

    Ok(manifest)
}

fn write_backup_manifest(target_dir: &Path, manifest: &BackupManifest) -> crate::Result<()> {
    let tmp_manifest = target_dir.join(".backup.json.tmp");
    let _ = fs::remove_file(&tmp_manifest);
    let body = serde_json::to_vec_pretty(manifest)
        .map_err(|e| format!("Cannot serialize backup manifest: {e}"))?;
    let write_res = (|| -> crate::Result<()> {
        let mut file = create_private_file(&tmp_manifest)?;
        file.write_all(&body)
            .and_then(|_| file.sync_all())
            .map_err(|e| format!("Cannot write backup manifest: {e}"))?;
        drop(file);
        fs::rename(&tmp_manifest, target_dir.join(MANIFEST_FILE))
            .map_err(|e| format!("Cannot finalize backup manifest: {e}"))
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_manifest);
    }
    write_res
}

/// Validate manifest structure, instance binding, regular files (no symlinks),
/// and SHA-256 checksums before touching any Docker resource.
pub fn verify_backup(dir: &Path, expected_instance: &str) -> crate::Result<BackupManifest> {
    let manifest_path = dir.join(MANIFEST_FILE);
    let meta = fs::symlink_metadata(&manifest_path)
        .map_err(|e| format!("Cannot access {}: {e}", manifest_path.display()))?;
    if !meta.is_file() {
        return Err(format!("{MANIFEST_FILE} must be a regular file."));
    }
    let file = File::open(&manifest_path)
        .map_err(|e| format!("Cannot open {}: {e}", manifest_path.display()))?;
    let mut raw = Vec::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("Cannot read {MANIFEST_FILE}: {e}"))?;
    if raw.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(format!("{MANIFEST_FILE} is too large."));
    }
    let manifest: BackupManifest =
        serde_json::from_slice(&raw).map_err(|e| format!("Invalid {MANIFEST_FILE}: {e}"))?;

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
    if !integrity::is_hex64(&manifest.data_sha256) {
        return Err("Invalid data_sha256 in backup.json.".into());
    }
    let data_path = dir.join(DATA_ARCHIVE);
    let (actual_data_sha, actual_data_bytes) =
        integrity::hash_regular_file(&data_path, DATA_ARCHIVE)?;
    if actual_data_bytes != manifest.data_bytes
        || !actual_data_sha.eq_ignore_ascii_case(&manifest.data_sha256)
    {
        return Err("Backup data.tar checksum mismatch. Restore aborted.".into());
    }

    if let Some(expected_priv) = manifest.private_sha256.as_deref() {
        if !integrity::is_hex64(expected_priv) {
            return Err("Invalid private_sha256 in backup.json.".into());
        }
        let priv_path = dir.join(PRIVATE_ARCHIVE);
        let (actual_priv_sha, actual_priv_bytes) =
            integrity::hash_regular_file(&priv_path, PRIVATE_ARCHIVE)?;
        if actual_priv_bytes != manifest.private_bytes
            || !actual_priv_sha.eq_ignore_ascii_case(expected_priv)
        {
            return Err("Backup private.tar checksum mismatch. Restore aborted.".into());
        }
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
) -> crate::Result<BackupManifest> {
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
    Ok(manifest)
}

fn parse_auto_backup_key(name: &str, prefix: &str) -> Option<(u64, u32, String)> {
    let rest = name.strip_prefix(prefix)?;
    let (ts_s, seq_s) = rest.rsplit_once('-')?;
    let ts = ts_s.parse::<u64>().ok()?;
    let seq = seq_s.parse::<u32>().ok()?;
    Some((ts, seq, name.to_string()))
}

/// Keep only the newest automatic snapshots matching `<prefix><unix>-<seq>` inside `root`.
/// Manual backups (even if starting with the same prefix) and symlinks are never removed.
pub fn prune_auto_backups(root: &Path, prefix: &str, keep: usize) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut dirs: Vec<((u64, u32, String), PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let key = parse_auto_backup_key(&name, prefix)?;
            let path = e.path();
            // Never follow symlinks when pruning backup directories.
            let is_real_dir = fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
            is_real_dir.then_some((key, path))
        })
        .collect();
    if dirs.len() <= keep {
        return;
    }
    // Sort numerically descending by (unix_ts, seq) so multi-digit sequences
    // (e.g. -10 vs -9) always preserve the newest snapshots.
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in dirs.into_iter().skip(keep) {
        let _ = fs::remove_dir_all(path);
    }
}

pub fn prune_pre_restore_backups(instance: &str) {
    if let Ok(root) = default_backup_root(instance) {
        prune_auto_backups(&root, "pre-restore-", KEEP_AUTO_BACKUPS);
    }
}

pub fn create_auto_pre_update(
    d: &dyn Docker,
    image_id: &str,
    instance: &str,
) -> crate::Result<PathBuf> {
    // Verify backup parent directories are NOT symlinks BEFORE any read_dir / pruning.
    let root = ensure_backup_root(instance)?;
    // Prune excess old automatic snapshots BEFORE allocating a new archive so peak disk
    // usage stays bounded at KEEP_AUTO_BACKUPS instead of spiking to KEEP_AUTO_BACKUPS + 1.
    prune_auto_backups(&root, "pre-update-", KEEP_AUTO_BACKUPS.saturating_sub(1));
    let dir = allocate_backup_dir(instance, "pre-update")?;
    if let Err(e) = create_in_dir(d, image_id, instance, &dir) {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    prune_auto_backups(&root, "pre-update-", KEEP_AUTO_BACKUPS);
    Ok(dir)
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
        prune_auto_backups(&t.0, "pre-update-", 2);
        assert!(!t.0.join("pre-update-100-0").exists());
        assert!(!t.0.join("pre-update-200-0").exists());
        assert!(t.0.join("pre-update-300-0").exists());
        assert!(t.0.join("pre-update-400-0").exists());
        assert!(t.0.join("pre-update-before-migration").exists());
        assert!(t.0.join("manual-keep").exists());

        prune_auto_backups(&t.0, "pre-restore-", 2);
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

        let script = RESTORE_SCRIPT.replace("/volume", vol.to_str().unwrap());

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

        // Negative (PROBE_B_RO_DIR): if removing an entry in /volume fails (0555 dir with child),
        // EXIT trap must still clean up .hh-restore-stage.<pid> so no staging archive leaks.
        use std::os::unix::fs::PermissionsExt;
        let ro_dir = vol.join("ro-dir");
        fs::create_dir_all(&ro_dir).unwrap();
        fs::write(ro_dir.join("locked.txt"), "x").unwrap();
        fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o555)).unwrap();
        let mut fail_ro = Command::new("/bin/sh")
            .args(["-c", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        fail_ro
            .stdin
            .take()
            .unwrap()
            .write_all(&tar_out.stdout)
            .unwrap();
        let ro_status = fail_ro.wait().unwrap();
        // Restore writable perms before assertions/cleanup.
        let _ = fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o755));
        assert!(!ro_status.success());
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
}
