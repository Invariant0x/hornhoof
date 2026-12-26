//! A decision as a model writes it. Read generously: a name or an id, a number as a word, a missing field;
//! a step nobody can make out is kept and refused in its turn.

use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_WORDS: usize = 160;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Act {
    Go(String),
    /// `{"room": 3}`, with `"at"` for a free spot of its deck.
    Walk {
        room: String,
        at: Option<[f64; 2]>,
    },
    Wear(String),
    Take {
        thing: String,
        now: Option<String>,
    },
    Put {
        place: String,
        now: Option<String>,
    },
    Give {
        to: String,
        now: Option<String>,
    },
    Pose(String),
    Move {
        what: String,
        x: Option<f64>,
        y: Option<f64>,
        turn: Option<i64>,
    },
    Build {
        room: String,
        /// The compartment it goes next to; any that fits when not said.
        beside: Option<String>,
    },
    Unknown(String),
}

#[derive(Debug, Default, PartialEq)]
pub struct Decided {
    pub steps: Vec<Act>,
    pub doing: Option<String>,
    pub manner: Option<String>,
    pub with: Option<Vec<String>>,
    /// Minutes until they want a moment of their own again.
    pub minutes: Option<f64>,
}

fn word(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let text: String = text.chars().take(MAX_WORDS).collect();
    (!text.is_empty()).then_some(text)
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
}

fn act(step: &Value) -> Act {
    let now = word(&step["now"]);
    let text = |key: &str| word(&step[key]).unwrap_or_default();
    let has = |key: &str| step.get(key).is_some();
    if step["go"].is_object() {
        let to = &step["go"];
        let at = match to["at"].as_array().map(Vec::as_slice) {
            Some([x, y]) => number(x).zip(number(y)).map(|(x, y)| [x, y]),
            _ => None,
        };
        Act::Walk {
            room: word(&to["room"]).unwrap_or_default(),
            at,
        }
    } else if has("go") {
        Act::Go(text("go"))
    } else if has("wear") {
        Act::Wear(text("wear").to_lowercase())
    } else if has("take") {
        Act::Take {
            thing: text("take"),
            now,
        }
    } else if has("put") {
        Act::Put {
            place: text("put"),
            now,
        }
    } else if has("give") {
        Act::Give {
            to: text("give"),
            now,
        }
    } else if has("pose") {
        Act::Pose(text("pose").to_lowercase())
    } else if has("move") {
        Act::Move {
            what: text("move"),
            x: number(&step["x"]),
            y: number(&step["y"]),
            turn: number(&step["turn"]).map(|n| n as i64),
        }
    } else if has("build") {
        Act::Build {
            room: text("build"),
            beside: word(&step["beside"]),
        }
    } else {
        Act::Unknown(step.to_string().chars().take(MAX_WORDS).collect())
    }
}

pub fn read(json: &str) -> Option<Decided> {
    let value: Value = serde_json::from_str(json).ok()?;
    value.as_object()?;
    let steps = match &value["steps"] {
        Value::Array(list) => list.iter().map(act).collect(),
        one @ Value::Object(_) => vec![act(one)],
        _ => vec![],
    };
    let with = match &value["with"] {
        Value::Array(list) => Some(list.iter().filter_map(word).collect()),
        Value::Null => None,
        one => Some(word(one).into_iter().collect()),
    };
    Some(Decided {
        steps,
        doing: word(&value["doing"]),
        manner: word(&value["manner"]),
        with,
        minutes: number(&value["for"]).filter(|m| *m > 0.0),
    })
}
