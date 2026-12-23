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
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use model::{
    CreateToolInput, ModelError, ProjectToolsStore, ProposeVersionInput, SandboxSnapshotInput,
    ToolVersion, TrialReport, VersionStatus, activate_version, apply_active_run_error,
    apply_active_run_result, apply_trial_report, check_no_forbidden, compare_versions,
    create_tool_plan, disable_tool, evaluate_sandbox, find_by_request_id, find_tool,
    find_version_idx, propose_version_plan, reject_version, rollback_tool,
};
use module::{
    build_filtered_input, cleanup_orphan_modules, load_module_artifact, output_to_trial_report,
    remove_module_artifact, save_module_artifact, validate_request_id,
};
use serde::Deserialize;
use serde_json::{Value, json};

const SLICE_ID: &str = "shared/project-tools";
const STORE_PATH: &str = "state/project-tools.json";
const MAX_BODY: usize = 64 * 1024;
const MAX_CREATE_BODY: usize = 160 * 1024;
const MAX_TRIAL_BODY: usize = 600 * 1024;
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
    /// The slice's own folder (grant `modules`), where the store keeps the module files: removing a module that
    /// was not recorded and sweeping orphans go through it, never through a path of the store.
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

#[derive(Debug)]
struct ApiErr {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({ "error": self.message, "code": self.code })),
        )
            .into_response()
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

fn storage_err(err: StoreError) -> ApiErr {
    ApiErr {
        status: if err.is_quota() {
            StatusCode::INSUFFICIENT_STORAGE
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        },
        code: "storage_error",
        message: err.to_string(),
    }
}

fn revision_conflict(expected: u64, actual: u64) -> ApiErr {
    ApiErr {
        status: StatusCode::CONFLICT,
        code: "revision_conflict",
        message: format!(
            "Состояние инструментов изменилось (ожидалась ревизия {expected}, текущая {actual})"
        ),
    }
}

fn require_member(access: Option<Extension<Access>>) -> Result<String, ApiErr> {
    let user = access
        .and_then(|Extension(a)| (!a.external).then_some(a.user).flatten())
        .ok_or_else(|| ApiErr {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            message: "Доступ только для вошедшего локального участника".into(),
        })?;
    Ok(user.id)
}

fn require_owner(access: Option<Extension<Access>>) -> Result<String, ApiErr> {
    let user = access
        .and_then(|Extension(a)| (!a.external).then_some(a.user).flatten())
        .filter(|u| u.owner)
        .ok_or_else(|| ApiErr {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            message: "Управление инструментами проекта доступно только локальному владельцу".into(),
        })?;
    Ok(user.id)
}

fn check_paused(deps: &Deps) -> Result<(), ApiErr> {
    if (deps.paused)() {
        return Err(ApiErr {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "paused",
            message: "Работа на паузе".into(),
        });
    }
    Ok(())
}

fn load_store(store: &SliceStore) -> Result<ProjectToolsStore, ApiErr> {
    match store.read_json::<ProjectToolsStore>(STORE_PATH) {
        Ok(Some(data)) => Ok(data),
        Ok(None) => Ok(ProjectToolsStore::default()),
        Err(err) => Err(storage_err(StoreError::Io(err))),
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
    let storage = (deps.store)().map_err(storage_err)?;
    let mut data = load_store(&storage)?;
    if data.revision != expected_revision {
        return Err(revision_conflict(expected_revision, data.revision));
    }
    let output = f(&mut data)?;
    storage.write_json(STORE_PATH, &data).map_err(storage_err)?;
    Ok((data.revision, output))
}

fn commit_planned_write<F>(
    deps: &Deps,
    expected_revision: u64,
    request_id: Option<&str>,
    dedup_tool_id: Option<&str>,
    now: u64,
    plan_fn: F,
) -> Result<(u64, model::ProjectTool), ApiErr>
where
    F: FnOnce(&mut ProjectToolsStore) -> Result<model::PlannedWrite, ModelError>,
{
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    check_paused(deps)?;
    let storage = (deps.store)().map_err(storage_err)?;
    let mut data = load_store(&storage)?;
    if let Some(rid) = validate_request_id(request_id)? {
        let existing = match dedup_tool_id {
            Some(tid) => data.tools.iter().find(|t| {
                t.id == tid
                    && t.versions
                        .iter()
                        .any(|v| v.request_id.as_deref() == Some(rid.as_str()))
            }),
            None => find_by_request_id(&data, &rid),
        };
        if let Some(tool) = existing {
            return Ok((data.revision, tool.clone()));
        }
    }
    if data.revision != expected_revision {
        return Err(revision_conflict(expected_revision, data.revision));
    }
    let planned = plan_fn(&mut data)?;
    if planned.deduplicated {
        return Ok((data.revision, planned.tool));
    }
    let saved_path = if let Some((tool_id, ver, src)) = planned.artifact {
        Some(
            save_module_artifact(&storage, &tool_id, ver, &src.source, &src.sha256, now)
                .map_err(storage_err)?,
        )
    } else {
        None
    };
    if let Err(err) = storage.write_json(STORE_PATH, &data) {
        if let (Some(rel), Ok(root)) = (saved_path, (deps.modules)()) {
            remove_module_artifact(&root, &rel);
        }
        return Err(storage_err(err));
    }
    if let Ok(root) = (deps.modules)() {
        cleanup_orphan_modules(&root, &data);
    }
    Ok((data.revision, planned.tool))
}

async fn no_store(mut res: Response) -> Response {
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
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
        .layer(middleware::map_response(no_store))
        .with_state(deps)
}

async fn get_state(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
) -> Result<impl IntoResponse, ApiErr> {
    require_member(access)?;
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let data = load_store(&(deps.store)().map_err(storage_err)?)?;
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
    let req_id = body.input.request_id.clone();
    let (revision, tool) = commit_planned_write(
        &deps,
        body.expected_revision,
        req_id.as_deref(),
        None,
        now,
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
        now,
        |data| propose_version_plan(data, &id, body.input, &actor, now),
    )?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "revision": revision, "tool": tool })),
    ))
}

