//! Who is aboard, who may write to whom, and how a letter is said in a terminal.

use super::{
    groups,
    log::{GROUP, Group, Kind, Letter, Log, Writer},
    ship::Ship,
};
use app_core::{access::Principal, exclusion::is_excluded, fold::fold};
use app_platform::{
    documents::{CrewSnapshot, agent_owner, crew_actor},
    errors::Refusal,
    work::{MachineOfMember, machine_of_member},
};
use axum::{Json, http::StatusCode};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The account of the ship's owner.
pub const CAPTAIN: &str = "captain";

/// Where a letter goes: see [`Letter`].
pub struct Addressed {
    pub to: Vec<String>,
    pub also: Vec<String>,
    pub to_all: bool,
}

/// A refusal: its code for a program, its words for an agent.
pub fn no(status: StatusCode, code: &str, words: &str) -> Refusal {
    (status, Json(json!({ "error": words, "code": code })))
}

pub fn bad(words: &str) -> Refusal {
    no(StatusCode::BAD_REQUEST, "bad_request", words)
}

pub struct Crew {
    record: CrewSnapshot,
    /// The first officer.
    pub officer: Option<String>,
    pub groups: Vec<Group>,
    /// Every address with the name that `mail.write` takes for it. Where two are called alike the address stands
    /// behind the name, so that an answer goes to whom it is for.
    names: Vec<(String, String)>,
}

impl Crew {
    /// The crew as it is now, without those who are off it, and with the groups that people `made`.
    pub fn read(ship: &dyn Ship, made: &[Group]) -> Result<Self, Refusal> {
        let (mut record, officer, departments) = ship.crew().ok_or_else(|| {
            let words = "the crew cannot be read now";
            no(StatusCode::INTERNAL_SERVER_ERROR, "crew_unread", words)
        })?;
        let gone = |m: &Value| m["id"].as_str().is_some_and(is_excluded);
        record.members.retain(|m| !gone(m));
        let groups = groups::all(&record, &departments, made);
        Ok(Self {
            names: names(&record.members, &groups),
            record,
            officer,
            groups,
        })
    }

    fn member(&self, id: &str) -> Option<&Value> {
        self.record.members.iter().find(|m| m["id"] == id)
    }

    /// The crew record's rows of members.
    pub fn members(&self) -> &[Value] {
        &self.record.members
    }

    pub fn is_agent(&self, id: &str) -> bool {
        self.member(id).is_some_and(|m| m["kind"] == "agent")
    }

    /// The computer an agent sits at (`Some(None)`: this one); `None`: no agent that is bound to any.
    pub fn seat(&self, agent: &str) -> Option<Option<String>> {
        match machine_of_member(&self.record, agent) {
            MachineOfMember::Local => Some(None),
            MachineOfMember::Machine(id) => Some(Some(id)),
            MachineOfMember::Unbound => None,
        }
    }

    pub fn group(&self, address: &str) -> Option<&Group> {
        let id = address.strip_prefix(GROUP)?;
        self.groups.iter().find(|group| group.id == id)
    }

    /// The name that `mail.write` takes for an address.
    pub fn called(&self, address: &str) -> Option<&str> {
        let named = self.names.iter().find(|(of, _)| of == address);
        named.map(|(_, name)| name.as_str())
    }

    /// Who writes or reads. Nobody says it of themselves: it comes from the sign-in, or from the line of the agent.
    pub fn writer(&self, who: &Principal) -> Result<Writer, Refusal> {
        let (id, kind) = match crew_actor(who) {
            Some(id) if self.is_agent(id) => (id, Kind::Agent),
            Some(id) => (id, Kind::Ship),
            None => (who.id.as_str(), Kind::Person),
        };
        if is_excluded(id) {
            let words = "you are off the crew";
            return Err(no(StatusCode::FORBIDDEN, "excluded", words));
        }
        let name = self.member(id).and_then(|m| m["name"].as_str());
        Ok(Writer {
            kind,
            id: id.to_owned(),
            name: name.unwrap_or(&who.name).to_owned(),
        })
    }

    /// The address meant by an id or a name, where `me` may look: a group only for those who are in it.
    pub fn talk(&self, me: &Writer, meant: &str) -> Result<&str, Refusal> {
        let by_id = self.names.iter().find(|(address, _)| address == meant);
        let by_name = || {
            self.names
                .iter()
                .find(|(_, name)| fold(name) == fold(meant))
        };
        // The common room goes by its name in every language, also where a second room of that name was once made.
        let by_room = || {
            let room = self.groups.first().filter(|room| room.is_called(meant))?;
            self.names.iter().find(|(address, _)| *address == room.address())
        };
        let found = by_id.or_else(by_room).or_else(by_name);
        let sees = |group: &Group| me.kind == Kind::Ship || group.has(&me.id);
        let Some((address, _)) = found else {
            let groups = self.groups.iter().filter(|group| sees(group));
            let groups = groups.filter_map(|group| self.called(&group.address()));
            let groups = groups.collect::<Vec<_>>().join(", ");
            let words = format!("nobody aboard and no group is called {meant}; the groups: {groups}");
            return Err(no(StatusCode::NOT_FOUND, "not_found", &words));
        };
        if self.group(address).is_some_and(|group| !sees(group)) {
            let words = "you are not in this group";
            return Err(no(StatusCode::FORBIDDEN, "not_member", words));
        }
        Ok(address)
    }

