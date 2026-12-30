//! HTTP API for shared/project-tools (F88): isolated per-project sandboxed tools,
//! JS modules, extensions, and dashboards with preview trials, explicit consent,
//! version comparison, rejection, disable, rollback, and lock-free execution.

#[path = "model.rs"]
mod model;
#[path = "module.rs"]
mod module;
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use app_core::clock::now_ms;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, LazyLock, Mutex},
};

use app_core::access::Access;
use app_platform::errors::ApiErr;
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use model::{
    CreateToolInput, ModelError, ProjectToolsStore, ProposeVersionInput, SandboxSnapshotInput,
    ToolVersion, TrialReport, activate_version, apply_active_run_error, apply_active_run_result,
    apply_trial_report, check_trialable, compare_versions, create_tool_plan, delete_tool,
    disable_tool, find_tool, find_version_idx, propose_version_plan, reject_version, rollback_tool,
};
use module::{
    build_filtered_input, load_module_artifact, output_to_trial_report, save_module_artifact,
    sweep_modules, validate_request_id,
};
use serde::Deserialize;
use serde_json::{Value, json};

const SLICE_ID: &str = "shared/project-tools";
const STORE_PATH: &str = "state/project-tools.json";
const MAX_BODY: usize = 64 * 1024;
const MAX_CREATE_BODY: usize = 160 * 1024;
/// A trial and a run carry the project's data as the screen holds it, so as much as its documents may hold; the module
/// gets only what it is allowed, and that is bounded on its own.
const MAX_TRIAL_BODY: usize = app_platform::BODY_BYTES;
/// The one lock of the production store: every request of this process goes through the same configured store.
static PROCESS_STORE_LOCK: LazyLock<Arc<Mutex<()>>> = LazyLock::new(|| Arc::new(Mutex::new(())));

type RunnerFn = Arc<
    dyn Fn(String, Value) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>
        + Send
        + Sync,
>;

#[derive(Clone)]
struct Deps {
    store: Arc<dyn Fn() -> Result<SliceStore, StoreError> + Send + Sync>,
    /// Serialises the read-modify-write of this store. It belongs to the store, not to the process: production shares
    /// one for its one store, and a separate store (a test rig) has its own, so the lock-free check of the runner sees
    /// only this store's holders.
    lock: Arc<Mutex<()>>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    paused: Arc<dyn Fn() -> bool + Send + Sync>,
    runner: RunnerFn,
    /// The slice's own folder (grant `modules`), where the store keeps the module files: orphans are swept through it,
    /// never through a path of the store.
    modules: Arc<dyn Fn() -> std::io::Result<super::Dir> + Send + Sync>,
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| Store::configured().for_slice(SLICE_ID)),
            lock: PROCESS_STORE_LOCK.clone(),
            clock: Arc::new(now_ms),
            paused: Arc::new(app_core::pause::is_paused),
            modules: Arc::new(|| super::resources().dir("modules")),
            runner: Arc::new(|source, input| {
                Box::pin(async move {
                    app_platform::work::module_runner::execute(&source, &input).await
                })
            }),
        }
    }
}

impl From<ModelError> for ApiErr {
    fn from(err: ModelError) -> Self {
        match err {
            ModelError::Invalid(msg) => Self {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                code: "invalid_input",
                message: msg.to_owned(),
            },
            ModelError::SandboxViolation(message) => Self {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                code: "sandbox_violation",
                message,
            },
            ModelError::NotFound(msg) => Self {
                status: StatusCode::NOT_FOUND,
                code: "not_found",
                message: msg.to_owned(),
            },
            ModelError::Conflict(code, message) => Self {
                status: StatusCode::CONFLICT,
                code,
                message,
            },
        }
    }
}

fn revision_conflict(expected: u64, actual: u64) -> ApiErr {
    ApiErr {
        status: StatusCode::CONFLICT,
        code: "revision_conflict",
        message: format!(
            "The state of the tools changed (expected revision {expected}, current {actual})"
        ),
    }
}

