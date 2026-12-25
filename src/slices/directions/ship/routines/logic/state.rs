//! What is kept of the life aboard: people, things, events. Times are seconds of the ship's active time.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::places::Placement;
use super::{biography::Biography, decision::Act, progression};

const MAX_EVENTS: usize = 80;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Traits {
    pub patience: u8,
    pub tidiness: u8,
    pub sociability: u8,
    pub chronotype: String,
    pub drink: String,
    pub habits: Vec<String>,
}

/// Where a thing is: in a slot of a place, in somebody's hand or on the floor of a compartment.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Spot {
    Place { place: String, slot: usize },
    Person { person: String },
    Floor { room: u8, floor: [f64; 2] },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Thing {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// A short word written by whoever used it last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    pub at: Spot,
    /// A personal mug: it goes to the first crew member without one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub claim: bool,
}

/// What a person is in the middle of; the scene is given it as it is (`WorldStep`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub kind: String,
    pub since: f64,
    pub until: f64,
    /// Where a "go" ends; the person stays where they set out until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<End>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thing: Option<String>,
    /// The place used when the step is over, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct End {
    pub room: u8,
    pub at: [f64; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub traits: Traits,
    pub room: u8,
    pub at: [f64; 2],
    #[serde(default)]
    pub facing: f64,
    #[serde(default)]
    pub place: Option<String>,
    pub pose: String,
    #[serde(default)]
    pub holding: Option<String>,
    #[serde(default)]
    pub doing: String,
    #[serde(default)]
    pub manner: Option<String>,
    #[serde(default)]
    pub with: Vec<String>,
    /// When they want a moment of their own again.
    #[serde(default)]
    pub until: Option<f64>,
    #[serde(default)]
    pub steps: VecDeque<Act>,
    #[serde(default)]
    pub step: Option<Step>,
    /// The captain asked them to stay where they are.
    #[serde(default)]
    pub hold: bool,
    /// What came of the last decision, in the words they read next.
    #[serde(default)]
    pub told: String,
    /// Something happened to them since their last moment of their own.
    #[serde(default)]
    pub nudged: bool,
    /// The id of the letter of their moment that is not answered yet.
    #[serde(default)]
    pub letter: Option<String>,
    #[serde(default)]
    pub absent_since: Option<f64>,
    #[serde(default)]
    pub biography: Biography,
    #[serde(default)]
    pub progress: progression::PersonProgress,
}

/// What they are told when nothing was in the way.
pub const DONE: &str = "Done as you decided.";

impl Person {
    /// One more thing that did not work out, for their next turn.
    pub fn refuse(&mut self, why: String) {
        if self.told == DONE {
            self.told.clear();
        }
        if !self.told.contains(&why) {
            if !self.told.is_empty() {
                self.told.push(' ');
            }
            self.told.push_str(&why);
        }
    }

    /// Breaks off what is under way. A walk leaves them where they had got to: on the line within a
    /// compartment, else in the compartment they are nearer to by time.
    pub fn halt(&mut self, t: f64) {
        let Some(step) = self.step.take() else {
            return;
        };
        let Some(end) = step.end else {
            return;
        };
        let share = ((t - step.since) / (step.until - step.since).max(0.001)).clamp(0.0, 1.0);
        if end.room == self.room {
            let part = |i: usize| self.at[i] + (end.at[i] - self.at[i]) * share;
            self.at = [part(0), part(1)];
        } else if share > 0.5 {
            (self.room, self.at) = (end.room, end.at);
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Event {
    pub at: f64,
    pub who: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<BTreeMap<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A rearrangement the captain can put back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<Undo>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Undo {
    pub id: u64,
    pub from: Option<Placement>,
    pub to: Placement,
}

/// Evacuation in force (mirror of `app_core::alarm::Evacuation`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Alarm {
    pub id: u64,
    pub rooms: BTreeSet<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safe: Option<u8>,
    pub reason: String,
    pub by: String,
}

/// The compartment that came aboard last, and the colleague who had it built; `None` is the captain.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Newest {
    pub room: u8,
    #[serde(default)]
    pub by: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct State {
    pub seed: u64,
    pub t: f64,
    pub revision: u64,
    /// Whether the crew has moments of its own between work.
    pub alive: bool,
    pub people: Vec<Person>,
    pub things: Vec<Thing>,
    pub events: Vec<Event>,
    /// Kept so that the muster is raised again after a restart.
    #[serde(default)]
    pub alarm: Option<Alarm>,
    /// The compartments already seen aboard.
    #[serde(default)]
    pub known: BTreeSet<u8>,
    #[serde(default)]
    pub newest: Option<Newest>,
    pub next_id: u64,
    #[serde(flatten, default)]
    pub ledger: progression::Ledger,
}

impl State {
    pub fn new(seed: u64) -> State {
        State {
            seed,
            t: 0.0,
            revision: 1,
            alive: true,
            people: vec![],
            things: vec![],
            events: vec![],
            alarm: None,
            known: BTreeSet::new(),
            newest: None,
            next_id: 1,
            ledger: progression::Ledger::default(),
        }
    }
    pub fn person(&self, id: &str) -> Option<&Person> {
        self.people.iter().find(|p| p.id == id)
    }
    pub fn thing(&self, id: &str) -> Option<&Thing> {
        self.things.iter().find(|t| t.id == id)
    }
    /// Time nobody watched: the clock goes on, a step under way keeps what is left of it.
    pub fn skip_unseen(&mut self, seconds: f64) {
        if seconds <= 0.0 {
            return;
        }
        self.t += seconds;
        for step in self.people.iter_mut().filter_map(|p| p.step.as_mut()) {
            step.since += seconds;
            step.until += seconds;
            // The browser has the old times of this step.
            self.revision += 1;
        }
    }
    pub fn event(&mut self, who: &str, key: &str, params: &[(&str, Value)], text: Option<&str>) {
        let params = params
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect::<BTreeMap<_, _>>();
        self.events.push(Event {
            at: self.t,
            who: who.to_owned(),
            key: key.to_owned(),
            params: (!params.is_empty()).then_some(params),
            text: text.map(str::to_owned),
            undo: None,
        });
        let extra = self.events.len().saturating_sub(MAX_EVENTS);
        self.events.drain(..extra);
    }
}
