//! The one rule of who may write to whom (F90/F89 §10–§11), for the operations `may_reach`, `may_join` and
//! `reachable`. Telegram and Slack ask it instead of keeping their own copies. Nothing is decided from what a
//! message or a service says: the answer comes from the records read at the moment of the call (the person
//! from membership, the agents and their roles from crew, the departments from departments `roster`).
//!
//! - reach: `active && (owner || agent == orchestrator || ∃ department: person ∈ people && agent ∈ agents)`;
//! - join: `active && ∃ department id: person ∈ people` (the owner has no exception).
use app_core::access::Principal;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// An active agent of the crew.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Agent {
    pub id: String,
    pub name: String,
    pub role: String,
}

/// A department and who is in it, as `roster` answers it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Department {
    pub id: String,
    pub name: String,
    pub agents: BTreeSet<String>,
    pub people: BTreeSet<String>,
}

/// The company as the records have it right now.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Company {
    pub agents: Vec<Agent>,
    pub departments: Vec<Department>,
    /// The first officer as crew answers it: the one who takes a message addressed to nobody.
    pub officer: Option<String>,
}

impl Company {
    /// From the crew members (only agents that are not excluded count) and the answer of departments `roster`.
    pub(crate) fn from_records(members: &[Value], roster: &Value, officer: Option<&str>) -> Self {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let agents = members
            .iter()
            .filter(|m| m["kind"] == "agent" && m.get("excluded").is_none_or(Value::is_null))
            .filter_map(|m| {
                let id = m["id"].as_str().filter(|id| !id.is_empty())?;
                Some(Agent {
                    id: id.to_owned(),
                    name: m["name"].as_str().unwrap_or(id).to_owned(),
                    role: text(&m["role"]),
                })
            })
            .collect();
        let ids = |v: &Value| -> BTreeSet<String> {
            v.as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        };
        let list = roster.get("departments").unwrap_or(roster);
        let departments = list
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| {
                Some(Department {
                    id: d["id"].as_str().filter(|id| !id.is_empty())?.to_owned(),
                    name: text(&d["name"]),
                    agents: ids(&d["agentIds"]),
                    people: ids(&d["personIds"]),
                })
            })
            .collect();
        Self {
            agents,
            departments,
            officer: officer.map(str::to_owned),
        }
    }

    fn agent(&self, id: &str) -> Option<&Agent> {
        self.agents.iter().find(|a| a.id == id)
    }

    fn shares_a_department(&self, person: &str, agent: &str) -> bool {
        self.departments
            .iter()
            .any(|d| d.people.contains(person) && d.agents.contains(agent))
    }
}

fn allowed() -> Value {
    json!({ "allowed": true })
}

fn refused(reason: &str) -> Value {
    json!({ "allowed": false, "reason": reason })
}

/// May this person write to this agent. `person` is the stored account (`None`: unknown or removed).
pub(crate) fn may_reach(person: Option<&Principal>, agent: &str, company: &Company) -> Value {
    let Some(person) = person else {
        return refused("inactive");
    };
    if company.agent(agent).is_none() {
        return refused("unknown_agent");
    }
    if person.owner
        || company.officer.as_deref() == Some(agent)
        || company.shares_a_department(&person.id, agent)
    {
        allowed()
    } else {
        refused("no_department")
    }
}

/// May this person take part in the group conversation of a department. `department` is the id after
/// `group:`; the caller has already refused any other conversation.
pub(crate) fn may_join(person: Option<&Principal>, department: &str, company: &Company) -> Value {
    let Some(person) = person else {
        return refused("inactive");
    };
    match company.departments.iter().find(|d| d.id == department) {
        None => refused("unknown_conversation"),
        Some(d) if d.people.contains(&person.id) => allowed(),
        Some(_) => refused("not_in_department"),
    }
}

/// Everything this person may write to, with names: the agents [`may_reach`] allows, in crew order, and
/// the group conversations [`may_join`] allows, in board order; `orchestrator` when the crew has one. An
/// unknown or removed person reaches nothing.
pub(crate) fn reachable(person: Option<&Principal>, company: &Company) -> Value {
    let Some(person) = person else {
        return json!({ "agents": [], "groups": [] });
    };
    let agents: Vec<Value> = company
        .agents
        .iter()
        .filter(|a| may_reach(Some(person), &a.id, company)["allowed"] == true)
        .map(|a| json!({ "id": a.id, "name": a.name }))
        .collect();
    let groups: Vec<Value> = company
        .departments
        .iter()
        .filter(|d| d.people.contains(&person.id))
        .map(|d| json!({ "conversation": format!("group:{}", d.id), "name": d.name }))
        .collect();
    let mut answer = json!({ "agents": agents, "groups": groups });
    if let Some(id) = &company.officer {
        answer["orchestrator"] = json!(id);
    }
    answer
}
