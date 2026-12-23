//! What this slice needs to know of the work of others, and takes from nobody yet. Whose turn runs, which task it
//! belongs to, whether a machine is reachable: the owners are assignments, providers and terminals (the turn and the
//! task), crew (the agent is alive) and machines (the machine). Each is asked, read-only, through this one trait and
//! never copied; the working implementation is connected when those owners have an operation for it.
//! Until then `Nothing` answers "no data", and "no data" refuses.
use super::{
    queue::Queue,
    registry::{LOCAL, SLICE_ID},
};
use app_platform::storage::Store;
use std::sync::Arc;

/// The turn an agent runs, as its owner says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    /// It runs now, the agent is alive; `task` is the task the turn works on, if it has one.
    Running { task: Option<String> },
    /// The turn was cancelled.
    Cancelled,
    /// The turn is over, unknown, or its agent was removed.
    Over,
}
/// A task as its owner says, enough to tell whose it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Task {
    pub id: String,
    /// The personal assistants of people that the task is assigned to or run by. A phone is lent for such a task
    /// only to that assistant itself.
    pub assistants: Vec<String>,
}
/// A machine of the project that a phone is plugged into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Machine {
    Online,
    /// It does not answer now; it may come back.
    Offline,
    /// It was removed from the project; it does not come back.
    Revoked,
}
pub(super) trait Work: Send + Sync {
    /// The turn `turn` of the agent `agent`.
    fn turn(&self, agent: &str, turn: &str) -> Turn;
    /// A task by its number or id, in the project of this installation.
    fn task(&self, reference: &str) -> Option<Task>;
    /// A machine by its id. The computer this installation runs on is never asked about.
    fn machine(&self, machine: &str) -> Machine;
}
/// No owner is connected: no turn runs, no task is known, no machine answers.
#[derive(Debug)]
pub(super) struct Nothing;
impl Work for Nothing {
    fn turn(&self, _: &str, _: &str) -> Turn {
        Turn::Over
    }
    fn task(&self, _: &str) -> Option<Task> {
        None
    }
    fn machine(&self, _: &str) -> Machine {
        Machine::Offline
    }
}

impl Queue {
    /// The queue of this installation, over its own store, with no owner of the work connected yet.
    pub fn local() -> Self {
        Self::local_over(Arc::new(Nothing))
    }
    /// The queue of this installation over these owners of the work.
    pub fn local_over(work: Arc<dyn Work>) -> Self {
        Self::new(
            LOCAL,
            Arc::new(|| Store::configured().for_slice(SLICE_ID)),
            work,
            Arc::new(app_core::clock::now_ms),
        )
    }
}
