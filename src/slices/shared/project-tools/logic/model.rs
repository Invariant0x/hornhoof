//! Domain model of shared/project-tools (F88).
//! All tools live strictly inside one project (`state/project-tools.json`), never receive
//! secrets or cross-project data, require explicit consent for officer initiative or new
//! permissions, and support version comparison, rejection, disable, and rollback without
//! mutating goals, plans, results, or previously working versions.
use super::module::{STANDARD_PERMISSIONS, validate_request_id, validate_source};
use app_core::slug::Slug;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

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
    /// None: a version of the former built-in previews. It is kept to be seen and deleted.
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
    pub source: String,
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

/// Closes a change of `tool`: the next revision of the store, and a line of the tool's history of that number.
fn record(
    revision: &mut u64,
    tool: &mut ProjectTool,
    now: u64,
    actor: &str,
    kind: &str,
    detail: String,
) -> ProjectTool {
    *revision += 1;
    tool.updated_at = now;
    tool.history.push(ToolEvent {
        id: format!("ev-{now}-{revision}"),
        at: now,
        actor: actor.to_owned(),
        kind: kind.to_owned(),
        detail,
    });
    let extra = tool.history.len().saturating_sub(MAX_HISTORY);
    tool.history.drain(..extra);
    tool.clone()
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
    granted: &[String],
    requested: &[String],
    disabled: bool,
) -> bool {
    if initiator == Initiator::Officer || disabled {
        return true;
    }
    requested
        .iter()
        .any(|p| !STANDARD_PERMISSIONS.contains(&p.as_str()) && !granted.iter().any(|g| g == p))
}

pub(super) struct PreparedSource {
    pub source: String,
    pub sha256: String,
}

pub(super) struct PlannedWrite {
    pub tool: ProjectTool,
    pub artifact: (String, u32, PreparedSource),
}

/// The next draft of `tool`, checked: what a new tool and a new version share. `errors` name the purpose and the
/// way to verify in the words of the caller.
fn draft_version(
    tool: &ProjectTool,
    input: ProposeVersionInput,
    errors: [&'static str; 2],
    actor: &str,
    now: u64,
) -> Result<(ToolVersion, PreparedSource), ModelError> {
    let purpose = clean_text(&input.purpose, 400, errors[0])?;
    let verification_hint = clean_text(&input.verification_hint, 300, errors[1])?;
    let inputs = validate_allowlist(&input.inputs, ALLOWED_SOURCES, "data source", true)?;
    let mut permissions =
        validate_allowlist(&input.permissions, ALLOWED_PERMISSIONS, "permission", false)?;
    let (source, bytes, sha256) = validate_source(&input.source)?;
    if !permissions.iter().any(|p| p == "web:read") {
        permissions.push("web:read".to_owned());
        permissions.sort();
    }
    let consent_required = compute_consent_required(
        input.initiator,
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
        source_file: Some(super::module::module_rel_path(&tool.id, number)),
        source_bytes: Some(bytes),
        source_sha256: Some(sha256.clone()),
        request_id: input.request_id,
        status: VersionStatus::Draft,
        consent_required,
        consented_at: None,
        consented_by: None,
        activated_at: None,
        last_trial: None,
    };
    Ok((version, PreparedSource { source, sha256 }))
}

pub(super) fn create_tool_plan(
    store: &mut ProjectToolsStore,
    input: CreateToolInput,
    actor: &str,
    now: u64,
) -> Result<PlannedWrite, ModelError> {
    let request_id = validate_request_id(input.version.request_id.as_deref())?;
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
    let tool = record(
        &mut store.revision,
        &mut tool,
        now,
        actor,
        "created",
        format!("Draft v1 “{name}” is ready in the project sandbox"),
    );
    store.tools.push(tool.clone());
    Ok(PlannedWrite {
        tool,
        artifact: (id, 1, prepared_source),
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
    let tool = record(
        &mut store.revision,
        tool,
        now,
        actor,
        "version_proposed",
        format!("Version v{next_ver} is ready in the sandbox"),
    );
    Ok(PlannedWrite {
        tool,
        artifact: (tool_id.to_owned(), next_ver, prepared_source),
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

fn reconcile_version_consent(tool: &mut ProjectTool) {
    let granted = tool.granted_permissions.clone();
    let disabled = tool.disabled_at.is_some();
    for v in &mut tool.versions {
        v.consent_required =
            compute_consent_required(v.initiator, &granted, &v.permissions, disabled);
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
    let summary = report.summary.clone();
    tool.versions[idx].last_trial = Some(report);
    if tool.versions[idx].status == VersionStatus::Draft {
        tool.versions[idx].status = VersionStatus::Tested;
    }
    Ok(record(
        &mut store.revision,
        tool,
        now,
        actor,
        "trial_run",
        format!("Trial run of v{version_num} in the sandbox: {summary}"),
    ))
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
    let summary = report.summary.clone();
    tool.last_good_result = Some(report);
    tool.last_run_error = None;
    Ok(record(
        &mut store.revision,
        tool,
        now,
        actor,
        "run_ok",
        format!("Update of v{active_ver}: {summary}"),
    ))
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
    let clean_msg: String = message.chars().take(400).collect();
    tool.last_run_error = Some(clean_msg.clone());
    Ok(record(
        &mut store.revision,
        tool,
        now,
        actor,
        "run_failed",
        format!("Run error in v{active_ver}: {clean_msg}"),
    ))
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
    reconcile_version_consent(tool);
    Ok(record(
        &mut store.revision,
        tool,
        now,
        actor,
        "activated",
        format!("Version v{version_num} is connected"),
    ))
}

pub(super) fn reject_version(
    store: &mut ProjectToolsStore,
    tool_id: &str,
    version_num: u32,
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
    tool.versions[idx].status = VersionStatus::Rejected;
    Ok(record(
        &mut store.revision,
        tool,
        now,
        actor,
        "rejected",
        format!("Version v{version_num} is rejected; the working version is unchanged"),
    ))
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
    reconcile_version_consent(tool);
    Ok(record(
        &mut store.revision,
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
    ))
}

/// Its modules go with the next sweep of the folder.
pub(super) fn delete_tool(store: &mut ProjectToolsStore, tool_id: &str) -> Result<(), ModelError> {
    find_tool(store, tool_id)?;
    store.tools.retain(|t| t.id != tool_id);
    store.revision += 1;
    Ok(())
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
    let approved = target.activated_at.is_some()
        && !matches!(
            target.status,
            VersionStatus::Rejected | VersionStatus::Active
        )
        && target.last_trial.as_ref().is_some_and(|t| t.passed)
        && compute_added_permissions(&tool.granted_permissions, &target.permissions).is_empty();
    let Some(prev) = tool.active_version.filter(|_| approved) else {
        return Err(ModelError::Conflict(
            "invalid_rollback_target",
            "Roll back only to a previously activated and approved version that passed its check"
                .into(),
        ));
    };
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
    tool.last_good_result = good;
    tool.last_run_error = None;
    reconcile_version_consent(tool);
    Ok(record(
        &mut store.revision,
        tool,
        now,
        actor,
        "rolled_back",
        format!("Rolled back from v{prev} to the checked version v{target_version}"),
    ))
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
        source_changed,
        from_source_bytes: a.source_bytes,
        to_source_bytes: b.source_bytes,
        from_source_sha256: a.source_sha256.clone(),
        to_source_sha256: b.source_sha256.clone(),
    })
}
