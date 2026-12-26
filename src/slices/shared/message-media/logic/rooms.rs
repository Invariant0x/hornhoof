//! Delivery 3 of the operations: the files of a department's group (`group:<id>`) and of a meeting
//! (`meeting:<scope>`). The server asks the slice that knows who is in the conversation (departments `roster`,
//! team-log `meeting_line`) and never decides it from what the caller says; the file goes to an agent only while
//! the agent is in the conversation and its letter was written.
use app_core::access::Principal;
use app_platform::{operations::OperationError, storage::SliceStore};
use serde_json::{Value, json};

use super::super::api::media::{self, Thread};
use super::super::api::store::RECORDS;
use super::super::api::{Attachment, Seat, now_ms, paths};
use super::{record, refused};

const DEPARTMENTS: &str = "shared/departments";
const TEAM_LOG: &str = "shared/team-log";

/// Asks departments as `who`. In a test the stand-in of that test answers.
fn ask_departments(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    #[cfg(test)]
    if let Some(peer) = super::peers::get() {
        return peer(who, DEPARTMENTS, op, input);
    }
    app_platform::operations::call(DEPARTMENTS, who, op, input, super::super::resources())
}

/// Asks team-log as `who`. In a test the stand-in of that test answers.
fn ask_team_log(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    #[cfg(test)]
    if let Some(peer) = super::peers::get() {
        return peer(who, TEAM_LOG, op, input);
    }
    app_platform::operations::call(TEAM_LOG, who, op, input, super::super::resources())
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

/// A reply line of a meeting as team-log tells it.
struct Reply {
    parent: String,
    author: String,
    members: Vec<String>,
}

fn reply_of(who: &Principal, scope: &str, reply: &str) -> Result<Option<Reply>, OperationError> {
    let input = json!({ "scope": scope, "reply": reply });
    let Some(out) = answer(ask_team_log(who, "meeting_line", input))? else {
        return Ok(None);
    };
    let (Some(parent), Some(author)) = (out["parent"].as_str(), out["author"].as_str()) else {
        return Ok(None);
    };
    if out["outcome"] != "found" {
        return Ok(None);
    }
    let members = out["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m.as_str().map(str::to_owned))
        .collect();
    Ok(Some(Reply {
        parent: parent.to_owned(),
        author: author.to_owned(),
        members,
    }))
}

/// The reply a meeting letter (`meeting_<reply>`) names.
fn reply_id(letter: &str) -> Option<&str> {
    letter.strip_prefix("meeting_").filter(|r| !r.is_empty())
}

/// The key of the line a letter belongs to (`group:<dept>/<line>`, `meeting:<scope>/<parent>`), when its
/// recipient is in the conversation now; none when he is not or the letter does not belong to it.
fn key_for(
    who: &Principal,
    thread: &Thread,
    letter: &str,
    recipient: &str,
    line: Option<&str>,
) -> Result<Option<String>, OperationError> {
    if Thread::parse(&format!("direct:{recipient}")).is_none() {
        return Ok(None);
    }
    match thread {
        Thread::Group(dept) => {
            let Some(line) = line
                .filter(|l| !l.is_empty() && l.len() <= 200 && !l.chars().any(char::is_control))
            else {
                return Ok(None);
            };
            Ok(in_group(who, dept, recipient)?.then(|| format!("group:{dept}/{line}")))
        }
        Thread::Meeting(scope) => {
            let Some(reply) = reply_id(letter) else {
                return Ok(None);
            };
            let Some(r) = reply_of(who, scope, reply)? else {
                return Ok(None);
            };
            let in_it = r.author == recipient && r.members.iter().any(|m| m == recipient);
            Ok(in_it.then(|| format!("meeting:{scope}/{}", r.parent)))
        }
        Thread::Direct(_) => Ok(None),
    }
}

/// `attach` for a group or a meeting: the files of one letter to one agent.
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
    let Some(key) = key_for(who, thread, letter, recipient, line)? else {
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

/// `confirm` for a group or a meeting: this agent's letter was written.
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

/// `release` for a group or a meeting: this agent's letter was not written.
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

/// A file of a group or a meeting by its id, when this slice holds one.
pub(super) fn find(
    store: &SliceStore,
    id: &str,
) -> Result<Option<(Thread, Attachment)>, OperationError> {
    let Ok(folders) = store.list("message-media") else {
        return Ok(None);
    };
    for (folder, is_folder) in &folders {
        let room = is_folder
            .then(|| Thread::from_folder(folder))
            .flatten()
            .filter(|t| !matches!(t, Thread::Direct(_)));
        if let Some(thread) = room
            && let Some(a) = record(store, &thread, id)?
        {
            return Ok(Some((thread, a)));
        }
    }
    Ok(None)
}

/// Whether the file of this group or meeting goes to the agent: its letter was written, and the agent is in the
/// conversation now, as the slice that knows says it (for a meeting, by the agent's own reply to the line the
/// file was sent with). `who` is the agent's own principal.
pub(super) fn receives(
    who: &Principal,
    thread: &Thread,
    a: &Attachment,
    agent: &str,
) -> Result<bool, OperationError> {
    // Passed into a group and bound to no line there: for those who are in it now. Who is in a room is not
    // known here, it is open to every agent as the lounge is.
    if let (Thread::Group(id), None) = (thread, &a.key) {
        return Ok(a.is_sent() && in_group(who, id, agent)?);
    }
    let Some(seat) = a.confirmed.iter().find(|s| s.agent == agent) else {
        return Ok(false);
    };
    match thread {
        Thread::Group(dept) => in_group(who, dept, agent),
        Thread::Meeting(scope) => {
            let Some(reply) = reply_id(&seat.letter) else {
                return Ok(false);
            };
            let Some(r) = reply_of(who, scope, reply)? else {
                return Ok(false);
            };
            let key = format!("meeting:{scope}/{}", r.parent);
            Ok(r.author == agent
                && r.members.iter().any(|m| m == agent)
                && a.key.as_deref() == Some(key.as_str()))
        }
        Thread::Direct(_) => Ok(false),
    }
}