enum ExecutionPlan {
    JsModule {
        source: String,
        input: Value,
        used_sources: Vec<String>,
        blocked_sources: Vec<String>,
        total_tasks: usize,
    },
    BuiltinSpec {
        version: Box<ToolVersion>,
        snapshot: SandboxSnapshotInput,
    },
}

fn prepare_execution(
    storage: &SliceStore,
    ver: &ToolVersion,
    snapshot: SandboxSnapshotInput,
) -> Result<ExecutionPlan, ApiErr> {
    if let Some(rel) = ver.source_file.as_deref() {
        check_no_forbidden(&snapshot.requested_extra_sources)?;
        let (input, used_sources, blocked_sources) = build_filtered_input(ver, &snapshot)?;
        let total_tasks = if used_sources.iter().any(|s| s == "tasks") {
            snapshot.tasks.len()
        } else {
            0
        };
        let artifact = load_module_artifact(storage, rel)
            .map_err(|e| storage_err(StoreError::Io(e)))?
            .ok_or_else(|| ApiErr {
                status: StatusCode::NOT_FOUND,
                code: "source_missing",
                message: "Файл исходного кода модуля не найден".into(),
            })?;
        Ok(ExecutionPlan::JsModule {
            source: artifact.source,
            input,
            used_sources,
            blocked_sources,
            total_tasks,
        })
    } else {
        Ok(ExecutionPlan::BuiltinSpec {
            version: Box::new(ver.clone()),
            snapshot,
        })
    }
}

async fn execute_plan(
    deps: &Deps,
    plan: ExecutionPlan,
    now: u64,
) -> Result<TrialReport, ExecOutcomeErr> {
    match plan {
        ExecutionPlan::BuiltinSpec { version, snapshot } => {
            evaluate_sandbox(&version, &snapshot, now).map_err(|e| ExecOutcomeErr::Api(e.into()))
        }
        ExecutionPlan::JsModule {
            source,
            input,
            used_sources,
            blocked_sources,
            total_tasks,
        } => {
            if !blocked_sources.is_empty() {
                return Ok(TrialReport {
                    passed: false,
                    checked_at: now,
                    summary: String::new(),
                    rows: Vec::new(),
                    used_sources,
                    blocked_sources,
                    total_tasks,
                    truncated: false,
                    raw_output: None,
                });
            }
            match (deps.runner)(source, input).await {
                Ok(output) => {
                    output_to_trial_report(output, used_sources, blocked_sources, total_tasks, now)
                        .map_err(|e| ExecOutcomeErr::ModuleFailed(e.to_string()))
                }
                Err(msg) => Err(ExecOutcomeErr::ModuleFailed(msg)),
            }
        }
    }
}

