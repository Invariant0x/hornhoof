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

/// The agent of the record, not excluded, with an officer's role (the first by id when there are several),
/// else the default one while such an agent, else nobody. A person never is.
fn first_officer(crew: &Value) -> Option<&str> {
    let agents = || {
        crew["members"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["kind"] == "agent" && m.get("excluded").is_none_or(Value::is_null))
            .filter_map(|m| Some((m["id"].as_str().filter(|id| !id.is_empty())?, m)))
    };
    agents()
        .filter(|(_, m)| {
            m["role"]
                .as_str()
                .is_some_and(|r| ROLES.contains(&r.trim().to_lowercase().as_str()))
        })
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
