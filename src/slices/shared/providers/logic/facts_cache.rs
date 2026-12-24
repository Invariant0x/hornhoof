//! F46 v2: what a CLI last reported for a member's line, kept on disk so that a card is told it
//! after a restart or before a terminal is opened (`cli-cached`).
//!
//! Only values the CLI reported are kept, never a setting or a guess. Each entry carries the choice
//! of model and effort it was reported under; once the member's choice or profile is another, the
//! entry no longer answers and is dropped, so an old fact is never shown under a new assignment.
use super::super::super::Dir;
use super::runtime_facts::{RuntimeFacts, Source, Via};
use serde::{Deserialize, Serialize};
use std::{
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The file in the provider's data folder (the `data` grant, `<data>/provider`).
const FILE: &str = "facts.json";

/// The most lines kept; the oldest confirmation goes first.
const MAX_ENTRIES: usize = 256;
/// A fact reported again unchanged is written again only after this long.
const REFRESH: Duration = Duration::from_secs(600);
/// The file is small; a larger one is not ours and is not read.
const MAX_BYTES: u64 = 256 << 10;

/// One writer at a time within this server.
static WRITING: Mutex<()> = Mutex::new(());

/// A member's choice of model and effort ("auto" is none).
pub(crate) type Choice = (Option<String>, Option<String>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    profile: String,
    agent: String,
    /// The choice the facts were reported under.
    chosen_model: Option<String>,
    chosen_effort: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    via: Via,
    confirmed_at: u64,
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The provider's data folder, through the platform (no link is followed below it).
fn folder() -> Option<Dir> {
    super::super::super::resources().dir("data").ok()
}

fn load(dir: &Dir) -> Vec<Entry> {
    let ok = dir
        .stat(FILE)
        .is_ok_and(|m| m.is_file() && m.len <= MAX_BYTES);
    if !ok {
        return vec![];
    }
    dir.read(FILE)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Owner-only, atomic and synced (`Dir::write`); a link at the name is refused.
fn save(dir: &Dir, entries: &[Entry]) {
    let Ok(data) = serde_json::to_vec(entries) else {
        return;
    };
    let _ = dir.write(FILE, &data, 0o600);
}

/// Keeps what the CLI of this line reported now (values with source `cli`); nothing else is kept.
pub(crate) fn observe(profile: &str, agent: &str, choice: &Choice, facts: &RuntimeFacts) {
    if let Some(dir) = folder() {
        observe_in(&dir, profile, agent, choice, facts, now_ms());
    }
}

pub(crate) fn observe_in(
    dir: &Dir,
    profile: &str,
    agent: &str,
    choice: &Choice,
    facts: &RuntimeFacts,
    at: u64,
) {
    let fresh =
        |v: &Option<String>, s: Option<Source>| v.clone().filter(|_| s == Some(Source::Cli));
    let model = fresh(&facts.model, facts.model_source);
    let effort = fresh(&facts.effort, facts.effort_source);
    let Some(via) = facts.via.filter(|_| model.is_some() || effort.is_some()) else {
        return;
    };
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut entries = load(dir);
    let same = |e: &Entry| e.profile == profile && e.agent == agent;
    let old = entries.iter().position(same).map(|i| entries.remove(i));
    let mut entry = Entry {
        profile: profile.to_owned(),
        agent: agent.to_owned(),
        chosen_model: choice.0.clone(),
        chosen_effort: choice.1.clone(),
        model: model.clone(),
        effort: effort.clone(),
        via,
        confirmed_at: at,
    };
    if let Some(old) = &old
        && (old.chosen_model.as_ref(), old.chosen_effort.as_ref())
            == (choice.0.as_ref(), choice.1.as_ref())
        && old.via == via
    {
        // What was confirmed before under the same choice stays for what is not reported now
        // (Claude's journal never names an effort).
        entry.model = model.or_else(|| old.model.clone());
        entry.effort = effort.or_else(|| old.effort.clone());
        let unchanged = (&entry.model, &entry.effort) == (&old.model, &old.effort);
        if unchanged && at.saturating_sub(old.confirmed_at) < REFRESH.as_millis() as u64 {
            entries.push(old.clone());
            return;
        }
    }
    entries.push(entry);
    if entries.len() > MAX_ENTRIES {
        entries.sort_by_key(|e| std::cmp::Reverse(e.confirmed_at));
        entries.truncate(MAX_ENTRIES);
    }
    save(dir, &entries);
}

/// What the CLI reported before for this line, as `cli-cached`, while the member's choice is the
/// one it was reported under; an entry under another choice is dropped.
pub(crate) fn kept(profile: &str, agent: &str, choice: &Choice) -> Option<RuntimeFacts> {
    kept_in(&folder()?, profile, agent, choice)
}

pub(crate) fn kept_in(
    dir: &Dir,
    profile: &str,
    agent: &str,
    choice: &Choice,
) -> Option<RuntimeFacts> {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut entries = load(dir);
    let i = entries
        .iter()
        .position(|e| e.profile == profile && e.agent == agent)?;
    let e = &entries[i];
    // A peer's alias has no crew record here: its choice comes with each order, so a card that asks has none
    // to compare with.
    if !super::super::mirror::peer_alias(agent)
        && (e.chosen_model.as_ref(), e.chosen_effort.as_ref())
            != (choice.0.as_ref(), choice.1.as_ref())
    {
        entries.remove(i);
        save(dir, &entries);
        return None;
    }
    let mark = |v: &Option<String>| v.as_ref().map(|_| Source::CliCached);
    Some(RuntimeFacts {
        model_source: mark(&e.model),
        effort_source: mark(&e.effort),
        model: e.model.clone(),
        effort: e.effort.clone(),
        via: Some(e.via),
        confirmed_at: Some(e.confirmed_at),
    })
}

#[cfg(test)]
#[path = "../tests/facts_cache_tests.rs"]
mod tests;
