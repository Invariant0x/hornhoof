//! Sandboxed JS module artifacts, allowlisted input filtering, output bounding,
//! and orphan cleanup for shared/project-tools (F88).
use super::model::{
    ModelError, ProjectToolsStore, SandboxSnapshotInput, ToolVersion, TrialReport, TrialRow,
};
use app_platform::storage::{SliceStore, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, io, path::Path};

use super::super::{Dir, Kind};

pub(super) const MAX_SOURCE_BYTES: usize = 64 * 1024;
pub(super) const MAX_INPUT_BYTES: usize = 512 * 1024;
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
}

pub(super) fn module_rel_path(tool_id: &str, version: u32) -> String {
    format!("{MODULE_DIR_NAME}/{tool_id}/v{version}.json")
}

pub(super) fn validate_source(raw: &str) -> Result<(String, usize, String), ModelError> {
    if raw.trim().is_empty() {
        return Err(ModelError::Invalid(
            "The module source code cannot be empty",
        ));
    }
    let bytes = raw.len();
    if bytes > MAX_SOURCE_BYTES {
        return Err(ModelError::Invalid(
            "The module source code is larger than 64 KiB",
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
        return Err(ModelError::Invalid("The request id is not valid"));
    }
    Ok(Some(value.to_owned()))
}

pub(super) fn save_module_artifact(
    storage: &SliceStore,
    tool_id: &str,
    version: u32,
    source: &str,
    sha256: &str,
) -> Result<(), StoreError> {
    let artifact = ModuleArtifact {
        tool_id: tool_id.to_owned(),
        version,
        source: source.to_owned(),
        sha256: sha256.to_owned(),
    };
    storage.write_json(&module_rel_path(tool_id, version), &artifact)
}

pub(super) fn load_module_artifact(
    storage: &SliceStore,
    rel_path: &str,
) -> io::Result<Option<ModuleArtifact>> {
    storage.read_json(rel_path)
}

/// Takes away the modules no version names: what a write cut short has left. `root` is the slice's own folder (grant
/// `modules`): what the store names `project-tools/<tool>/v<n>.json` is `<tool>/v<n>.json` here.
pub(super) fn sweep_modules(root: &Dir, store: &ProjectToolsStore) {
    let named: BTreeSet<&Path> = store
        .tools
        .iter()
        .flat_map(|t| &t.versions)
        .filter_map(|v| v.source_file.as_deref().map(Path::new))
        .collect();
    let list = |dir: &Path| root.list(dir).unwrap_or_default();
    for tool in list(Path::new("")).iter().filter(|e| e.kind == Kind::Dir) {
        let dir = Path::new(&tool.name);
        for file in list(dir) {
            let path = dir.join(file.name);
            if !named.contains(Path::new(MODULE_DIR_NAME).join(&path).as_path()) {
                let _ = root.remove_file(&path);
            }
        }
        // One that still holds a module stays: only an empty folder is removed.
        let _ = root.remove_dir(dir);
    }
}

pub(super) fn build_filtered_input(
    ver: &ToolVersion,
    snapshot: &SandboxSnapshotInput,
) -> Result<(Value, Vec<String>), ModelError> {
    let allowed_inputs: BTreeSet<&str> = ver.inputs.iter().map(String::as_str).collect();
    let allowed_perms: BTreeSet<&str> = ver.permissions.iter().map(String::as_str).collect();
    let has = |src: &str, perm: &str| allowed_inputs.contains(src) && allowed_perms.contains(perm);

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
        for name in ["goals", "goalTitle"] {
            map.insert(name.into(), Value::String(snapshot.goal_title.clone()));
        }
    }
    if can_subgoals {
        map.insert("subgoals".into(), json!(snapshot.subgoals));
    }
    if can_tasks {
        let tasks: Vec<Value> = snapshot
            .tasks
            .iter()
            .map(|t| {
                let mut obj = serde_json::Map::new();
                obj.insert("title".into(), Value::String(t.title.clone()));
                obj.insert("status".into(), Value::String(t.status.clone()));
                obj.insert("owners".into(), json!(t.owners));
                if can_subgoals && let Some(sub) = &t.subgoal {
                    obj.insert("subgoal".into(), Value::String(sub.clone()));
                }
                if can_results && let Some(res) = &t.result_text {
                    obj.insert("resultText".into(), Value::String(res.clone()));
                }
                Value::Object(obj)
            })
            .collect();
        map.insert("tasks".into(), Value::Array(tasks));
    }
    if can_results {
        // Anonymized non-empty result strings, with or without read:tasks.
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
        .map_err(|_| ModelError::Invalid("Could not serialize the input"))?
        .len();
    if encoded_len > MAX_INPUT_BYTES {
        return Err(ModelError::Invalid(
            "The filtered input data is larger than 512 KiB",
        ));
    }
    Ok((input, used_sources))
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
    now: u64,
) -> TrialReport {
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
    // The output itself is shown only where it gave no rows.
    let raw_output = rows.is_empty().then_some(output);
    TrialReport {
        passed: true,
        checked_at: now,
        summary,
        rows,
        used_sources,
        truncated,
        raw_output,
    }
}
