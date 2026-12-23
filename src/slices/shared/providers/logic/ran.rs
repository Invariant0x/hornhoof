//! F91: which model ran a member's turn for a task, for the platform's fact `ran_model` (the independent
//! review of assignments reads it through the platform, never by calling this slice). One entry per
//! (agent, task) in this slice's own store, `state/providers.ran.json`, written after every turn that names
//! its task (`taskId` of `chat-request`) and whose CLI reported its model in that turn. Only the model, its
//! provider and source, the subscription and the time are kept: no file name, path or text of the turn.
use super::lane::runtime_facts::{RuntimeFacts, Source, Via};
use app_platform::facts::{RanModel, RanQuery};
use app_platform::storage::{SliceStore, Store};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Mutex;

const SLICE_ID: &str = "shared/providers";
const FILE: &str = "state/providers.ran.json";

/// The most entries kept; the oldest turn goes first.
const MAX_ENTRIES: usize = 256;

/// One writer at a time within this server.
static WRITING: Mutex<()> = Mutex::new(());

/// What ran one turn of `agent` for `task`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Ran {
    pub agent: String,
    pub task: String,
    pub subscription_id: String,
    pub provider: String,
    pub model: String,
    pub source: String,
    pub at: u64,
}

/// The member's subscription that has this profile, and its provider, by the crew record.
pub(crate) fn subscription_of(
    crew: &Value,
    agent: &str,
    profile: &str,
) -> Option<(String, String)> {
    let member = crew["members"]
        .as_array()?
        .iter()
        .find(|m| m["id"].as_str() == Some(agent))?;
    let id = member["subscriptionId"].as_str()?;
    let subscription = crew["subscriptions"]
        .as_array()?
        .iter()
        .find(|s| s["id"].as_str() == Some(id) && s["profileId"].as_str() == Some(profile))?;
    let provider = subscription["provider"]
        .as_str()
        .filter(|p| !p.trim().is_empty())?;
    Some((id.to_owned(), provider.to_owned()))
}

/// The model an assistant message of OpenCode names, by its own `modelID`; the `providerID` beside it is our
/// alias in the configuration, not a name of anything.
pub(super) fn opencode_model(info: &Value) -> Option<String> {
    let model = info["modelID"].as_str()?.trim();
    (!model.is_empty()).then(|| model.to_owned())
}

fn via_name(via: Via) -> Option<String> {
    serde_json::to_value(via).ok()?.as_str().map(str::to_owned)
}

/// The entry for a turn: only with its task, a subscription of the member on this profile, and a model the
/// line's CLI reported in this very turn (`cli`); a setting or an earlier report is not this turn's.
pub(crate) fn of_turn(
    task: Option<&str>,
    crew: &Value,
    profile: &str,
    agent: &str,
    facts: &RuntimeFacts,
    at: u64,
) -> Option<Ran> {
    let task = task.filter(|t| !t.is_empty())?;
    let (subscription_id, provider) = subscription_of(crew, agent, profile)?;
    let model = facts
        .model
        .clone()
        .filter(|m| !m.trim().is_empty() && facts.model_source == Some(Source::Cli))?;
    let source = via_name(facts.via?)?;
    Some(Ran {
        agent: agent.to_owned(),
        task: task.to_owned(),
        subscription_id,
        provider,
        model,
        source,
        at,
    })
}

/// After a turn: keeps what ran it when the turn names its task and its CLI reported the model; nothing
/// otherwise. A crew or a store that cannot be had keeps nothing (the review then finds no fact and waits).
pub(crate) fn after_turn(task: Option<&str>, profile: &str, agent: &str, facts: &RuntimeFacts) {
    if task.is_none() {
        return;
    }
    let Some(crew) = app_platform::documents::read_records(&["shared/crew"])
        .and_then(|records| records.values.get("shared/crew").cloned())
    else {
        return;
    };
    let at = super::lane::facts_cache::now_ms();
    if let Some(ran) = of_turn(task, &crew, profile, agent, facts, at)
        && let Ok(store) = Store::current().for_slice(SLICE_ID)
    {
        let _ = keep(&store, ran);
    }
}

/// Keeps the turn: it replaces the entry of the same agent and task, other tasks stay; past the limit the
/// oldest go.
pub(crate) fn keep(store: &SliceStore, ran: Ran) -> Result<(), ()> {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    // Only «not there» is empty: a record that cannot be read now is not written over.
    let mut entries: Vec<Ran> = store.read_json(FILE).map_err(|_| ())?.unwrap_or_default();
    entries
        .retain(|e| (e.agent.as_str(), e.task.as_str()) != (ran.agent.as_str(), ran.task.as_str()));
    entries.push(ran);
    if entries.len() > MAX_ENTRIES {
        entries.sort_by_key(|e| std::cmp::Reverse(e.at));
        entries.truncate(MAX_ENTRIES);
    }
    store.write_json(FILE, &entries).map_err(|_| ())
}

/// The platform's fact `ran_model`: the model of exactly this turn, read from this slice's own store. It
/// answers only for the same agent and task, under the subscription the member has now, from a turn not
/// earlier than `since`; anything else, or nothing kept, is `None`.
pub(crate) fn read(store: &SliceStore, query: &RanQuery) -> Option<RanModel> {
    let entries: Vec<Ran> = store.read_json(FILE).ok()??;
    let e = entries
        .iter()
        .find(|e| e.agent == query.agent_id && e.task == query.task_id)?;
    if e.subscription_id != query.subscription_id || e.at < query.since {
        return None;
    }
    Some(RanModel {
        provider: e.provider.clone(),
        model: e.model.clone(),
        source: e.source.clone(),
        at: e.at,
    })
}

#[cfg(test)]
#[path = "../tests/ran_tests.rs"]
mod tests;
