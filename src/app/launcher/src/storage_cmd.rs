//! Storage ownership, quota, usage, and backup footprint inspection for an instance (I3).

use crate::backup;
use crate::docker::{self, Docker, LABEL};
use crate::lifecycle;
use std::path::Path;

const MIB: f64 = 1_048_576.0;
const GIB: f64 = 1_073_741_824.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageReport {
    pub instance: String,
    pub container_exists: bool,
    pub data_volume: String,
    pub private_volume: String,
    pub data_exists: bool,
    pub private_exists: bool,
    pub quota_bytes: Option<u64>,
    pub data_bytes: u64,
    pub private_bytes: u64,
    pub backup_bytes: u64,
    pub kits_bytes: u64,
    pub pressure: &'static str,
}

/// After a good installation the unpacked kit it ran from is the only one kept, without the image archive,
/// which Docker has loaded: an installer unpacks its own again whenever it is run. A launcher that runs from elsewhere touches nothing, and what cannot be removed
/// (Windows keeps a running program) stays.
pub fn drop_other_kits(kits: &Path, root: &Path) {
    let own = root.parent().and_then(|kit| kit.canonicalize().ok());
    let (Ok(kits), Some(own)) = (kits.canonicalize(), own) else {
        return;
    };
    if own.parent() != Some(&kits) {
        return;
    }
    let _ = std::fs::remove_file(root.join(crate::integrity::IMAGE_FILE));
    drop_kits(&kits, Some(&own));
}

/// The mark of a kit, held shared by a launcher for as long as it runs from it: nothing takes that kit away.
pub fn hold_kit(root: &Path) -> Option<std::fs::File> {
    let mark = std::fs::File::open(root.parent()?.join(".complete")).ok()?;
    mark.try_lock_shared().ok()?;
    Some(mark)
}

/// Every unpacked kit but `keep` that no launcher holds: up to several installations share the folder.
pub fn drop_kits(kits: &Path, keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(kits) else {
        return;
    };
    for entry in entries.flatten() {
        let (kit, name) = (entry.path(), entry.file_name());
        let unpacked = name
            .to_str()
            .is_some_and(|n| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit()));
        if unpacked && Some(kit.as_path()) != keep && entry.file_type().is_ok_and(|t| t.is_dir()) {
            let mark = std::fs::File::open(kit.join(".complete")).ok();
            if mark.as_ref().is_some_and(|mark| mark.try_lock().is_err()) {
                continue;
            }
            // The mark first: a copy that goes only in part is unpacked anew.
            let _ = std::fs::remove_file(kit.join(".complete"));
            let _ = std::fs::remove_dir_all(&kit);
        }
    }
}

/// Read the one named variable of an owned container without leaking other env vars.
pub fn container_variable(d: &dyn Docker, container: &str, name: &str) -> Option<String> {
    let format = format!(
        r#"{{{{range .Config.Env}}}}{{{{if eq (index (split . "=") 0) "{name}"}}}}{{{{println .}}}}{{{{end}}}}{{{{end}}}}"#
    );
    let out = docker::exec(d, &["container", "inspect", "--format", &format, container]).ok()?;
    out.lines()
        .find_map(|l| l.trim().strip_prefix(name)?.strip_prefix('='))
        .map(str::to_owned)
}

/// Read `APP_DATA_QUOTA_BYTES` directly from an owned container.
pub fn container_quota_bytes(d: &dyn Docker, container: &str) -> Option<u64> {
    container_variable(d, container, "APP_DATA_QUOTA_BYTES")?
        .parse()
        .ok()
}

pub fn classify_pressure(quota_bytes: Option<u64>, used_bytes: u64) -> &'static str {
    let Some(quota) = quota_bytes else {
        return "unknown";
    };
    app_core::storage_pressure::classify_usage(quota, used_bytes)
}

fn parse_du_volumes(
    out: &str,
    data_volume: Option<&str>,
    private_volume: Option<&str>,
) -> crate::Result<(u64, u64)> {
    let mut data_bytes: Option<u64> = None;
    let mut private_bytes: Option<u64> = None;
    for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let mut parts = line.split_whitespace();
        let bytes = parts
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| "Invalid size reported for Hornhoof volume.".to_string())?;
        let target = parts
            .next()
            .ok_or_else(|| "Invalid size reported for Hornhoof volume.".to_string())?;
        if parts.next().is_some() {
            return Err("Unexpected trailing tokens in volume size output.".to_string());
        }
        match target {
            "/vol-data" => {
                if data_bytes.replace(bytes).is_some() {
                    return Err("Duplicate size entry reported for data volume.".to_string());
                }
            }
            "/vol-private" => {
                if private_bytes.replace(bytes).is_some() {
                    return Err("Duplicate size entry reported for private volume.".to_string());
                }
            }
            _ => {}
        }
    }
    let db = match data_volume {
        Some(vol) => data_bytes.ok_or_else(|| format!("Cannot read size of volume {vol}."))?,
        None => 0,
    };
    let pb = match private_volume {
        Some(vol) => private_bytes.ok_or_else(|| format!("Cannot read size of volume {vol}."))?,
        None => 0,
    };
    Ok((db, pb))
}

