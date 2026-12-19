//! Releases of the canon as the system keeps them: `canon/releases/<version>-<12 hex>/` with `release.json`. Nothing
//! here trusts a release: the hash of the tree is computed from the files every time and must equal both the manifest
//! and the id.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `<version>-<12 hex>`, nothing that could leave the releases folder.
pub fn valid_id(id: &str) -> bool {
    let Some((version, hash)) = id.rsplit_once('-') else {
        return false;
    };
    !version.is_empty()
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.')
        && hash.len() == 12
        && hash.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub release_id: String,
    pub version: String,
    pub sha256: String,
    pub canon_rules_hash: String,
    pub status: String,
    pub parent: Option<String>,
    #[serde(default)]
    pub migration: String,
    #[serde(default)]
    pub compat: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub enum Fault {
    Unknown,
    Tampered(String),
}

fn skipped(rel: &str) -> bool {
    rel == "release.json" || rel == "node_modules" || rel.starts_with("node_modules/")
}

fn files(dir: &Path, prefix: &str, out: &mut Vec<String>) -> io::Result<()> {
    let mut names: Vec<String> = fs::read_dir(dir.join(prefix))?
        .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<_>>()?;
    names.sort();
    for name in names {
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if skipped(&rel) {
            continue;
        }
        let kind = fs::symlink_metadata(dir.join(&rel))?.file_type();
        if kind.is_symlink() {
            return Err(io::Error::other(format!(
                "{rel}: ссылка внутри выпуска не допускается"
            )));
        }
        if kind.is_dir() {
            files(dir, &rel, out)?;
        } else {
            out.push(rel);
        }
    }
    Ok(())
}

/// The hash of a tree: the path and the content hash of every file, folder by folder in sorted order
/// (the same algorithm as `hashTree` of the launcher of the system check).
pub fn hash_tree(dir: &Path) -> io::Result<String> {
    let mut list = Vec::new();
    files(dir, "", &mut list)?;
    let mut data = String::new();
    for rel in list {
        data.push_str(&format!(
            "{rel}\0{}\n",
            sha256_hex(&fs::read(dir.join(&rel))?)
        ));
    }
    Ok(sha256_hex(data.as_bytes()))
}

pub fn dir_of(canon: &Path, id: &str) -> PathBuf {
    canon.join("releases").join(id)
}

/// The manifest of a release whose files still hash to what its id and manifest say.
pub fn load(canon: &Path, id: &str) -> Result<(Manifest, String), Fault> {
    if !valid_id(id) {
        return Err(Fault::Unknown);
    }
    let dir = dir_of(canon, id);
    let raw = fs::read(dir.join("release.json")).map_err(|_| Fault::Unknown)?;
    let manifest: Manifest = serde_json::from_slice(&raw)
        .map_err(|_| Fault::Tampered("release.json не читается".into()))?;
    let hash = hash_tree(&dir).map_err(|e| Fault::Tampered(format!("выпуск не читается: {e}")))?;
    if manifest.release_id != id {
        return Err(Fault::Tampered(
            "release_id манифеста не совпадает с именем папки".into(),
        ));
    }
    if hash != manifest.sha256 || !id.ends_with(&hash[..12]) {
        return Err(Fault::Tampered(
            "хеш файлов выпуска не совпадает с манифестом и идентификатором".into(),
        ));
    }
    Ok((manifest, hash))
}

/// Ids of the releases present (staging folders are not releases).
pub fn list(canon: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(canon.join("releases")) else {
        return vec![];
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| valid_id(name))
        .collect();
    ids.sort();
    ids
}

/// The rules of a release, checked against `canon_rules_hash` of its manifest.
pub fn rules(canon: &Path, manifest: &Manifest) -> Result<Value, String> {
    let file = dir_of(canon, &manifest.release_id).join("standard/canon/rules.json");
    let bytes =
        fs::read(&file).map_err(|_| "в выпуске нет standard/canon/rules.json".to_owned())?;
    if sha256_hex(&bytes) != manifest.canon_rules_hash {
        return Err("rules.json выпуска не совпадает с canon_rules_hash".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "rules.json выпуска не читается".to_owned())
}

fn flatten(prefix: &str, value: &Value, out: &mut BTreeMap<String, Value>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, inner) in map {
                flatten(
                    &if prefix.is_empty() {
                        key.clone()
                    } else {
                        format!("{prefix}.{key}")
                    },
                    inner,
                    out,
                );
            }
        }
        Value::Array(items) if !items.is_empty() => {
            for (index, inner) in items.iter().enumerate() {
                flatten(&format!("{prefix}[{index}]"), inner, out);
            }
        }
        leaf => {
            out.insert(prefix.to_owned(), leaf.clone());
        }
    }
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Change {
    pub added: Vec<Value>,
    pub removed: Vec<Value>,
    pub changed: Vec<Value>,
}

/// Which rules appeared, went away or changed between the active edition and the candidate (`before` is `None` when
/// nothing is active yet). Computed from the two rule files, never from the text of the candidate.
pub fn compare(before: Option<&Value>, after: &Value) -> Change {
    let (mut old, mut new) = (BTreeMap::new(), BTreeMap::new());
    if let Some(before) = before {
        flatten("", before, &mut old);
    }
    flatten("", after, &mut new);
    let mut change = Change::default();
    for (path, value) in &new {
        match old.get(path) {
            None => change
                .added
                .push(serde_json::json!({"rule": path, "value": value})),
            Some(was) if was != value => change
                .changed
                .push(serde_json::json!({"rule": path, "before": was, "after": value})),
            Some(_) => {}
        }
    }
    for (path, value) in &old {
        if !new.contains_key(path) {
            change
                .removed
                .push(serde_json::json!({"rule": path, "value": value}));
        }
    }
    change
}

/// Projects whose latest evidence names this release: the ones a change of the active edition touches.
pub fn pinned_to(system: &Path, release_id: &str) -> Vec<String> {
    let Ok(projects) = fs::read_dir(system.join("evidence")) else {
        return vec![];
    };
    let mut found = Vec::new();
    for project in projects.flatten() {
        let Ok(entries) = fs::read_dir(project.path()) else {
            continue;
        };
        let newest = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .max();
        let Some((_, file)) = newest else { continue };
        let pinned = fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|v| v["release_id"].as_str().map(str::to_owned));
        if pinned.as_deref() == Some(release_id) {
            found.push(project.file_name().to_string_lossy().into_owned());
        }
    }
    found.sort();
    found
}
