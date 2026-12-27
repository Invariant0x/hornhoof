//! Edits of the assignments record that other slices ask for through `operations.rs`: tasks are put on
//! hold for a reason and later given back their earlier status. Pure functions of the old record; the
//! write itself is `documents::commit_as` (rule: `document::save`).

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A task as it stood before it was put on hold.
pub(super) struct Held<'a> {
    pub id: &'a str,
    pub status: &'a str,
    pub reason: Option<&'a str>,
}

/// Moves the listed `active`/`pending` tasks to `blocked` with `reason`, keeping their payloads.
pub(super) fn hold(old: &Value, ids: &[&str], reason: &str) -> Option<Value> {
    if !old.is_object() || ids.is_empty() {
        return None;
    }
    let mut next = old.clone();
    let items = next.get_mut("items")?.as_array_mut()?;
    let mut changed = false;
    for item in items.iter_mut() {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        if !ids.contains(&id) {
            continue;
        }
        if matches!(item["status"].as_str().unwrap_or(""), "active" | "pending") {
            item["status"] = json!("blocked");
            item["reason"] = json!(reason);
            changed = true;
        }
    }
    changed.then_some(next)
}

/// The tasks whose every assignee is one of `agents`, but not those whose result waits for a decision: that
/// work is done.
pub(super) fn only_of<'a>(board: &'a Value, agents: &[&str]) -> Vec<&'a str> {
    let theirs = |owner: &Value| owner.as_str().is_some_and(|id| agents.contains(&id));
    board["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|task| {
            task["ownerIds"]
                .as_array()
                .is_some_and(|owners| !owners.is_empty() && owners.iter().all(theirs))
        })
        .filter(|task| super::turns::undecided(task).is_none())
        .filter_map(|task| task["id"].as_str())
        .collect()
}

/// Gives the listed tasks their earlier status and reason, but only those still blocked with `reason`:
/// a task somebody edited meanwhile (done, cancelled, another reason) is left as it is.
pub(super) fn release(old: &Value, held: &[Held], reason: &str) -> Option<Value> {
    if !old.is_object() || held.is_empty() {
        return None;
    }
    let lookup: BTreeMap<&str, &Held> = held.iter().map(|h| (h.id, h)).collect();
    let mut next = old.clone();
    let items = next.get_mut("items")?.as_array_mut()?;
    let mut changed = false;
    for item in items.iter_mut() {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        let Some(before) = lookup.get(id) else {
            continue;
        };
        if item["status"].as_str() != Some("blocked") || item["reason"].as_str() != Some(reason) {
            continue;
        }
        item["status"] = json!(before.status);
        match before.reason {
            Some(earlier) => item["reason"] = json!(earlier),
            None => {
                if let Some(obj) = item.as_object_mut() {
                    obj.remove("reason");
                }
            }
        }
        changed = true;
    }
    changed.then_some(next)
}

#[cfg(test)]
#[path = "../tests/tasks_tests.rs"]
mod tests;
