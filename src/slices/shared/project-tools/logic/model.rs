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
const FORBIDDEN_MARKERS: &[&str] = &[
    "secret",
    "vault",
    "credential",
    "token",
    "other_project",
    "other-project",
    "cross_project",
    "shell",
    "exec",
    "network",
    "http",
    "fs:",
    "env",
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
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
    pub blocked_sources: Vec<String>,
    #[serde(default)]
    pub total_tasks: usize,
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
    pub added_permissions: Vec<String>,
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
    #[serde(default)]
    pub requested_extra_sources: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct VersionDiff {
    pub from_version: u32,
    pub to_version: u32,
    pub purpose_changed: bool,
    pub from_purpose: String,
    pub to_purpose: String,
    pub added_inputs: Vec<String>,
    pub removed_inputs: Vec<String>,
    pub added_permissions: Vec<String>,
    pub removed_permissions: Vec<String>,
    pub spec_changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_metric: Option<SandboxMetric>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_metric: Option<SandboxMetric>,
    pub from_status: VersionStatus,
    pub to_status: VersionStatus,
    pub source_changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_source_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_source_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_source_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_source_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_source: Option<String>,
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

pub(super) fn check_no_forbidden(values: &[String]) -> Result<(), ModelError> {
    for value in values {
        let lower = value.trim().to_ascii_lowercase();
        if FORBIDDEN_MARKERS.iter().any(|m| lower.contains(m)) {
            return Err(ModelError::SandboxViolation(format!(
                "Песочница проекта запрещает доступ к «{}» (секреты, другие проекты и системные права закрыты по умолчанию)",
                value.trim()
            )));
        }
    }
    Ok(())
}

fn validate_allowlist(
    values: &[String],
    allowed: &[&str],
    label: &str,
    allow_empty: bool,
) -> Result<Vec<String>, ModelError> {
    check_no_forbidden(values)?;
    let mut unique = BTreeSet::new();
    for raw in values {
        let item = raw.trim().to_ascii_lowercase();
        if item.is_empty() {
            continue;
        }
        if !allowed.contains(&item.as_str()) {
            return Err(ModelError::SandboxViolation(format!(
                "Недопустимое значение {label}: «{item}»"
            )));
        }
        unique.insert(item);
    }
    if unique.is_empty() && !allow_empty {
        return Err(ModelError::Invalid(
            "Нужно указать хотя бы одно разрешённое значение",
        ));
    }
    Ok(unique.into_iter().collect())
}

fn validate_spec(spec: &ToolSpec) -> Result<ToolSpec, ModelError> {
    if let Some(status) = &spec.filter_status {
        let s = status.trim();
        if !s.is_empty()
            && !matches!(
                s,
                "pending" | "active" | "done" | "blocked" | "cancelled" | "handed-off"
            )
        {
            return Err(ModelError::Invalid("Некорректный фильтр статуса задач"));
        }
    }
    if let Some(limit) = spec.limit
        && (limit == 0 || limit > 50)
    {
        return Err(ModelError::Invalid("Лимит выборки должен быть от 1 до 50"));
    }
    Ok(ToolSpec {
        metric: spec.metric,
        filter_status: spec
            .filter_status
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        limit: spec.limit,
    })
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
            "Выбранный режим песочницы требует источник «{req_src}» и разрешение «{req_perm}»"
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
            let validated = validate_spec(s)?;
            validate_metric_access(validated.metric, inputs, permissions)?;
            Some(validated)
        }
        (None, true) => None,
        (None, false) => {
            return Err(ModelError::Invalid(
                "Укажите режим песочницы или исходный код модуля",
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

pub(super) fn create_tool_plan(
    store: &mut ProjectToolsStore,
    input: CreateToolInput,
    actor: &str,
    now: u64,
) -> Result<PlannedWrite, ModelError> {
    let request_id = validate_request_id(input.request_id.as_deref())?;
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
            "Достигнут предел инструментов в этом проекте".into(),
        ));
    }
    let name = clean_line(
        &input.name,
        80,
        "Укажите название инструмента (до 80 символов)",
    )?;
    let purpose = clean_text(&input.purpose, 400, "Опишите назначение инструмента")?;
    let verification_hint = clean_text(
        &input.verification_hint,
        300,
        "Опишите способ проверить пользу инструмента",
    )?;
    let has_source = input.source.is_some();
    let inputs = validate_allowlist(
        &input.inputs,
        ALLOWED_SOURCES,
        "источника данных",
        has_source,
    )?;
    let mut permissions =
        validate_allowlist(&input.permissions, ALLOWED_PERMISSIONS, "разрешения", false)?;
    let (spec, prepared_source) = validate_spec_and_source(
        input.spec.as_ref(),
        input.source.as_deref(),
        &inputs,
        &permissions,
    )?;
    let is_js = prepared_source.is_some();
    if is_js && !permissions.iter().any(|p| p == "web:read") {
        permissions.push("web:read".to_owned());
        permissions.sort();
    }
    let added_permissions = permissions.clone();
    let consent_required =
        compute_consent_required(input.initiator, is_js, &[], &permissions, false);

    let id = slug_id(&name, &store.tools);
    let source_file = prepared_source
        .as_ref()
        .map(|_| super::module::module_rel_path(&id, 1));
    let source_bytes = prepared_source.as_ref().map(|s| s.bytes);
    let source_sha256 = prepared_source.as_ref().map(|s| s.sha256.clone());

    let v1 = ToolVersion {
        version: 1,
        created_at: now,
        created_by: actor.to_owned(),
        initiator: input.initiator,
        purpose,
        inputs,
        permissions,
        verification_hint,
        spec,
        source_file,
        source_bytes,
        source_sha256,
        request_id,
        status: VersionStatus::Draft,
        consent_required,
        added_permissions,
        consented_at: None,
        consented_by: None,
        activated_at: None,
        reject_reason: None,
        last_trial: None,
    };
    let mut tool = ProjectTool {
        id: id.clone(),
        name: name.clone(),
        kind: input.kind,
        active_version: None,
        granted_permissions: Vec::new(),
        versions: vec![v1],
        history: Vec::new(),
        disabled_at: None,
        last_good_result: None,
        last_run_error: None,
        created_at: now,
        updated_at: now,
    };
    push_event(
        &mut store.next_seq,
        &mut tool,
        now,
        actor,
        "created",
        format!("Подготовлен черновик v1 «{name}» в песочнице проекта"),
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
            "Достигнут предел версий инструмента".into(),
        ));
    }
    let purpose = clean_text(&input.purpose, 400, "Опишите назначение версии")?;
    let verification_hint = clean_text(
        &input.verification_hint,
        300,
        "Опишите способ проверить пользу версии",
    )?;
    let has_source = input.source.is_some();
    let inputs = validate_allowlist(
        &input.inputs,
        ALLOWED_SOURCES,
        "источника данных",
        has_source,
    )?;
    let mut permissions =
        validate_allowlist(&input.permissions, ALLOWED_PERMISSIONS, "разрешения", false)?;
    let (spec, prepared_source) = validate_spec_and_source(
        input.spec.as_ref(),
        input.source.as_deref(),
        &inputs,
        &permissions,
    )?;
    let is_js = prepared_source.is_some();
    if is_js && !permissions.iter().any(|p| p == "web:read") {
        permissions.push("web:read".to_owned());
        permissions.sort();
    }
    let added_permissions = compute_added_permissions(&tool.granted_permissions, &permissions);
    let consent_required = compute_consent_required(
        input.initiator,
        is_js,
        &tool.granted_permissions,
        &permissions,
        tool.disabled_at.is_some(),
    );

    let next_ver = tool.versions.iter().map(|v| v.version).max().unwrap_or(0) + 1;
    let source_file = prepared_source
        .as_ref()
        .map(|_| super::module::module_rel_path(tool_id, next_ver));
    let source_bytes = prepared_source.as_ref().map(|s| s.bytes);
    let source_sha256 = prepared_source.as_ref().map(|s| s.sha256.clone());

    tool.versions.push(ToolVersion {
        version: next_ver,
        created_at: now,
        created_by: actor.to_owned(),
        initiator: input.initiator,
        purpose,
        inputs,
        permissions,
        verification_hint,
        spec,
        source_file,
        source_bytes,
        source_sha256,
        request_id,
        status: VersionStatus::Draft,
        consent_required,
        added_permissions,
        consented_at: None,
        consented_by: None,
        activated_at: None,
        reject_reason: None,
        last_trial: None,
    });
    tool.updated_at = now;
    let mut seq = store.next_seq;
    push_event(
        &mut seq,
        tool,
        now,
        actor,
        "version_proposed",
        format!("Подготовлена версия v{next_ver} в песочнице"),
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

fn collect_sandbox_inputs<'a>(
    ver: &ToolVersion,
    snapshot: &'a SandboxSnapshotInput,
    can_tasks: bool,
    can_results: bool,
) -> (Vec<&'a SandboxTaskInput>, Vec<&'a SandboxTaskInput>, usize) {
    let filter_status = ver.spec.as_ref().and_then(|s| s.filter_status.as_deref());
    let metric = ver.spec.as_ref().map(|s| s.metric);
    let tasks: Vec<&SandboxTaskInput> = if can_tasks {
        snapshot
            .tasks
            .iter()
            .filter(|t| filter_status.is_none_or(|f| t.status == f))
            .collect()
    } else {
        Vec::new()
    };
    let result_items: Vec<&SandboxTaskInput> = if can_results {
        if can_tasks {
            tasks.clone()
        } else {
            snapshot.tasks.iter().collect()
        }
    } else {
        Vec::new()
    };
    let total_tasks = if can_tasks {
        if metric == Some(SandboxMetric::CompletionRate) {
            tasks.iter().filter(|t| t.status != "cancelled").count()
        } else {
            tasks.len()
        }
    } else if can_results {
        result_items
            .iter()
            .filter(|t| {
                t.result_text
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty())
            })
            .count()
    } else {
        0
    };
    (tasks, result_items, total_tasks)
}

