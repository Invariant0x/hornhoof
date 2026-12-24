//! Who the first officer is. Crew alone answers: the record is read with the answer beside the members
//! (`firstOfficer`), by the screens and the other slices; the file never holds it.

use serde_json::{Value, json};

/// The roles that make an agent the first officer.
const ROLES: &[&str] = &[
    "orchestrator",
    "first officer",
    "first-officer",
    "chief of staff",
    "coordinator",
    "старпом",
    "оркестратор",
    "координатор",
];
/// The first officer of the default crew: the one while no agent aboard has such a role.
const DEFAULT: &str = "mira";

/// What an exclusion of the first officer answers when nobody takes the place.
pub(crate) const NO_SUCCESSOR: &str = "Старпома исключают только вместе с назначением нового";

fn officers_role(role: &Value) -> bool {
    role.as_str()
        .is_some_and(|r| ROLES.contains(&r.trim().to_lowercase().as_str()))
}

pub(crate) fn is_first(crew: &Value, id: &str) -> bool {
    first_officer(crew) == Some(id)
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
        // The coordination and the talk about the goal go with the place: the prompt and the screen take them
        // from the record. A record without a list has an empty one.
        for (list, id) in [("profiles", "coordination"), ("skills", "mission-dialogue")] {
            let held = row.entry(list).or_insert(Value::Null);
            let mut ids = held.as_array().cloned().unwrap_or_default();
            if !ids.iter().any(|held| held == id) {
                ids.push(json!(id));
            }
            *held = Value::Array(ids);
        }
    }
    // Who reported to the old one reports to the new one.
    for member in after["members"].as_array_mut().into_iter().flatten() {
        if member["managerId"] == gone {
            member["managerId"] = json!(successor);
        }
    }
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
            Err(format!("Старпомом станет {name}: выберите этого агента"))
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
