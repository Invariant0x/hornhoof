//! How each followed agent stands, by the `state_only` watch of its terminal.

use super::lock;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    pub state: String,
    pub reason: Option<String>,
    /// Since when the state and the reason are these, in milliseconds since 1970.
    pub since: u64,
    pub session: Option<String>,
}

/// The code the page knows for what holds up an agent that the core reports `blocked`.
pub fn held_by(reason: Option<&str>) -> &'static str {
    match reason.unwrap_or_default() {
        "account_blocked" => "account",
        said if said.starts_with("authentication_") => "sign_in",
        "input_needed" | "permission_prompt" => "question",
        "rate_limit" => "limit",
        _ => "client",
    }
}

/// By agent: the watch that is the present one and what it said last.
#[derive(Default)]
pub(super) struct Standings(Mutex<HashMap<String, (String, Standing)>>);

impl Standings {
    pub(super) fn get(&self, agent: &str) -> Option<Standing> {
        lock(&self.0)
            .get(agent)
            .map(|(_, standing)| standing.clone())
    }

    /// The answer of a new watch. `true`: the standing changed.
    pub(super) fn watched(&self, agent: &str, frame: &Value) -> bool {
        put(&mut lock(&self.0), agent, frame)
    }

    /// An event. The agent, where it is of the present watch and the standing changed.
    pub(super) fn updated(&self, frame: &Value) -> Option<String> {
        let agent = frame["agent_id"].as_str()?;
        let mut all = lock(&self.0);
        let (watch, _) = all.get(agent)?;
        let present = frame["watch_id"].as_str() == Some(watch);
        (present && put(&mut all, agent, frame)).then(|| agent.to_owned())
    }

    pub(super) fn forget(&self, agent: &str) {
        lock(&self.0).remove(agent);
    }

    /// Forgets all, and says whose.
    pub(super) fn clear(&self) -> Vec<String> {
        lock(&self.0).drain().map(|(agent, _)| agent).collect()
    }
}

fn put(all: &mut HashMap<String, (String, Standing)>, agent: &str, frame: &Value) -> bool {
    let text = |key: &str| frame[key].as_str().map(str::to_owned);
    let (Some(watch), Some(state)) = (text("watch_id"), text("state")) else {
        return false;
    };
    let mut now = Standing {
        state,
        reason: text("reason"),
        since: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64),
        session: text("session_id"),
    };
    let before = all.get(agent).map(|(_, standing)| standing);
    if let Some(before) = before
        && before.state == now.state
        && before.reason == now.reason
    {
        now.since = before.since;
    }
    let changed = before != Some(&now);
    all.insert(agent.to_owned(), (watch, now));
    changed
}