enum ExecOutcomeErr {
    Api(ApiErr),
    ModuleFailed(String),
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
        let storage = (deps.store)().map_err(storage_err)?;
        let data = load_store(&storage)?;
        if data.revision != body.expected_revision {
            return Err(revision_conflict(body.expected_revision, data.revision));
        }
        let tool = find_tool(&data, &id)?;
        let idx = find_version_idx(tool, version)?;
        let ver = &tool.versions[idx];
        if ver.status == VersionStatus::Rejected {
            return Err(ModelError::Conflict(
                "version_rejected",
                "Отклонённую версию нельзя проверять в песочнице — создайте новую".into(),
            )
            .into());
        }
        if !matches!(ver.status, VersionStatus::Draft | VersionStatus::Tested) {
            return Err(ModelError::Conflict(
                "version_immutable",
                "Нельзя перезапускать пробу для уже активированной, отключённой или откаченной версии — создайте новую".into(),
            )
            .into());
        }
        prepare_execution(&storage, ver, body.snapshot)?
    };

    // Phase 2: execute strictly outside the store lock.
    let trial = match execute_plan(&deps, plan, now).await {
        Ok(report) => report,
        Err(ExecOutcomeErr::Api(err)) => return Err(err),
        Err(ExecOutcomeErr::ModuleFailed(msg)) => TrialReport {
            passed: false,
            checked_at: now,
            summary: msg.chars().take(400).collect(),
            rows: Vec::new(),
            used_sources: Vec::new(),
            blocked_sources: Vec::new(),
            total_tasks: 0,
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
        let storage = (deps.store)().map_err(storage_err)?;
        let data = load_store(&storage)?;
        if data.revision != body.expected_revision {
            return Err(revision_conflict(body.expected_revision, data.revision));
        }
        let tool = find_tool(&data, &id)?;
        let active_ver = tool.active_version.ok_or_else(|| {
            ModelError::Conflict("not_active", "У инструмента нет активной версии".into())
        })?;
        let idx = find_version_idx(tool, active_ver)?;
        let ver = &tool.versions[idx];
        (active_ver, prepare_execution(&storage, ver, body.snapshot)?)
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
        Err(ExecOutcomeErr::Api(err)) => Err(err),
        Err(ExecOutcomeErr::ModuleFailed(msg)) => {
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
struct RejectBody {
    expected_revision: u64,
    #[serde(default)]
    reason: Option<String>,
}

async fn post_reject(
    State(deps): State<Deps>,
    Path((id, version)): Path<(String, u32)>,
    access: Option<Extension<Access>>,
    Json(body): Json<RejectBody>,
) -> Result<impl IntoResponse, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, tool) = mutate(&deps, body.expected_revision, false, |data| {
        reject_version(data, &id, version, body.reason, &actor, now)
    })?;
    Ok(Json(json!({ "revision": revision, "tool": tool })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RevOnlyBody {
    expected_revision: u64,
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
    let storage = (deps.store)().map_err(storage_err)?;
    let data = load_store(&storage)?;
    let tool = find_tool(&data, &id)?;
    let idx = find_version_idx(tool, version)?;
    let ver = &tool.versions[idx];
    let rel = ver.source_file.as_deref().ok_or_else(|| ApiErr {
        status: StatusCode::NOT_FOUND,
        code: "no_source",
        message: "У этой версии нет исходного JS-кода".into(),
    })?;
    let artifact = load_module_artifact(&storage, rel)
        .map_err(|e| storage_err(StoreError::Io(e)))?
        .ok_or_else(|| ApiErr {
            status: StatusCode::NOT_FOUND,
            code: "source_missing",
            message: "Файл исходного кода модуля не найден".into(),
        })?;
    Ok(Json(json!({
        "toolId": artifact.tool_id,
        "version": artifact.version,
        "source": artifact.source,
        "bytes": ver.source_bytes.unwrap_or(artifact.source.len()),
        "sha256": artifact.sha256,
    })))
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
    let storage = (deps.store)().map_err(storage_err)?;
    let data = load_store(&storage)?;
    let mut diff = compare_versions(&data, &id, q.from, q.to)?;
    let tool = find_tool(&data, &id)?;
    if let Ok(a_idx) = find_version_idx(tool, q.from)
        && let Some(rel) = tool.versions[a_idx].source_file.as_deref()
        && let Ok(Some(art)) = load_module_artifact(&storage, rel)
    {
        diff.from_source = Some(art.source);
    }
    if let Ok(b_idx) = find_version_idx(tool, q.to)
        && let Some(rel) = tool.versions[b_idx].source_file.as_deref()
        && let Ok(Some(art)) = load_module_artifact(&storage, rel)
    {
        diff.to_source = Some(art.source);
    }
    Ok(Json(diff))
}
