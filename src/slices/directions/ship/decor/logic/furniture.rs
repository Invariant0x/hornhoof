//! Edits of the decor record that other slices ask for through `operations.rs`: the crew moves one
//! group. A pure function of the old record; the
//! write itself (revision check, retry, `document::save`) is `documents::commit_as`.

use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The decor record with `rooms` set to the built modules (`documents::apply` checks the composition
/// against them, so a stale list would be a conflict). A missing record becomes a fresh one.
fn base(old: &Value, modules: &BTreeSet<u8>) -> Option<Value> {
    let mut next = match old {
        Value::Null => json!({ "items": [] }),
        Value::Object(_) => old.clone(),
        _ => return None,
    };
    let obj = next.as_object_mut()?;
    obj.insert("rooms".into(), json!(modules));
    if !obj.get("items").is_some_and(Value::is_array) {
        obj.insert("items".into(), json!([]));
    }
    Some(next)
}

/// Crew edit: one group's new pose. Whose group may be moved, and where, is the record's own rule.
pub(super) fn crew_move(
    old: &Value,
    modules: &BTreeSet<u8>,
    code: u64,
    to: &Value,
) -> Option<Value> {
    let mut next = base(old, modules)?;
    let items = next.get_mut("items")?.as_array_mut()?;
    match items.iter_mut().find(|e| e["code"] == code) {
        Some(pose) => *pose = to.clone(),
        None => items.push(to.clone()),
    }
    Some(next)
}

#[cfg(test)]
#[path = "../tests/furniture_tests.rs"]
mod tests;
