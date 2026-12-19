//! HTTP API for workspace/project-tools (F88): isolated per-project sandboxed tools,
//! extensions, and dashboards with preview trials, explicit permission consent, version
//! comparison, rejection, disable, and rollback.

#[path = "model.rs"]
mod model;
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use std::{
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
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
    activate_version, compare_versions, create_tool, disable_tool, propose_version, reject_version,
    rollback_tool, run_trial,
};
use serde::Deserialize;
use serde_json::json;

const SLICE_ID: &str = "workspace/project-tools";
const STORE_PATH: &str = "state/project-tools.json";
const MAX_BODY: usize = 64 * 1024;
static STORE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone)]
struct Deps {
    store: Arc<dyn Fn() -> Result<SliceStore, StoreError> + Send + Sync>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    paused: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| Store::configured().for_slice(SLICE_ID)),
            clock: Arc::new(now_ms),
            paused: Arc::new(app_core::pause::is_paused),
        }
    }
}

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

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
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
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if hold_on_pause {
        check_paused(deps)?;
    }
    let storage = (deps.store)().map_err(storage_err)?;
    let mut data = load_store(&storage)?;
    if data.revision != expected_revision {
        return Err(ApiErr {
            status: StatusCode::CONFLICT,
            code: "revision_conflict",
            message: format!(
                "Состояние инструментов изменилось (ожидалась ревизия {expected_revision}, текущая {})",
                data.revision
            ),
        });
    }
    let output = f(&mut data)?;
    storage.write_json(STORE_PATH, &data).map_err(storage_err)?;
    Ok((data.revision, output))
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
                .layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/versions",
            post(post_version).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/versions/{version}/trial",
            post(post_trial).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/versions/{version}/activate",
            post(post_activate).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/versions/{version}/reject",
            post(post_reject).layer(DefaultBodyLimit::max(MAX_BODY)),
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
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
    let (revision, tool) = mutate(&deps, body.expected_revision, true, |data| {
        create_tool(data, body.input, &actor, now)
    })?;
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
    let (revision, tool) = mutate(&deps, body.expected_revision, true, |data| {
        propose_version(data, &id, body.input, &actor, now)
    })?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "revision": revision, "tool": tool })),
    ))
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
    let (revision, (tool, trial)) = mutate(&deps, body.expected_revision, true, |data| {
        run_trial(data, &id, version, body.snapshot, &actor, now)
    })?;
    Ok(Json(
        json!({ "revision": revision, "tool": tool, "trial": trial }),
    ))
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
    let data = load_store(&(deps.store)().map_err(storage_err)?)?;
    let diff = compare_versions(&data, &id, q.from, q.to)?;
    Ok(Json(diff))
}
