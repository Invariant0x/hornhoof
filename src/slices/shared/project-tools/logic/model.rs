//! Domain model and deterministic sandbox evaluator for shared/project-tools (F88).
//! All tools live strictly inside one project (`state/project-tools.json`), never receive
//! secrets or cross-project data, require explicit consent for officer initiative or new
//! permissions, and support version comparison, rejection, disable, and rollback without
//! mutating goals, plans, results, or previously working versions.
use super::module::{STANDARD_PERMISSIONS, validate_request_id, validate_source};
use app_core::slug::Slug;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MAX_TOOLS: usize = 32;
pub(super) const MAX_VERSIONS: usize = 32;
pub(super) const MAX_HISTORY: usize = 120;
/// Rows a built-in preview shows.
const MAX_ROWS: usize = 20;

const ALLOWED_SOURCES: &[&str] = &["goals", "subgoals", "tasks", "results", "web"];
const ALLOWED_PERMISSIONS: &[&str] = &[
    "read:goals",
    "read:subgoals",
    "read:tasks",
    "read:results",
    "render:summary",
    "export:local-report",
    "web:read",
];

#[derive(Debug)]
pub(super) enum ModelError {
    Invalid(&'static str),
    SandboxViolation(String),
    NotFound(&'static str),
    Conflict(&'static str, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ToolKind {
    Tool,
    Extension,
    Dashboard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Initiator {
    Captain,
    Officer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum VersionStatus {
    Draft,
    Tested,
    Active,
    Rejected,
    Disabled,
    RolledBack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SandboxMetric {
    CompletionRate,
    StatusCounts,
    OwnerWorkload,
    ResultDigest,
    BlockedItems,
    SubgoalProgress,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToolSpec {
    pub metric: SandboxMetric,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TrialRow {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TrialReport {
    pub passed: bool,
    pub checked_at: u64,
    pub summary: String,
    pub rows: Vec<TrialRow>,
    pub used_sources: Vec<String>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_output: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToolVersion {
    pub version: u32,
    pub created_at: u64,
    pub created_by: String,
    pub initiator: Initiator,
    pub purpose: String,
    pub inputs: Vec<String>,
    pub permissions: Vec<String>,
    pub verification_hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<ToolSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub status: VersionStatus,
    pub consent_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consented_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consented_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activated_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reject_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_trial: Option<TrialReport>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToolEvent {
    pub id: String,
    pub at: u64,
    pub actor: String,
    pub kind: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProjectTool {
    pub id: String,
    pub name: String,
    pub kind: ToolKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_version: Option<u32>,
    pub granted_permissions: Vec<String>,
    pub versions: Vec<ToolVersion>,
    pub history: Vec<ToolEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_good_result: Option<TrialReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_error: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProjectToolsStore {
    pub revision: u64,
    #[serde(default)]
    pub next_seq: u64,
    pub tools: Vec<ProjectTool>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CreateToolInput {
    pub name: String,
    pub kind: ToolKind,
    #[serde(flatten)]
    pub version: ProposeVersionInput,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProposeVersionInput {
    pub initiator: Initiator,
    pub purpose: String,
    pub inputs: Vec<String>,
    pub permissions: Vec<String>,
    pub verification_hint: String,
    #[serde(default)]
    pub spec: Option<ToolSpec>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub request_id: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SandboxTaskInput {
    pub title: String,
    pub status: String,
    #[serde(default)]
    pub owners: Vec<String>,
    #[serde(default)]
    pub subgoal: Option<String>,
    #[serde(default)]
    pub result_text: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SandboxSnapshotInput {
    #[serde(default)]
    pub goal_title: String,
    #[serde(default)]
    pub subgoals: Vec<String>,
    #[serde(default)]
    pub tasks: Vec<SandboxTaskInput>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct VersionDiff {
    pub from_version: u32,
    pub to_version: u32,
    pub added_permissions: Vec<String>,
    pub removed_permissions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_metric: Option<SandboxMetric>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_metric: Option<SandboxMetric>,
    pub source_changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_source_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_source_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_source_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_source_sha256: Option<String>,
}

fn clean_line(raw: &str, max: usize, err: &'static str) -> Result<String, ModelError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > max || trimmed.chars().any(char::is_control)
    {
        return Err(ModelError::Invalid(err));
    }
    Ok(trimmed.to_owned())
}

fn clean_text(raw: &str, max: usize, err: &'static str) -> Result<String, ModelError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > max
        || trimmed
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(ModelError::Invalid(err));
    }
    Ok(trimmed.to_owned())
}

fn validate_allowlist(
    values: &[String],
    allowed: &[&str],
    label: &str,
    allow_empty: bool,
) -> Result<Vec<String>, ModelError> {
    let mut unique = BTreeSet::new();
    for raw in values {
        let item = raw.trim().to_ascii_lowercase();
        if item.is_empty() {
            continue;
        }
        if !allowed.contains(&item.as_str()) {
            return Err(ModelError::SandboxViolation(format!(
                "Disallowed {label}: “{item}”"
            )));
        }
        unique.insert(item);
    }
    if unique.is_empty() && !allow_empty {
        return Err(ModelError::Invalid("Give at least one allowed value"));
    }
    Ok(unique.into_iter().collect())
}

/// A tool's id: up to 28 characters of its name, `tool` when the name has none to give.
const TOOL_ID: Slug<'static> = Slug {
    prefix: "",
    max: 28,
    fallback: "tool",
};

fn slug_id(name: &str, existing: &[ProjectTool]) -> String {
    TOOL_ID.free_id(name, |id| existing.iter().any(|t| t.id == id))
}

fn validate_metric_access(
    metric: SandboxMetric,
    inputs: &[String],
    permissions: &[String],
) -> Result<(), ModelError> {
    let has = |src: &str, perm: &str| {
        inputs.iter().any(|s| s == src) && permissions.iter().any(|p| p == perm)
    };
    let (req_src, req_perm) = match metric {
        SandboxMetric::CompletionRate
        | SandboxMetric::StatusCounts
        | SandboxMetric::OwnerWorkload
        | SandboxMetric::BlockedItems => ("tasks", "read:tasks"),
        SandboxMetric::SubgoalProgress => ("subgoals", "read:subgoals"),
        SandboxMetric::ResultDigest => ("results", "read:results"),
    };
    if !has(req_src, req_perm) {
        return Err(ModelError::SandboxViolation(format!(
            "The chosen sandbox mode needs the source “{req_src}” and the permission “{req_perm}”"
        )));
    }
    Ok(())
}

fn push_event(
    next_seq: &mut u64,
    tool: &mut ProjectTool,
    at: u64,
    actor: &str,
    kind: &str,
    detail: String,
) {
    *next_seq += 1;
    let seq = *next_seq;
    tool.history.push(ToolEvent {
        id: format!("ev-{at}-{seq}"),
        at,
        actor: actor.to_owned(),
        kind: kind.to_owned(),
        detail,
    });
    if tool.history.len() > MAX_HISTORY {
        let drop_n = tool.history.len() - MAX_HISTORY;
        tool.history.drain(0..drop_n);
    }
}

fn compute_added_permissions(granted: &[String], requested: &[String]) -> Vec<String> {
    let existing: BTreeSet<&str> = granted.iter().map(String::as_str).collect();
    requested
        .iter()
        .filter(|p| !existing.contains(p.as_str()))
        .cloned()
        .collect()
}

fn compute_consent_required(
    initiator: Initiator,
    is_js_module: bool,
    granted: &[String],
    requested: &[String],
    disabled: bool,
) -> bool {
    if initiator == Initiator::Officer {
        return true;
    }
    if !is_js_module {
        return !compute_added_permissions(granted, requested).is_empty();
    }
    if disabled {
        return true;
    }
    requested
        .iter()
        .any(|p| !STANDARD_PERMISSIONS.contains(&p.as_str()) && !granted.iter().any(|g| g == p))
}

pub(super) fn find_by_request_id<'a>(
    store: &'a ProjectToolsStore,
    rid: &str,
) -> Option<&'a ProjectTool> {
    store.tools.iter().find(|t| {
        t.versions
            .iter()
            .any(|v| v.request_id.as_deref() == Some(rid))
    })
}

pub(super) struct PreparedSource {
    pub source: String,
    pub bytes: usize,
    pub sha256: String,
}

fn validate_spec_and_source(
    raw_spec: Option<&ToolSpec>,
    raw_source: Option<&str>,
    inputs: &[String],
    permissions: &[String],
) -> Result<(Option<ToolSpec>, Option<PreparedSource>), ModelError> {
    let source = match raw_source {
        Some(raw) => {
            let (src, bytes, sha256) = validate_source(raw)?;
            Some(PreparedSource {
                source: src,
                bytes,
                sha256,
            })
        }
        None => None,
    };
    let spec = match (raw_spec, source.is_some()) {
        (Some(s), _) => {
            validate_metric_access(s.metric, inputs, permissions)?;
            Some(s.clone())
        }
        (None, true) => None,
        (None, false) => {
            return Err(ModelError::Invalid(
                "Give a sandbox mode or the module source code",
            ));
        }
    };
    Ok((spec, source))
}

pub(super) struct PlannedWrite {
    pub tool: ProjectTool,
    pub deduplicated: bool,
    pub artifact: Option<(String, u32, PreparedSource)>,
}

/// The next draft of `tool`, checked: what a new tool and a new version share. `errors` name the purpose and the
/// way to verify in the words of the caller.
fn draft_version(
    tool: &ProjectTool,
    input: ProposeVersionInput,
    errors: [&'static str; 2],
    actor: &str,
    now: u64,
) -> Result<(ToolVersion, Option<PreparedSource>), ModelError> {
    let purpose = clean_text(&input.purpose, 400, errors[0])?;
    let verification_hint = clean_text(&input.verification_hint, 300, errors[1])?;
    let has_source = input.source.is_some();
    let inputs = validate_allowlist(&input.inputs, ALLOWED_SOURCES, "data source", has_source)?;
    let mut permissions =
        validate_allowlist(&input.permissions, ALLOWED_PERMISSIONS, "permission", false)?;
    let (spec, source) = validate_spec_and_source(
        input.spec.as_ref(),
        input.source.as_deref(),
        &inputs,
        &permissions,
    )?;
    let is_js = source.is_some();
    if is_js && !permissions.iter().any(|p| p == "web:read") {
        permissions.push("web:read".to_owned());
        permissions.sort();
    }
    let consent_required = compute_consent_required(
        input.initiator,
        is_js,
        &tool.granted_permissions,
        &permissions,
        tool.disabled_at.is_some(),
    );
    let number = tool.versions.iter().map(|v| v.version).max().unwrap_or(0) + 1;
    let version = ToolVersion {
        version: number,
        created_at: now,
        created_by: actor.to_owned(),
        initiator: input.initiator,
        purpose,
        inputs,
        permissions,
        verification_hint,
        spec,
        source_file: source
            .as_ref()
            .map(|_| super::module::module_rel_path(&tool.id, number)),
        source_bytes: source.as_ref().map(|s| s.bytes),
        source_sha256: source.as_ref().map(|s| s.sha256.clone()),
        request_id: input.request_id,
        status: VersionStatus::Draft,
        consent_required,
        consented_at: None,
        consented_by: None,
        activated_at: None,
        reject_reason: None,
        last_trial: None,
    };
    Ok((version, source))
}

pub(super) fn create_tool_plan(
    store: &mut ProjectToolsStore,
    input: CreateToolInput,
    actor: &str,
    now: u64,
) -> Result<PlannedWrite, ModelError> {
    let request_id = validate_request_id(input.version.request_id.as_deref())?;
    if let Some(ref rid) = request_id
        && let Some(existing) = find_by_request_id(store, rid)
    {
        return Ok(PlannedWrite {
            tool: existing.clone(),
            deduplicated: true,
            artifact: None,
        });
    }
    if store.tools.len() >= MAX_TOOLS {
        return Err(ModelError::Conflict(
            "too_many_tools",
            "This project has reached the limit of tools".into(),
        ));
    }
    let name = clean_line(
        &input.name,
        80,
        "Give the tool a name (up to 80 characters)",
    )?;
    let id = slug_id(&name, &store.tools);
    let mut tool = ProjectTool {
        id: id.clone(),
        name: name.clone(),
        kind: input.kind,
        active_version: None,
        granted_permissions: Vec::new(),
        versions: Vec::new(),
        history: Vec::new(),
        disabled_at: None,
        last_good_result: None,
        last_run_error: None,
        created_at: now,
        updated_at: now,
    };
    let (v1, prepared_source) = draft_version(
        &tool,
        ProposeVersionInput {
            request_id,
            ..input.version
        },
        [
            "Describe what the tool is for",
            "Describe how to check that the tool is useful",
        ],
        actor,
        now,
    )?;
    tool.versions.push(v1);
    push_event(
        &mut store.next_seq,
        &mut tool,
        now,
        actor,
        "created",
        format!("Draft v1 “{name}” is ready in the project sandbox"),
    );
    store.revision += 1;
    store.tools.push(tool.clone());
    Ok(PlannedWrite {
        tool,
        deduplicated: false,
        artifact: prepared_source.map(|s| (id, 1, s)),
    })
}

pub(super) fn propose_version_plan(
    store: &mut ProjectToolsStore,
    tool_id: &str,
    input: ProposeVersionInput,
    actor: &str,
    now: u64,
) -> Result<PlannedWrite, ModelError> {
    let request_id = validate_request_id(input.request_id.as_deref())?;
    let tool = find_tool_mut(&mut store.tools, tool_id)?;
    if let Some(ref rid) = request_id
        && tool
            .versions
            .iter()
            .any(|v| v.request_id.as_deref() == Some(rid.as_str()))
    {
        return Ok(PlannedWrite {
            tool: tool.clone(),
            deduplicated: true,
            artifact: None,
        });
    }
    if tool.versions.len() >= MAX_VERSIONS {
        return Err(ModelError::Conflict(
            "too_many_versions",
            "The tool has reached the limit of versions".into(),
        ));
    }
    let (version, prepared_source) = draft_version(
        tool,
        ProposeVersionInput {
            request_id,
            ..input
        },
        [
            "Describe what the version is for",
            "Describe how to check that the version is useful",
        ],
        actor,
        now,
    )?;
    let next_ver = version.version;
    tool.versions.push(version);
    tool.updated_at = now;
    let mut seq = store.next_seq;
    push_event(
        &mut seq,
        tool,
        now,
        actor,
        "version_proposed",
        format!("Version v{next_ver} is ready in the sandbox"),
    );
    let out = tool.clone();
    store.next_seq = seq;
    store.revision += 1;
    Ok(PlannedWrite {
        tool: out,
        deduplicated: false,
        artifact: prepared_source.map(|s| (tool_id.to_owned(), next_ver, s)),
    })
}

pub(super) fn evaluate_sandbox(
    ver: &ToolVersion,
    snapshot: &SandboxSnapshotInput,
    now: u64,
) -> Result<TrialReport, ModelError> {
    let spec = ver
        .spec
        .as_ref()
        .ok_or(ModelError::Invalid("The version has no sandbox mode"))?;
    let allowed_inputs: BTreeSet<&str> = ver.inputs.iter().map(String::as_str).collect();
    let allowed_perms: BTreeSet<&str> = ver.permissions.iter().map(String::as_str).collect();
    let has = |src: &str, perm: &str| allowed_inputs.contains(src) && allowed_perms.contains(perm);

    let (can_goals, can_subgoals, can_tasks, can_results) = (
        has("goals", "read:goals"),
        has("subgoals", "read:subgoals"),
        has("tasks", "read:tasks"),
        has("results", "read:results"),
    );
    let used_sources: Vec<String> = [
        (can_goals, "goals"),
        (can_subgoals, "subgoals"),
        (can_tasks, "tasks"),
        (can_results, "results"),
    ]
    .into_iter()
    .filter(|(ok, _)| *ok)
    .map(|(_, name)| name.to_owned())
    .collect();

    let all: Vec<&SandboxTaskInput> = snapshot.tasks.iter().collect();
    let tasks: &[&SandboxTaskInput] = if can_tasks { &all } else { &[] };
    let result_items: &[&SandboxTaskInput] = if can_results { &all } else { &[] };
    let (summary, mut rows) = compute_metric(
        spec.metric,
        snapshot,
        tasks,
        result_items,
        can_goals,
        can_subgoals,
        can_tasks,
        can_results,
    );
    let truncated = rows.len() > MAX_ROWS;
    rows.truncate(MAX_ROWS);
    Ok(TrialReport {
        passed: true,
        checked_at: now,
        summary,
        rows,
        used_sources,
        truncated,
        raw_output: None,
    })
}

pub(super) fn find_tool<'a>(
    store: &'a ProjectToolsStore,
    id: &str,
) -> Result<&'a ProjectTool, ModelError> {
    store
        .tools
        .iter()
        .find(|t| t.id == id)
        .ok_or(ModelError::NotFound("Tool not found"))
}

fn find_tool_mut<'a>(
    tools: &'a mut [ProjectTool],
    id: &str,
) -> Result<&'a mut ProjectTool, ModelError> {
    tools
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or(ModelError::NotFound("Tool not found"))
}

pub(super) fn find_version_idx(tool: &ProjectTool, version_num: u32) -> Result<usize, ModelError> {
    tool.versions
        .iter()
        .position(|v| v.version == version_num)
        .ok_or(ModelError::NotFound("Version not found"))
}

fn push_counts(rows: &mut Vec<TrialRow>, counts: BTreeMap<&str, usize>) {
    for (label, n) in counts {
        rows.push(TrialRow {
            label: label.to_owned(),
            value: n.to_string(),
        });
    }
}

fn metric_owner_workload(tasks: &[&SandboxTaskInput], rows: &mut Vec<TrialRow>) -> String {
    let mut by_owner: BTreeMap<&str, usize> = BTreeMap::new();
    for t in tasks {
        if t.owners.is_empty() {
            *by_owner.entry("unassigned").or_insert(0) += 1;
        } else {
            for o in &t.owners {
                *by_owner.entry(o.as_str()).or_insert(0) += 1;
            }
        }
    }
    let count = by_owner.len();
    push_counts(rows, by_owner);
    format!("Member workload: {count} entries")
}

fn metric_result_digest(
    items: &[&SandboxTaskInput],
    can_tasks: bool,
    can_results: bool,
    rows: &mut Vec<TrialRow>,
) -> String {
    let mut count = 0_usize;
    if can_results {
        for t in items {
            if let Some(txt) = t
                .result_text
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                count += 1;
                let label = if can_tasks {
                    t.title.clone()
                } else {
                    format!("Result #{count}")
                };
                rows.push(TrialRow {
                    label,
                    value: txt.chars().take(120).collect(),
                });
            }
        }
    }
    format!("Result digest: {count} in total")
}

#[allow(clippy::too_many_arguments)]
fn compute_metric(
    metric: SandboxMetric,
    snapshot: &SandboxSnapshotInput,
    tasks: &[&SandboxTaskInput],
    result_items: &[&SandboxTaskInput],
    can_goals: bool,
    can_subgoals: bool,
    can_tasks: bool,
    can_results: bool,
) -> (String, Vec<TrialRow>) {
    let mut rows = Vec::new();
    if can_goals && !snapshot.goal_title.trim().is_empty() {
        rows.push(TrialRow {
            label: "Project goal".into(),
            value: snapshot.goal_title.trim().to_owned(),
        });
    }
    let summary = match metric {
        SandboxMetric::CompletionRate => {
            let active: Vec<_> = tasks.iter().filter(|t| t.status != "cancelled").collect();
            let total = active.len();
            let done = active.iter().filter(|t| t.status == "done").count();
            let pct = (done * 100).checked_div(total).unwrap_or(0);
            rows.push(TrialRow {
                label: "Completed".into(),
                value: format!("{done} / {total} ({pct}%)"),
            });
            format!("Progress on the permitted tasks: {pct}% ({done}/{total})")
        }
        SandboxMetric::StatusCounts => {
            let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
            for t in tasks {
                *counts.entry(t.status.as_str()).or_insert(0) += 1;
            }
            push_counts(&mut rows, counts);
            format!("Breakdown by status: {} task(s)", tasks.len())
        }
        SandboxMetric::OwnerWorkload => metric_owner_workload(tasks, &mut rows),
        SandboxMetric::ResultDigest => {
            metric_result_digest(result_items, can_tasks, can_results, &mut rows)
        }
        SandboxMetric::BlockedItems => {
            let blocked: Vec<_> = tasks.iter().filter(|t| t.status == "blocked").collect();
            for t in &blocked {
                rows.push(TrialRow {
                    label: t.title.clone(),
                    value: "blocked".into(),
                });
            }
            format!("Blocked tasks: {}", blocked.len())
        }
        SandboxMetric::SubgoalProgress => {
            let list = if can_subgoals {
                snapshot.subgoals.as_slice()
            } else {
                &[]
            };
            for sg in list {
                let matched = tasks
                    .iter()
                    .filter(|t| t.subgoal.as_deref() == Some(sg.as_str()))
                    .count();
                rows.push(TrialRow {
                    label: sg.clone(),
                    value: format!("{matched} task(s)"),
                });
            }
            format!("Subgoals in the overview: {}", list.len())
        }
    };
    (summary, rows)
}

fn reconcile_version_consent(tool: &mut ProjectTool) {
    let granted = tool.granted_permissions.clone();
    let disabled = tool.disabled_at.is_some();
    for v in &mut tool.versions {
        v.consent_required = compute_consent_required(
            v.initiator,
            v.source_file.is_some(),
            &granted,
            &v.permissions,
            disabled,
        );
    }
}

/// Only a version that was never activated or rejected is tried.
pub(super) fn check_trialable(ver: &ToolVersion) -> Result<(), ModelError> {
    match ver.status {
        VersionStatus::Draft | VersionStatus::Tested => Ok(()),
        VersionStatus::Rejected => Err(ModelError::Conflict(
            "version_rejected",
            "A rejected version cannot be tried in the sandbox; create a new one".into(),
        )),
        _ => Err(ModelError::Conflict(
            "version_immutable",
            "An activated, disabled or rolled back version cannot be tried again; create a new one"
                .into(),
        )),
    }
}

pub(super) fn apply_trial_report(
    store: &mut ProjectToolsStore,
    tool_id: &str,
    version_num: u32,
    report: TrialReport,
    actor: &str,
    now: u64,
) -> Result<ProjectTool, ModelError> {
    let tool = find_tool_mut(&mut store.tools, tool_id)?;
    let idx = find_version_idx(tool, version_num)?;
    check_trialable(&tool.versions[idx])?;
    let summary = report.summary.clone();
    tool.versions[idx].last_trial = Some(report);
    if tool.versions[idx].status == VersionStatus::Draft {
        tool.versions[idx].status = VersionStatus::Tested;
    }
    tool.updated_at = now;
    push_event(
        &mut store.next_seq,
        tool,
        now,
        actor,
        "trial_run",
        format!("Trial run of v{version_num} in the sandbox: {summary}"),
    );
    let out = tool.clone();
    store.revision += 1;
    Ok(out)
}

pub(super) fn apply_active_run_result(
    store: &mut ProjectToolsStore,
    tool_id: &str,
    active_ver: u32,
    report: TrialReport,
    actor: &str,
    now: u64,
) -> Result<ProjectTool, ModelError> {
    let tool = find_tool_mut(&mut store.tools, tool_id)?;
    if tool.active_version != Some(active_ver) {
        return Err(ModelError::Conflict(
            "revision_conflict",
            "The active version of the tool changed during the run".into(),
        ));
    }
    let summary = report.summary.clone();
    let passed = report.passed;
    if passed {
        tool.last_good_result = Some(report);
        tool.last_run_error = None;
    } else {
        tool.last_run_error = Some(summary.clone());
    }
    tool.updated_at = now;
    push_event(
        &mut store.next_seq,
        tool,
        now,
        actor,
        if passed { "run_ok" } else { "run_failed" },
        if passed {
            format!("Update of v{active_ver}: {summary}")
        } else {
            format!("Update of v{active_ver} failed: {summary}")
        },
    );
    let out = tool.clone();
    store.revision += 1;
    Ok(out)
}

pub(super) fn apply_active_run_error(
    store: &mut ProjectToolsStore,
    tool_id: &str,
    active_ver: u32,
    message: &str,
    actor: &str,
    now: u64,
) -> Result<ProjectTool, ModelError> {
    let tool = find_tool_mut(&mut store.tools, tool_id)?;
    if tool.active_version != Some(active_ver) {
        return Err(ModelError::Conflict(
            "revision_conflict",
            "The active version of the tool changed during the run".into(),
        ));
    }
    let clean_msg: String = message.chars().take(400).collect();
    tool.last_run_error = Some(clean_msg.clone());
    tool.updated_at = now;
    push_event(
        &mut store.next_seq,
        tool,
        now,
        actor,
        "run_failed",
        format!("Run error in v{active_ver}: {clean_msg}"),
    );
    let out = tool.clone();
    store.revision += 1;
    Ok(out)
}

pub(super) fn activate_version(
    store: &mut ProjectToolsStore,
    tool_id: &str,
    version_num: u32,
    consent_granted: bool,
    actor: &str,
    now: u64,
) -> Result<ProjectTool, ModelError> {
    let tool = find_tool_mut(&mut store.tools, tool_id)?;
    let idx = find_version_idx(tool, version_num)?;
    if tool.versions[idx].status == VersionStatus::Rejected {
        return Err(ModelError::Conflict(
            "version_rejected",
            "A rejected version cannot be activated; create a new one".into(),
        ));
    }
    if tool.versions[idx].status == VersionStatus::Active {
        return Err(ModelError::Conflict(
            "already_active",
            "This version of the tool is already active".into(),
        ));
    }
    let Some(trial) = tool.versions[idx].last_trial.as_ref() else {
        return Err(ModelError::Conflict(
            "trial_required",
            "First try the version in the sandbox on the permitted data".into(),
        ));
    };
    if !trial.passed {
        return Err(ModelError::Conflict(
            "trial_failed",
            "A version that failed the sandbox check cannot be activated".into(),
        ));
    }
    let added =
        compute_added_permissions(&tool.granted_permissions, &tool.versions[idx].permissions);
    let needs_consent = compute_consent_required(
        tool.versions[idx].initiator,
        tool.versions[idx].source_file.is_some(),
        &tool.granted_permissions,
        &tool.versions[idx].permissions,
        tool.disabled_at.is_some(),
    );
    if needs_consent && !consent_granted {
        let message = if !added.is_empty() {
            format!(
                "The owner's explicit consent is needed before connecting (new permissions: {})",
                added.join(", ")
            )
        } else if tool.versions[idx].initiator == Initiator::Officer {
            "The owner's explicit consent is needed before connecting (the first officer's initiative)"
                .to_owned()
        } else {
            "The owner's explicit consent is needed before connecting (turning it on again)"
                .to_owned()
        };
        return Err(ModelError::Conflict("consent_required", message));
    }
    for v in &mut tool.versions {
        if v.status == VersionStatus::Active {
            v.status = VersionStatus::Disabled;
        }
    }
    let ver = &mut tool.versions[idx];
    ver.status = VersionStatus::Active;
    ver.activated_at = Some(now);
    if needs_consent {
        ver.consented_at = Some(now);
        ver.consented_by = Some(actor.to_owned());
    }
    let good = ver.last_trial.clone();
    tool.granted_permissions = ver.permissions.clone();
    tool.active_version = Some(version_num);
    tool.disabled_at = None;
    tool.last_good_result = good;
    tool.last_run_error = None;
    tool.updated_at = now;
    reconcile_version_consent(tool);
    push_event(
        &mut store.next_seq,
        tool,
        now,
        actor,
        "activated",
        format!("Version v{version_num} is connected"),
    );
    let out = tool.clone();
    store.revision += 1;
    Ok(out)
}

pub(super) fn reject_version(
    store: &mut ProjectToolsStore,
    tool_id: &str,
    version_num: u32,
    reason: Option<String>,
    actor: &str,
    now: u64,
) -> Result<ProjectTool, ModelError> {
    let tool = find_tool_mut(&mut store.tools, tool_id)?;
    let idx = find_version_idx(tool, version_num)?;
    if tool.versions[idx].status == VersionStatus::Active {
        return Err(ModelError::Conflict(
            "cannot_reject_active",
            "Disable or roll back the active version instead of rejecting it as a draft".into(),
        ));
    }
    let reject_reason = match reason.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s)
            if s.chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) =>
        {
            return Err(ModelError::Invalid(
                "The rejection reason has characters that are not allowed",
            ));
        }
        Some(s) => Some(s.chars().take(240).collect()),
        None => None,
    };
    tool.versions[idx].status = VersionStatus::Rejected;
    tool.versions[idx].reject_reason = reject_reason;
    tool.updated_at = now;
    push_event(
        &mut store.next_seq,
        tool,
        now,
        actor,
        "rejected",
        format!("Version v{version_num} is rejected; the working version is unchanged"),
    );
    let out = tool.clone();
    store.revision += 1;
    Ok(out)
}

pub(super) fn disable_tool(
    store: &mut ProjectToolsStore,
    tool_id: &str,
    actor: &str,
    now: u64,
) -> Result<ProjectTool, ModelError> {
    let tool = find_tool_mut(&mut store.tools, tool_id)?;
    let prev = tool.active_version;
    for v in &mut tool.versions {
        if v.status == VersionStatus::Active {
            v.status = VersionStatus::Disabled;
        }
    }
    tool.active_version = None;
    tool.granted_permissions.clear();
    tool.disabled_at = Some(now);
    tool.updated_at = now;
    reconcile_version_consent(tool);
    push_event(
        &mut store.next_seq,
        tool,
        now,
        actor,
        "disabled",
        match prev {
            Some(v) => {
                format!("The tool is disabled and its permissions revoked (v{v} was active)")
            }
            None => "The tool stays disabled".into(),
        },
    );
    let out = tool.clone();
    store.revision += 1;
    Ok(out)
}

pub(super) fn rollback_tool(
    store: &mut ProjectToolsStore,
    tool_id: &str,
    target_version: u32,
    actor: &str,
    now: u64,
) -> Result<ProjectTool, ModelError> {
    let tool = find_tool_mut(&mut store.tools, tool_id)?;
    let target_idx = find_version_idx(tool, target_version)?;
    let target = &tool.versions[target_idx];
    let was_activated = target.activated_at.is_some();
    let trial_passed = target.last_trial.as_ref().is_some_and(|t| t.passed);
    let missing_perms =
        !compute_added_permissions(&tool.granted_permissions, &target.permissions).is_empty();
    let missing_officer_consent =
        target.initiator == Initiator::Officer && target.consented_at.is_none();
    if !was_activated
        || target.status == VersionStatus::Rejected
        || target.status == VersionStatus::Active
        || !trial_passed
        || missing_perms
        || missing_officer_consent
    {
        return Err(ModelError::Conflict(
            "invalid_rollback_target",
            "Roll back only to a previously activated and approved version that passed its check"
                .into(),
        ));
    }
    let prev = tool.active_version;
    let next_perms = tool.versions[target_idx].permissions.clone();
    let good = tool.versions[target_idx].last_trial.clone();
    for v in &mut tool.versions {
        if v.status == VersionStatus::Active {
            v.status = VersionStatus::RolledBack;
        }
    }
    tool.versions[target_idx].status = VersionStatus::Active;
    tool.active_version = Some(target_version);
    tool.granted_permissions = next_perms;
    tool.disabled_at = None;
    tool.last_good_result = good;
    tool.last_run_error = None;
    tool.updated_at = now;
    reconcile_version_consent(tool);
    push_event(
        &mut store.next_seq,
        tool,
        now,
        actor,
        "rolled_back",
        match prev {
            Some(v) => format!("Rolled back from v{v} to the checked version v{target_version}"),
            None => format!(
                "Rolled back from the disabled state to the checked version v{target_version}"
            ),
        },
    );
    let out = tool.clone();
    store.revision += 1;
    Ok(out)
}

pub(super) fn compare_versions(
    store: &ProjectToolsStore,
    tool_id: &str,
    from_v: u32,
    to_v: u32,
) -> Result<VersionDiff, ModelError> {
    let tool = find_tool(store, tool_id)?;
    let a = &tool.versions[find_version_idx(tool, from_v)?];
    let b = &tool.versions[find_version_idx(tool, to_v)?];

    let a_perm: BTreeSet<&str> = a.permissions.iter().map(String::as_str).collect();
    let b_perm: BTreeSet<&str> = b.permissions.iter().map(String::as_str).collect();

    let source_changed = a.source_sha256 != b.source_sha256;
    Ok(VersionDiff {
        from_version: from_v,
        to_version: to_v,
        added_permissions: b_perm
            .difference(&a_perm)
            .map(|s| (*s).to_owned())
            .collect(),
        removed_permissions: a_perm
            .difference(&b_perm)
            .map(|s| (*s).to_owned())
            .collect(),
        from_metric: a.spec.as_ref().map(|s| s.metric),
        to_metric: b.spec.as_ref().map(|s| s.metric),
        source_changed,
        from_source_bytes: a.source_bytes,
        to_source_bytes: b.source_bytes,
        from_source_sha256: a.source_sha256.clone(),
        to_source_sha256: b.source_sha256.clone(),
    })
}
