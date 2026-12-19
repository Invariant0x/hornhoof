//! Срез workspace/departments (F55): создание отделов, ответственный, очередь
//! поручений, права доступа, исполнение на общем ресурсе, потеря рабочего места
//! и запрет одновременных несовместимых задач на одном сотруднике.

#[path = "model.rs"]
pub(super) mod model;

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
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};

use model::{
    DepartmentDraft, DepartmentPatch, DepartmentsStore, ModelError, OrderDraft, WorkstationState,
    add_order, complete_order, create_department, delete_department, reassign_order,
    set_workstation_state, start_order, update_department,
};

const SLICE_ID: &str = "workspace/departments";
const STORE_PATH: &str = "state/departments.json";
const MAX_BODY: usize = 64 * 1024;
static STORE_LOCK: Mutex<()> = Mutex::new(());

type StoreSource = Arc<dyn Fn() -> Result<SliceStore, StoreError> + Send + Sync>;
type ClockSource = Arc<dyn Fn() -> u64 + Send + Sync>;
type PauseSource = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone)]
struct Deps {
    store: StoreSource,
    clock: ClockSource,
    paused: PauseSource,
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
            ModelError::BadRequest(msg) => Self {
                status: StatusCode::BAD_REQUEST,
                code: "bad_request",
                message: msg.to_owned(),
            },
            ModelError::Forbidden(msg) => Self {
                status: StatusCode::FORBIDDEN,
                code: "forbidden",
                message: msg.to_owned(),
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
    let status = if err.is_quota() {
        StatusCode::INSUFFICIENT_STORAGE
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    };
    ApiErr {
        status,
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
            message: "Управление отделами доступно только локальному владельцу".into(),
        })?;
    Ok(user.id)
}

fn load_store(store: &SliceStore) -> Result<DepartmentsStore, ApiErr> {
    match store.read_json::<DepartmentsStore>(STORE_PATH) {
        Ok(Some(data)) => Ok(data),
        Ok(None) => Ok(DepartmentsStore::default()),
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
    F: FnOnce(&mut DepartmentsStore) -> Result<T, ModelError>,
{
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if hold_on_pause && (deps.paused)() {
        return Err(ApiErr {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "paused",
            message: "Компания на паузе: запуск и возобновление поручений приостановлены".into(),
        });
    }
    let storage = (deps.store)().map_err(storage_err)?;
    let mut data = load_store(&storage)?;
    if data.revision != expected_revision {
        return Err(ApiErr {
            status: StatusCode::CONFLICT,
            code: "revision_conflict",
            message: format!(
                "Состояние отделов изменилось (ожидалась ревизия {expected_revision}, текущая {})",
                data.revision
            ),
        });
    }
    let output = f(&mut data)?;
    storage.write_json(STORE_PATH, &data).map_err(storage_err)?;
    Ok((data.revision, output))
}

pub(super) fn router() -> Router {
    routes(Deps::production())
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route(
            "/",
            get(get_state)
                .post(create_one)
                .layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}",
            put(update_one)
                .delete(remove_one)
                .layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/orders",
            post(create_order).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/orders/{order_id}/start",
            post(run_order).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/orders/{order_id}/complete",
            post(finish_order).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/orders/{order_id}/reassign",
            post(reassign_one).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/workstation",
            post(change_workstation).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .layer(middleware::map_response(no_store))
        .with_state(deps)
}

async fn no_store(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
}

async fn get_state(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, ApiErr> {
    require_member(access)?;
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let data = load_store(&(deps.store)().map_err(storage_err)?)?;
    Ok(Json(json!({
        "revision": data.revision,
        "paused": (deps.paused)(),
        "departments": data.departments,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreatePayload {
    expected_revision: u64,
    department: DepartmentDraft,
}

async fn create_one(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Json(body): Json<CreatePayload>,
) -> Result<(StatusCode, Json<Value>), ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, department) = mutate(&deps, body.expected_revision, false, |data| {
        create_department(data, body.department, &actor, now)
    })?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "revision": revision, "department": department })),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdatePayload {
    expected_revision: u64,
    patch: DepartmentPatch,
}

async fn update_one(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    Json(body): Json<UpdatePayload>,
) -> Result<Json<Value>, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, department) = mutate(&deps, body.expected_revision, false, |data| {
        update_department(data, &id, body.patch, &actor, now)
    })?;
    Ok(Json(
        json!({ "revision": revision, "department": department }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteQuery {
    expected_revision: u64,
}

async fn remove_one(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    Query(query): Query<DeleteQuery>,
) -> Result<Json<Value>, ApiErr> {
    require_owner(access)?;
    let (revision, ()) = mutate(&deps, query.expected_revision, false, |data| {
        delete_department(data, &id)
    })?;
    Ok(Json(json!({ "revision": revision, "deleted": id })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddOrderPayload {
    expected_revision: u64,
    order: OrderDraft,
}

async fn create_order(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    Json(body): Json<AddOrderPayload>,
) -> Result<(StatusCode, Json<Value>), ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, (department, order)) = mutate(&deps, body.expected_revision, false, |data| {
        add_order(data, &id, body.order, &actor, now)
    })?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "revision": revision, "department": department, "order": order })),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartOrderPayload {
    expected_revision: u64,
    #[serde(default)]
    assignee_id: Option<String>,
}

async fn run_order(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path((id, order_id)): Path<(String, String)>,
    Json(body): Json<StartOrderPayload>,
) -> Result<Json<Value>, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, (department, order)) = mutate(&deps, body.expected_revision, true, |data| {
        start_order(
            data,
            &id,
            &order_id,
            body.assignee_id.as_deref(),
            &actor,
            now,
        )
    })?;
    Ok(Json(
        json!({ "revision": revision, "department": department, "order": order }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CompleteOrderPayload {
    expected_revision: u64,
    #[serde(default)]
    result: String,
}

async fn finish_order(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path((id, order_id)): Path<(String, String)>,
    Json(body): Json<CompleteOrderPayload>,
) -> Result<Json<Value>, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, (department, order)) = mutate(&deps, body.expected_revision, false, |data| {
        complete_order(data, &id, &order_id, &body.result, &actor, now)
    })?;
    Ok(Json(
        json!({ "revision": revision, "department": department, "order": order }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReassignPayload {
    expected_revision: u64,
    assignee_id: String,
    #[serde(default)]
    resume: bool,
}

async fn reassign_one(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path((id, order_id)): Path<(String, String)>,
    Json(body): Json<ReassignPayload>,
) -> Result<Json<Value>, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, (department, order)) =
        mutate(&deps, body.expected_revision, body.resume, |data| {
            reassign_order(
                data,
                &id,
                &order_id,
                &body.assignee_id,
                body.resume,
                &actor,
                now,
            )
        })?;
    Ok(Json(
        json!({ "revision": revision, "department": department, "order": order }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkstationPayload {
    expected_revision: u64,
    state: WorkstationState,
}

async fn change_workstation(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    Json(body): Json<WorkstationPayload>,
) -> Result<Json<Value>, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, department) = mutate(&deps, body.expected_revision, false, |data| {
        set_workstation_state(data, &id, body.state, &actor, now)
    })?;
    Ok(Json(
        json!({ "revision": revision, "department": department }),
    ))
}
