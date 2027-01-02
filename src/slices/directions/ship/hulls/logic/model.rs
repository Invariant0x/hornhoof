use super::super::Dir;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const HULL_STATE_PATH: &str = "state/ship-hulls.json";
pub const DEFAULT_HULL_ID: &str = "keel";
pub const DEFAULT_HULL_VERSION: &str = "1.0.0";
pub const WORLD_ID: &str = "ship";
pub const MAX_EXTRA_MANIFESTS: usize = 32;
pub const MAX_MANIFEST_BYTES: u64 = 65_536;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HullManifest {
    pub id: String,
    pub version: String,
    pub world: String,
    pub built_in: bool,
    pub name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub localized_names: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InvalidManifestDiagnostic {
    pub file: String,
    pub reason_code: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedCatalog {
    pub hulls: Vec<HullManifest>,
    pub invalid_manifests: Vec<InvalidManifestDiagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HullBinding {
    pub hull_id: String,
    pub hull_version: String,
    pub hull_name: String,
    pub pinned_at_ms: u64,
    pub pinned_by: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HullRecord {
    pub revision: u64,
    #[serde(default)]
    pub binding: Option<HullBinding>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum IntegrityStatus {
    Unpinned,
    Matched,
    Missing,
    VersionMismatch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvaluatedIntegrity {
    pub status: IntegrityStatus,
    pub installed_version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHullManifest {
    id: String,
    version: String,
    world: String,
    name: String,
    #[serde(default)]
    localized_names: BTreeMap<String, String>,
}

pub fn built_in_keel() -> HullManifest {
    let mut localized_names = BTreeMap::new();
    localized_names.insert("en".to_string(), "Keel".to_string());
    localized_names.insert("ru".to_string(), "Киль".to_string());
    localized_names.insert("pt-BR".to_string(), "Keel".to_string());

    HullManifest {
        id: DEFAULT_HULL_ID.to_string(),
        version: DEFAULT_HULL_VERSION.to_string(),
        world: WORLD_ID.to_string(),
        built_in: true,
        name: "Keel".to_string(),
        localized_names,
    }
}

pub fn valid_hull_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if !(2..=32).contains(&bytes.len()) {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    if !bytes[bytes.len() - 1].is_ascii_lowercase() && !bytes[bytes.len() - 1].is_ascii_digit() {
        return false;
    }
    if id.contains("--") {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

pub fn valid_semver(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 {
        return false;
    }
    parts.iter().all(|part| {
        !part.is_empty()
            && part.len() <= 5
            && part.bytes().all(|b| b.is_ascii_digit())
            && !(part.len() > 1 && part.starts_with('0'))
            && part.parse::<u32>().is_ok()
    })
}

fn sanitize_localized_map(
    map: BTreeMap<String, String>,
    max_len: usize,
) -> BTreeMap<String, String> {
    map.into_iter()
        .filter(|(lang, _)| matches!(lang.as_str(), "en" | "ru" | "pt-BR"))
        .filter_map(|(lang, value)| {
            let trimmed = value.trim().to_string();
            if trimmed.is_empty() || trimmed.chars().count() > max_len {
                None
            } else {
                Some((lang, trimmed))
            }
        })
        .collect()
}

fn validate_raw_manifest(raw: RawHullManifest) -> Result<HullManifest, &'static str> {
    let id = raw.id.trim().to_string();
    if !valid_hull_id(&id) {
        return Err("invalid_id");
    }
    let version = raw.version.trim().to_string();
    if !valid_semver(&version) {
        return Err("invalid_version");
    }
    if raw.world.trim() != WORLD_ID {
        return Err("wrong_world");
    }
    let name = raw.name.trim().to_string();
    if !(2..=48).contains(&name.chars().count()) {
        return Err("invalid_name");
    }
    Ok(HullManifest {
        id,
        version,
        world: WORLD_ID.to_string(),
        built_in: false,
        name,
        localized_names: sanitize_localized_map(raw.localized_names, 48),
    })
}

/// Reads the manifests of one granted folder. The folder was opened without following a link, and so is each
/// file in it: a link is reported, never read through.
fn scan_manifest_dir(
    dir: &Dir,
    seen_ids: &mut BTreeSet<String>,
    extras: &mut Vec<HullManifest>,
    invalid: &mut Vec<InvalidManifestDiagnostic>,
) {
    let Ok(listing) = dir.list("") else {
        return;
    };
    let mut entries: Vec<String> = listing
        .into_iter()
        .filter_map(|entry| {
            let name = entry.name.into_string().ok()?;
            if !name.ends_with(".json") || name.starts_with('.') {
                return None;
            }
            Some(name)
        })
        .collect();
    entries.sort();

    for file in entries.into_iter().take(MAX_EXTRA_MANIFESTS) {
        let Ok(meta) = dir.stat(&file) else {
            invalid.push(InvalidManifestDiagnostic {
                file,
                reason_code: "unreadable".to_string(),
            });
            continue;
        };
        if !meta.is_file() {
            invalid.push(InvalidManifestDiagnostic {
                file,
                reason_code: "symlink_rejected".to_string(),
            });
            continue;
        }
        if meta.len > MAX_MANIFEST_BYTES {
            invalid.push(InvalidManifestDiagnostic {
                file,
                reason_code: "file_too_large".to_string(),
            });
            continue;
        }
        let Ok(bytes) = dir.read(&file) else {
            invalid.push(InvalidManifestDiagnostic {
                file,
                reason_code: "unreadable".to_string(),
            });
            continue;
        };
        let Ok(raw) = serde_json::from_slice::<RawHullManifest>(&bytes) else {
            invalid.push(InvalidManifestDiagnostic {
                file,
                reason_code: "invalid_json".to_string(),
            });
            continue;
        };
        match validate_raw_manifest(raw) {
            Ok(manifest) => {
                if !seen_ids.insert(manifest.id.clone()) {
                    invalid.push(InvalidManifestDiagnostic {
                        file,
                        reason_code: "duplicate_id".to_string(),
                    });
                    continue;
                }
                extras.push(manifest);
            }
            Err(reason) => {
                invalid.push(InvalidManifestDiagnostic {
                    file,
                    reason_code: reason.to_string(),
                });
            }
        }
    }
}

/// The catalog from the two granted folders: `local` (the data folder's `hulls`) and `extra`
/// (`HORNHOOF_HULLS_DIR`). A folder that is missing or refused adds nothing; the same folder is read once.
pub fn load_catalog(local: Option<&Dir>, extra: Option<&Dir>) -> LoadedCatalog {
    let keel = built_in_keel();
    let mut seen_ids = BTreeSet::new();
    seen_ids.insert(keel.id.clone());

    let mut extras = Vec::new();
    let mut invalid = Vec::new();

    if let Some(dir) = local {
        scan_manifest_dir(dir, &mut seen_ids, &mut extras, &mut invalid);
    }
    if let Some(dir) = extra
        && local.is_none_or(|local| local.path() != dir.path())
    {
        scan_manifest_dir(dir, &mut seen_ids, &mut extras, &mut invalid);
    }

    extras.sort_by(|a, b| a.id.cmp(&b.id));
    let mut hulls = Vec::with_capacity(1 + extras.len());
    hulls.push(keel);
    hulls.extend(extras);

    LoadedCatalog {
        hulls,
        invalid_manifests: invalid,
    }
}

pub fn evaluate_integrity(
    catalog: &LoadedCatalog,
    binding: Option<&HullBinding>,
) -> EvaluatedIntegrity {
    let Some(binding) = binding else {
        return EvaluatedIntegrity {
            status: IntegrityStatus::Unpinned,
            installed_version: None,
        };
    };
    let Some(installed) = catalog.hulls.iter().find(|h| h.id == binding.hull_id) else {
        return EvaluatedIntegrity {
            status: IntegrityStatus::Missing,
            installed_version: None,
        };
    };
    if installed.version != binding.hull_version {
        return EvaluatedIntegrity {
            status: IntegrityStatus::VersionMismatch,
            installed_version: Some(installed.version.clone()),
        };
    }
    EvaluatedIntegrity {
        status: IntegrityStatus::Matched,
        installed_version: Some(installed.version.clone()),
    }
}

pub fn binding_from_manifest(
    manifest: &HullManifest,
    pinned_at_ms: u64,
    pinned_by: String,
) -> HullBinding {
    HullBinding {
        hull_id: manifest.id.clone(),
        hull_version: manifest.version.clone(),
        hull_name: manifest.name.clone(),
        pinned_at_ms,
        pinned_by,
    }
}

pub fn catalog_payload(catalog: &LoadedCatalog) -> Value {
    json!({
        "hulls": catalog.hulls,
        "requiresChoice": catalog.hulls.len() > 1,
        "defaultHullId": DEFAULT_HULL_ID,
        "invalidManifests": catalog.invalid_manifests,
    })
}

pub fn state_payload(catalog: &LoadedCatalog, record: &HullRecord) -> Value {
    let integrity = evaluate_integrity(catalog, record.binding.as_ref());
    json!({
        "revision": record.revision,
        "status": integrity.status,
        "binding": record.binding,
        "installedVersion": integrity.installed_version,
        "hulls": catalog.hulls,
        "requiresChoice": catalog.hulls.len() > 1,
        "defaultHullId": DEFAULT_HULL_ID,
        "invalidManifests": catalog.invalid_manifests,
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::TempDir;
    use super::*;

    /// A data folder of its own for one test, removed when the test ends.
    fn data() -> TempDir {
        super::super::super::resources()
            .temp("hulls-model")
            .unwrap()
    }

    /// The data folder's `hulls`, as the `local` grant opens it: nothing when it is missing.
    fn local(data: &Dir) -> Option<Dir> {
        data.sub("hulls").ok()
    }

    fn put(data: &Dir, file: &str, text: &str) {
        data.create_dir_all("hulls", 0o700).unwrap();
        data.write(format!("hulls/{file}"), text.as_bytes(), 0o600)
            .unwrap();
    }

    fn meridian_json(version: &str) -> String {
        json!({
            "id": "meridian",
            "version": version,
            "world": "ship",
            "name": "Meridian",
            "localizedNames": { "en": "Meridian", "ru": "Меридиан", "pt-BR": "Meridiano" },
            "summary": "Long-range survey hull with dual aft airlocks.",
            "localizedSummaries": {
                "en": "Long-range survey hull with dual aft airlocks.",
                "ru": "Дальний исследовательский корпус с двумя кормовыми шлюзами.",
                "pt-BR": "Casco de reconhecimento de longo alcance com duas comportas de popa."
            },
            "starterModule": {
                "id": 1,
                "code": "01-M",
                "name": "Survey Bridge",
                "dimensionsMeters": { "width": 12.4, "depth": 5.1 }
            },
            "ports": [
                { "id": "port-left", "side": "port", "label": "Port survey airlock" },
                { "id": "port-starboard", "side": "starboard", "label": "Starboard airlock" },
                { "id": "port-aft-a", "side": "aft", "label": "Aft port airlock" },
                { "id": "port-aft-b", "side": "aft", "label": "Aft starboard airlock" }
            ],
            "places": [
                { "id": "bridge-console", "kind": "workstation", "count": 2, "label": "Dual helm & scan consoles" },
                { "id": "survey-bunks", "kind": "rest", "count": 2, "label": "Survey berths" },
                { "id": "compact-galley", "kind": "galley", "count": 1, "label": "Compact galley" }
            ],
            "maxModules": 28
        })
        .to_string()
    }

    #[test]
    fn default_shipment_has_only_keel_and_skips_choice() {
        let dir = data();
        let catalog = load_catalog(local(&dir).as_ref(), None);
        assert_eq!(catalog.hulls.len(), 1);
        assert_eq!(catalog.hulls[0].id, "keel");
        assert_eq!(catalog.hulls[0].version, "1.0.0");
        assert!(catalog.hulls[0].built_in);
        assert!(catalog.invalid_manifests.is_empty());
        assert!(!dir.exists("hulls"), "read must not create hulls dir");
    }

    #[test]
    fn adding_valid_test_hull_enables_choice_and_rejects_bad_manifests() {
        let dir = data();
        put(&dir, "meridian.json", &meridian_json("1.0.0"));
        put(
            &dir,
            "duplicate-keel.json",
            &meridian_json("1.0.0").replace("\"meridian\"", "\"keel\""),
        );
        put(
            &dir,
            "wrong-world.json",
            &meridian_json("1.0.0")
                .replace("\"meridian\"", "\"neon-tower\"")
                .replace("\"ship\"", "\"neon\""),
        );
        put(&dir, "broken.json", "{not-json");

        let catalog = load_catalog(local(&dir).as_ref(), None);
        assert_eq!(catalog.hulls.len(), 2);
        assert_eq!(catalog.hulls[0].id, "keel");
        assert_eq!(catalog.hulls[1].id, "meridian");
        assert_eq!(catalog.invalid_manifests.len(), 3);
        assert!(
            catalog
                .invalid_manifests
                .iter()
                .any(|d| d.file == "duplicate-keel.json" && d.reason_code == "duplicate_id")
        );
        assert!(
            catalog
                .invalid_manifests
                .iter()
                .any(|d| d.file == "wrong-world.json" && d.reason_code == "wrong_world")
        );
        assert!(
            catalog
                .invalid_manifests
                .iter()
                .any(|d| d.file == "broken.json" && d.reason_code == "invalid_json")
        );
    }

    #[test]
    fn missing_and_mismatched_hull_never_silently_substitutes_keel() {
        let dir = data();
        put(&dir, "meridian.json", &meridian_json("1.0.0"));

        let catalog_with_meridian = load_catalog(local(&dir).as_ref(), None);
        let meridian = catalog_with_meridian
            .hulls
            .iter()
            .find(|h| h.id == "meridian")
            .unwrap();
        let binding = binding_from_manifest(meridian, 1_700_000_000_000, "Captain".to_string());

        // Matched when manifest matches pinned id + version.
        let matched = evaluate_integrity(&catalog_with_meridian, Some(&binding));
        assert_eq!(matched.status, IntegrityStatus::Matched);
        assert_eq!(matched.installed_version.as_deref(), Some("1.0.0"));

        // Version changed on disk -> version-mismatch, NEVER silently falls back or upgrades.
        put(&dir, "meridian.json", &meridian_json("2.0.0"));
        let catalog_v2 = load_catalog(local(&dir).as_ref(), None);
        let mismatch = evaluate_integrity(&catalog_v2, Some(&binding));
        assert_eq!(mismatch.status, IntegrityStatus::VersionMismatch);
        assert_eq!(mismatch.installed_version.as_deref(), Some("2.0.0"));

        // Manifest removed -> missing, NEVER silently substitutes keel!
        dir.remove_file("hulls/meridian.json").unwrap();
        let catalog_missing = load_catalog(local(&dir).as_ref(), None);
        assert_eq!(catalog_missing.hulls.len(), 1);
        assert_eq!(catalog_missing.hulls[0].id, "keel");
        let missing = evaluate_integrity(&catalog_missing, Some(&binding));
        assert_eq!(missing.status, IntegrityStatus::Missing);
        assert!(missing.installed_version.is_none());
    }
}
