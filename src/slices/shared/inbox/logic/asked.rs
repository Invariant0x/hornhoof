//! What the page and the other slices ask about the letters. Nothing is changed here.

use super::{
    chat::Chat,
    crew::{CAPTAIN, Crew},
    log::{Kind, Letter, Log, Writer},
};
use app_core::{access::Principal, clock::now_ms};
use app_platform::errors::Refusal;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// After so long without an answer the dispatcher is told.
const LONG: u64 = 5 * 60 * 1000;

fn reach_of(log: &Log, crew: &Crew, me: &Writer) -> Vec<Value> {
    let agents = crew
        .reach(log, me)
        .into_iter()
        .filter(|id| crew.is_agent(id));
    agents
        .map(|id| json!({ "id": id, "name": crew.called(id) }))
        .collect()
}

impl Chat {
    /// What is new for a person. The number names what was looked at, so nothing between two looks is lost.
    pub fn summary(&self, who: &Principal) -> Result<Value, Refusal> {
        let revision = *self.news.borrow();
        self.with(|log, crew| {
            let me = crew.writer(who)?;
            let talk = |l: &Letter| l.group().unwrap_or(&l.from.id).to_owned();
            let theirs = |l: &&Letter| l.from.id != me.id && l.from.kind != Kind::Ship;
            let mut unread = BTreeMap::<String, u64>::new();
            for letter in log.letters().filter(theirs) {
                let talk = talk(letter);
                if letter.at > log.seen(&me.id, &talk) && crew.may_see(&me.id, letter) {
                    *unread.entry(talk).or_default() += 1;
                }
            }
            let to_me = |l: &&Letter| l.goes_to(&me.id) && crew.may_see(&me.id, l);
            let mut summary = json!({
                "revision": revision,
                "unreadBy": unread,
                "latest": log.letters().rev().filter(theirs).find(to_me),
                "atWork": [],
                "writing": [],
                "why": {},
            });
            self.what_is_waited_for(log, crew, &me, &mut summary);
            summary["writing"] = json!(self.writing(log, crew, &me));
            if me.id != CAPTAIN {
                summary["reach"] = reach_of(log, crew, &me).into();
            }
            Ok(summary)
        })
    }

    /// The talks of this person in which an agent is at a letter right now: a messenger shows «typing…» there.
    fn writing(&self, log: &Log, crew: &Crew, me: &Writer) -> BTreeSet<String> {
        let mut talks = BTreeSet::new();
        for agent in &crew.groups[0].members {
            if !self.is_busy(agent) {
                continue;
            }
            for open in log.open_of(agent).into_iter().filter(|open| !open.answered) {
                match open.letter.group() {
                    Some(group) if crew.may_see(&me.id, open.letter) => {
                        talks.insert(group.to_owned());
                    }
                    None if open.letter.from.id == me.id => {
                        talks.insert(agent.clone());
                    }
                    _ => {}
                }
            }
        }
        talks
    }

    /// Of each agent with a letter of this person open: whether it is at it, and why it waits.
    fn what_is_waited_for(&self, log: &Log, crew: &Crew, me: &Writer, summary: &mut Value) {
        let mut at_work = Vec::new();
        let mut why = serde_json::Map::new();
        for agent in &crew.groups[0].members {
            let open = log.open_of(agent);
            if !open.iter().any(|o| !o.answered && o.letter.from.id == me.id) {
                continue;
            }
            if self.is_busy(agent) {
                at_work.push(agent.as_str());
            }
            if let Some(held) = self.why(agent) {
                why.insert(agent.clone(), held);
            }
        }
        summary["atWork"] = json!(at_work);
        summary["why"] = why.into();
    }

    pub fn groups(&self, who: &Principal) -> Result<Value, Refusal> {
        self.with(|_, crew| {
            let me = crew.writer(who)?;
            let seen = crew.groups.iter().filter(|group| group.has(&me.id));
            let seen = seen.map(|g| json!({ "id": g.id, "name": g.name, "members": g.members }));
            Ok(json!({ "groups": seen.collect::<Vec<_>>() }))
        })
    }

    /// The agents that somebody may write to, and the one of them who takes what is addressed to nobody.
    pub fn reach(&self, who: &Principal, agent: Option<&str>) -> Result<Value, Refusal> {
        self.with(|log, crew| {
            let mut agents = reach_of(log, crew, &crew.writer(who)?);
            agents.retain(|a| agent.is_none_or(|one| a["id"] == one));
            let officer = agents
                .iter()
                .map(|a| &a["id"])
                .find(|id| id.as_str() == crew.officer.as_deref());
            Ok(json!({ "orchestrator": officer, "agents": agents }))
        })
    }

    /// The people whose letters an agent has in its terminal and is not done with, each with the newest one.
    pub fn askers(&self, agent: &str) -> Result<Value, Refusal> {
        self.with(|log, _| {
            let mut people = BTreeMap::new();
            for open in log.open_of(agent) {
                if open.written.is_some() && open.letter.from.kind == Kind::Person {
                    people.insert(&open.letter.from.id, open.letter);
                }
            }
            let people = people
                .iter()
                .map(|(id, letter)| json!({ "id": id, "letter": letter }));
            Ok(json!({ "people": people.collect::<Vec<_>>() }))
        })
    }

    /// Whether a letter that the agent is not done with was given to the core of this computer.
    pub fn at_turn(&self, agent: &str, computer: &str) -> Result<Value, Refusal> {
        self.with(|log, _| {
            let mut open = log.open_of(agent).into_iter();
            let yes = open.any(|open| open.given.as_deref() == Some(computer));
            Ok(json!({ "yes": yes }))
        })
    }

    /// Whether a letter of `from` still waits to be typed to an agent; with `id`, that letter.
    pub fn unread(&self, from: &str, to: &str, id: Option<&str>) -> Result<Value, Refusal> {
        self.with(|log, _| {
            let mut open = log.open_of(to).into_iter();
            let unread = open.any(|open| {
                let asked = id.is_none_or(|id| open.letter.id == id);
                asked && open.written.is_none() && open.letter.from.id == from
            });
            Ok(json!({ "unread": unread }))
        })
    }

    /// The agents that have not answered for five minutes, each since when.
    pub fn waiting(&self) -> Result<Value, Refusal> {
        let long_ago = now_ms().saturating_sub(LONG);
        self.with(|log, crew| {
            let mut agents = Vec::new();
            for agent in &crew.groups[0].members {
                let open = log.open_of(agent).into_iter().filter(|open| !open.answered);
                let since = open.map(|open| open.letter.at).min();
                if let Some(since) = since.filter(|since| *since < long_ago) {
                    let mut row = json!({ "agent": agent, "since": since });
                    if let Some(held) = self.why(agent) {
                        row["why"] = held["why"].clone();
                    }
                    agents.push(row);
                }
            }
            Ok(json!({ "agents": agents }))
        })
    }
}
