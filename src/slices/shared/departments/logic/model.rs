//! Domain model and invariants for shared/departments (F55): the departments the first officer organises,
//! and their groups. Repositories stored by earlier versions are kept as they are.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub(super) const MAX_DEPARTMENTS: usize = 32;
pub(super) const MAX_NAME: usize = 80;
pub(super) const MAX_PURPOSE: usize = 400;
/// Agents and people of a department's group (D1 `roster`), each.
pub(super) const MAX_MEMBERS: usize = 150;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Department {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) purpose: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) lead_id: Option<String>,
    /// D1: the agents of the department's group (crew ids), without repeats.
    #[serde(default)]
    pub(super) agent_ids: Vec<String>,
    /// D1: the people of the department's group (membership ids), without repeats.
    #[serde(default)]
    pub(super) person_ids: Vec<String>,
    /// Written by earlier versions: the department's Git repositories, kept as they are.
    #[serde(default)]
    pub(super) repositories: Vec<Value>,
    pub(super) created_at: u64,
    pub(super) updated_at: u64,
    /// What an earlier version stored beside these (queue, history, permissions): kept as it is.
    #[serde(flatten)]
    pub(super) rest: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentsStore {
    pub(super) revision: u64,
    #[serde(default)]
    pub(super) next_seq: u64,
    #[serde(default)]
    pub(super) departments: Vec<Department>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentDraft {
    pub(super) name: String,
    #[serde(default)]
    pub(super) purpose: String,
    #[serde(default)]
    pub(super) lead_id: Option<String>,
    #[serde(default)]
    pub(super) agent_ids: Vec<String>,
    #[serde(default)]
    pub(super) person_ids: Vec<String>,
    /// A repeated creation (the first officer asks again): when a department of this name exists, use it
    /// instead of refusing (see `ensure_department`).
    #[serde(default)]
    pub(super) reuse: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ModelError {
    BadRequest(&'static str),
    Conflict(&'static str, String),
}

fn clean_line(raw: &str, max: usize) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > max || trimmed.chars().any(char::is_control) {
        return None;
    }
    Some(trimmed.to_owned())
}

fn clean_text(raw: &str, max: usize) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > max
        || trimmed
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return None;
    }
    Some(trimmed.to_owned())
}

fn clean_opt_id(raw: Option<&str>) -> Result<Option<String>, ModelError> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if s.len() > 96
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(ModelError::BadRequest("invalid identifier"));
    }
    Ok(Some(s.to_owned()))
}

/// Valid ids in their first order, without repeats; at most [`MAX_MEMBERS`] of them.
fn clean_members(raw: &[String]) -> Result<Vec<String>, ModelError> {
    let mut ids: Vec<String> = Vec::new();
    for item in raw {
        let id = clean_opt_id(Some(item.as_str()))?
            .ok_or(ModelError::BadRequest("invalid identifier"))?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.len() > MAX_MEMBERS {
        return Err(ModelError::BadRequest("too many members in the department"));
    }
    Ok(ids)
}

/// One name whatever its case or spelling of the Russian yo.
pub(super) fn fold_name(s: &str) -> String {
    s.trim().to_lowercase().replace('ё', "е")
}

fn department_name(raw: &str) -> Result<String, ModelError> {
    clean_line(raw, MAX_NAME)
        .filter(|s| !s.is_empty())
        .ok_or(ModelError::BadRequest("department name is required"))
}

/// No two departments may have one name, whatever its case or spelling of the Russian yo.
fn check_name_free(store: &DepartmentsStore, name: &str) -> Result<(), ModelError> {
    let key = fold_name(name);
    if store.departments.iter().any(|d| fold_name(&d.name) == key) {
        return Err(ModelError::Conflict(
            "duplicate_name",
            "A department with this name already exists".into(),
        ));
    }
    Ok(())
}

pub(super) fn create_department(
    store: &mut DepartmentsStore,
    draft: DepartmentDraft,
    now: u64,
) -> Result<Department, ModelError> {
    if store.departments.len() >= MAX_DEPARTMENTS {
        return Err(ModelError::Conflict(
            "limit_reached",
            "The limit of departments is reached".into(),
        ));
    }
    let name = department_name(&draft.name)?;
    check_name_free(store, &name)?;
    let purpose = clean_text(&draft.purpose, MAX_PURPOSE)
        .ok_or(ModelError::BadRequest("invalid department purpose"))?;
    let lead_id = clean_opt_id(draft.lead_id.as_deref())?;
    let agent_ids = clean_members(&draft.agent_ids)?;
    let person_ids = clean_members(&draft.person_ids)?;
    store.next_seq += 1;
    let dept = Department {
        id: format!("dept-{now}-{}", store.next_seq),
        name,
        purpose,
        lead_id,
        agent_ids,
        person_ids,
        repositories: Vec::new(),
        created_at: now,
        updated_at: now,
        rest: Map::new(),
    };
    store.revision += 1;
    store.departments.push(dept.clone());
    Ok(dept)
}

/// The department of this name when `draft.reuse` and it exists, untouched: nothing of the repeat is applied
/// (not the lead, group or repositories), so the revision stays. Otherwise the department is created, and an existing name without `reuse`
/// is refused (`duplicate_name`). The flag says whether it was created now.
pub(super) fn ensure_department(
    store: &mut DepartmentsStore,
    draft: DepartmentDraft,
    now: u64,
) -> Result<(Department, bool), ModelError> {
    if draft.reuse {
        let key = clean_line(&draft.name, MAX_NAME).map(|name| fold_name(&name));
        if let Some(found) = store
            .departments
            .iter()
            .find(|d| Some(fold_name(&d.name)) == key)
        {
            return Ok((found.clone(), false));
        }
    }
    create_department(store, draft, now).map(|department| (department, true))
}
