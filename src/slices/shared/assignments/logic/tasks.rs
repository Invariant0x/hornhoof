//! Tasks wait with a reason. Pure functions of
//! the old record; the write itself is `documents::commit_as` (rule: `document::save`).

use serde_json::{Value, json};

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

#[cfg(test)]
#[path = "../tests/tasks_tests.rs"]
mod tests;
