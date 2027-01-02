//! Slice shared/departments (F55): the departments of the plans the first officer brings, and their groups.

#[path = "model.rs"]
pub(super) mod model;

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use app_core::access::Access;
use app_core::clock::now_ms;
use app_core::fold::fold;
use app_platform::errors::ApiErr;
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{Extension, Json, Router, extract::State, http::StatusCode, routing::get};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

use model::{Department, DepartmentDraft, DepartmentsStore, ensure_department, rename};

const SLICE_ID: &str = "shared/departments";
const STORE_PATH: &str = "state/departments.json";
/// The crew record, read only to know which agents are in a department (operation `roster`).
const CREW: &str = "shared/crew";
static STORE_LOCK: Mutex<()> = Mutex::new(());

type StoreSource = Arc<dyn Fn() -> Result<SliceStore, StoreError> + Send + Sync>;

fn configured() -> Result<SliceStore, StoreError> {
    Store::configured().for_slice(SLICE_ID)
}

/// The signed-in member of this installation; at the published address the captain alone.
fn require_member(access: Option<Extension<Access>>) -> Result<(), ApiErr> {
    match access {
        Some(Extension(a)) if !a.outsider() && a.user.is_some() => Ok(()),
        _ => Err(ApiErr {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            message: "Only a signed-in local member has access".into(),
        }),
    }
}

fn load_store(store: &SliceStore) -> Result<DepartmentsStore, ApiErr> {
    match store.read_json::<DepartmentsStore>(STORE_PATH) {
        Ok(data) => Ok(data.unwrap_or_default()),
        Err(err) => Err(ApiErr::from(StoreError::Io(err))),
    }
}

pub(super) fn router() -> Router {
    routes(Arc::new(configured))
}

fn routes(store: StoreSource) -> Router {
    Router::new().route("/", get(get_state)).with_state(store)
}

async fn get_state(
    State(store): State<StoreSource>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, ApiErr> {
    require_member(access)?;
    let crew = crew();
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let data = load_store(&store().map_err(ApiErr::from)?)?;
    Ok(Json(state_answer(&data, &crew)))
}

fn state_answer(data: &DepartmentsStore, crew: &Value) -> Value {
    let mut departments = data.departments.clone();
    for dept in &mut departments {
        dept.lead_id = live_lead(dept, crew).map(str::to_owned);
    }
    json!({ "departments": departments })
}

/// The departments of an approved plan. None when the store does not answer: the start is tried again.
pub(super) fn planned(input: &Value) -> Option<Value> {
    let drafts = input["departments"].as_array()?;
    let crew = crew();
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = configured().ok()?;
    let mut data = load_store(&store).ok()?;
    let before = data.clone();
    arrange(&mut data, drafts, &crew, now_ms());
    // A repeat changes nothing and writes nothing.
    if data != before {
        store.write_json(STORE_PATH, &data).ok()?;
    }
    Some(json!({}))
}

/// Operation `rename` (`contract/operations.json`). None when the store does not answer.
pub(super) fn renamed(input: &Value) -> Option<Value> {
    let (from, to) = (input["from"].as_str()?, input["to"].as_str()?);
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = configured().ok()?;
    let mut data = load_store(&store).ok()?;
    Some(match rename(&mut data, from, to) {
        Ok(found) => {
            if found {
                store.write_json(STORE_PATH, &data).ok()?;
            }
            json!({ "found": found })
        }
        Err(why) => json!({ "refused": why }),
    })
}

/// One department for each draft: one of the same name is used as it is, so a repeat adds none. A draft the
/// rules do not take is left out, so it never holds the start.
fn arrange(data: &mut DepartmentsStore, drafts: &[Value], crew: &Value, now: u64) {
    for draft in drafts {
        let Ok(draft) = serde_json::from_value::<DepartmentDraft>(draft.clone()) else {
            continue;
        };
        let lead = draft.lead_id.clone();
        let Some(row) = ensure_department(data, draft, now) else {
            continue;
        };
        // A head hired into a department that has none, or whose head is gone or works in another.
        if lead.is_some() && row.lead_id != lead && headless(crew, row) {
            row.lead_id = lead;
        }
    }
}

/// Whether nobody heads a department: no head is written, or the crew has them neither aboard nor on the way,
/// or in another department.
/// A crew that was not read says nothing about anybody.
fn headless(crew: &Value, dept: &Department) -> bool {
    let Some(lead) = dept.lead_id.as_deref() else {
        return true;
    };
    let rows = |key: &str| crew[key].as_array().into_iter().flatten();
    let aboard =
        rows("members").any(|m| m["id"] == lead && m["excluded"].is_null() && !elsewhere(m, dept));
    let coming = rows("hiring").any(|q| q["person"]["id"] == lead && q["unfit"] != true);
    crew["members"].is_array() && !aboard && !coming
}

/// Whether the crew record of a member names another department.
fn elsewhere(member: &Value, dept: &Department) -> bool {
    let place = member["department"].as_str().map_or(String::new(), fold);
    !place.is_empty() && place != fold(&dept.name)
}

fn live_lead<'a>(dept: &'a Department, crew: &Value) -> Option<&'a str> {
    let mut members = crew["members"].as_array().into_iter().flatten();
    dept.lead_id.as_deref().filter(|id| {
        !members.any(|m| m["id"] == *id && (!m["excluded"].is_null() || elsewhere(m, dept)))
    })
}

fn crew() -> Value {
    app_platform::documents::read_records(&[CREW])
        .and_then(|records| records.values.get(CREW).cloned())
        .unwrap_or(Value::Null)
}

/// Operation `roster` (`contract/operations.json`): every department with its group, for inbox groups and telegram.
pub(super) fn roster() -> Option<Value> {
    let data = load_store(&configured().ok()?).ok()?;
    Some(roster_answer(&data, &crew()))
}

/// Only who is in each group: ids and the department's name. An agent is in the department its crew record
/// names, and nowhere else is that written.
/// The lead, when the crew knows it as an agent, is in the group too, until they are moved to another
/// department: then they are neither its lead nor in it. Who was excluded from the crew is neither.
/// No repositories or anything else about a person.
fn roster_answer(data: &DepartmentsStore, crew: &Value) -> Value {
    let members = || crew["members"].as_array().into_iter().flatten();
    let gone = |m: &Value| !m["excluded"].is_null();
    let rows: Vec<Value> = data
        .departments
        .iter()
        .map(|dept| {
            let here = Some(fold(&dept.name));
            let lead = live_lead(dept, crew);
            let agents: Vec<&str> = members()
                .filter(|m| m["kind"] == "agent" && !gone(m))
                .filter_map(|m| Some((m["id"].as_str()?, m["department"].as_str().map(fold))))
                .filter(|(id, place)| *place == here || lead == Some(*id))
                .map(|(id, _)| id)
                .collect();
            let mut row = json!({
                "id": dept.id,
                "name": dept.name,
                "agentIds": agents,
            });
            if let Some(lead) = lead {
                row["leadId"] = json!(lead);
            }
            row
        })
        .collect();
    Value::Array(rows)
}
