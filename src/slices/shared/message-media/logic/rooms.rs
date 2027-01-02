//! Delivery 3 of the operations: the files of a department's group (`group:<id>`). The server asks departments
//! (`roster`) who is in it and never decides it from what the caller says; the file goes to an agent only while the
//! agent is in the group and its letter was written.
use app_core::access::Principal;
use app_platform::{operations::OperationError, storage::SliceStore};
use serde_json::{Value, json};

use super::super::api::media::{self, Thread};
use super::super::api::store::RECORDS;
use super::super::api::{Attachment, Seat, now_ms, paths};
use super::{record, refused};

const DEPARTMENTS: &str = "shared/departments";

/// Asks departments as `who`. In a test the stand-in of that test answers.
fn ask_departments(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    #[cfg(test)]
    if let Some(peer) = super::peers::get() {
        return peer(who, DEPARTMENTS, op, input);
    }
    app_platform::operations::call(DEPARTMENTS, who, op, input, super::super::resources())
}

/// An answer, or none when the slice is not in this build; any other failure is ours to report.
fn answer(got: Result<Value, OperationError>) -> Result<Option<Value>, OperationError> {
    match got {
        Ok(v) => Ok(Some(v)),
        Err(OperationError::UnknownOwner) => Ok(None),
        Err(_) => Err(OperationError::Internal),
    }
}

// Only the inbox can call attach, confirm and release. It resolves a crew or custom
// group's recipients at posting time. Each file keeps that list in its existing seats.
fn inbox_group(id: &str) -> bool {
    id == "crew" || id.starts_with("room-")
}

pub(super) fn may_bind(who: &Principal, thread: &Thread) -> bool {
    match thread {
        Thread::Group(id) if inbox_group(id) => !who.id.is_empty(),
        _ => who.owner,
    }
}

/// A department has a live roster, the inbox supplies its own groups' confirmed recipients.
pub(super) fn in_group(who: &Principal, dept: &str, agent: &str) -> Result<bool, OperationError> {
    if inbox_group(dept) {
        return Ok(!app_core::exclusion::is_excluded(agent));
    }
    let Some(roster) = answer(ask_departments(who, "roster", json!({})))? else {
        return Ok(false);
    };
    Ok(roster.as_array().into_iter().flatten().any(|d| {
        d["id"].as_str() == Some(dept)
            && d["agentIds"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(agent)))
    }))
}

/// The key of the line a letter belongs to (`group:<dept>/<line>`), when its recipient is in the group now; none
/// when he is not or the thread is not a group.
fn key_for(
    who: &Principal,
    thread: &Thread,
    recipient: &str,
    line: Option<&str>,
) -> Result<Option<String>, OperationError> {
    let Thread::Group(dept) = thread else {
        return Ok(None);
    };
    let Some(line) =
        line.filter(|l| !l.is_empty() && l.len() <= 200 && !l.chars().any(char::is_control))
    else {
        return Ok(None);
    };
    if Thread::parse(&format!("direct:{recipient}")).is_none() {
        return Ok(None);
    }
    Ok(in_group(who, dept, recipient)?.then(|| format!("group:{dept}/{line}")))
}

/// `attach` for a group: the files of one letter to one agent.
pub(super) fn attach(
    store: &SliceStore,
    who: &Principal,
    thread: &Thread,
    letter: &str,
    files: &[Value],
    input: &Value,
) -> Result<Value, OperationError> {
    let recipient = input["recipient"].as_str().unwrap_or("");
    let line = input["line"].as_str();
    let Some(key) = key_for(who, thread, recipient, line)? else {
        return Ok(refused("invalid_thread", None));
    };
    let _one = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let mut found: Vec<Attachment> = Vec::with_capacity(files.len());
    for f in files {
        let id = f["id"]
            .as_str()
            .filter(|id| media::valid_id(id))
            .ok_or(OperationError::Invalid("files.id"))?;
        let size = f["size"]
            .as_u64()
            .ok_or(OperationError::Invalid("files.size"))?;
        let Some(a) = record(store, thread, id)? else {
            return Ok(refused("media_not_found", Some(id)));
        };
        if a.size != size {
            return Ok(refused("size_mismatch", Some(id)));
        }
        // One file belongs to one line, and one agent has one letter for it.
        let other_line = a.key.as_deref().is_some_and(|k| k != key);
        let other_letter = a
            .recipients
            .iter()
            .any(|s| s.agent == recipient && s.letter != letter);
        if other_line || other_letter {
            return Ok(refused("already_attached", Some(id)));
        }
        if found.iter().any(|b| b.id == a.id) {
            return Err(OperationError::Invalid("files.id"));
        }
        found.push(a);
    }
    let mut taken: Vec<String> = Vec::new();
    for a in &mut found {
        if a.recipients.iter().any(|s| s.agent == recipient) {
            continue;
        }
        a.key = Some(key.clone());
        a.attached_to = Some(key.clone());
        a.recipients.push(Seat {
            agent: recipient.to_owned(),
            letter: letter.to_owned(),
            since_ms: now_ms(),
        });
        let (_, rel) = paths(thread, &a.id);
        if store.write_json(&rel, a).is_err() {
            // All or nothing: what this call already took is let go again.
            let _ = let_go(store, thread, letter, Some(recipient), &taken);
            return Err(OperationError::Internal);
        }
        taken.push(a.id.clone());
    }
    let files: Vec<Value> = found
        .iter()
        .map(|a| json!({ "id": a.id, "name": a.name, "type": a.mime, "size": a.size }))
        .collect();
    Ok(json!({ "outcome": "attached", "files": files, "taken": taken }))
}

