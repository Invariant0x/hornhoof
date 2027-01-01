//! The groups: the common room, one for each department, and those that people made.

use super::{
    chat::{Chat, unwritten},
    crew::{CAPTAIN, bad, not_allowed},
    log::{GROUP, Group},
};
use app_core::access::Principal;
use app_platform::{documents::CrewSnapshot, errors::Refusal, words::said, work::clean_line};
use rand_core::{OsRng, RngCore};
use serde::Deserialize;
use serde_json::Value;

/// The common room: everybody is in it.
const ROOM: &str = "crew";

impl Group {
    pub fn address(&self) -> String {
        format!("{GROUP}{}", self.id)
    }

    pub fn has(&self, id: &str) -> bool {
        self.id == ROOM || self.members.iter().chain(&self.people).any(|one| one == id)
    }
}

/// All there are now, by the crew, the departments and what people `made`; in each the agents that are aboard.
pub fn all(crew: &CrewSnapshot, departments: &Value, made: &[Group]) -> Vec<Group> {
    let ids = |kind: &str| -> Vec<String> {
        let those = crew.members.iter().filter(|m| m["kind"] == kind);
        those
            .filter_map(|m| Some(m["id"].as_str()?.to_owned()))
            .collect()
    };
    let agents = ids("agent");
    let mut groups = vec![Group {
        id: ROOM.into(),
        name: said(
            "Crew lounge",
            crew.locale.as_deref().unwrap_or_default(),
            &[],
        ),
        members: agents.clone(),
        people: ids("human"),
    }];
    groups.extend(departments.as_array().into_iter().flatten().map(department));
    groups.extend_from_slice(made);
    for group in &mut groups {
        group.members.retain(|id| agents.contains(id));
    }
    groups
}

/// The captain sees the group of every department.
fn department(row: &Value) -> Group {
    let ids = |key: &str| {
        let ids = row[key].as_array().into_iter().flatten();
        ids.filter_map(|id| Some(id.as_str()?.to_owned()))
    };
    let text = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
    Group {
        id: text("id"),
        name: text("name"),
        members: ids("agentIds").collect(),
        people: ids("personIds").chain([CAPTAIN.to_owned()]).collect(),
    }
}

/// What a person makes a group of: members by name or id, and all of some departments.
#[derive(Deserialize)]
pub struct Making {
    name: String,
    #[serde(default)]
    members: Vec<String>,
    #[serde(default, rename = "departmentIds")]
    departments: Vec<String>,
}

impl Chat {
    /// A group of a person, with those they may write to.
    pub fn make_group(&self, who: &Principal, making: Making) -> Result<Group, Refusal> {
        let group = self.with(|log, crew| {
            let me = crew.writer(who)?;
            let mut group = Group {
                id: format!("room-{:016x}", OsRng.next_u64()),
                name: clean_line(&making.name),
                members: Vec::new(),
                people: vec![me.id.clone()],
            };
            if group.name.is_empty() {
                return Err(bad("a group needs a name"));
            }
            let reach = crew.reach(log, &me);
            for meant in &making.members {
                let id = crew.talk(&me, meant)?;
                if !reach.contains(id) {
                    return Err(not_allowed());
                }
                match crew.is_agent(id) {
                    true => group.members.push(id.to_owned()),
                    false => group.people.push(id.to_owned()),
                }
            }
            for id in &making.departments {
                let of = crew.talk(&me, &format!("{GROUP}{id}"))?;
                if let Some(of) = crew.group(of) {
                    group.members.extend_from_slice(&of.members);
                    group.people.extend_from_slice(&of.people);
                }
            }
            for list in [&mut group.members, &mut group.people] {
                list.sort();
                list.dedup();
            }
            log.change(|state| state.groups.push(group.clone()))
                .map_err(unwritten)?;
            Ok(group)
        })?;
        self.tell();
        Ok(group)
    }
}
