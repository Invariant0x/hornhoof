//! `meeting_line` and the index it reads: which journals know an agent. The index is the slice's own record,
//! written only by the owner's authenticated writes (`save`); no subject names a journal in a question.
use super::model::{Event, Journal, Meeting};
use super::{Error, Result, journal_path, owner_key};
use app_core::access::Principal;
use app_platform::{documents::crew_actor, operations::OperationError, storage::SliceStore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// The journals (by their file key) in which an agent is a member of some meeting.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Known {
    owners: BTreeSet<String>,
}

fn known_path(agent: &str) -> String {
    format!("team-log/index/{:x}.json", Sha256::digest(agent.as_bytes()))
}

fn known(store: &SliceStore, agent: &str) -> std::result::Result<Known, ()> {
    store
        .read_json(&known_path(agent))
        .map(Option::unwrap_or_default)
        .map_err(|_| ())
}

/// Every agent that is a member of some meeting of the journal.
pub(super) fn agents(journal: &Journal) -> BTreeSet<String> {
    journal
        .meetings
        .iter()
        .flat_map(|m| m.members.iter().map(|p| p.id.clone()))
        .collect()
}

/// What a write changes in the index: who it may seat, and (a change of members only) who it may unseat.
pub(super) enum Touch {
    Members,
    Send,
    Other,
}

pub(super) fn touch(event: &Event) -> Touch {
    match event {
        Event::Members { .. } => Touch::Members,
        Event::Send { .. } => Touch::Send,
        _ => Touch::Other,
    }
}

fn edit<'a>(
    store: &SliceStore,
    owner: &str,
    agents: impl Iterator<Item = &'a String>,
    seat: bool,
) -> Result<()> {
    for agent in agents {
        let mut now = known(store, agent).map_err(|_| Error::Storage)?;
        let changed = if seat {
            now.owners.insert(owner.to_owned())
        } else {
            now.owners.remove(owner)
        };
        if changed {
            store
                .write_json(&known_path(agent), &now)
                .map_err(|_| Error::Storage)?;
        }
    }
    Ok(())
}

/// The journal of `owner` knows these agents: asked before the journal is written, so a refused index refuses the write.
pub(super) fn seat<'a>(
    store: &SliceStore,
    owner: &str,
    agents: impl Iterator<Item = &'a String>,
) -> Result<()> {
    edit(store, owner, agents, true)
}

/// The journal of `owner` no longer holds these agents. Asked after the journal is written; a stale entry only names
/// a journal the agent may read its own replies in, and the meeting's members are checked by the asker.
pub(super) fn unseat<'a>(
    store: &SliceStore,
    owner: &str,
    agents: impl Iterator<Item = &'a String>,
) {
    let _ = edit(store, owner, agents, false);
}

fn refused(reason: &str) -> Value {
    json!({ "outcome": "refused", "reason": reason })
}

fn scope_ok(scope: &str) -> bool {
    scope == "project"
        || scope.strip_prefix("task/").is_some_and(|id| {
            !id.is_empty()
                && id.len() <= 120
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
}

fn reply_ok(reply: &str) -> bool {
    !reply.is_empty()
        && reply.len() <= 64
        && reply
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// The question: exactly a `scope` and a `reply`, both text of the right form.
fn question(input: &Value) -> Option<(&str, &str)> {
    let map = input.as_object().filter(|m| m.len() == 2)?;
    let scope = map.get("scope")?.as_str().filter(|s| scope_ok(s))?;
    let reply = map.get("reply")?.as_str().filter(|r| reply_ok(r))?;
    Some((scope, reply))
}

fn answer(meeting: &Meeting, reply: &str, agent: Option<&str>) -> Option<Value> {
    let line = meeting.lines.iter().find(|l| l.id == reply)?;
    let parent = line.reply_to.as_ref()?;
    if agent.is_some_and(|a| a != line.author.id) {
        return None;
    }
    let members: Vec<&str> = meeting.members.iter().map(|m| m.id.as_str()).collect();
    Some(json!({
        "outcome": "found",
        "parent": parent,
        "author": line.author.id,
        "members": members,
    }))
}

/// The reply line `reply` of the meeting `scope`. The owner asks his own journal; an agent (`crew:<id>`) its own
/// replies, in the journals that know it. Anyone else is Forbidden.
pub(super) fn meeting_line(
    store: &SliceStore,
    who: &Principal,
    input: &Value,
) -> std::result::Result<Value, OperationError> {
    if who.id.trim().is_empty() {
        return Err(OperationError::Forbidden);
    }
    let agent = if who.owner {
        None
    } else {
        Some(crew_actor(who).ok_or(OperationError::Forbidden)?)
    };
    let Some((scope, reply)) = question(input) else {
        return Ok(refused("invalid"));
    };
    let keys: Vec<String> = match agent {
        None => vec![owner_key(&who.id)],
        Some(agent) => known(store, agent)
            .map_err(|_| OperationError::Internal)?
            .owners
            .into_iter()
            .collect(),
    };
    for key in keys {
        let journal: Journal = match store.read_json(&journal_path(&key)) {
            Ok(Some(journal)) => journal,
            Ok(None) => continue,
            Err(_) => return Err(OperationError::Internal),
        };
        // The index only says where to look: the journal itself says whether the agent is a member now.
        if agent.is_some_and(|a| !agents(&journal).contains(a)) {
            continue;
        }
        let found = journal
            .meetings
            .iter()
            .find(|m| m.scope == scope)
            .and_then(|m| answer(m, reply, agent));
        if let Some(found) = found {
            return Ok(found);
        }
    }
    Ok(refused("not_found"))
}
