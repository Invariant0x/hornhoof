//! Edits of the decor record that other slices ask for through `operations.rs`: the crew moves one
//! group, the owner puts a group back. Pure functions of the old record; the
//! write itself (revision check, retry, `document::save`) is `documents::commit_as`.

use serde_json::{Value, json};
use std::{cell::Cell, collections::BTreeSet};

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

/// Owner edit returning a group to its recorded pose, which makes it the captain's again. `None` with
/// `mismatch` set means it moved since.
pub(super) fn revert(
    old: &Value,
    modules: &BTreeSet<u8>,
    code: u64,
    from: Option<&Value>,
    to: &Value,
    mismatch: &Cell<bool>,
) -> Option<Value> {
    let mut next = base(old, modules)?;
    let items = next.get_mut("items")?.as_array_mut()?;
    match (items.iter().position(|e| e["code"] == code), from) {
        (Some(k), _) => {
            let cur = &items[k];
            let same = cur["x"].as_f64() == to["x"].as_f64()
                && cur["y"].as_f64() == to["y"].as_f64()
                && cur["turn"].as_i64() == to["turn"].as_i64();
            if !same {
                mismatch.set(true);
                return None;
            }
            match from {
                Some(f) => {
                    let mut pose = f.clone();
                    if let Some(obj) = pose.as_object_mut() {
                        obj.remove("by");
                    }
                    items[k] = pose;
                }
                None => {
                    items.remove(k);
                }
            }
        }
        (None, None) => return None,
        // The crew set it to its own place, so the record keeps nothing of it.
        (None, Some(from)) if super::super::document::at_home(to) => {
            let mut pose = from.clone();
            if let Some(obj) = pose.as_object_mut() {
                obj.remove("by");
            }
            items.push(pose);
        }
        (None, Some(_)) => {
            mismatch.set(true);
            return None;
        }
    }
    Some(next)
}

#[cfg(test)]
#[path = "../tests/furniture_tests.rs"]
mod tests;
