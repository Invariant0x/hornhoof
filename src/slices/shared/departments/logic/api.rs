//! Срез shared/departments (F55): создание отделов, ответственный, очередь
//! поручений, права доступа, исполнение на общем ресурсе, потеря доступа к рабочему ресурсу
//! и запрет одновременных несовместимых задач на одном сотруднике.

#[path = "model.rs"]
pub(super) mod model;

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use app_core::clock::now_ms;
use std::sync::{Arc, Mutex};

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
    DepartmentDraft, DepartmentPatch, DepartmentsStore, ModelError, OrderDraft, RepositoryDraft,
    RepositoryPatch, WorkstationState, add_order, add_repository, complete_order,
    delete_department, ensure_department, reassign_order, remove_repository, set_workstation_state,
    start_order, update_department, update_repository,
};

const SLICE_ID: &str = "shared/departments";
const STORE_PATH: &str = "state/departments.json";
/// The crew record, read only to know whether a lead is an agent (operation `roster`).
const CREW: &str = "shared/crew";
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
    let before = data.clone();
    let output = f(&mut data)?;
    // A call that changed nothing (a repeated creation that reused a department) writes nothing.
    if data != before {
        storage.write_json(STORE_PATH, &data).map_err(storage_err)?;
    }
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
        .route(
            "/{id}/repositories",
            post(create_repository).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/{id}/repositories/{repo_id}",
            put(change_repository)
                .delete(drop_repository)
                .layer(DefaultBodyLimit::max(MAX_BODY)),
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
    let (revision, (department, created)) = mutate(&deps, body.expected_revision, false, |data| {
        ensure_department(data, body.department, &actor, now)
    })?;
    // 201 for a department made now, 200 for the one that was there.
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let answer = json!({ "revision": revision, "department": department, "created": created });
    Ok((status, Json(answer)))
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddRepositoryPayload {
    expected_revision: u64,
    repository: RepositoryDraft,
}

async fn create_repository(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    Json(body): Json<AddRepositoryPayload>,
) -> Result<(StatusCode, Json<Value>), ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, (department, repository)) =
        mutate(&deps, body.expected_revision, false, |data| {
            add_repository(data, &id, body.repository, &actor, now)
        })?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "revision": revision, "department": department, "repository": repository })),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangeRepositoryPayload {
    expected_revision: u64,
    patch: RepositoryPatch,
}

async fn change_repository(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path((id, repo_id)): Path<(String, String)>,
    Json(body): Json<ChangeRepositoryPayload>,
) -> Result<Json<Value>, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, (department, repository)) =
        mutate(&deps, body.expected_revision, false, |data| {
            update_repository(data, &id, &repo_id, body.patch, &actor, now)
        })?;
    Ok(Json(
        json!({ "revision": revision, "department": department, "repository": repository }),
    ))
}

async fn drop_repository(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path((id, repo_id)): Path<(String, String)>,
    Query(query): Query<DeleteQuery>,
) -> Result<Json<Value>, ApiErr> {
    let actor = require_owner(access)?;
    let now = (deps.clock)();
    let (revision, department) = mutate(&deps, query.expected_revision, false, |data| {
        remove_repository(data, &id, &repo_id, &actor, now)
    })?;
    Ok(Json(
        json!({ "revision": revision, "department": department }),
    ))
}

/// Operation `repository_of` (`contract/operations.json`): the repository when the department allows it.
pub(super) fn repository_of(department_id: &str, repository_id: &str) -> Option<Value> {
    let store = (Deps::production().store)().ok()?;
    let data = load_store(&store).ok()?;
    Some(repository_answer(&data, department_id, repository_id))
}

fn repository_answer(data: &DepartmentsStore, department_id: &str, repository_id: &str) -> Value {
    match model::repository_of(data, department_id, repository_id) {
        Ok((dept, repo)) => {
            let mut repository = json!({
                "id": repo.id, "name": repo.name, "url": repo.url,
                "branch": repo.branch, "folder": repo.folder,
            });
            // F07: the check only when it is whole.
            if let Some(check) = model::check_of(repo) {
                repository["checkImage"] = json!(check.image);
                repository["checkCommand"] = json!(check.command);
                repository["checkTimeoutSec"] = json!(check.timeout_sec);
            }
            json!({ "outcome": "allowed", "departmentName": dept.name, "repository": repository })
        }
        Err(reason) => json!({ "outcome": "refused", "reason": reason }),
    }
}

/// Operation `roster` (`contract/operations.json`): every department with its group, for inbox groups and telegram.
pub(super) fn roster() -> Option<Value> {
    let store = (Deps::production().store)().ok()?;
    let data = load_store(&store).ok()?;
    let crew = app_platform::documents::read_records(&[CREW])
        .and_then(|records| records.values.get(CREW).cloned())
        .unwrap_or(Value::Null);
    Some(roster_answer(&data, &crew))
}

/// The group conversations of the departments for outside services, in board order (the order of
/// `roster`): `[["group:<id>", "<name>"], …]`. Nothing about who is in them.
pub(super) fn conversations() -> Option<Value> {
    let store = (Deps::production().store)().ok()?;
    let data = load_store(&store).ok()?;
    Some(conversations_answer(&data))
}

fn conversations_answer(data: &DepartmentsStore) -> Value {
    data.departments
        .iter()
        .map(|dept| json!([format!("group:{}", dept.id), dept.name]))
        .collect()
}

/// Only who is in each group: ids and the department's name. The lead, when the crew knows it as an
/// agent, is always in the group. No queue, permissions, repositories, history or anything about a person.
fn roster_answer(data: &DepartmentsStore, crew: &Value) -> Value {
    let is_agent = |id: &str| {
        crew["members"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|m| m["id"].as_str() == Some(id) && m["kind"] == "agent")
    };
    let rows: Vec<Value> = data
        .departments
        .iter()
        .map(|dept| {
            let mut agents = dept.agent_ids.clone();
            if let Some(lead) = dept.lead_id.as_deref()
                && is_agent(lead)
                && !agents.iter().any(|a| a == lead)
            {
                agents.push(lead.to_owned());
            }
            let mut row = json!({
                "id": dept.id,
                "name": dept.name,
                "agentIds": agents,
                "personIds": dept.person_ids,
            });
            if let Some(lead) = &dept.lead_id {
                row["leadId"] = json!(lead);
            }
            row
        })
        .collect();
    Value::Array(rows)
}