fn require_member(access: Option<Extension<Access>>) -> Result<String, ApiErr> {
    let user = access
        .and_then(|Extension(a)| (!a.outsider()).then_some(a.user).flatten())
        .ok_or_else(|| ApiErr {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            message: "Only a signed-in local member has access".into(),
        })?;
    Ok(user.id)
}

fn require_owner(access: Option<Extension<Access>>) -> Result<String, ApiErr> {
    app_platform::access::captain(access)
        .map(|user| user.id)
        .map_err(|_| ApiErr {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            message: "Only the captain can manage the project tools".into(),
        })
}

fn check_paused(deps: &Deps) -> Result<(), ApiErr> {
    if (deps.paused)() {
        return Err(ApiErr {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "paused",
            message: "Work is paused".into(),
        });
    }
    Ok(())
}

fn load_store(store: &SliceStore) -> Result<ProjectToolsStore, ApiErr> {
    match store.read_json::<ProjectToolsStore>(STORE_PATH) {
        Ok(Some(data)) => Ok(data),
        Ok(None) => Ok(ProjectToolsStore::default()),
        Err(err) => Err(ApiErr::from(StoreError::Io(err))),
    }
}

fn mutate<T, F>(
    deps: &Deps,
    expected_revision: u64,
    hold_on_pause: bool,
    f: F,
) -> Result<(u64, T), ApiErr>
where
    F: FnOnce(&mut ProjectToolsStore) -> Result<T, ModelError>,
{
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    if hold_on_pause {
        check_paused(deps)?;
    }
    let storage = (deps.store)().map_err(ApiErr::from)?;
    let mut data = load_store(&storage)?;
    if data.revision != expected_revision {
        return Err(revision_conflict(expected_revision, data.revision));
    }
    let output = f(&mut data)?;
    storage
        .write_json(STORE_PATH, &data)
        .map_err(ApiErr::from)?;
    Ok((data.revision, output))
}

fn commit_planned_write<F>(
    deps: &Deps,
    expected_revision: u64,
    request_id: Option<&str>,
    dedup_tool_id: Option<&str>,
    plan_fn: F,
) -> Result<(u64, model::ProjectTool), ApiErr>
where
    F: FnOnce(&mut ProjectToolsStore) -> Result<model::PlannedWrite, ModelError>,
{
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    check_paused(deps)?;
    let storage = (deps.store)().map_err(ApiErr::from)?;
    let mut data = load_store(&storage)?;
    if let Some(rid) = validate_request_id(request_id)? {
        let existing = data.tools.iter().find(|t| {
            dedup_tool_id.is_none_or(|id| t.id == id)
                && t.versions
                    .iter()
                    .any(|v| v.request_id.as_deref() == Some(rid.as_str()))
        });
        if let Some(tool) = existing {
            return Ok((data.revision, tool.clone()));
        }
    }
    if data.revision != expected_revision {
        return Err(revision_conflict(expected_revision, data.revision));
    }
    let planned = plan_fn(&mut data)?;
    let (tool_id, ver, src) = planned.artifact;
    save_module_artifact(&storage, &tool_id, ver, &src.source, &src.sha256)?;
    storage.write_json(STORE_PATH, &data)?;
    if let Ok(root) = (deps.modules)() {
        sweep_modules(&root, &data);
    }
    Ok((data.revision, planned.tool))
}

/// The first officer's `propose_module`: a draft, a new one or the next version of the tool of that name. The
/// captain tries it and turns it on in the screen of the tools.
pub(super) fn propose(actor: &str, input: Value) -> Result<Value, ApiErr> {
    propose_with(&Deps::production(), actor, input)
}

