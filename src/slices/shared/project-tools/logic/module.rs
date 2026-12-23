//! Sandboxed JS module artifacts, allowlisted input filtering, output bounding,
//! and orphan cleanup for shared/project-tools (F88).
use super::model::{
    ModelError, ProjectToolsStore, SandboxSnapshotInput, ToolVersion, TrialReport, TrialRow,
};
use app_platform::storage::{SliceStore, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{self, ErrorKind},
    path::Path,
};

use super::super::{Dir, Kind};

pub(super) const MAX_SOURCE_BYTES: usize = 64 * 1024;
pub(super) const MAX_INPUT_BYTES: usize = 512 * 1024;
pub(super) const MAX_OUTPUT_BYTES: usize = 128 * 1024;
const MAX_OUTPUT_ROWS: usize = 50;
const MAX_SUMMARY_CHARS: usize = 400;
const MAX_LABEL_CHARS: usize = 120;
const MAX_VALUE_CHARS: usize = 500;
const MODULE_DIR_NAME: &str = "project-tools";

pub(super) const STANDARD_PERMISSIONS: &[&str] = &[
    "read:goals",
    "read:subgoals",
    "read:tasks",
    "read:results",
    "render:summary",
    "web:read",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ModuleArtifact {
    pub tool_id: String,
    pub version: u32,
    pub source: String,
    pub sha256: String,
    pub saved_at: u64,
}

pub(super) fn module_rel_path(tool_id: &str, version: u32) -> String {
    format!("{MODULE_DIR_NAME}/{tool_id}/v{version}.json")
}

pub(super) fn validate_source(raw: &str) -> Result<(String, usize, String), ModelError> {
    if raw.trim().is_empty() {
        return Err(ModelError::Invalid(
            "Исходный код модуля не может быть пустым",
        ));
    }
    let bytes = raw.len();
    if bytes > MAX_SOURCE_BYTES {
        return Err(ModelError::Invalid(
            "Размер исходного кода модуля превышает 64 КиБ",
        ));
    }
    let sha256 = format!("{:x}", Sha256::digest(raw.as_bytes()));
    Ok((raw.to_owned(), bytes, sha256))
}

pub(super) fn validate_request_id(raw: Option<&str>) -> Result<Option<String>, ModelError> {
    let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if value.len() > 96
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
    {
        return Err(ModelError::Invalid("Некорректный идентификатор запроса"));
    }
    Ok(Some(value.to_owned()))
}

pub(super) fn save_module_artifact(
    storage: &SliceStore,
    tool_id: &str,
    version: u32,
    source: &str,
    sha256: &str,
    now: u64,
) -> Result<String, StoreError> {
    let rel = module_rel_path(tool_id, version);
    let artifact = ModuleArtifact {
        tool_id: tool_id.to_owned(),
        version,
        source: source.to_owned(),
        sha256: sha256.to_owned(),
        saved_at: now,
    };
    storage.write_json(&rel, &artifact)?;
    Ok(rel)
}

pub(super) fn load_module_artifact(
    storage: &SliceStore,
    rel_path: &str,
) -> io::Result<Option<ModuleArtifact>> {
    storage.read_json(rel_path)
}

/// `root` is the slice's own folder (grant `modules`): the store writes a module as
/// `project-tools/<tool>/v<n>.json` of the data folder, which is `<tool>/v<n>.json` here.
pub(super) fn remove_module_artifact(root: &Dir, rel_path: &str) {
    let Some(suffix) = rel_path.strip_prefix(&format!("{MODULE_DIR_NAME}/")) else {
        return;
    };
    if root.stat(suffix).is_ok_and(|s| s.is_file()) {
        let _ = root.remove_file(suffix);
    }
    if let Some(parent) = Path::new(suffix)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        let _ = root.remove_dir(parent);
    }
}

fn collect_referenced_paths(store: &ProjectToolsStore) -> BTreeSet<String> {
    store
        .tools
        .iter()
        .flat_map(|t| t.versions.iter())
        .filter_map(|v| v.source_file.clone())
        .collect()
}

fn sweep_dir(root: &Dir, dir: &Path, keep: &BTreeSet<String>, removed: &mut usize) {
    let Ok(entries) = root.list(dir) else {
        return;
    };
    for entry in entries {
        let path = dir.join(&entry.name);
        match entry.kind {
            Kind::Dir => {
                sweep_dir(root, &path, keep, removed);
                let _ = root.remove_dir(&path);
            }
            Kind::File if path.extension().is_some_and(|e| e == "json") => {
                let rel = format!(
                    "{MODULE_DIR_NAME}/{}",
                    path.to_string_lossy().replace('\\', "/")
                );
                if !keep.contains(&rel) && root.remove_file(&path).is_ok() {
                    *removed += 1;
                }
            }
            _ => {}
        }
    }
}

/// Remove unreferenced `.json` module files and empty subdirectories under `project-tools/` (`root`, the
/// slice's own folder: grant `modules`).
pub(super) fn cleanup_orphan_modules(root: &Dir, store: &ProjectToolsStore) -> usize {
    let keep = collect_referenced_paths(store);
    let mut removed = 0usize;
    sweep_dir(root, Path::new(""), &keep, &mut removed);
    removed
}