pub(super) fn evaluate_sandbox(
    ver: &ToolVersion,
    snapshot: &SandboxSnapshotInput,
    now: u64,
) -> Result<TrialReport, ModelError> {
    let spec = ver
        .spec
        .as_ref()
        .ok_or(ModelError::Invalid("У версии нет режима песочницы"))?;
    check_no_forbidden(&snapshot.requested_extra_sources)?;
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

    let (tasks, result_items, total_tasks) =
        collect_sandbox_inputs(ver, snapshot, can_tasks, can_results);
    let (summary, mut rows) = compute_metric(
        spec.metric,
        snapshot,
        &tasks,
        &result_items,
        can_goals,
        can_subgoals,
        can_tasks,
        can_results,
    );
    let row_limit = spec.limit.unwrap_or(20);
    let truncated = rows.len() > row_limit;
    if truncated {
        rows.truncate(row_limit);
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
        .ok_or(ModelError::NotFound("Инструмент не найден"))
}

fn find_tool_mut<'a>(
    tools: &'a mut [ProjectTool],
    id: &str,
) -> Result<&'a mut ProjectTool, ModelError> {
    tools
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or(ModelError::NotFound("Инструмент не найден"))
}

pub(super) fn find_version_idx(tool: &ProjectTool, version_num: u32) -> Result<usize, ModelError> {
    tool.versions
        .iter()
        .position(|v| v.version == version_num)
        .ok_or(ModelError::NotFound("Версия не найдена"))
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
    format!("Нагрузка участников: {count} записей")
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
                    format!("Результат #{count}")
                };
                rows.push(TrialRow {
                    label,
                    value: txt.chars().take(120).collect(),
                });
            }
        }
    }
    format!("Сводка результатов: {count} шт.")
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
            label: "Цель проекта".into(),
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
                label: "Выполнено".into(),
                value: format!("{done} / {total} ({pct}%)"),
            });
            format!("Готовность по разрешённым задачам: {pct}% ({done}/{total})")
        }
        SandboxMetric::StatusCounts => {
            let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
            for t in tasks {
                *counts.entry(t.status.as_str()).or_insert(0) += 1;
            }
            push_counts(&mut rows, counts);
            format!("Разбор по статусам: {} задач", tasks.len())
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
            format!("Заблокированных задач: {}", blocked.len())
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
                    value: format!("{matched} задач"),
                });
            }
            format!("Подцелей в обзоре: {}", list.len())
        }
    };
    (summary, rows)
}