fn propose_with(deps: &Deps, actor: &str, mut input: Value) -> Result<Value, ApiErr> {
    if let Some(permissions) = input["permissions"].as_array_mut()
        && !permissions.iter().any(|p| p == "web:read")
    {
        permissions.push(json!("web:read"));
    }
    let name = input["name"].as_str().unwrap_or_default().trim().to_lowercase();
    let (revision, known) = {
        let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
        let data = load_store(&(deps.store)().map_err(ApiErr::from)?)?;
        let mut tools = data.tools.iter();
        let known = tools.find(|t| t.name.trim().to_lowercase() == name);
        (data.revision, known.map(|t| t.id.clone()))
    };
    let invalid = |_| ApiErr::from(ModelError::Invalid("A module needs name, kind, purpose, inputs, permissions, verificationHint and source"));
    let now = (deps.clock)();
    let (_, tool) = match known {
        Some(id) => {
            let version: ProposeVersionInput = serde_json::from_value(input).map_err(invalid)?;
            commit_planned_write(deps, revision, None, Some(&id), |data| {
                propose_version_plan(data, &id, version, actor, now)
            })?
        }
        None => {
            let draft: CreateToolInput = serde_json::from_value(input).map_err(invalid)?;
            commit_planned_write(deps, revision, None, None, |data| {
                create_tool_plan(data, draft, actor, now)
            })?
        }
    };
    let version = tool.versions.last().map_or(1, |v| v.version);
    Ok(json!({ "done": format!(
        "{} v{version} is saved as a draft. The captain tries it and turns it on in the dashboard: tell them.",
        tool.name
    ) }))
}

pub(super) fn router() -> Router {
    routes(Deps::production())
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route(
            "/",
            get(get_state)
                .post(post_tool)
                .layer(DefaultBodyLimit::max(MAX_CREATE_BODY)),
        )
        .route("/{id}", delete(delete_one))
        .route(
            "/{id}/versions",
            post(post_version).layer(DefaultBodyLimit::max(MAX_CREATE_BODY)),
        )
        .route(
            "/{id}/versions/{version}/trial",
            post(post_trial).layer(DefaultBodyLimit::max(MAX_TRIAL_BODY)),
        )
        .route("/{id}/versions/{version}/source", get(get_version_source))
        .route(
            "/{id}/versions/{version}/activate",
            post(post_activate).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/versions/{version}/reject",
            post(post_reject).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/run",
            post(post_run).layer(DefaultBodyLimit::max(MAX_TRIAL_BODY)),
        )
        .route(
            "/{id}/disable",
            post(post_disable).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/rollback",
            post(post_rollback).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route("/{id}/compare", get(get_compare))
        .with_state(deps)
}

async fn get_state(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
) -> Result<impl IntoResponse, ApiErr> {
    require_member(access)?;
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let data = load_store(&(deps.store)().map_err(ApiErr::from)?)?;
    Ok(Json(json!({
        "revision": data.revision,
        "paused": (deps.paused)(),
        "tools": data.tools,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateBody {
    expected_revision: u64,
    #[serde(flatten)]
    input: CreateToolInput,
}

async fn post_tool(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Json(body): Json<CreateBody>,
) -> Result<impl IntoResponse, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let req_id = body.input.version.request_id.clone();
    let (revision, tool) = commit_planned_write(
        &deps,
        body.expected_revision,
        req_id.as_deref(),
        None,
        |data| create_tool_plan(data, body.input, &actor, now),
    )?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "revision": revision, "tool": tool })),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProposeBody {
    expected_revision: u64,
    #[serde(flatten)]
    input: ProposeVersionInput,
}

async fn post_version(
    State(deps): State<Deps>,
    Path(id): Path<String>,
    access: Option<Extension<Access>>,
    Json(body): Json<ProposeBody>,
) -> Result<impl IntoResponse, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let req_id = body.input.request_id.clone();
    let (revision, tool) = commit_planned_write(
        &deps,
        body.expected_revision,
        req_id.as_deref(),
        Some(&id),
        |data| propose_version_plan(data, &id, body.input, &actor, now),
    )?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "revision": revision, "tool": tool })),
    ))
}

struct ExecutionPlan {
    source: String,
    input: Value,
    used_sources: Vec<String>,
}