fn measure_volumes_bytes(
    d: &dyn Docker,
    image_id: &str,
    data_volume: Option<&str>,
    private_volume: Option<&str>,
) -> crate::Result<(u64, u64)> {
    let mut args = vec![
        "run".to_string(),
        "--pull".to_string(),
        "never".to_string(),
        "--rm".to_string(),
        "--network".to_string(),
        "none".to_string(),
        "--read-only".to_string(),
        "--cap-drop".to_string(),
        "ALL".to_string(),
        "--security-opt".to_string(),
        "no-new-privileges".to_string(),
        "--label".to_string(),
        LABEL.to_string(),
        "--entrypoint".to_string(),
        "du".to_string(),
    ];
    let mut targets = Vec::new();
    if let Some(v) = data_volume {
        args.push("-v".to_string());
        args.push(format!("{v}:/vol-data:ro"));
        targets.push("/vol-data");
    }
    if let Some(v) = private_volume {
        args.push("-v".to_string());
        args.push(format!("{v}:/vol-private:ro"));
        targets.push("/vol-private");
    }
    if targets.is_empty() {
        return Ok((0, 0));
    }
    args.push(image_id.to_string());
    args.push("-sb".to_string());
    for t in &targets {
        args.push((*t).to_string());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = docker::exec(d, &refs)?;
    parse_du_volumes(&out, data_volume, private_volume)
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            total = total.saturating_add(dir_size_bytes(&entry.path()));
        }
    }
    total
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GiB ({} B)", bytes as f64 / GIB, bytes)
    } else if bytes >= 1024 * 1024 {
        format!("{:.2} MiB ({} B)", bytes as f64 / MIB, bytes)
    } else {
        format!("{bytes} B")
    }
}

pub fn inspect_instance(d: &dyn Docker, root: &Path) -> crate::Result<StorageReport> {
    let container = docker::instance();
    let data_volume = format!("{container}-data");
    let private_volume = format!("{data_volume}-private");

    // Verify ownership labels first — refuses foreign volumes with clear error.
    let data_exists = docker::owned(d, "volume", &data_volume)?;
    let private_exists = docker::owned(d, "volume", &private_volume)?;
    let container_exists = docker::owned(d, "container", container)?;

    let quota_bytes = if container_exists {
        container_quota_bytes(d, container)
    } else {
        None
    };

    let (data_bytes, private_bytes) = if data_exists || private_exists {
        let image_id = lifecycle::resolve_verified_image(d, root)?;
        measure_volumes_bytes(
            d,
            &image_id,
            data_exists.then_some(data_volume.as_str()),
            private_exists.then_some(private_volume.as_str()),
        )?
    } else {
        (0, 0)
    };

    let backup_bytes = backup::default_backup_root(container)
        .map(|p| dir_size_bytes(&p))
        .unwrap_or(0);
    let kits_bytes = crate::host_os::app_data_dir()
        .map(|p| dir_size_bytes(&p.join("kits")))
        .unwrap_or(0);
    let total_used = data_bytes.saturating_add(private_bytes);
    let pressure = classify_pressure(quota_bytes, total_used);

    Ok(StorageReport {
        instance: container.to_string(),
        container_exists,
        data_volume,
        private_volume,
        data_exists,
        private_exists,
        quota_bytes,
        data_bytes,
        private_bytes,
        backup_bytes,
        kits_bytes,
        pressure,
    })
}

