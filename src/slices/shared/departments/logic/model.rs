//! Domain model and invariants for shared/departments (F55): the departments the first officer organises,
//! and their groups. What earlier versions stored is kept as it is.

use app_core::fold::fold;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const MAX_DEPARTMENTS: usize = 32;
const MAX_NAME: usize = 80;
const MAX_PURPOSE: usize = 400;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Department {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) purpose: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) lead_id: Option<String>,
    /// D1: the people of the department's group (membership ids), as an earlier version stored them.
    #[serde(default)]
    pub(super) person_ids: Vec<String>,
    pub(super) created_at: u64,
    pub(super) updated_at: u64,
    /// What an earlier version stored beside these (queue, history, permissions, repositories): kept as it is.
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentDraft {
    pub(super) name: String,
    #[serde(default)]
    pub(super) purpose: String,
    #[serde(default)]
    pub(super) lead_id: Option<String>,
}

fn clean_line(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let sound =
        (1..=MAX_NAME).contains(&trimmed.chars().count()) && !trimmed.chars().any(char::is_control);
    sound.then(|| trimmed.to_owned())
}

fn clean_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let odd = |c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t');
    let sound = trimmed.chars().count() <= MAX_PURPOSE && !trimmed.chars().any(odd);
    sound.then(|| trimmed.to_owned())
}

fn valid_id(id: &str) -> bool {
    id.len() <= 96
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The department of this name, whatever its case or spelling of the Russian yo: the one that is there,
/// untouched, or a new one. `None` when the rules do not take the draft.
pub(super) fn ensure_department(
    store: &mut DepartmentsStore,
    draft: DepartmentDraft,
    now: u64,
) -> Option<&mut Department> {
    let name = clean_line(&draft.name)?;
    let key = fold(&name);
    if let Some(i) = store.departments.iter().position(|d| fold(&d.name) == key) {
        return Some(&mut store.departments[i]);
    }
    let purpose = clean_text(&draft.purpose)?;
    let lead_id = draft
        .lead_id
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty());
    if store.departments.len() >= MAX_DEPARTMENTS || !lead_id.as_deref().is_none_or(valid_id) {
        return None;
    }
    store.next_seq += 1;
    store.revision += 1;
    store.departments.push(Department {
        id: format!("dept-{now}-{}", store.next_seq),
        name,
        purpose,
        lead_id,
        person_ids: Vec::new(),
        created_at: now,
        updated_at: now,
        rest: Map::new(),
    });
    store.departments.last_mut()
}
