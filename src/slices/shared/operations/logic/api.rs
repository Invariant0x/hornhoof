//! The dispatcher: the agent with the skill `ops-task-watch`, who helps where another one gives no answer. Here is the
//! round; the terminal of an agent is in `operations.rs`. What is to be done the dispatcher decides.

use app_core::{clock::now_ms, pause};
use app_platform::{documents, operations, storage::Store, words::said_from};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
};

#[path = "room.rs"]
mod room;
#[cfg(test)]
#[path = "../tests/round_tests.rs"]
mod tests;

const CREW: &str = "shared/crew";

/// What was told already. It is not kept over a restart, so what still holds then is told once more.
static TOLD: Mutex<Told> = Mutex::new(Told {
    agents: BTreeMap::new(),
    room: BTreeSet::new(),
});

#[derive(Default)]
struct Told {
    /// To each dispatcher: what was told last of each agent.
    agents: BTreeMap<String, BTreeMap<String, Unanswered>>,
    /// To the first officer: what has waited for room on the disk since it ran out.
    room: BTreeSet<String>,
}

/// An operation of shared/inbox; None when it failed.
type Inbox<'a> = dyn Fn(&str, Value) -> Option<Value> + 'a;

/// The answer of `waiting` of shared/inbox.
#[derive(Deserialize)]
struct Waiting {
    agents: Vec<Unanswered>,
}

/// Since when the letter waits, and why: no `why` where nothing holds the agent up.
#[derive(Deserialize)]
struct Unanswered {
    agent: String,
    since: u64,
    why: Option<String>,
}

/// Nothing of the dispatcher is asked over HTTP.
pub(super) fn router() -> axum::Router {
    axum::Router::new()
}

/// Called by the one timer of the ship. Blocks.
pub(super) fn round() {
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(crew) = crew() {
        let short = Store::configured().storage_shortfall();
        go_round(&crew, &mut told, now_ms(), short, &inbox);
    }
}

fn go_round(
    crew: &Value,
    told: &mut Told,
    now: u64,
    short: Option<room::Shortfall>,
    inbox: &Inbox,
) {
    if !pause::is_paused() {
        tell_of_agents(crew, &mut told.agents, now, inbox);
        room::tell(crew, &mut told.room, short, inbox);
    }
}

/// Who has given no answer and was not told of goes to the dispatcher as one letter. When it is the dispatcher, the
/// common room gets a line, which wakes nobody.
fn tell_of_agents(
    crew: &Value,
    told: &mut BTreeMap<String, BTreeMap<String, Unanswered>>,
    now: u64,
    inbox: &Inbox,
) {
    let dispatcher = agents(crew).find(|agent| watches(agent));
    let Some(dispatcher) = dispatcher.and_then(|agent| agent["id"].as_str()) else {
        return;
    };
    let waiting = inbox("waiting", json!({})).map(serde_json::from_value);
    let agents = match waiting {
        Some(Ok(Waiting { agents })) => agents,
        Some(Err(error)) => return eprintln!("operations: who waits was not understood: {error}"),
        None => return,
    };
    let told = told.entry(dispatcher.to_owned()).or_default();
    // A reason that only went away is no news: the agent is at work again.
    let news = agents.into_iter().filter(|row| {
        told.get(&row.agent).is_none_or(|last| {
            row.since != last.since || row.why.is_some() && row.why != last.why
        })
    });
    let (own, others): (Vec<_>, Vec<_>) = news.partition(|row| row.agent == dispatcher);
    let mut tell = |to: &str, rows: Vec<Unanswered>, line: Line| {
        let lines: Vec<_> = rows.iter().map(|row| line(crew, row, now)).collect();
        let letter = json!({ "to": [to], "text": lines.join("\n") });
        if !rows.is_empty() && inbox("send", letter).is_some() {
            told.extend(rows.into_iter().map(|row| (row.agent.clone(), row)));
        }
    };
    tell(dispatcher, others, for_dispatcher);
    tell("group:crew", own, for_room);
}

type Line = fn(&Value, &Unanswered, u64) -> String;

fn for_dispatcher(crew: &Value, row: &Unanswered, now: u64) -> String {
    let Unanswered { agent, since, why } = row;
    let name = documents::member_name(crew, agent).unwrap_or_default();
    let why = why.as_ref().map(|why| format!(": {why}"));
    format!(
        "{name} ({agent}) has not answered for {} minutes{}",
        minutes(*since, now),
        why.unwrap_or_default()
    )
}

fn for_room(crew: &Value, row: &Unanswered, now: u64) -> String {
    let name = documents::member_name(crew, &row.agent).unwrap_or_default();
    said_from(
        include_str!("../contract/said.json"),
        "{} is on watch and has not answered for {} minutes.",
        crew["locale"].as_str().unwrap_or_default(),
        &[name, &minutes(row.since, now).to_string()],
    )
}

pub(super) fn minutes(since: u64, now: u64) -> u64 {
    now.saturating_sub(since) / 60_000
}

pub(super) fn crew() -> Option<Value> {
    documents::read_records(&[CREW])?.values.remove(CREW)
}

/// The agents aboard.
pub(super) fn agents(crew: &Value) -> impl Iterator<Item = &Value> {
    let members = crew["members"].as_array().into_iter().flatten();
    members.filter(|m| m["kind"] == "agent" && m["excluded"].is_null())
}

/// Whether this agent is a dispatcher.
pub(super) fn watches(agent: &Value) -> bool {
    let mut skills = agent["skills"].as_array().into_iter().flatten();
    skills.any(|skill| skill == "ops-task-watch")
}

/// Asked as the ship. What failed is asked again by the next round.
fn inbox(op: &str, input: Value) -> Option<Value> {
    let ship = documents::crew_principal("operations", "Ship");
    operations::call("shared/inbox", &ship, op, input, super::resources())
        .inspect_err(|error| eprintln!("operations: {op} of the inbox failed: {error:?}"))
        .ok()
}
