//! Slice shared/departments (F55): departments the first officer creates, and their groups.

#[path = "model.rs"]
pub(super) mod model;

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use app_core::clock::now_ms;
use std::sync::{Arc, Mutex};

use app_core::access::{Access, Principal};
use app_platform::errors::ApiErr;
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};

use model::{DepartmentDraft, DepartmentsStore, ModelError, ensure_department, fold_name};

const SLICE_ID: &str = "shared/departments";
const STORE_PATH: &str = "state/departments.json";
/// The crew record, read only to know which agents are in a department (operation `roster`).
const CREW: &str = "shared/crew";
const MAX_BODY: usize = 64 * 1024;
static STORE_LOCK: Mutex<()> = Mutex::new(());

type StoreSource = Arc<dyn Fn() -> Result<SliceStore, StoreError> + Send + Sync>;
type ClockSource = Arc<dyn Fn() -> u64 + Send + Sync>;

#[derive(Clone)]
struct Deps {
    store: StoreSource,
    clock: ClockSource,
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| Store::configured().for_slice(SLICE_ID)),
            clock: Arc::new(now_ms),
        }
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
            ModelError::Conflict(code, message) => Self {
                status: StatusCode::CONFLICT,
                code,
                message,
            },
        }
    }
}

/// The signed-in member of this installation; at the published address the captain alone.
fn local_user(access: Option<Extension<Access>>) -> Option<Principal> {
    access.and_then(|Extension(a)| (!a.outsider()).then_some(a.user).flatten())
}

fn forbidden(message: &str) -> ApiErr {
    ApiErr {
        status: StatusCode::FORBIDDEN,
        code: "forbidden",
        message: message.into(),
    }
}

fn require_member(access: Option<Extension<Access>>) -> Result<(), ApiErr> {
    local_user(access)
        .map(drop)
        .ok_or_else(|| forbidden("Only a signed-in local member has access"))
}

fn require_owner(access: Option<Extension<Access>>) -> Result<(), ApiErr> {
    app_platform::access::captain(access)
        .map(drop)
        .map_err(|_| forbidden("Only the captain can manage the departments"))
}

fn load_store(store: &SliceStore) -> Result<DepartmentsStore, ApiErr> {
    match store.read_json::<DepartmentsStore>(STORE_PATH) {
        Ok(Some(data)) => Ok(data),
        Ok(None) => Ok(DepartmentsStore::default()),
        Err(err) => Err(ApiErr::from(StoreError::Io(err))),
    }
}

fn mutate<T, F>(deps: &Deps, expected_revision: u64, f: F) -> Result<(u64, T), ApiErr>
where
    F: FnOnce(&mut DepartmentsStore) -> Result<T, ModelError>,
{
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let storage = (deps.store)().map_err(ApiErr::from)?;
    let mut data = load_store(&storage)?;
    if data.revision != expected_revision {
        return Err(ApiErr {
            status: StatusCode::CONFLICT,
            code: "revision_conflict",
            message: format!(
                "The state of the departments changed (expected revision {expected_revision}, current {})",
                data.revision
            ),
        });
    }
    let before = data.clone();
    let output = f(&mut data)?;
    // A call that changed nothing (a repeated creation that reused a department) writes nothing.
    if data != before {
        storage
            .write_json(STORE_PATH, &data)
            .map_err(ApiErr::from)?;
    }
    Ok((data.revision, output))
}

pub(super) fn router() -> Router {
    routes(Deps::production())
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route("/", get(get_state).post(create_one))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(deps)
}

