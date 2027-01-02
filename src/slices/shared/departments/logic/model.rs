//! Domain model and invariants for shared/departments (F55): the departments the first officer organises,
//! and their groups.

use app_core::fold::fold;
use serde::{Deserialize, Serialize};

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
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentsStore {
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
    store.departments.push(Department {
        id: format!("dept-{now}-{}", store.next_seq),
        name,
        purpose,
        lead_id,
    });
    store.departments.last_mut()
}

/// The department `from` under the name `to`, its id and head as they are; `false` when there is none.
pub(super) fn rename(
    store: &mut DepartmentsStore,
    from: &str,
    to: &str,
) -> Result<bool, &'static str> {
    let to = clean_line(to).ok_or("a department's name has up to 80 characters")?;
    let (from, new) = (fold(from.trim()), fold(&to));
    // Looked for first: a repeat after the rename is no clash with the name it took.
    let Some(at) = store.departments.iter().position(|d| fold(&d.name) == from) else {
        return Ok(false);
    };
    if from != new && store.departments.iter().any(|d| fold(&d.name) == new) {
        return Err("a department of that name is there");
    }
    store.departments[at].name = to;
    Ok(true)
}