fn version_source(storage: &SliceStore, ver: &ToolVersion) -> Result<String, ApiErr> {
    let rel = ver.source_file.as_deref().ok_or_else(|| ApiErr {
        status: StatusCode::NOT_FOUND,
        code: "no_source",
        message: "This version has no JS source code".into(),
    })?;
    let artifact = load_module_artifact(storage, rel)
        .map_err(|e| ApiErr::from(StoreError::Io(e)))?
        .ok_or_else(|| ApiErr {
            status: StatusCode::NOT_FOUND,
            code: "source_missing",
            message: "The module source file is not found".into(),
        })?;
    Ok(artifact.source)
}

fn prepare_execution(
    storage: &SliceStore,
    ver: &ToolVersion,
    snapshot: &SandboxSnapshotInput,
) -> Result<ExecutionPlan, ApiErr> {
    let source = version_source(storage, ver)?;
    let (input, used_sources) = build_filtered_input(ver, snapshot)?;
    Ok(ExecutionPlan {
        source,
        input,
        used_sources,
    })
}

/// What the module gave, or why it failed.
async fn execute_plan(deps: &Deps, plan: ExecutionPlan, now: u64) -> Result<TrialReport, String> {
    let output = (deps.runner)(plan.source, plan.input).await?;
    Ok(output_to_trial_report(output, plan.used_sources, now))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrialBody {
    expected_revision: u64,
    #[serde(default)]
    snapshot: SandboxSnapshotInput,
}

async fn post_trial(
    State(deps): State<Deps>,
    Path((id, version)): Path<(String, u32)>,
    access: Option<Extension<Access>>,
    Json(body): Json<TrialBody>,
) -> Result<impl IntoResponse, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();

    // Phase 1: short lock to validate state, build filtered input, and load source.
    let plan = {
        let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
        check_paused(&deps)?;
        let storage = (deps.store)().map_err(ApiErr::from)?;
        let data = load_store(&storage)?;
        if data.revision != body.expected_revision {
            return Err(revision_conflict(body.expected_revision, data.revision));
        }
        let tool = find_tool(&data, &id)?;
        let idx = find_version_idx(tool, version)?;
        let ver = &tool.versions[idx];
        check_trialable(ver)?;
        prepare_execution(&storage, ver, &body.snapshot)?
    };

    // Phase 2: execute strictly outside the store lock.
    let trial = match execute_plan(&deps, plan, now).await {
        Ok(report) => report,
        Err(msg) => TrialReport {
            passed: false,
            checked_at: now,
            summary: msg.chars().take(400).collect(),
            rows: Vec::new(),
            used_sources: Vec::new(),
            truncated: false,
            raw_output: None,
        },
    };

    // Phase 3: short lock to re-verify pause + revision and persist result.
    let (revision, tool) = mutate(&deps, body.expected_revision, true, |data| {
        apply_trial_report(data, &id, version, trial.clone(), &actor, now)
    })?;
    Ok(Json(
        json!({ "revision": revision, "tool": tool, "trial": trial }),
    ))
}

async fn post_run(
    State(deps): State<Deps>,
    Path(id): Path<String>,
    access: Option<Extension<Access>>,
    Json(body): Json<TrialBody>,
) -> Result<Response, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();

    // Phase 1: short lock to validate active version, filter input, and read source.
    let (active_ver, plan) = {
        let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
        check_paused(&deps)?;
        let storage = (deps.store)().map_err(ApiErr::from)?;
        let data = load_store(&storage)?;
        if data.revision != body.expected_revision {
            return Err(revision_conflict(body.expected_revision, data.revision));
        }
        let tool = find_tool(&data, &id)?;
        let active_ver = tool.active_version.ok_or_else(|| {
            ModelError::Conflict("not_active", "The tool has no active version".into())
        })?;
        let idx = find_version_idx(tool, active_ver)?;
        let ver = &tool.versions[idx];
        (
            active_ver,
            prepare_execution(&storage, ver, &body.snapshot)?,
        )
    };

    // Phase 2: execute strictly outside the store lock.
    let outcome = execute_plan(&deps, plan, now).await;

    // Phase 3: short lock to re-verify pause + revision and record outcome safely.
    match outcome {
        Ok(report) => {
            let (revision, tool) = mutate(&deps, body.expected_revision, true, |data| {
                apply_active_run_result(data, &id, active_ver, report.clone(), &actor, now)
            })?;
            Ok(
                Json(json!({ "revision": revision, "tool": tool, "trial": report }))
                    .into_response(),
            )
        }
        Err(msg) => {
            let (revision, tool) = mutate(&deps, body.expected_revision, true, |data| {
                apply_active_run_error(data, &id, active_ver, &msg, &actor, now)
            })?;
            Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({
                    "error": msg,
                    "code": "module_run_failed",
                    "revision": revision,
                    "tool": tool,
                })),
            )
                .into_response())
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivateBody {
    expected_revision: u64,
    #[serde(default)]
    consent_granted: bool,
}