/// `confirm` for a group: this agent's letter was written.
pub(super) fn confirm(
    store: &SliceStore,
    thread: &Thread,
    letter: &str,
    recipient: Option<&str>,
    ids: &[String],
) -> Result<Value, OperationError> {
    let Some(recipient) = recipient else {
        return Ok(refused("invalid_thread", None));
    };
    let _one = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let mut confirmed = Vec::new();
    for id in ids {
        let Some(mut a) = record(store, thread, id)? else {
            continue;
        };
        let Some(seat) = a
            .recipients
            .iter()
            .find(|s| s.agent == recipient && s.letter == letter)
            .cloned()
        else {
            continue;
        };
        if !a.is_confirmed(&seat) {
            a.confirmed.push(seat);
            let (_, rel) = paths(thread, id);
            store
                .write_json(&rel, &a)
                .map_err(|_| OperationError::Internal)?;
        }
        confirmed.push(id.clone());
    }
    Ok(json!({ "outcome": "confirmed", "ids": confirmed }))
}

/// `release` for a group: this agent's letter was not written.
pub(super) fn release(
    store: &SliceStore,
    thread: &Thread,
    letter: &str,
    recipient: Option<&str>,
    ids: &[String],
) -> Result<Value, OperationError> {
    let Some(recipient) = recipient else {
        return Ok(refused("invalid_thread", None));
    };
    let _one = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let released = let_go(store, thread, letter, Some(recipient), ids)?;
    Ok(json!({ "outcome": "released", "ids": released }))
}

/// Takes this agent's unwritten letter off the files. A written one stays; a file nobody holds is a draft again.
fn let_go(
    store: &SliceStore,
    thread: &Thread,
    letter: &str,
    recipient: Option<&str>,
    ids: &[String],
) -> Result<Vec<String>, OperationError> {
    let mut released = Vec::new();
    for id in ids {
        let Some(mut a) = record(store, thread, id)? else {
            continue;
        };
        let mine = |s: &Seat| Some(s.agent.as_str()) == recipient && s.letter == letter;
        if !a.recipients.iter().any(|s| mine(s) && !a.is_confirmed(s)) {
            continue;
        }
        let gone: Vec<Seat> = a.recipients.iter().filter(|s| mine(s)).cloned().collect();
        a.drop_seats(|s| gone.contains(s), now_ms());
        let (_, rel) = paths(thread, id);
        store
            .write_json(&rel, &a)
            .map_err(|_| OperationError::Internal)?;
        released.push(id.clone());
    }
    Ok(released)
}

/// Whether the file of this group goes to the agent: its letter was written, and the agent is in the group now.
/// `who` is the agent's own principal.
pub(super) fn receives(
    who: &Principal,
    thread: &Thread,
    a: &Attachment,
    agent: &str,
) -> Result<bool, OperationError> {
    // Bound to no line. In a room that people made, those it names have it; the lounge and a department are
    // asked who is in them now.
    if let (Thread::Group(id), None) = (thread, &a.key) {
        let named = !id.starts_with("room-") || a.confirmed.iter().any(|s| s.agent == agent);
        return Ok(a.is_sent() && named && in_group(who, id, agent)?);
    }
    match thread {
        Thread::Group(dept) => {
            Ok(a.confirmed.iter().any(|s| s.agent == agent) && in_group(who, dept, agent)?)
        }
        Thread::Meeting(_) | Thread::Direct(_) => Ok(false),
    }
}
