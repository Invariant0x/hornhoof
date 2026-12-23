//! The turns of agents as providers tells them (`turn_opened`, `turn_closed`): this slice asks nobody. What is told is
//! kept in memory only, and a turn that was not told, or that was closed, is not a running turn.
use super::work::{Machine, Task, Turn, Work};
use app_platform::operations::OperationError;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard},
};

/// How many turns are kept: the closed ones are forgotten first, then the oldest; a forgotten turn is over.
const KEPT_MAX: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Opened {
    agent: String,
    task: String,
    turn_token: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Closed {
    turn_token: String,
    state: How,
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum How {
    Over,
    Cancelled,
}

/// One turn as it was told: whose and on which task it was opened, and how it was closed.
struct Kept {
    token: String,
    of: Option<(String, String)>,
    closed: Option<Turn>,
}
/// The turns this slice was told of.
#[derive(Clone, Default)]
pub(super) struct Turns {
    kept: Arc<Mutex<VecDeque<Kept>>>,
}
impl Turns {
    /// One `turn_opened` or `turn_closed`, at once: memory only, no wait and no panic, for providers calls it from where
    /// it can neither wait nor panic. The first word of a turn stays.
    pub fn told(&self, op: &str, input: Value) -> Result<Value, OperationError> {
        let invalid = |_: serde_json::Error| OperationError::Invalid("the input of the operation");
        match op {
            "turn_opened" => self.opened(serde_json::from_value(input).map_err(invalid)?)?,
            "turn_closed" => self.closed(serde_json::from_value(input).map_err(invalid)?),
            _ => return Err(OperationError::UnknownOperation),
        }
        Ok(json!({}))
    }
    fn kept(&self) -> MutexGuard<'_, VecDeque<Kept>> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn opened(&self, said: Opened) -> Result<(), OperationError> {
        let of = (said.agent, said.task);
        let mut kept = self.kept();
        let Some(at) = kept.iter().position(|k| k.token == said.turn_token) else {
            let (token, of) = (said.turn_token, Some(of));
            let closed = None;
            keep(&mut kept, Kept { token, of, closed });
            return Ok(());
        };
        match &kept[at].of {
            Some(known) if *known != of => {
                Err(OperationError::Invalid("the turn was opened for another"))
            }
            _ => Ok(()),
        }
    }
    fn closed(&self, said: Closed) {
        let how = match said.state {
            How::Over => Turn::Over,
            How::Cancelled => Turn::Cancelled,
        };
        let mut kept = self.kept();
        match kept.iter().position(|k| k.token == said.turn_token) {
            Some(at) => {
                kept[at].closed.get_or_insert(how);
            }
            None => {
                let (token, closed) = (said.turn_token, Some(how));
                let of = None;
                keep(&mut kept, Kept { token, of, closed });
            }
        }
    }
    /// Leaves the lock of the turns poisoned, as a panic under it would.
    #[cfg(test)]
    pub fn poison(&self) {
        let kept = self.kept.clone();
        let broken = std::thread::spawn(move || {
            let _held = kept.lock();
            panic!("poisoned for the test");
        });
        assert!(broken.join().is_err());
    }
}
fn keep(kept: &mut VecDeque<Kept>, one: Kept) {
    if kept.len() >= KEPT_MAX {
        let at = kept.iter().position(|k| k.closed.is_some()).unwrap_or(0);
        kept.remove(at);
    }
    kept.push_back(one);
}
impl Work for Turns {
    /// What was told of this turn: how it was closed, else running for the agent it was opened for, else over.
    fn turn(&self, agent: &str, turn: &str) -> Turn {
        let kept = self.kept();
        let Some(known) = kept.iter().find(|k| k.token == turn) else {
            return Turn::Over;
        };
        match (&known.closed, &known.of) {
            (Some(how), _) => how.clone(),
            (None, Some((of, task))) if of == agent => Turn::Running {
                task: Some(task.clone()),
            },
            _ => Turn::Over,
        }
    }
    /// A task is told by its id alone; whose it is waits for the operation of the assignments.
    fn task(&self, reference: &str) -> Option<Task> {
        Some(Task {
            id: reference.to_owned(),
            assistants: Vec::new(),
        })
    }
    fn machine(&self, _: &str) -> Machine {
        Machine::Offline
    }
}
