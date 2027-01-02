//! What the chat keeps: the log of letters, which is only added to, and one small record of how far everybody is
//! with it.

use app_core::{clock::now_ms, exclusion};
use app_platform::storage::{SliceStore, StoreError};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

const STATE: &str = "state/inbox.json";
/// About how many bytes of letters one file of the log takes. Only the last file is ever written.
const PIECE: usize = 1_000_000;
/// What an address of a group begins with.
pub const GROUP: &str = "group:";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Person,
    Agent,
    /// The ship itself: a reminder, the board. It gives nobody a right.
    Ship,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Writer {
    pub kind: Kind,
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Letter {
    pub id: String,
    pub from: Writer,
    /// Ids of members and `group:<id>`; beside a group stand its agents that are to answer.
    pub to: Vec<String>,
    /// The other agents of the group: everybody in it gets what is said there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// A person's words that name nobody wake those too, and the answer of any agent is one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub to_all: bool,
    pub text: String,
    /// What a messenger shows under the words, where the page draws a card of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below: Option<String>,
    /// In milliseconds. It grows with each letter, so it is the letter's place in the log too.
    pub at: u64,
    /// The messenger it came through; none for the chat itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// The letter this one answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// Its text is an emoji put on that letter.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reaction: bool,
    /// The first words of an agent on a letter, said while it works: no answer yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first: bool,
}

impl Letter {
    /// A person's words want an answer of this agent; their reaction and any other letter only a turn that takes them in.
    pub fn asks(&self, agent: &str) -> bool {
        self.goes_to(agent) && self.from.kind == Kind::Person && !self.reaction
    }

    /// Whether it wakes this agent. Else it is quiet: it comes with the next one that does.
    pub fn wakes(&self, agent: &str) -> bool {
        self.goes_to(agent) || self.to_all && self.is_also_for(agent)
    }

    fn is_also_for(&self, agent: &str) -> bool {
        self.also.iter().any(|also| also == agent)
    }

    /// The group it stands in. Without one it is between its writer and each of `to`.
    pub fn group(&self) -> Option<&str> {
        let mut to = self.to.iter().map(String::as_str);
        to.find(|to| to.starts_with(GROUP))
    }

    pub fn goes_to(&self, address: &str) -> bool {
        self.to.iter().any(|to| to == address)
    }

    /// Whether it stands in the talk of `me` with an agent, a person or a group.
    pub fn in_talk(&self, me: &str, with: &str) -> bool {
        match self.group() {
            Some(group) => group == with,
            None => {
                self.from.id == me && self.goes_to(with) || self.from.id == with && self.goes_to(me)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    letter: String,
    /// The computer whose core has it; empty: this one.
    #[serde(
        default,
        deserialize_with = "computer",
        skip_serializing_if = "Option::is_none"
    )]
    given: Option<String>,
    /// When the core said it was typed into the terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    written: Option<u64>,
    /// The turn that took it in has ended.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    over: bool,
}

/// Logs before 2.1.0 had only whether the core has it, which then was the one here.
fn computer<'de, D: Deserializer<'de>>(said: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Whether(bool),
        At(String),
    }
    Ok(match Option::<Given>::deserialize(said)? {
        Some(Given::At(at)) => Some(at),
        Some(Given::Whether(true)) => Some(String::new()),
        _ => None,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tray {
    /// Up to where the letters to the agent were taken up.
    upto: u64,
    open: Vec<Kept>,
    /// The moment of the last reset of its memory that the core has carried out.
    #[serde(default)]
    reset: u64,
}

/// A letter that an agent is not done with.
pub struct Open<'a> {
    pub letter: &'a Letter,
    pub given: Option<String>,
    pub written: Option<u64>,
    /// The turn that took it in has ended.
    pub over: bool,
    /// The agent has written to its writer or into its group since it was written.
    pub answered: bool,
    /// The same, and its first words count.
    pub heard: bool,
}

/// A group that people made. The common room and those of the departments come from the crew.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    /// Its agents.
    pub members: Vec<String>,
    pub people: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub agents: BTreeMap<String, Tray>,
    /// By person and talk: up to where they have seen it.
    pub seen: BTreeMap<String, BTreeMap<String, u64>>,
    pub groups: Vec<Group>,
}

pub struct Log {
    store: SliceStore,
    /// The letters of each file, in their order.
    pieces: Vec<Vec<Letter>>,
    pub state: State,
}

fn file(piece: usize) -> String {
    format!("state/inbox.{piece}.json")
}

impl Log {
    /// Reads all of it. What cannot be read is an error and not "empty": nothing is written over it.
    pub fn open(store: SliceStore) -> Result<Self, StoreError> {
        let state = store.read_json(STATE)?.unwrap_or_default();
        let mut pieces = Vec::new();
        while let Some(piece) = store.read_json(&file(pieces.len()))? {
            pieces.push(piece);
        }
        Ok(Self {
            store,
            pieces,
            state,
        })
    }

    pub fn letters(&self) -> impl DoubleEndedIterator<Item = &Letter> {
        self.pieces.iter().flatten()
    }

    pub fn letter(&self, id: &str) -> Option<&Letter> {
        self.letters().rfind(|letter| letter.id == id)
    }

    /// The id a letter of `from` stands under: the one they name, or the next free one where that is somebody else's.
    pub fn id_for(&self, from: &str, named: &str) -> String {
        let mut id = named.to_owned();
        let mut n = 1;
        while self.letter(&id).is_some_and(|there| there.from.id != from) {
            n += 1;
            id = format!("{named}-{n}");
        }
        id
    }

    /// The letters from a moment on, the newest first.
    fn since(&self, at: u64) -> impl Iterator<Item = &Letter> {
        let newest = self.letters().rev();
        newest.take_while(move |letter| letter.at >= at)
    }

    /// The moment of the newest letter.
    pub fn end(&self) -> u64 {
        self.letters().next_back().map_or(0, |letter| letter.at)
    }

    /// One more letter, on the disk before anybody is told of it.
    pub fn add(&mut self, mut letter: Letter) -> Result<Letter, StoreError> {
        letter.at = now_ms().max(self.end() + 1);
        let size = |piece: &Vec<Letter>| piece.iter().map(|l| l.text.len() + 256).sum::<usize>();
        if self.pieces.last().is_none_or(|last| size(last) > PIECE) {
            self.pieces.push(Vec::new());
        }
        let last = self.pieces.len() - 1;
        self.pieces[last].push(letter.clone());
        if let Err(error) = self.store.write_json(&file(last), &self.pieces[last]) {
            self.pieces[last].pop();
            return Err(error);
        }
        Ok(letter)
    }

    /// Changes the record, on the disk first. Whether anything is other than before: the same again writes nothing.
    pub fn change(&mut self, edit: impl FnOnce(&mut State)) -> Result<bool, StoreError> {
        let mut next = self.state.clone();
        edit(&mut next);
        if next == self.state {
            return Ok(false);
        }
        self.store.write_json(STATE, &next)?;
        self.state = next;
        Ok(true)
    }

    /// What an agent is not done with of the letters that wake it.
    pub fn open_of(&self, agent: &str) -> Vec<Open<'_>> {
        let mut open = self.all_open_of(agent);
        open.retain(|open| open.letter.wakes(agent));
        open
    }

    /// What an agent is not done with, in its order: the letters taken up before and all that came since. Nothing of
    /// those who are off the crew, and nothing from before its memory was reset.
    pub fn all_open_of(&self, agent: &str) -> Vec<Open<'_>> {
        if exclusion::is_excluded(agent) {
            return Vec::new();
        }
        let tray = self.state.agents.get(agent);
        let upto = tray.map_or(0, |tray| tray.upto);
        let kept = tray.into_iter().flat_map(|tray| &tray.open);
        let kept = kept
            .filter_map(|k| Some((self.letter(&k.letter)?, k.given.clone(), k.written, k.over)));
        let new = self.since(upto + 1);
        let new = new.filter(|l| l.goes_to(agent) || l.is_also_for(agent));
        let mut new: Vec<&Letter> = new.collect();
        new.reverse();
        let since = exclusion::memory_reset_at(agent);
        kept.chain(new.into_iter().map(|letter| (letter, None, None, false)))
            .filter(|(l, ..)| l.at > since && !exclusion::is_excluded(&l.from.id))
            .map(|(letter, given, written, over)| Open {
                letter,
                given,
                written,
                over,
                answered: written.is_some_and(|at| self.heard(agent, letter, at, false)),
                heard: written.is_some_and(|at| self.heard(agent, letter, at, true)),
            })
            .collect()
    }

    /// Whether the agent has answered a letter typed to it at `written`; one to everybody, whether any agent has.
    pub fn heard(&self, agent: &str, asked: &Letter, written: u64, first_words: bool) -> bool {
        let since = if asked.to_all { asked.at } else { written };
        self.since(since).any(|l| {
            let there = asked.group().is_some_and(|group| l.goes_to(group));
            let theirs = l.from.id == agent && (there || l.goes_to(&asked.from.id));
            let anybodys = asked.to_all && there && l.from.kind == Kind::Agent;
            (first_words || !l.first) && (theirs || anybodys)
        })
    }

    /// Goes through [`Log::all_open_of`] and keeps those for which `keep` says so, as it leaves them. What came since is
    /// taken up in the same write.
    pub fn go_through(
        &mut self,
        agent: &str,
        keep: impl FnMut(&mut Open) -> bool,
    ) -> Result<(), StoreError> {
        let mut open = self.all_open_of(agent);
        open.retain_mut(keep);
        let open = open.into_iter().map(|open| Kept {
            letter: open.letter.id.clone(),
            given: open.given,
            written: open.written,
            over: open.over,
        });
        let tray = Tray {
            upto: self.end(),
            open: open.collect(),
            reset: self.reset_of(agent),
        };
        let was = self.state.agents.get(agent);
        if was.map_or(&[][..], |was| &was.open) == tray.open {
            // Nothing to write. In memory it moves on, so that the same letters are not looked through again.
            self.state.agents.insert(agent.to_owned(), tray);
            return Ok(());
        }
        self.change(|state| {
            state.agents.insert(agent.to_owned(), tray);
        })
        .map(drop)
    }

    pub fn reset_of(&self, agent: &str) -> u64 {
        self.state.agents.get(agent).map_or(0, |tray| tray.reset)
    }

    pub fn carried_out(&mut self, agent: &str, reset: u64) -> Result<bool, StoreError> {
        self.change(|state| {
            state.agents.entry(agent.to_owned()).or_default().reset = reset;
        })
    }

    /// What the core has of an agent's letters and has not said it typed, by their ids.
    pub fn unwritten(&self, agent: &str) -> Vec<String> {
        let tray = self.state.agents.get(agent);
        let kept = tray.into_iter().flat_map(|tray| &tray.open);
        let kept = kept.filter(|k| k.given.is_some() && k.written.is_none());
        kept.map(|k| k.letter.clone()).collect()
    }

    /// Up to where a person has seen a talk.
    pub fn seen(&self, person: &str, talk: &str) -> u64 {
        let talks = self.state.seen.get(person);
        talks
            .and_then(|talks| talks.get(talk))
            .copied()
            .unwrap_or(0)
    }
}
