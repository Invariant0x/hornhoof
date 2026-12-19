use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const HULL_STATE_PATH: &str = "state/ship-hull.json";
pub const DEFAULT_HULL_ID: &str = "keel";
pub const DEFAULT_HULL_VERSION: &str = "1.0.0";
pub const WORLD_ID: &str = "ship";
pub const MAX_EXTRA_MANIFESTS: usize = 32;
pub const MAX_MANIFEST_BYTES: u64 = 65_536;
pub const MAX_HISTORY: usize = 40;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModuleDimensions {
    pub width: f64,
    pub depth: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StarterModuleSpec {
    pub id: u8,
    pub code: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimensions_meters: Option<ModuleDimensions>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HullPortSpec {
    pub id: String,
    pub side: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HullPlaceSpec {
    pub id: String,
    pub kind: String,
    pub count: u8,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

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
    pub summary: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub localized_summaries: BTreeMap<String, String>,
    pub starter_module: StarterModuleSpec,
    pub ports: Vec<HullPortSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bow_note_key: Option<String>,
    pub places: Vec<HullPlaceSpec>,
    pub max_modules: u8,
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
    pub starter_module_code: String,
    pub port_count: usize,
    pub place_count: usize,
    pub pinned_at_ms: u64,
    pub pinned_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HullEvent {
    pub id: String,
    pub kind: String,
    pub at_ms: u64,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HullRecord {
    pub revision: u64,
    #[serde(default)]
    pub binding: Option<HullBinding>,
    #[serde(default)]
    pub history: Vec<HullEvent>,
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
    pub active_hull: Option<HullManifest>,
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
    #[serde(default)]
    summary: String,
    #[serde(default)]
    localized_summaries: BTreeMap<String, String>,
    starter_module: StarterModuleSpec,
    ports: Vec<HullPortSpec>,
    #[serde(default)]
    bow_note_key: Option<String>,
    places: Vec<HullPlaceSpec>,
    max_modules: u8,
}

pub fn built_in_keel() -> HullManifest {
    let mut localized_names = BTreeMap::new();
    localized_names.insert("en".to_string(), "Keel".to_string());
    localized_names.insert("ru".to_string(), "Киль".to_string());
    localized_names.insert("pt-BR".to_string(), "Keel".to_string());

    let mut localized_summaries = BTreeMap::new();
    localized_summaries.insert(
        "en".to_string(),
        "Expedition starter hull with Pilot Cabin 01, three docking airlocks, an open glass bow, and expansion up to 26 modules.".to_string(),
    );
    localized_summaries.insert(
        "ru".to_string(),
        "Стартовый экспедиционный корпус с пилотной кабиной 01, тремя стыковочными шлюзами, открытым стеклянным носом и расширением до 26 отсеков.".to_string(),
    );
    localized_summaries.insert(
        "pt-BR".to_string(),
        "Casco inicial de expedição com Cabine Piloto 01, três comportas de acoplagem, proa envidraçada livre e expansão até 26 módulos.".to_string(),
    );

    HullManifest {
        id: DEFAULT_HULL_ID.to_string(),
        version: DEFAULT_HULL_VERSION.to_string(),
        world: WORLD_ID.to_string(),
        built_in: true,
        name: "Keel".to_string(),
        localized_names,
        summary: localized_summaries["en"].clone(),
        localized_summaries,
        starter_module: StarterModuleSpec {
            id: 1,
            code: "01".to_string(),
            name: "Pilot Cabin".to_string(),
            key: Some("pilot-cabin".to_string()),
            dimensions_meters: Some(ModuleDimensions {
                width: 11.89,
                depth: 4.54,
            }),
        },
        ports: vec![
            HullPortSpec {
                id: "port-left".to_string(),
                side: "port".to_string(),
                label: "Port airlock".to_string(),
                key: Some("port-airlock".to_string()),
            },
            HullPortSpec {
                id: "port-starboard".to_string(),
                side: "starboard".to_string(),
                label: "Starboard airlock".to_string(),
                key: Some("starboard-airlock".to_string()),
            },
            HullPortSpec {
                id: "port-aft".to_string(),
                side: "aft".to_string(),
                label: "Aft corridor airlock".to_string(),
                key: Some("aft-airlock".to_string()),
            },
        ],
        bow_note_key: Some("open-glass-bow".to_string()),
        places: vec![
            HullPlaceSpec {
                id: "helm-console".to_string(),
                kind: "workstation".to_string(),
                count: 1,
                label: "Shared helm console".to_string(),
                key: Some("shared-helm-console".to_string()),
            },
            HullPlaceSpec {
                id: "rest-berths".to_string(),
                kind: "rest".to_string(),
                count: 2,
                label: "Crew rest berths".to_string(),
                key: Some("rest-bunks-mats".to_string()),
            },
            HullPlaceSpec {
                id: "compact-galley".to_string(),
                kind: "galley".to_string(),
                count: 1,
                label: "Compact galley".to_string(),
                key: Some("compact-galley".to_string()),
            },
        ],
        max_modules: 26,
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

fn valid_side(side: &str) -> bool {
    matches!(
        side,
        "port" | "starboard" | "aft" | "bow" | "dorsal" | "ventral"
    )
}

fn valid_place_kind(kind: &str) -> bool {
    matches!(
        kind,
        "workstation" | "rest" | "galley" | "medical" | "storage" | "cryo" | "utility"
    )
}

fn sanitize_localized_map(map: BTreeMap<String, String>, max_len: usize) -> BTreeMap<String, String> {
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
    let starter = &raw.starter_module;
    let starter_code = starter.code.trim().to_string();
    let starter_name = starter.name.trim().to_string();
    if starter.id == 0
        || starter.id > 99
        || starter_code.is_empty()
        || starter_code.chars().count() > 8
        || !(2..=48).contains(&starter_name.chars().count())
    {
        return Err("invalid_starter_module");
    }
    if let Some(dim) = &starter.dimensions_meters
        && (!dim.width.is_finite()
            || !dim.depth.is_finite()
            || dim.width <= 0.0
            || dim.depth <= 0.0
            || dim.width > 120.0
            || dim.depth > 120.0)
    {
        return Err("invalid_starter_module");
    }
    if raw.ports.is_empty() || raw.ports.len() > 8 {
        return Err("invalid_ports");
    }
    let mut seen_ports = BTreeSet::new();
    let mut ports = Vec::with_capacity(raw.ports.len());
    for p in raw.ports {
        let pid = p.id.trim().to_string();
        let side = p.side.trim().to_string();
        let label = p.label.trim().to_string();
        if pid.is_empty()
            || pid.len() > 32
            || !valid_side(&side)
            || label.is_empty()
            || label.chars().count() > 48
            || !seen_ports.insert(pid.clone())
        {
            return Err("invalid_ports");
        }
        ports.push(HullPortSpec {
            id: pid,
            side,
            label,
            key: p
                .key
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty() && k.len() <= 32),
        });
    }
    if raw.places.is_empty() || raw.places.len() > 12 {
        return Err("invalid_places");
    }
    let mut seen_places = BTreeSet::new();
    let mut places = Vec::with_capacity(raw.places.len());
    for place in raw.places {
        let pid = place.id.trim().to_string();
        let kind = place.kind.trim().to_string();
        let label = place.label.trim().to_string();
        if pid.is_empty()
            || pid.len() > 32
            || !valid_place_kind(&kind)
            || place.count == 0
            || place.count > 32
            || label.is_empty()
            || label.chars().count() > 48
            || !seen_places.insert(pid.clone())
        {
            return Err("invalid_places");
        }
        places.push(HullPlaceSpec {
            id: pid,
            kind,
            count: place.count,
            label,
            key: place
                .key
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty() && k.len() <= 32),
        });
    }
    if raw.max_modules == 0 || raw.max_modules > 64 {
        return Err("invalid_max_modules");
    }
    let summary = raw.summary.trim().to_string();
    if summary.chars().count() > 240 {
        return Err("invalid_summary");
    }

    Ok(HullManifest {
        id,
        version,
        world: WORLD_ID.to_string(),
        built_in: false,
        name,
        localized_names: sanitize_localized_map(raw.localized_names, 48),
        summary,
        localized_summaries: sanitize_localized_map(raw.localized_summaries, 240),
        starter_module: StarterModuleSpec {
            id: starter.id,
            code: starter_code,
            name: starter_name,
            key: starter
                .key
                .clone()
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty() && k.len() <= 32),
            dimensions_meters: starter.dimensions_meters.clone(),
        },
        ports,
        bow_note_key: raw
            .bow_note_key
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty() && k.len() <= 32),
        places,
        max_modules: raw.max_modules,
    })
}

fn scan_manifest_dir(
    dir: &Path,
    seen_ids: &mut BTreeSet<String>,
    extras: &mut Vec<HullManifest>,
    invalid: &mut Vec<InvalidManifestDiagnostic>,
) {
    let Ok(dir_meta) = fs::symlink_metadata(dir) else {
        return;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(String, PathBuf)> = read_dir
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !name.ends_with(".json") || name.starts_with('.') {
                return None;
            }
            Some((name, entry.path()))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    for (file, path) in entries.into_iter().take(MAX_EXTRA_MANIFESTS) {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            invalid.push(InvalidManifestDiagnostic {
                file,
                reason_code: "unreadable".to_string(),
            });
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            invalid.push(InvalidManifestDiagnostic {
                file,
                reason_code: "symlink_rejected".to_string(),
            });
            continue;
        }
        if meta.len() > MAX_MANIFEST_BYTES {
            invalid.push(InvalidManifestDiagnostic {
                file,
                reason_code: "file_too_large".to_string(),
            });
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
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

pub fn load_catalog(data_dir: &Path, extra_dir: Option<&Path>) -> LoadedCatalog {
    let keel = built_in_keel();
    let mut seen_ids = BTreeSet::new();
    seen_ids.insert(keel.id.clone());

    let mut extras = Vec::new();
    let mut invalid = Vec::new();

    let local_hulls_dir = data_dir.join("hulls");
    scan_manifest_dir(&local_hulls_dir, &mut seen_ids, &mut extras, &mut invalid);

    if let Some(dir) = extra_dir
        && dir != local_hulls_dir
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
            active_hull: None,
            installed_version: None,
        };
    };
    let Some(installed) = catalog.hulls.iter().find(|h| h.id == binding.hull_id) else {
        return EvaluatedIntegrity {
            status: IntegrityStatus::Missing,
            active_hull: None,
            installed_version: None,
        };
    };
    if installed.version != binding.hull_version {
        return EvaluatedIntegrity {
            status: IntegrityStatus::VersionMismatch,
            active_hull: None,
            installed_version: Some(installed.version.clone()),
        };
    }
    EvaluatedIntegrity {
        status: IntegrityStatus::Matched,
        active_hull: Some(installed.clone()),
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
        starter_module_code: manifest.starter_module.code.clone(),
        port_count: manifest.ports.len(),
        place_count: manifest.places.iter().map(|p| usize::from(p.count)).sum(),
        pinned_at_ms,
        pinned_by,
    }
}

pub fn push_event(record: &mut HullRecord, kind: &str, at_ms: u64, summary: String, meta: Value) {
    let id = format!("hull-evt-{}-{}", at_ms, record.history.len() + 1);
    record.history.push(HullEvent {
        id,
        kind: kind.to_string(),
        at_ms,
        summary,
        meta: Some(meta),
    });
    if record.history.len() > MAX_HISTORY {
        let drop_count = record.history.len() - MAX_HISTORY;
        record.history.drain(0..drop_count);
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
        "activeHull": integrity.active_hull,
        "installedVersion": integrity.installed_version,
        "hulls": catalog.hulls,
        "requiresChoice": catalog.hulls.len() > 1,
        "defaultHullId": DEFAULT_HULL_ID,
        "invalidManifests": catalog.invalid_manifests,
        "history": record.history,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "hornhoof-hulls-model-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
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
        let dir = TempDir::new();
        let catalog = load_catalog(&dir.0, None);
        assert_eq!(catalog.hulls.len(), 1);
        assert_eq!(catalog.hulls[0].id, "keel");
        assert_eq!(catalog.hulls[0].version, "1.0.0");
        assert!(catalog.hulls[0].built_in);
        assert_eq!(catalog.hulls[0].starter_module.code, "01");
        assert_eq!(catalog.hulls[0].ports.len(), 3);
        assert_eq!(catalog.hulls[0].places.len(), 3);
        assert!(catalog.invalid_manifests.is_empty());
        assert!(!dir.0.join("hulls").exists(), "read must not create hulls dir");
    }

    #[test]
    fn adding_valid_test_hull_enables_choice_and_rejects_bad_manifests() {
        let dir = TempDir::new();
        let hulls_dir = dir.0.join("hulls");
        fs::create_dir_all(&hulls_dir).unwrap();
        fs::write(hulls_dir.join("meridian.json"), meridian_json("1.0.0")).unwrap();
        fs::write(
            hulls_dir.join("duplicate-keel.json"),
            meridian_json("1.0.0").replace("\"meridian\"", "\"keel\""),
        )
        .unwrap();
        fs::write(
            hulls_dir.join("wrong-world.json"),
            meridian_json("1.0.0")
                .replace("\"meridian\"", "\"neon-tower\"")
                .replace("\"ship\"", "\"neon\""),
        )
        .unwrap();
        fs::write(hulls_dir.join("broken.json"), "{not-json").unwrap();

        let catalog = load_catalog(&dir.0, None);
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
        let dir = TempDir::new();
        let hulls_dir = dir.0.join("hulls");
        fs::create_dir_all(&hulls_dir).unwrap();
        let meridian_path = hulls_dir.join("meridian.json");
        fs::write(&meridian_path, meridian_json("1.0.0")).unwrap();

        let catalog_with_meridian = load_catalog(&dir.0, None);
        let meridian = catalog_with_meridian
            .hulls
            .iter()
            .find(|h| h.id == "meridian")
            .unwrap();
        let binding = binding_from_manifest(meridian, 1_700_000_000_000, "Captain".to_string());

        // Matched when manifest matches pinned id + version.
        let matched = evaluate_integrity(&catalog_with_meridian, Some(&binding));
        assert_eq!(matched.status, IntegrityStatus::Matched);
        assert_eq!(matched.active_hull.as_ref().unwrap().id, "meridian");

        // Version changed on disk -> version-mismatch, NEVER silently falls back or upgrades.
        fs::write(&meridian_path, meridian_json("2.0.0")).unwrap();
        let catalog_v2 = load_catalog(&dir.0, None);
        let mismatch = evaluate_integrity(&catalog_v2, Some(&binding));
        assert_eq!(mismatch.status, IntegrityStatus::VersionMismatch);
        assert!(mismatch.active_hull.is_none());
        assert_eq!(mismatch.installed_version.as_deref(), Some("2.0.0"));

        // Manifest removed -> missing, NEVER silently substitutes keel!
        fs::remove_file(&meridian_path).unwrap();
        let catalog_missing = load_catalog(&dir.0, None);
        assert_eq!(catalog_missing.hulls.len(), 1);
        assert_eq!(catalog_missing.hulls[0].id, "keel");
        let missing = evaluate_integrity(&catalog_missing, Some(&binding));
        assert_eq!(missing.status, IntegrityStatus::Missing);
        assert!(missing.active_hull.is_none());
        assert!(missing.installed_version.is_none());
    }
}
