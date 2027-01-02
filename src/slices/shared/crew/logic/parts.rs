//! What the captain's page changes of the crew record beside the people: a subscription, a computer, a department's
//! name. Each gives the record to write; the record's own rule checks it.

use super::super::super::document::group;
use super::{fold, list};
use app_platform::tools::NOT_A_MEMBERS;
use serde_json::{Value, json};

#[cfg(test)]
#[path = "../tests/parts_tests.rs"]
mod tests;

/// The longest name the page takes.
const MAX_NAME: usize = 60;

/// The row of this id, else of this name.
fn called<'a>(rows: &'a [Value], word: &Value) -> Option<&'a Value> {
    let word = word.as_str()?.trim();
    let named = |r: &&Value| r["name"].as_str().is_some_and(|n| fold(n) == fold(word));
    let by_id = rows.iter().find(|r| r["id"] == word);
    by_id.or_else(|| rows.iter().find(named))
}

/// A name that fits and that none of `others` has.
fn free<'a>(name: &'a str, mut others: impl Iterator<Item = &'a Value>) -> Option<&'a str> {
    let name = name.trim();
    let taken = others.any(|r| r["name"].as_str().is_some_and(|n| fold(n) == fold(name)));
    (!name.is_empty() && name.chars().count() <= MAX_NAME && !taken).then_some(name)
}

/// A subscription with what `input` gives, written on the row found: the record's save spreads it to the
/// subscription's other computers. A member's word takes only their own.
pub(super) fn subscribed(
    crew: &Value,
    input: &Value,
    asker: Option<&str>,
) -> Result<Value, &'static str> {
    let rows = list(crew, "subscriptions");
    let item = called(rows, &input["subscription"]).ok_or("no subscription is called so")?;
    if asker.is_some_and(|a| item["ownerId"] != a) {
        return Err(NOT_A_MEMBERS);
    }
    let same = |s: &Value| {
        s["id"] == item["id"] || item["group"].is_string() && group::key(s) == group::key(item)
    };
    let mut set = Vec::new();
    if let Some(name) = input["name"].as_str() {
        let name = free(name, rows.iter().filter(|s| !same(s)));
        let name = name.ok_or("a name of its own is needed, up to 60 characters")?;
        set.push(("name", Some(json!(name))));
    }
    if let Some(on) = input["enabled"].as_bool() {
        set.push(("enabled", Some(json!(on))));
    }
    if !input["cap"].is_null() {
        let cap = input["cap"].as_u64().filter(|c| (1..=100).contains(c));
        let cap = cap.ok_or("cap is a percent from 1 to 100")?;
        set.push(("cap", (cap < 100).then(|| json!(cap))));
    }
    if let Some(word) = input["reserve"].as_str() {
        let reserve = match word.trim() {
            "" => None,
            _ => {
                let other = called(rows, &input["reserve"]).filter(|s| !same(s));
                Some(other.ok_or("no other subscription is called so")?["id"].clone())
            }
        };
        set.push(("reserveId", reserve));
    }
    let mut next = crew.clone();
    let mut all = next["subscriptions"].as_array_mut().into_iter().flatten();
    let row = all.find(|s| s["id"] == item["id"]);
    let row = row.and_then(Value::as_object_mut);
    let row = row.ok_or("the record cannot be read")?;
    for (key, value) in set {
        match value {
            Some(value) => row.insert(key.into(), value),
            None => row.remove(key),
        };
    }
    Ok(next)
}

pub(super) fn computer_named(crew: &Value, input: &Value) -> Result<Value, &'static str> {
    let rows = list(crew, "machines");
    let item = called(rows, &input["computer"]).ok_or("no computer is called so")?;
    let others = rows.iter().filter(|m| m["id"] != item["id"]);
    let name = free(input["name"].as_str().unwrap_or_default(), others);
    let name = name.ok_or("a name of its own is needed, up to 60 characters")?;
    let mut next = crew.clone();
    let all = next["machines"].as_array_mut().into_iter().flatten();
    for row in all.filter(|m| m["id"] == item["id"]) {
        row["name"] = json!(name);
    }
    Ok(next)
}

/// Everybody aboard and waiting who is in the department `from`, in `to`.
pub(super) fn department_named(crew: &Value, from: &str, to: &str) -> Value {
    let mut next = crew.clone();
    let renamed = |person: &mut Value| {
        let there = person["department"].as_str();
        if there.is_some_and(|d| fold(d) == fold(from)) {
            person["department"] = json!(to);
        }
    };
    let members = next["members"].as_array_mut().into_iter().flatten();
    members.for_each(renamed);
    let hiring = next["hiring"].as_array_mut().into_iter().flatten();
    hiring.for_each(|q| renamed(&mut q["person"]));
    next
}