fn reconcile_version_consent(tool: &mut ProjectTool) {
    let granted = tool.granted_permissions.clone();
    let disabled = tool.disabled_at.is_some();
    for v in &mut tool.versions {
        let added = compute_added_permissions(&granted, &v.permissions);
        v.consent_required = compute_consent_required(
            v.initiator,
            v.source_file.is_some(),
            &granted,
            &v.permissions,
            disabled,
        );
        v.added_permissions = added;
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
    if tool.versions[idx].status == VersionStatus::Rejected {
        return Err(ModelError::Conflict(
            "version_rejected",
            "Отклонённую версию нельзя проверять в песочнице — создайте новую".into(),
        ));
    }
    if !matches!(
        tool.versions[idx].status,
        VersionStatus::Draft | VersionStatus::Tested
    ) {
        return Err(ModelError::Conflict(
            "version_immutable",
            "Нельзя перезапускать пробу для уже активированной, отключённой или откаченной версии — создайте новую".into(),
        ));
    }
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
        format!("Пробный запуск v{version_num} в песочнице: {summary}"),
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
            "Активная версия инструмента изменилась во время запуска".into(),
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
            format!("Обновление v{active_ver}: {summary}")
        } else {
            format!("Сбой обновления v{active_ver}: {summary}")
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
            "Активная версия инструмента изменилась во время запуска".into(),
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
        format!("Ошибка запуска v{active_ver}: {clean_msg}"),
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
            "Отклонённую версию нельзя активировать — создайте новую".into(),
        ));
    }
    if tool.versions[idx].status == VersionStatus::Active {
        return Err(ModelError::Conflict(
            "already_active",
            "Эта версия инструмента уже активна".into(),
        ));
    }
    let Some(trial) = tool.versions[idx].last_trial.as_ref() else {
        return Err(ModelError::Conflict(
            "trial_required",
            "Сначала проверьте версию в песочнице на разрешённых данных".into(),
        ));
    };
    if !trial.passed {
        return Err(ModelError::Conflict(
            "trial_failed",
            "Нельзя активировать версию, не прошедшую проверку песочницы".into(),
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
        return Err(ModelError::Conflict(
            "consent_required",
            format!(
                "Требуется явное согласие владельца перед подключением (новые права: {})",
                if added.is_empty() {
                    if tool.versions[idx].initiator == Initiator::Officer {
                        "инициатива старпома".to_owned()
                    } else {
                        "повторное включение".to_owned()
                    }
                } else {
                    added.join(", ")
                }
            ),
        ));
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
        format!("Подключена версия v{version_num}"),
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
            "Активную версию нужно отключить или откатить, а не отклонить как черновик".into(),
        ));
    }
    let reject_reason = match reason.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s)
            if s.chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) =>
        {
            return Err(ModelError::Invalid(
                "Причина отклонения содержит недопустимые символы",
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
        format!("Отклонена версия v{version_num} без изменения рабочей версии"),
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
            Some(v) => format!("Инструмент отключён и права отозваны (ранее активна v{v})"),
            None => "Инструмент остаётся отключённым".into(),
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
            "Откатить можно только на ранее активированную и согласованную версию с успешной проверкой".into(),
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
        format!(
            "Откат с {} на проверенную версию v{target_version}",
            prev.map_or_else(|| "отключённого состояния".to_owned(), |v| format!("v{v}"))
        ),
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

    let a_in: BTreeSet<&str> = a.inputs.iter().map(String::as_str).collect();
    let b_in: BTreeSet<&str> = b.inputs.iter().map(String::as_str).collect();
    let a_perm: BTreeSet<&str> = a.permissions.iter().map(String::as_str).collect();
    let b_perm: BTreeSet<&str> = b.permissions.iter().map(String::as_str).collect();

    let source_changed = a.source_sha256 != b.source_sha256;
    Ok(VersionDiff {
        from_version: from_v,
        to_version: to_v,
        purpose_changed: a.purpose != b.purpose,
        from_purpose: a.purpose.clone(),
        to_purpose: b.purpose.clone(),
        added_inputs: b_in.difference(&a_in).map(|s| (*s).to_owned()).collect(),
        removed_inputs: a_in.difference(&b_in).map(|s| (*s).to_owned()).collect(),
        added_permissions: b_perm
            .difference(&a_perm)
            .map(|s| (*s).to_owned())
            .collect(),
        removed_permissions: a_perm
            .difference(&b_perm)
            .map(|s| (*s).to_owned())
            .collect(),
        spec_changed: a.spec != b.spec,
        from_metric: a.spec.as_ref().map(|s| s.metric),
        to_metric: b.spec.as_ref().map(|s| s.metric),
        from_status: a.status,
        to_status: b.status,
        source_changed,
        from_source_bytes: a.source_bytes,
        to_source_bytes: b.source_bytes,
        from_source_sha256: a.source_sha256.clone(),
        to_source_sha256: b.source_sha256.clone(),
        from_source: None,
        to_source: None,
    })
}
