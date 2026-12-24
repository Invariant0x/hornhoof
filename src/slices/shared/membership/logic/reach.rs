//! The one rule of who may write to whom (F90/F89 §10–§11), for the operations `may_reach` and
//! `reachable`. Telegram and Slack ask it instead of keeping their own copies. Nothing is decided from what a
//! message or a service says: the answer comes from the records read at the moment of the call (the person
//! from membership, the agents from crew, the departments from departments `roster`).
//!
//! - reach: `active && (owner || the agent is the person's: agent -> subscription -> ownerId)`;
//! - groups: `active && ∃ department: person ∈ people` (the owner has no exception).
use app_core::access::Principal;
use app_platform::documents::agent_owner;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// An active agent of the crew.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Agent {
    pub id: String,
    pub name: String,
    /// Whose it is ([`agent_owner`]).
    pub owner: Option<String>,
}

/// A department and who is in it, as `roster` answers it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Department {
    pub id: String,
    pub name: String,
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
    pub(crate) fn from_records(
        members: &[Value],
        subscriptions: &[Value],
        roster: &Value,
        officer: Option<&str>,
    ) -> Self {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let agents = members
            .iter()
            .filter(|m| m["kind"] == "agent" && m.get("excluded").is_none_or(Value::is_null))
            .filter_map(|m| {
                let id = m["id"].as_str().filter(|id| !id.is_empty())?;
                Some(Agent {
                    id: id.to_owned(),
                    name: m["name"].as_str().unwrap_or(id).to_owned(),
                    owner: agent_owner(members, subscriptions, id).map(str::to_owned),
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
        let departments = roster
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| {
                Some(Department {
                    id: d["id"].as_str().filter(|id| !id.is_empty())?.to_owned(),
                    name: text(&d["name"]),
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
    let Some(agent) = company.agent(agent) else {
        return refused("unknown_agent");
    };
    if person.owner || agent.owner.as_deref() == Some(person.id.as_str()) {
        allowed()
    } else {
        refused("not_yours")
    }
}

/// Everything this person may write to, with names: the agents [`may_reach`] allows, in crew order, and
/// the group conversations of the person's departments (the owner has no exception), in board order; `orchestrator` when the person may write to it. An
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
    let officer = company.officer.as_deref();
    if let Some(id) = officer.filter(|id| may_reach(Some(person), id, company)["allowed"] == true) {
        answer["orchestrator"] = json!(id);
    }
    answer
}