pub fn format_report(r: &StorageReport) -> String {
    let total = r.data_bytes.saturating_add(r.private_bytes);
    let quota_line = match r.quota_bytes {
        Some(q) => {
            let avail = q.saturating_sub(total);
            format!(
                "Managed quota: {} · Available headroom: {} · Pressure: {}",
                format_bytes(q),
                format_bytes(avail),
                r.pressure
            )
        }
        None if !r.container_exists => format!(
            "Managed quota: not configured (container absent) · Pressure: {}",
            r.pressure
        ),
        None => format!(
            "Managed quota: not configured (APP_DATA_QUOTA_BYTES missing or inspect unavailable) · Pressure: {}",
            r.pressure
        ),
    };
    format!(
        "Instance: {}\n  Data volume ({}): {} ({})\n  Private volume ({}): {} ({})\n  Total managed usage: {}\n  {}\n  Local host backups: {}\n  Local unpacked kits: {}\n  Scope: Managed app quota enforces data + private writes atomically; du -sb includes directory entries and excludes the runtime atomic-write reserve. Docker images, virtual disk, host backups, and unpacked kits use space separately.",
        r.instance,
        r.data_volume,
        if r.data_exists { "owned" } else { "absent" },
        format_bytes(r.data_bytes),
        r.private_volume,
        if r.private_exists { "owned" } else { "absent" },
        format_bytes(r.private_bytes),
        format_bytes(total),
        quota_line,
        format_bytes(r.backup_bytes),
        format_bytes(r.kits_bytes),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_kit_the_launcher_runs_from_is_kept() {
        let base = std::env::temp_dir().join(format!("hornhoof-one-kit-{}", std::process::id()));
        let kits = base.join("kits");
        let [own, old] = ["a", "b"].map(|c| kits.join(c.repeat(64)));
        let other = kits.join("mine");
        for kit in [&own, &old, &other] {
            std::fs::create_dir_all(kit.join("top")).unwrap();
        }
        // Run from elsewhere, nothing goes.
        drop_other_kits(&kits, &other.join("top").join("bin"));
        assert!(old.exists());
        let archive = own.join("top").join(crate::integrity::IMAGE_FILE);
        std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
        std::fs::write(&archive, "loaded").unwrap();
        // Another installation's launcher runs from the old one: it stays.
        std::fs::write(old.join(".complete"), "").unwrap();
        let held = hold_kit(&old.join("top"));
        assert!(held.is_some());
        drop_other_kits(&kits, &own.join("top"));
        assert!(old.exists());
        drop(held);
        drop_other_kits(&kits, &own.join("top"));
        assert!(own.exists() && other.exists() && !old.exists());
        assert!(!archive.exists(), "Docker has it");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn pressure_classification_matches_platform_thresholds_without_overflow() {
        assert_eq!(classify_pressure(None, 0), "unknown");
        assert_eq!(classify_pressure(Some(0), 0), "critical");
        assert_eq!(classify_pressure(Some(100), 84), "ok");
        assert_eq!(classify_pressure(Some(100), 85), "warning");
        assert_eq!(classify_pressure(Some(100), 94), "warning");
        assert_eq!(classify_pressure(Some(100), 95), "critical");
        assert_eq!(classify_pressure(Some(100), 120), "critical");
        assert_eq!(classify_pressure(Some(u64::MAX), u64::MAX), "critical");
    }

    #[test]
    fn format_report_discloses_managed_quota_scope_clearly() {
        let rep = StorageReport {
            instance: "hornhoof-keel".into(),
            container_exists: true,
            data_volume: "hornhoof-keel-data".into(),
            private_volume: "hornhoof-keel-data-private".into(),
            data_exists: true,
            private_exists: true,
            quota_bytes: Some(20u64 << 30),
            data_bytes: 12 * 1024 * 1024,
            private_bytes: 4096,
            backup_bytes: 2 * 1024 * 1024,
            kits_bytes: 4 * 1024 * 1024,
            pressure: "ok",
        };
        let text = format_report(&rep);
        assert!(text.contains("hornhoof-keel-data"));
        assert!(text.contains("hornhoof-keel-data-private"));
        assert!(text.contains("Local unpacked kits:"));
        assert!(text.contains("Pressure: ok"));
        assert!(text.contains(
            "Docker images, virtual disk, host backups, and unpacked kits use space separately"
        ));

        let missing_env = StorageReport {
            quota_bytes: None,
            pressure: "unknown",
            ..rep
        };
        assert!(format_report(&missing_env).contains("APP_DATA_QUOTA_BYTES missing"));
    }

    #[test]
    fn parse_du_volumes_requires_every_requested_volume_entry() {
        // Positive: both requested volumes parsed accurately.
        let (d, p) = parse_du_volumes(
            "12345\t/vol-data\n678\t/vol-private\n",
            Some("hornhoof-keel-data"),
            Some("hornhoof-keel-data-private"),
        )
        .unwrap();
        assert_eq!((d, p), (12345, 678));

        // Negative: empty or partial output must error rather than silently returning 0.
        assert!(parse_du_volumes("", Some("hornhoof-keel-data"), None).is_err());
        assert!(
            parse_du_volumes(
                "12345\t/vol-data\n",
                Some("hornhoof-keel-data"),
                Some("hornhoof-keel-data-private"),
            )
            .is_err()
        );
        assert!(parse_du_volumes("99\t/other\n", Some("hornhoof-keel-data"), None).is_err());
        // Duplicate volume entries and trailing garbage tokens must also fail closed.
        assert!(
            parse_du_volumes(
                "10\t/vol-data\n20\t/vol-data\n",
                Some("hornhoof-keel-data"),
                None,
            )
            .is_err()
        );
        assert!(
            parse_du_volumes("10\t/vol-data extra\n", Some("hornhoof-keel-data"), None).is_err()
        );
    }
}
