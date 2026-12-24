//! F100: one subscription of a person on several computers. A record stays one per sign-in; records that carry
//! the same `group` (and owner and provider) are one subscription to the owner. What they share is written to all
//! of them here, when the record is saved, so that no reader follows a link.
use std::collections::BTreeMap;

use serde_json::Value;

/// The same on every record of a group. `reserveId` is shared too, through the reserve's own group.
const SHARED: [&str; 3] = ["name", "cap", "enabled"];

fn rows(doc: &Value) -> impl Iterator<Item = &Value> {
    doc["subscriptions"].as_array().into_iter().flatten()
}

fn find<'a>(doc: &'a Value, id: &Value) -> Option<&'a Value> {
    rows(doc).find(|s| id.is_string() && s["id"] == *id)
}

/// The records `id` stands for: those of its group, or itself alone.
fn same<'a>(doc: &'a Value, id: &Value) -> Vec<&'a Value> {
    let Some(one) = find(doc, id) else {
        return Vec::new();
    };
    if !one["group"].is_string() {
        return vec![one];
    }
    rows(doc).filter(|s| key(s) == key(one)).collect()
}

fn key(subscription: &Value) -> (Option<&str>, Option<&str>, Option<&str>) {
    (
        subscription["group"].as_str(),
        subscription["ownerId"].as_str(),
        subscription["provider"].as_str(),
    )
}

/// The record whose `field` the group takes: the one this save changed, else one that was in the group before,
/// else one that was saved before (a new record takes what the others have).
fn source<'a>(old: &Value, members: &[&'a Value], field: &str) -> Option<&'a Value> {
    let before = |s: &Value| find(old, &s["id"]);
    members
        .iter()
        .find(|s| before(s).is_some_and(|b| b[field] != s[field]))
        .or_else(|| {
            members
                .iter()
                .find(|s| before(s).is_some_and(|b| key(b) == key(s)))
        })
        .or_else(|| members.iter().find(|s| before(s).is_some()))
        .or_else(|| members.first())
        .copied()
}

pub(super) fn spread(old: &Value, value: &mut Value) {
    let mut groups = BTreeMap::new();
    for s in rows(value).filter(|s| s["group"].is_string()) {
        groups.entry(key(s)).or_insert_with(Vec::new).push(s);
    }
    let mut writes: Vec<(Value, &str, Option<Value>)> = Vec::new();
    for members in groups.values() {
        for field in SHARED {
            let shared = source(old, members, field)
                .and_then(|s| s.get(field))
                .cloned();
            writes.extend(
                members
                    .iter()
                    .map(|s| (s["id"].clone(), field, shared.clone())),
            );
        }
        // The reserve stands on the same computer: each record takes the reserve's record of its own machine,
        // or none. When nobody chose one now, a record that has one says which it is.
        let chosen = source(old, members, "reserveId")
            .filter(|s| find(old, &s["id"]).is_some_and(|b| b["reserveId"] != s["reserveId"]));
        let reserve = match chosen {
            Some(s) => Some(&s["reserveId"]),
            None => members.iter().find_map(|s| s.get("reserveId")),
        };
        let reserves = reserve.map_or_else(Vec::new, |id| {
            let found = same(value, id);
            // A removed record still tells which subscription it was.
            if found.is_empty() {
                find(old, id).map_or_else(Vec::new, |gone| {
                    rows(value)
                        .filter(|s| gone["group"].is_string() && key(s) == key(gone))
                        .collect()
                })
            } else {
                found
            }
        });
        for s in members {
            let mine = reserves
                .iter()
                .find(|r| r["machineId"] == s["machineId"] && r["id"] != s["id"])
                .map(|r| r["id"].clone());
            writes.push((s["id"].clone(), "reserveId", mine));
        }
    }
    let subscriptions = value["subscriptions"].as_array_mut().into_iter().flatten();
    for subscription in subscriptions {
        let id = subscription["id"].clone();
        let Some(row) = subscription.as_object_mut() else {
            continue;
        };
        for (_, field, shared) in writes.iter().filter(|(of, ..)| *of == id) {
            match shared {
                Some(shared) => row.insert((*field).to_owned(), shared.clone()),
                None => row.remove(*field),
            };
        }
    }
}

#[cfg(test)]
#[path = "../tests/group_tests.rs"]
mod tests;
