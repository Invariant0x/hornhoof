//! The requests of agents this process has taken (`agent.rs`): which turns had their one request, and what became of the
//! last one of each agent on a task. Memory only.
use super::{Outcome, TOKENS_MAX, Who};
use std::{collections::VecDeque, sync::Mutex};

type Pair = (String, String);
/// The requests this process has taken: which turn tokens are used, and the last result of each agent on a task.
pub(in super::super) struct Book {
    max: usize,
    used: Mutex<VecDeque<Pair>>,
    last: Mutex<VecDeque<(Pair, Outcome)>>,
    /// The pause counter at the last request: a pause since then ends what the agents hold.
    pause: Mutex<Option<u64>>,
}
impl Default for Book {
    fn default() -> Self {
        Self::limited(TOKENS_MAX)
    }
}
impl Book {
    pub(in super::super) fn limited(max: usize) -> Self {
        Self {
            max,
            used: Mutex::default(),
            last: Mutex::default(),
            pause: Mutex::default(),
        }
    }
    #[cfg(test)]
    pub(in super::super) fn used_len(&self) -> usize {
        self.used.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
    /// The last request of the agent on the task, as it ended.
    pub(in super::super) fn last_result(&self, agent: &str, task: &str) -> Option<Outcome> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let found = last.iter().find(|(key, _)| key.0 == agent && key.1 == task);
        found.map(|(_, outcome)| outcome.clone())
    }
    /// The turn takes its one request: `false` when it had taken it already.
    pub(super) fn claim(&self, who: &Who) -> bool {
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        let key = (who.agent.clone(), who.token.clone());
        if used.contains(&key) {
            return false;
        }
        used.push_back(key);
        while used.len() > self.max {
            used.pop_front();
        }
        true
    }
    pub(super) fn record(&self, who: &Who, outcome: &Outcome) {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        last.retain(|(key, _)| !(key.0 == who.agent && key.1 == who.task));
        last.push_back(((who.agent.clone(), who.task.clone()), outcome.clone()));
        while last.len() > self.max {
            last.pop_front();
        }
    }
    /// Whether the pause counter is not what it was at the last request (the first request sets it and asks nothing).
    pub(super) fn paused_since_last(&self, now: u64) -> bool {
        let mut seen = self.pause.lock().unwrap_or_else(|e| e.into_inner());
        seen.replace(now).is_some_and(|before| before != now)
    }
}