pub(super) fn build_filtered_input(
    ver: &ToolVersion,
    snapshot: &SandboxSnapshotInput,
) -> Result<(Value, Vec<String>, Vec<String>), ModelError> {
    let allowed_inputs: BTreeSet<&str> = ver.inputs.iter().map(String::as_str).collect();
    let allowed_perms: BTreeSet<&str> = ver.permissions.iter().map(String::as_str).collect();
    let has = |src: &str, perm: &str| allowed_inputs.contains(src) && allowed_perms.contains(perm);

    let mut blocked_sources = Vec::new();
    for extra in &snapshot.requested_extra_sources {
        let lower = extra.trim().to_ascii_lowercase();
        if !lower.is_empty() && !allowed_inputs.contains(lower.as_str()) {
            blocked_sources.push(lower);
        }
    }

    let (can_goals, can_subgoals, can_tasks, can_results, can_web) = (
        has("goals", "read:goals"),
        has("subgoals", "read:subgoals"),
        has("tasks", "read:tasks"),
        has("results", "read:results"),
        has("web", "web:read"),
    );
    let used_sources: Vec<String> = [
        (can_goals, "goals"),
        (can_subgoals, "subgoals"),
        (can_tasks, "tasks"),
        (can_results, "results"),
        (can_web, "web"),
    ]
    .into_iter()
    .filter(|(ok, _)| *ok)
    .map(|(_, name)| name.to_owned())
    .collect();

    let mut map = serde_json::Map::new();
    if can_goals {
        map.insert(
            "goalTitle".into(),
            Value::String(snapshot.goal_title.clone()),
        );
    }
    if can_subgoals {
        map.insert("subgoals".into(), json!(snapshot.subgoals));
    }
    if can_tasks {
        let tasks: Vec<Value> = snapshot
            .tasks
            .iter()
            .filter(|t| {
                ver.spec
                    .as_ref()
                    .and_then(|s| s.filter_status.as_deref())
                    .is_none_or(|f| t.status == f)
            })
            .map(|t| {
                let mut obj = serde_json::Map::new();
                obj.insert("title".into(), Value::String(t.title.clone()));
                obj.insert("status".into(), Value::String(t.status.clone()));
                obj.insert("owners".into(), json!(t.owners));
                if let Some(sub) = &t.subgoal {
                    obj.insert("subgoal".into(), Value::String(sub.clone()));
                }
                if can_results && let Some(res) = &t.result_text {
                    obj.insert("resultText".into(), Value::String(res.clone()));
                }
                Value::Object(obj)
            })
            .collect();
        map.insert("tasks".into(), Value::Array(tasks));
    } else if can_results {
        // Without read:tasks, expose only anonymized non-empty result strings.
        let results: Vec<Value> = snapshot
            .tasks
            .iter()
            .filter_map(|t| {
                t.result_text
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| Value::String(s.to_owned()))
            })
            .collect();
        map.insert("results".into(), Value::Array(results));
    }

    let input = Value::Object(map);
    let encoded_len = serde_json::to_vec(&input)
        .map_err(|_| ModelError::Invalid("Не удалось сериализовать входные данные"))?
        .len();
    if encoded_len > MAX_INPUT_BYTES {
        return Err(ModelError::Invalid(
            "Размер отфильтрованных входных данных превышает 512 КиБ",
        ));
    }
    Ok((input, used_sources, blocked_sources))
}

fn clean_display(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) fn output_to_trial_report(
    output: Value,
    used_sources: Vec<String>,
    blocked_sources: Vec<String>,
    total_tasks: usize,
    now: u64,
) -> Result<TrialReport, io::Error> {
    let serialized = serde_json::to_vec(&output)
        .map_err(|e| io::Error::new(ErrorKind::InvalidData, format!("bad json output: {e}")))?;
    if serialized.len() > MAX_OUTPUT_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Превышен лимит вывода модуля (128 КиБ)",
        ));
    }

    let mut summary = String::new();
    let mut rows = Vec::new();
    let mut truncated = false;

    if let Some(obj) = output.as_object() {
        if let Some(raw_summary) = obj.get("summary").and_then(Value::as_str) {
            summary = clean_display(raw_summary, MAX_SUMMARY_CHARS);
        }
        if let Some(raw_rows) = obj.get("rows").and_then(Value::as_array) {
            if raw_rows.len() > MAX_OUTPUT_ROWS {
                truncated = true;
            }
            for item in raw_rows.iter().take(MAX_OUTPUT_ROWS) {
                let Some(row_obj) = item.as_object() else {
                    continue;
                };
                let Some(label) = row_obj
                    .get("label")
                    .or_else(|| row_obj.get("title"))
                    .and_then(Value::as_str)
                else {
                    continue;
                };
                let value = match row_obj.get("value") {
                    Some(Value::String(s)) => clean_display(s, MAX_VALUE_CHARS),
                    Some(Value::Number(n)) => n.to_string(),
                    Some(Value::Bool(b)) => b.to_string(),
                    Some(v) => clean_display(&v.to_string(), MAX_VALUE_CHARS),
                    None => continue,
                };
                let clean_label = clean_display(label, MAX_LABEL_CHARS);
                if !clean_label.is_empty() {
                    rows.push(TrialRow {
                        label: clean_label,
                        value,
                    });
                }
            }
        }
    }
    Ok(TrialReport {
        passed: blocked_sources.is_empty(),
        checked_at: now,
        summary,
        rows,
        used_sources,
        blocked_sources,
        total_tasks,
        truncated,
        raw_output: Some(output),
    })
}
