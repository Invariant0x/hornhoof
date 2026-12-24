//! Non-sensitive liveness signals. Each app process serves exactly one installation.
//! No task bodies, terminal output, personal data or credentials belong here.
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    Working,
    Finished,
    Cancelled,
    Offline,
    Timeout,
    SignIn,
    Limit,
    Failure,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signal {
    pub agent: String,
    pub state: State,
    /// When a turn of the agent last went well; 0 for never.
    pub done_ms: u64,
}

/// The last state of each agent, when it was told and when a turn last went well: past `SLOTS` the oldest goes.
type Samples = BTreeMap<String, (State, u64, u64)>;
const SLOTS: usize = 1024;
fn signals() -> &'static Mutex<Samples> {
    static CURRENT: OnceLock<Mutex<Samples>> = OnceLock::new();
    CURRENT.get_or_init(Mutex::default)
}

pub fn report(agent: &str, state: State) {
    if agent.is_empty()
        || agent.len() > 128
        || !agent
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    if let Ok(mut samples) = signals().lock() {
        if samples.len() >= SLOTS
            && !samples.contains_key(agent)
            && let Some((oldest, _)) = samples.iter().min_by_key(|(_, (_, at_ms, _))| *at_ms)
        {
            let oldest = oldest.clone();
            samples.remove(&oldest);
        }
        let done_ms = match state {
            State::Finished => now,
            _ => samples.get(agent).map_or(0, |(_, _, done_ms)| *done_ms),
        };
        samples.insert(agent.to_owned(), (state, now, done_ms));
    }
}

pub fn snapshot() -> Vec<Signal> {
    signals()
        .lock()
        .map(|s| {
            s.iter()
                .map(|(agent, (state, _, done_ms))| Signal {
                    agent: agent.clone(),
                    state: *state,
                    done_ms: *done_ms,
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_good_turn_is_kept_through_what_comes_after_it() {
        let of = || snapshot().into_iter().find(|s| s.agent == "one").unwrap();
        report("one", State::Limit);
        assert_eq!(of().done_ms, 0);
        report("one", State::Finished);
        let done = of().done_ms;
        assert!(done > 0);
        report("one", State::Working);
        report("one", State::Limit);
        assert_eq!((of().state, of().done_ms), (State::Limit, done));
    }
}
