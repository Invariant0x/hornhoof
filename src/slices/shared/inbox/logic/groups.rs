//! The groups: the common room, one for each department, and those that people made.

use super::{
    chat::{Chat, unwritten},
    crew::{CAPTAIN, Crew, bad, not_allowed},
    log::{GROUP, Group, Kind, Log, Writer},
};
use app_core::{access::Principal, fold::fold};
use app_platform::{
    documents::{CrewSnapshot, crew_actor},
    errors::Refusal,
    tools::rights_of,
    words::said,
    work::clean_line,
};
use rand_core::{OsRng, RngCore};
use serde::Deserialize;
use serde_json::Value;

/// The common room: everybody is in it.
const ROOM: &str = "crew";
const ROOM_NAME: &str = "Lounge";

impl Group {
    pub fn address(&self) -> String {
        format!("{GROUP}{}", self.id)
    }

    pub fn has(&self, id: &str) -> bool {
        self.id == ROOM || self.members.iter().chain(&self.people).any(|one| one == id)
    }

    /// Whether this is its name; of the common room, in any language.
    pub fn is_called(&self, name: &str) -> bool {
        let room = |lang: &&str| fold(&said(ROOM_NAME, lang, &[])) == fold(name);
        fold(&self.name) == fold(name) || self.id == ROOM && ["en", "ru", "pt-BR"].iter().any(room)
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
        name: said(ROOM_NAME, crew.locale.as_deref().unwrap_or_default(), &[]),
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
    /// A new name for the group `set_group` names.
    #[serde(default)]
    to: Option<String>,
}

/// What the id of a group that somebody made begins with; the lounge and the departments follow the crew.
const MADE: &str = "room-";

impl Chat {
    /// A group of a person, with those they may write to.
    pub fn make_group(&self, who: &Principal, making: Making) -> Result<Group, Refusal> {
        self.group_of(who, making, false).map(|(group, _)| group)
    }

    /// The tool `set_group`: an agent makes a group with the captain's rights, or says anew who is in the one of
    /// that name. While a member's letter is in its turn it makes one as that member does on the page.
    pub fn set_group(&self, who: &Principal, making: Making) -> Result<String, Refusal> {
        let agent = crew_actor(who).ok_or_else(not_allowed)?;
        let asked = self.askers(agent)?;
        let whose = self.with(|_, crew| Ok(rights_of(crew.members(), &asked)))?;
        let (group, names) = match whose.ok_or_else(not_allowed)? {
            None => self.group_of(who, making, true)?,
            // A member's page renames no group.
            Some(_) if making.to.is_some() => return Err(not_allowed()),
            Some(member) => {
                let member = Principal {
                    id: member,
                    name: String::new(),
                    email: String::new(),
                    owner: false,
                };
                self.group_of(&member, making, false)?
            }
        };
        Ok(format!("Group {}: {}.", group.name, names.join(", ")))
    }

    /// The group written, and the names of who is in it. `anew`: the made group of that name takes these members.
    fn group_of(
        &self,
        who: &Principal,
        making: Making,
        anew: bool,
    ) -> Result<(Group, Vec<String>), Refusal> {
        let made = self.with(|log, crew| written(log, crew, who, &making, anew))?;
        self.tell();
        Ok(made)
    }
}

/// [`Chat::group_of`], with the log held.
fn written(
    log: &mut Log,
    crew: &Crew,
    who: &Principal,
    making: &Making,
    anew: bool,
) -> Result<(Group, Vec<String>), Refusal> {
    let me = crew.writer(who)?;
    let name = clean_line(&making.name);
    if name.is_empty() {
        return Err(bad("a group needs a name"));
    }
    // Only one the captain is in: saying another's anew would open its talk to the captain and the agent.
    let mine = |g: &&Group| g.is_called(&name) && g.has(CAPTAIN);
    // One that somebody made comes first: it can be given another name.
    let old = crew.groups.iter().rev().find(mine).filter(|_| anew);
    if old.is_some_and(|g| !g.id.starts_with(MADE)) {
        return Err(bad("that group follows the crew and its departments"));
    }
    if old.is_none() && crew.groups[0].is_called(&name) {
        return Err(bad("a group of that name is there"));
    }
    let to = new_name(crew, old, making.to.as_deref().filter(|_| anew))?;
    // With no members named, those of the group that is there stay.
    let unnamed = making.members.is_empty() && making.departments.is_empty();
    let (members, people) = match old.filter(|_| unnamed) {
        Some(old) => (old.members.clone(), old.people.clone()),
        None => gathered(log, crew, &me, making)?,
    };
    let group = Group {
        id: old.map_or_else(
            || format!("{MADE}{:016x}", OsRng.next_u64()),
            |g| g.id.clone(),
        ),
        name: to.unwrap_or_else(|| name.clone()),
        members,
        people,
    };
    let all = group.members.iter().chain(&group.people);
    let names = all
        .filter_map(|id| crew.called(id).map(str::to_owned))
        .collect();
    log.change(
        |state| match state.groups.iter_mut().find(|g| g.id == group.id) {
            Some(kept) => *kept = group.clone(),
            None => state.groups.push(group.clone()),
        },
    )
    .map_err(unwritten)?;
    Ok((group, names))
}

/// The name `to` gives the made group `old`, or why it cannot.
fn new_name(crew: &Crew, old: Option<&Group>, to: Option<&str>) -> Result<Option<String>, Refusal> {
    let Some(to) = to.map(clean_line) else {
        return Ok(None);
    };
    let Some(old) = old else {
        return Err(bad("no group of that name was made"));
    };
    if to.is_empty() {
        return Err(bad("a group needs a name"));
    }
    let taken = |g: &Group| g.id != old.id && g.is_called(&to) && g.has(CAPTAIN);
    if crew.groups.iter().any(taken) {
        return Err(bad("a group of that name is there"));
    }
    Ok(Some(to))
}

/// The agents and the people of a group that `me` makes with those `making` names.
fn gathered(
    log: &mut Log,
    crew: &Crew,
    me: &Writer,
    making: &Making,
) -> Result<(Vec<String>, Vec<String>), Refusal> {
    let (mut members, mut people) = (Vec::new(), Vec::new());
    // An agent stands in it beside the captain, and finds the others as the captain does.
    let seen = match me.kind == Kind::Agent {
        true => {
            members.push(me.id.clone());
            people.push(CAPTAIN.to_owned());
            Writer {
                kind: Kind::Person,
                id: CAPTAIN.to_owned(),
                name: String::new(),
            }
        }
        false => {
            people.push(me.id.clone());
            me.clone()
        }
    };
    let reach = crew.reach(log, &seen);
    let departments = making.departments.iter().map(|id| format!("{GROUP}{id}"));
    for meant in making.members.iter().cloned().chain(departments) {
        let id = crew.talk(&seen, &meant)?;
        if let Some(of) = crew.group(id) {
            members.extend_from_slice(&of.members);
            people.extend_from_slice(&of.people);
        } else if !reach.contains(id) {
            return Err(not_allowed());
        } else if crew.is_agent(id) {
            members.push(id.to_owned());
        } else {
            people.push(id.to_owned());
        }
    }
    for list in [&mut members, &mut people] {
        list.sort();
        list.dedup();
    }
    Ok((members, people))
}