async fn get_state(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, ApiErr> {
    require_member(access)?;
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let data = load_store(&(deps.store)().map_err(ApiErr::from)?)?;
    Ok(Json(json!({
        "revision": data.revision,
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
    require_owner(access)?;
    let now = (deps.clock)();
    let (revision, (department, created)) = mutate(&deps, body.expected_revision, |data| {
        ensure_department(data, body.department, now)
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

/// The departments of an approved plan, one each: one of the same name is used as it is, so a repeat adds
/// none. A draft the rules do not take is left out, so it never holds the start; None when the store moved or
/// does not answer.
pub(super) fn planned(input: &Value) -> Option<Value> {
    let deps = Deps::production();
    let crew = crew();
    for draft in input["departments"].as_array()? {
        let Ok(mut draft) = serde_json::from_value::<DepartmentDraft>(draft.clone()) else {
            continue;
        };
        draft.reuse = true;
        let revision = stored()?.revision;
        let lead = draft.lead_id.clone();
        let done = mutate(&deps, revision, |data| {
            let found = ensure_department(data, draft, (deps.clock)())?;
            // A head hired into a department that has none, or whose head is gone.
            let row = data.departments.iter_mut().find(|d| d.id == found.0.id);
            if let Some(row) =
                row.filter(|d| lead.is_some() && headless(&crew, d.lead_id.as_deref()))
            {
                row.lead_id = lead;
                data.revision += 1;
            }
            Ok(())
        });
        // A limit or a name the rules refuse is left out; a store that moved or failed is tried again.
        if done.is_err_and(|e| matches!(e.code, "revision_conflict" | "storage_error")) {
            return None;
        }
    }
    Some(json!({}))
}

/// Whether nobody heads a department: no head is written, or the crew has them neither aboard nor on the way.
/// A crew that was not read says nothing about anybody.
fn headless(crew: &Value, lead: Option<&str>) -> bool {
    let Some(lead) = lead else {
        return true;
    };
    let rows = |key: &str| crew[key].as_array().into_iter().flatten();
    let aboard = rows("members").any(|m| m["id"] == lead && m["excluded"].is_null());
    let coming = rows("hiring").any(|q| q["person"]["id"] == lead && q["unfit"] != true);
    crew["members"].is_array() && !aboard && !coming
}

fn crew() -> Value {
    app_platform::documents::read_records(&[CREW])
        .and_then(|records| records.values.get(CREW).cloned())
        .unwrap_or(Value::Null)
}

/// The departments as stored, for the operations of other slices.
fn stored() -> Option<DepartmentsStore> {
    let store = (Deps::production().store)().ok()?;
    load_store(&store).ok()
}

/// Operation `roster` (`contract/operations.json`): every department with its group, for inbox groups and telegram.
pub(super) fn roster() -> Option<Value> {
    let data = stored()?;
    Some(roster_answer(&data, &crew()))
}

/// The group conversations of the departments for outside services, in board order (the order of
/// `roster`): `[["group:<id>", "<name>"], …]`. Nothing about who is in them.
pub(super) fn conversations() -> Option<Value> {
    stored().map(|data| conversations_answer(&data))
}

fn conversations_answer(data: &DepartmentsStore) -> Value {
    data.departments
        .iter()
        .map(|dept| json!([format!("group:{}", dept.id), dept.name]))
        .collect()
}

/// Only who is in each group: ids and the department's name. An agent is in the department its crew record
/// names, and nowhere else is that written.
/// The lead, when the crew knows it as an agent, is always in the group. No repositories or anything else
/// about a person.
fn roster_answer(data: &DepartmentsStore, crew: &Value) -> Value {
    // Every agent of the crew with the name of its department, when it has one.
    let crew: Vec<(&str, Option<String>)> = crew["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["kind"] == "agent")
        .filter_map(|m| Some((m["id"].as_str()?, m["department"].as_str().map(fold_name))))
        .collect();
    let rows: Vec<Value> = data
        .departments
        .iter()
        .map(|dept| {
            let here = Some(fold_name(&dept.name));
            let agents: Vec<&str> = crew
                .iter()
                .filter(|(id, place)| *place == here || dept.lead_id.as_deref() == Some(*id))
                .map(|(id, _)| *id)
                .collect();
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
