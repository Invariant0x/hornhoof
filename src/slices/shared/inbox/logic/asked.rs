//! What the page and the other slices ask about the letters. Nothing is changed here.

use super::{
    chat::Chat,
    crew::{CAPTAIN, Crew},
    log::{GROUP, Kind, Letter, Log, Writer},
};
use app_core::{access::Principal, clock::now_ms};
use app_platform::{errors::Refusal, ports::incoming};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// After so long without an answer the dispatcher is told.
const LONG: u64 = 5 * 60 * 1000;
/// The same of an agent at work.
const LONG_WORK: u64 = 30 * 60 * 1000;
/// As many characters of a letter as a card may need; the page cuts them to its lines.
const FIRST_WORDS: usize = 200;

fn reach_of(log: &Log, crew: &Crew, me: &Writer) -> Vec<Value> {
    let agents = crew
        .reach(log, me)
        .into_iter()
        .filter(|id| crew.is_agent(id));
    agents
        .map(|id| json!({ "id": id, "name": crew.called(id) }))
        .collect()
}

/// What each one at work is at: the words of the letter typed last among those of its turn, and who wrote
/// them unless it was the ship, as with a timer. Nothing where `me` cannot read that letter.
fn doing(log: &Log, crew: &Crew, me: &Writer, at_work: &[&String]) -> Map<String, Value> {
    let said = |agent: &str| {
        let open = log.open_of(agent).into_iter();
        let typed = open.filter(|o| o.written.is_some() && !o.over && !o.letter.reaction);
        let letter = typed.max_by_key(|o| o.written)?.letter;
        let words = incoming::trailing(&letter.text).0.trim();
        if words.is_empty() || !crew.may_read(&me.id, letter) {
            return None;
        }
        let words: String = words.chars().take(FIRST_WORDS).collect();
        let from = (letter.from.kind != Kind::Ship).then_some(&letter.from.name);
        let moment = letter.from.id == "world";
        Some(json!({ "from": from, "text": words, "moment": moment }))
    };
    let all = at_work.iter();
    all.filter_map(|agent| Some(((*agent).clone(), said(agent)?)))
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
            // The last line of each group, the person's own too: an open group is read anew by it.
            let mut newest = BTreeMap::new();
            for letter in log.letters().filter(|l| crew.may_see(&me.id, l)) {
                if let Some(group) = letter.group() {
                    newest.insert(group.to_owned(), letter.id.clone());
                }
            }
            let to_me = |l: &&Letter| l.goes_to(&me.id) && crew.may_see(&me.id, l);
            let mut summary = json!({
                "revision": revision,
                "unreadBy": unread,
                "newest": newest,
                "latest": log.letters().rev().filter(theirs).find(to_me),
            });
            self.what_became_of_mine(log, crew, &me, &mut summary);
            let at_work = self.at_work(crew);
            summary["doing"] = doing(log, crew, &me, &at_work).into();
            summary["atWork"] = json!(at_work);
            if me.id != CAPTAIN {
                summary["reach"] = reach_of(log, crew, &me).into();
            }
            Ok(summary)
        })
    }

    /// The agents whose program is in a turn right now, whoever they are at it for. One at a computer that is not
    /// heard is not known to be.
    fn at_work<'a>(&self, crew: &'a Crew) -> Vec<&'a String> {
        let heard = self.ship.computers();
        let members = crew.groups[0].members.iter();
        let mut agents: Vec<_> = members.filter(|a| self.is_busy(a)).collect();
        agents.retain(|a| crew.seat(a).flatten().is_none_or(|at| heard.contains(&at)));
        agents
    }

    /// Of this person's own letters: `mine.open` has those not read yet, every other one up to `mine.upto` is read.
    /// `deferred`: no agent it wakes can take it now (`why`); `delivered`: the ship has it and not all have it typed, or a
    /// person has not seen it.
    /// `writing`: the talks in which an agent is in the turn of a letter and has said nothing on it yet; `why`: why
    /// letters to an agent wait.
    fn what_became_of_mine(&self, log: &Log, crew: &Crew, me: &Writer, summary: &mut Value) {
        let mut open_mine = BTreeMap::<&str, &str>::new();
        let mut held_up = BTreeMap::<&str, usize>::new();
        let mut writing = BTreeSet::new();
        let mut why = serde_json::Map::new();
        for agent in &crew.groups[0].members {
            let mut open = log.open_of(agent);
            open.retain(|o| !o.answered && o.letter.from.id == me.id);
            if open.is_empty() {
                continue;
            }
            let held = self.why(agent);
            let at_work = held.is_none() && self.is_busy(agent);
            for open in open {
                if open.written.is_some() {
                    if at_work && !open.heard && !open.over && open.letter.goes_to(agent) {
                        writing.insert(open.letter.group().unwrap_or(agent).to_owned());
                    }
                    continue;
                }
                let mark = open_mine.entry(&open.letter.id).or_insert("delivered");
                let held_up = held_up.entry(&open.letter.id).or_default();
                *held_up += usize::from(held.is_some());
                let wakes = |id: &&String| crew.is_agent(id) && open.letter.wakes(id);
                let all = open.letter.to.iter().chain(&open.letter.also).filter(wakes);
                if *held_up == all.count() {
                    *mark = "deferred";
                }
            }
            if let Some(held) = held {
                why.insert(agent.clone(), held);
            }
        }
        for letter in log.letters().filter(|l| l.from.id == me.id) {
            let talk = letter.group().unwrap_or(&me.id);
            let person = |to: &&String| !to.starts_with(GROUP) && !crew.is_agent(to);
            let mut people = letter.to.iter().filter(person);
            if people.any(|to| letter.at > log.seen(to, talk)) {
                open_mine.entry(&letter.id).or_insert("delivered");
            }
        }
        summary["mine"] = json!({ "upto": log.end(), "open": open_mine });
        summary["writing"] = json!(writing);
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

    /// Whether no person but the captain has a letter that the agent is not done with.
    pub(super) fn only_captain_asks(&self, agent: &str) -> bool {
        let asks = self.with(|log, _| {
            let open = log.open_of(agent);
            Ok(open.iter().all(|open| {
                open.letter.from.kind != Kind::Person || open.letter.from.id == CAPTAIN
            }))
        });
        asks.unwrap_or(false)
    }

    /// Whether a letter that the agent is not done with was given to the core of this computer.
    pub fn at_turn(&self, agent: &str, computer: &str) -> Result<Value, Refusal> {
        self.with(|log, _| {
            let mut open = log.open_of(agent).into_iter();
            let yes = open.any(|open| open.given.as_deref() == Some(computer));
            Ok(json!({ "yes": yes }))
        })
    }

    /// Whether a letter of `from` still waits for an agent, or the agent is in the turn it was typed into; with `id`,
    /// that letter. `busy`: the agent is in a turn, whatever it is about.
    pub fn unread(&self, from: &str, to: &str, id: Option<&str>) -> Result<Value, Refusal> {
        self.with(|log, _| {
            let mut open = log.open_of(to).into_iter();
            let unread = open.any(|open| {
                let asked = id.is_none_or(|id| open.letter.id == id);
                let waits = open.written.is_none() || self.is_busy(to);
                asked && waits && open.letter.from.id == from
            });
            Ok(json!({ "unread": unread, "busy": self.is_busy(to) }))
        })
    }

    /// The agents that have not answered for five minutes, one at work for half an hour, each since when.
    pub fn waiting(&self) -> Result<Value, Refusal> {
        self.late(now_ms())
    }

    pub(super) fn late(&self, now: u64) -> Result<Value, Refusal> {
        self.with(|log, crew| {
            let mut agents = Vec::new();
            for agent in &crew.groups[0].members {
                let open = log.open_of(agent).into_iter();
                let open = open.filter(|open| !open.answered && open.letter.goes_to(agent));
                // Another may have answered everybody's before this one has read it.
                let open = open.filter(|o| !(o.letter.to_all && log.heard(agent, o.letter, 0, false)));
                let since = open.map(|open| open.letter.at).min();
                let why = self.why(agent);
                let works = why.is_none() && self.is_busy(agent);
                let long = if works { LONG_WORK } else { LONG };
                if let Some(since) = since.filter(|since| since + long < now) {
                    let mut row = json!({ "agent": agent, "since": since });
                    if let Some(held) = why {
                        row["why"] = held["why"].clone();
                    }
                    agents.push(row);
                }
            }
            Ok(json!({ "agents": agents }))
        })
    }
}