    /// Whom somebody may write to by themselves: a person the agents of their own subscriptions and whoever wrote to
    /// them, the captain and everybody else anybody.
    pub fn reach(&self, log: &Log, from: &Writer) -> BTreeSet<&str> {
        let all = self.record.members.iter().filter_map(|m| m["id"].as_str());
        if from.kind != Kind::Person || from.id == CAPTAIN {
            return all.collect();
        }
        let to_them = |l: &&Letter| l.group().is_none() && l.goes_to(&from.id);
        let wrote = log.letters().filter(to_them).map(|l| l.from.id.as_str());
        let wrote: BTreeSet<&str> = wrote.collect();
        let CrewSnapshot {
            members,
            subscriptions,
            ..
        } = &self.record;
        let own = |id: &str| agent_owner(members, subscriptions, id) == Some(from.id.as_str());
        all.filter(|id| own(id) || wrote.contains(id)).collect()
    }

    /// Where a letter goes: to those its writer means and may write to, and in a group to all its agents. Those named
    /// beside it or in the words are to answer; where a person names nobody, the first officer, without them everybody.
    pub fn addressed(
        &self,
        log: &Log,
        from: &Writer,
        to: &[String],
        (words, reaction): (&str, bool),
    ) -> Result<Addressed, Refusal> {
        let to = to.iter().map(|meant| self.talk(from, meant));
        let mut to = to.collect::<Result<Vec<&str>, Refusal>>()?;
        if to.is_empty() {
            return Err(bad("say in `to` whom it is for"));
        }
        let group = to.iter().find_map(|to| self.group(to));
        let place = group.map(Group::address);
        let may: BTreeSet<&str> = match group {
            Some(group) => group.members.iter().map(String::as_str).collect(),
            None => self.reach(log, from),
        };
        if !to
            .iter()
            .all(|one| may.contains(one) || place.as_deref() == Some(one))
        {
            return Err(not_allowed());
        }
        // Nobody gets their own words, and a sign put on a line is for whom that line is from.
        let others = group.map_or(&[][..], |group| &group.members).iter();
        let others = others.map(String::as_str).filter(|id| *id != from.id);
        let mut others: Vec<&str> = others.filter(|_| !reaction).collect();
        to.extend(self.named(&others, words));
        let to_all = from.kind == Kind::Person && to.len() == 1 && !others.is_empty();
        if to_all {
            let officer = others.iter().find(|id| self.officer.as_deref() == Some(**id));
            match officer {
                Some(officer) => to.push(officer),
                None => to.extend(&others),
            }
        }
        let mut once = BTreeSet::new();
        to.retain(|one| once.insert(*one));
        others.retain(|one| !once.contains(one));
        let own = |ids: Vec<&str>| ids.into_iter().map(str::to_owned).collect();
        Ok(Addressed {
            to: own(to),
            also: own(others),
            to_all,
        })
    }

    /// Those of `agents` that the words name by `@Name`, or all of them by `@all`.
    fn named<'a>(&self, agents: &[&'a str], words: &str) -> Vec<&'a str> {
        let words = fold(words);
        let named = |name: &str| {
            let name = format!("@{}", fold(name));
            let mut found = words.match_indices(&name);
            found.any(|(at, _)| !words[at + name.len()..].starts_with(char::is_alphanumeric))
        };
        let all = named("all") || named("все");
        let name = |id: &str| self.member(id).and_then(|m| m["name"].as_str());
        let agents = agents.iter().copied();
        agents
            .filter(|id| all || name(id).is_some_and(named))
            .collect()
    }

    /// Whether `me` can read a letter: one of their talks, and for the captain what the box of an agent shows,
    /// which is all but what a person wrote and what stands in a group.
    pub fn may_read(&self, me: &str, letter: &Letter) -> bool {
        let boxed = letter.group().is_none() && letter.from.kind != Kind::Person;
        me == CAPTAIN && boxed || self.may_see(me, letter)
    }

    /// Whether a letter is for the eyes of `me`: of a group they are in, or theirs with somebody still aboard.
    pub fn may_see(&self, me: &str, letter: &Letter) -> bool {
        match letter.group() {
            Some(group) => self.group(group).is_some_and(|group| group.has(me)),
            None if letter.from.id == me => letter.to.iter().any(|to| !is_excluded(to)),
            None => letter.goes_to(me) && !is_excluded(&letter.from.id),
        }
    }
}

pub fn not_allowed() -> Refusal {
    let words =
        "you may write to your own agents, to those who wrote to you and to the agents of a group";
    no(StatusCode::FORBIDDEN, "not_allowed", words)
}

fn names(members: &[Value], groups: &[Group]) -> Vec<(String, String)> {
    let members = members.iter().filter_map(|m| {
        let id = m["id"].as_str()?;
        Some((id.to_owned(), m["name"].as_str().unwrap_or(id).to_owned()))
    });
    let groups = groups.iter().map(|g| (g.address(), g.name.clone()));
    let mut names: Vec<(String, String)> = members.chain(groups).collect();
    let folded: Vec<String> = names.iter().map(|(_, name)| fold(name)).collect();
    for ((address, name), mine) in names.iter_mut().zip(&folded) {
        if folded.iter().filter(|other| *other == mine).count() > 1 {
            *name = format!("{name} ({address})");
        }
    }
    names
}
