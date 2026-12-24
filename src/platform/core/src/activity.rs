//! Non-sensitive liveness signals. Each app process serves exactly one installation.
//! No task bodies, terminal output, personal data or credentials belong here.
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Agent,
    Terminal,
    Subscription,
    Machine,
    Phone,
    Queue,
    Test,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    Working,
    Progress,
    Finished,
    Cancelled,
    Offline,
    Timeout,
    SignIn,
    Limit,
    Failure,
    UpdatePrompt,
    Recovered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signal {
    pub source: Source,
    pub subject: String,
    pub state: State,
    pub since_ms: u64,
    pub at_ms: u64,
}

type Samples = BTreeMap<(Source, String), Signal>;
const SLOTS: usize = 1024;
fn signals() -> &'static Mutex<Samples> {
    static CURRENT: OnceLock<Mutex<Samples>> = OnceLock::new();
    CURRENT.get_or_init(Mutex::default)
}

pub fn report(source: Source, subject: &str, state: State) {
    if subject.is_empty()
        || subject.len() > 128
        || !subject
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
        record(&mut samples, source, subject, state, now);
    }
}

fn record(samples: &mut Samples, source: Source, subject: &str, state: State, now: u64) {
    let key = (source, subject.to_owned());
    if samples.len() >= SLOTS
        && !samples.contains_key(&key)
        && let Some((oldest, _)) = samples.iter().min_by_key(|(_, signal)| signal.at_ms)
    {
        let oldest = oldest.clone();
        samples.remove(&oldest);
    }
    let since_ms = samples
        .get(&key)
        .filter(|previous| previous.state == state && state != State::Working)
        .map_or(now, |s| s.since_ms);
    samples.insert(
        key,
        Signal {
            source,
            subject: subject.to_owned(),
            state,
            since_ms,
            at_ms: now,
        },
    );
}

pub fn snapshot() -> Vec<Signal> {
    signals()
        .lock()
        .map(|s| s.values().cloned().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn waiting_and_running_are_distinct_and_same_fault_has_a_single_start() {
        let mut map = Samples::new();
        record(&mut map, Source::Agent, "one", State::Waiting, 5);
        record(&mut map, Source::Agent, "one", State::Working, 10);
        record(&mut map, Source::Phone, "one", State::Offline, 12);
        record(&mut map, Source::Phone, "one", State::Offline, 14);
        assert_eq!(map[&(Source::Agent, "one".into())].since_ms, 10);
        let phone = &map[&(Source::Phone, "one".into())];
        assert_eq!((phone.since_ms, phone.at_ms), (12, 14));
    }
}