async fn post_activate(
    State(deps): State<Deps>,
    Path((id, version)): Path<(String, u32)>,
    access: Option<Extension<Access>>,
    Json(body): Json<ActivateBody>,
) -> Result<impl IntoResponse, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, tool) = mutate(&deps, body.expected_revision, true, |data| {
        activate_version(data, &id, version, body.consent_granted, &actor, now)
    })?;
    Ok(Json(json!({ "revision": revision, "tool": tool })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RevOnlyBody {
    expected_revision: u64,
}

async fn post_reject(
    State(deps): State<Deps>,
    Path((id, version)): Path<(String, u32)>,
    access: Option<Extension<Access>>,
    Json(body): Json<RevOnlyBody>,
) -> Result<impl IntoResponse, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, tool) = mutate(&deps, body.expected_revision, false, |data| {
        reject_version(data, &id, version, &actor, now)
    })?;
    Ok(Json(json!({ "revision": revision, "tool": tool })))
}

async fn post_disable(
    State(deps): State<Deps>,
    Path(id): Path<String>,
    access: Option<Extension<Access>>,
    Json(body): Json<RevOnlyBody>,
) -> Result<impl IntoResponse, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, tool) = mutate(&deps, body.expected_revision, false, |data| {
        disable_tool(data, &id, &actor, now)
    })?;
    Ok(Json(json!({ "revision": revision, "tool": tool })))
}

async fn delete_one(
    State(deps): State<Deps>,
    Path(id): Path<String>,
    access: Option<Extension<Access>>,
    Json(body): Json<RevOnlyBody>,
) -> Result<impl IntoResponse, ApiErr> {
    require_owner(access)?;
    let (revision, ()) = mutate(&deps, body.expected_revision, true, |data| {
        delete_tool(data, &id)
    })?;
    Ok(Json(json!({ "revision": revision })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RollbackBody {
    expected_revision: u64,
    target_version: u32,
}

async fn post_rollback(
    State(deps): State<Deps>,
    Path(id): Path<String>,
    access: Option<Extension<Access>>,
    Json(body): Json<RollbackBody>,
) -> Result<impl IntoResponse, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, tool) = mutate(&deps, body.expected_revision, false, |data| {
        rollback_tool(data, &id, body.target_version, &actor, now)
    })?;
    Ok(Json(json!({ "revision": revision, "tool": tool })))
}

async fn get_version_source(
    State(deps): State<Deps>,
    Path((id, version)): Path<(String, u32)>,
    access: Option<Extension<Access>>,
) -> Result<impl IntoResponse, ApiErr> {
    require_member(access)?;
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let storage = (deps.store)().map_err(ApiErr::from)?;
    let data = load_store(&storage)?;
    let tool = find_tool(&data, &id)?;
    let idx = find_version_idx(tool, version)?;
    let ver = &tool.versions[idx];
    Ok(Json(json!({ "source": version_source(&storage, ver)? })))
}

#[derive(Deserialize)]
struct CompareQuery {
    from: u32,
    to: u32,
}

async fn get_compare(
    State(deps): State<Deps>,
    Path(id): Path<String>,
    Query(q): Query<CompareQuery>,
    access: Option<Extension<Access>>,
) -> Result<impl IntoResponse, ApiErr> {
    require_member(access)?;
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let data = load_store(&(deps.store)().map_err(ApiErr::from)?)?;
    Ok(Json(compare_versions(&data, &id, q.from, q.to)?))
}
