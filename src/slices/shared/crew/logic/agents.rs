//! Edits of the crew record that other slices ask for through `operations.rs`: an agent joins the
//! crew once (idempotent by origin) and an unsubscribed agent of a given origin leaves it. Pure
//! functions of the old record; the write itself is `documents::commit_as` (rule: `document::save`).

use serde_json::Value;
use std::cell::RefCell;

/// What the caller asks to add. `member` is the whole record; its `name` is only a wish.
pub(super) struct Enrollment<'a> {
    pub member: &'a Value,
    /// Appended as ` (<suffix>)` when the name is already taken.
    pub name_suffix: &'a str,
    /// A record with this id counts as the same agent when its prompt starts and contains these.
    pub origin_prefix: &'a str,
    pub origin_contains: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Enrolled {
    Added(String),
    /// The same id is held by an agent of this origin: nothing to do.
    Exists,
    /// The id is held by someone else.
    Collision,
}

fn same_origin(existing: &Value, spec: &Enrollment) -> bool {
    existing["kind"] == "agent"
        && existing["prompt"]
            .as_str()
            .is_some_and(|p| p.starts_with(spec.origin_prefix) && p.contains(spec.origin_contains))
}

/// Adds the member. `None` with `seen` empty means the record is unusable; with `seen` set, nothing to write.
pub(super) fn enroll(
    old: &Value,
    spec: &Enrollment,
    seen: &RefCell<Option<Enrolled>>,
) -> Option<Value> {
    if !old.is_object() {
        return None;
    }
    let mut next = old.clone();
    let members = next.get_mut("members")?.as_array_mut()?;
    if let Some(existing) = members.iter().find(|m| m["id"] == spec.member["id"]) {
        *seen.borrow_mut() = Some(if same_origin(existing, spec) {
            Enrolled::Exists
        } else {
            Enrolled::Collision
        });
        return None;
    }
    let base_name = spec.member["name"].as_str().unwrap_or_default();
    let folded = base_name.trim().to_lowercase();
    let taken = members.iter().any(|m| {
        m["name"]
            .as_str()
            .is_some_and(|n| n.trim().to_lowercase() == folded)
    });
    let name = if taken {
        format!("{base_name} ({})", spec.name_suffix)
    } else {
        base_name.to_owned()
    };
    let mut member = spec.member.clone();
    member["name"] = name.clone().into();
    members.push(member);
    *seen.borrow_mut() = Some(Enrolled::Added(name));
    Some(next)
}

/// Removes an agent that has no subscription and whose prompt starts with `prompt_prefix`; the people it
/// managed lose their manager. `None` when nothing qualifies.
pub(super) fn remove_agent(old: &Value, id: &str, prompt_prefix: &str) -> Option<Value> {
    if !old.is_object() {
        return None;
    }
    let mut next = old.clone();
    let members = next.get_mut("members")?.as_array_mut()?;
    let removable = members.iter().any(|m| {
        m["id"].as_str() == Some(id)
            && m["kind"] == "agent"
            && m.get("subscriptionId")
                .and_then(Value::as_str)
                .is_none_or(|s| s.trim().is_empty())
            && m["prompt"]
                .as_str()
                .is_some_and(|p| p.starts_with(prompt_prefix))
    });
    if !removable {
        return None;
    }
    members.retain(|m| m["id"].as_str() != Some(id));
    for m in members.iter_mut() {
        if m.get("managerId").and_then(Value::as_str) == Some(id)
            && let Some(obj) = m.as_object_mut()
        {
            obj.remove("managerId");
        }
    }
    Some(next)
}

#[cfg(test)]
#[path = "../tests/agents_tests.rs"]
mod tests;
