//! Who the first officer is. Crew alone answers: the record is read with the answer beside the members
//! (`firstOfficer`), by the screens and the other slices; the file never holds it.

use serde_json::{Value, json};
use std::sync::LazyLock;

/// The roles that make an agent the first officer. The start of a plan reads the same list.
static ROLES: LazyLock<Vec<String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../contract/officer-roles.json")).unwrap_or_default()
});
/// The first officer of the default crew: the one while no agent aboard has such a role.
const DEFAULT: &str = "mira";

/// What an exclusion of the first officer answers when nobody takes the place.
pub(crate) const NO_SUCCESSOR: &str = "The first officer is removed only when a new one is named";

pub(crate) fn officers_role(role: &Value) -> bool {
    role.as_str()
        .is_some_and(|r| ROLES.contains(&r.trim().to_lowercase()))
}

pub(crate) fn is_first(crew: &Value, id: &str) -> bool {
    first_officer(crew) == Some(id)
}

/// The skills of the post itself: the coordination's own, and the older name of the talk about the goal.
pub(crate) fn officers_skill(id: &str) -> bool {
    matches!(id, "ops-schedule" | "ops-meeting" | "goal-discovery") || id.starts_with("mission-")
}

/// The post passed on, however it did: the former one gives up what came with it and the new one gets the
/// coordination and the talk about the goal. The next turn's text is made from the record. A first save hands
/// nothing over.
pub(super) fn hand_over(old: &Value, value: &mut Value) {
    if old.is_null() {
        return;
    }
    let former = first_officer(old);
    let next = first_officer(value).map(str::to_owned);
    if former == next.as_deref() {
        return;
    }
    let members = value.get_mut("members").and_then(Value::as_array_mut);
    for row in members
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        let id = row.get("id").and_then(Value::as_str);
        let lost = former.is_some() && id == former;
        let gained = next.is_some() && id == next.as_deref();
        if lost {
            if let Some(ids) = row.get_mut("profiles").and_then(Value::as_array_mut) {
                ids.retain(|id| id != "coordination");
            }
            if let Some(ids) = row.get_mut("skills").and_then(Value::as_array_mut) {
                ids.retain(|id| !id.as_str().is_some_and(officers_skill));
            }
        }
        if gained {
            // A record without a list has an empty one.
            for (list, id) in [("profiles", "coordination"), ("skills", "mission-dialogue")] {
                let held = row.entry(list).or_insert(Value::Null);
                let mut ids = held.as_array().cloned().unwrap_or_default();
                if !ids.iter().any(|held| held == id) {
                    ids.push(json!(id));
                }
                *held = Value::Array(ids);
            }
        }
    }
}

/// F76: `after` is `before` with `gone` excluded. When `gone` was the first officer, `successor` takes the place
/// by the same write, or nothing is to be written.
pub(crate) fn succeed(
    before: &Value,
    after: &mut Value,
    gone: &str,
    successor: Option<&str>,
) -> Result<(), String> {
    if !is_first(before, gone) {
        return Ok(());
    }
    let role = before["members"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["id"] == gone)
        .map(|m| &m["role"])
        .filter(|r| officers_role(r))
        .cloned()
        .unwrap_or_else(|| match before["locale"].as_str() {
            Some(locale) if locale.starts_with("ru") => json!("Старпом"),
            _ => json!("First officer"),
        });
    let row = after["members"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .find(|m| {
            m["kind"] == "agent"
                && m.get("excluded").is_none_or(Value::is_null)
                && m["id"].as_str() == successor
        })
        .ok_or(NO_SUCCESSOR)?;
    if !officers_role(&row["role"]) {
        row["role"] = role;
    }
    if let Some(row) = row.as_object_mut() {
        // The first officer reports to nobody.
        row.remove("managerId");
    }
    // Who reported to the old one reports to the new one.
    let pass = |person: &mut Value| {
        if person["managerId"] == gone {
            person["managerId"] = json!(successor);
        }
    };
    let members = after["members"].as_array_mut().into_iter().flatten();
    members.for_each(pass);
    // Those still waiting to come aboard too.
    let waiting = after.get_mut("hiring").and_then(Value::as_array_mut);
    let waiting = waiting.into_iter().flatten();
    waiting.filter_map(|q| q.get_mut("person")).for_each(pass);
    // Another agent with such a role would come before the chosen one.
    match first_officer(after) {
        next if next == successor => Ok(()),
        next => {
            let name = after["members"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|m| m["id"].as_str() == next)
                .and_then(|m| m["name"].as_str())
                .or(next)
                .unwrap_or_default();
            Err(format!(
                "{name} will become the first officer: choose that agent"
            ))
        }
    }
}

/// The agent of the record, not excluded, with an officer's role (the first by id when there are several),
/// else the default one while such an agent, else nobody. A person never is.
pub(crate) fn first_officer(crew: &Value) -> Option<&str> {
    let agents = || {
        crew["members"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["kind"] == "agent" && m.get("excluded").is_none_or(Value::is_null))
            .filter_map(|m| Some((m["id"].as_str().filter(|id| !id.is_empty())?, m)))
    };
    agents()
        .filter(|(_, m)| officers_role(&m["role"]))
        .map(|(id, _)| id)
        .min()
        .or_else(|| agents().map(|(id, _)| id).find(|id| *id == DEFAULT))
}

/// Puts the answer into a record that is read: the id, or `null` for nobody.
pub(crate) fn mark(crew: &mut Value) {
    let officer = json!(first_officer(crew));
    if let Some(record) = crew.as_object_mut() {
        record.insert("firstOfficer".to_owned(), officer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_newcomer_reports_to_the_successor() {
        let before = json!({
            "members": [
                {"id": "mira", "kind": "agent", "role": "Coordinator"},
                {"id": "ada", "kind": "agent", "role": "Analyst"}
            ],
            "hiring": [{"person": {"id": "new", "managerId": "mira"}}]
        });
        let mut after = before.clone();
        after["members"][0]["excluded"] = json!({"at": 1});
        succeed(&before, &mut after, "mira", Some("ada")).unwrap();
        assert_eq!(after["hiring"][0]["person"]["managerId"], "ada");
    }

    #[test]
    fn the_first_officer_is_an_agent_by_role_or_the_default_one() {
        let ann = json!({"id": "ann", "kind": "human", "role": "Координатор"});
        let agent = |id: &str, role: &str| json!({"id": id, "kind": "agent", "role": role});
        let z = agent("z-lead", "Orchestrator");
        let b = agent("b-lead", " Старпом ");
        let mira = agent("mira", "Первый помощник");
        let gone =
            json!({"id": "a-lead", "kind": "agent", "role": "coordinator", "excluded": {"at": 1}});
        let out = json!({"id": "mira", "kind": "agent", "excluded": {"at": 1}});
        let who = |members: &[&Value]| {
            let mut crew = json!({ "members": members });
            mark(&mut crew);
            crew["firstOfficer"].clone()
        };
        assert_eq!(who(&[&ann, &gone, &z, &b, &mira]), "b-lead");
        assert_eq!(who(&[&ann, &gone, &z, &mira]), "z-lead");
        assert_eq!(who(&[&ann, &gone, &mira]), "mira");
        assert_eq!(who(&[&ann, &gone, &out]), Value::Null);
    }
}
