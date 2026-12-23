//! What message-media offers to other slices (see `contract/operations.json`): the inbox binds the
//! files of a letter to it (`attach`) and lets them go if the letter is not written (`release`);
//! the receiving agent's line gets the bytes of a file that was sent to it (`export`) and says what
//! its CLI made of it in the turn (`delivered`).
use app_core::access::Principal;
use app_platform::operations::OperationError;
use app_platform::storage::SliceStore;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::api::media::{self, Thread};
use super::api::{Attachment, Delivery, paths};

mod rooms;

const MAX_FILES: usize = 4;
/// The most bytes one export answer carries.
pub(super) const EXPORT_PIECE: u64 = 1024 * 1024;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    let store = super::api::configured_store();
    match op {
        "attach" => attach(&store, who, &input),
        "confirm" => confirm(&store, who, &input),
        "release" => release(&store, who, &input),
        "export" => export(&store, who, &input),
        "delivered" => delivered(&store, who, &input),
        _ => Err(OperationError::UnknownOperation),
    }
}

fn refused(reason: &str, id: Option<&str>) -> Value {
    match id {
        Some(id) => json!({ "outcome": "refused", "reason": reason, "id": id }),
        None => json!({ "outcome": "refused", "reason": reason }),
    }
}

fn record(
    store: &SliceStore,
    thread: &Thread,
    id: &str,
) -> Result<Option<Attachment>, OperationError> {
    super::api::stored(store, thread, id).map_err(|_| OperationError::Internal)
}

pub(super) fn attach(
    store: &SliceStore,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    let Some(thread) = input["thread"].as_str().and_then(Thread::parse) else {
        return Ok(refused("invalid_thread", None));
    };
    if !rooms::may_bind(who, &thread) {
        return Err(OperationError::Forbidden);
    }
    let letter = input["letter"]
        .as_str()
        .filter(|l| !l.is_empty() && l.len() <= 200 && !l.chars().any(char::is_control))
        .ok_or(OperationError::Invalid("letter"))?;
    let files = input["files"]
        .as_array()
        .ok_or(OperationError::Invalid("files"))?;
    if files.is_empty() {
        return Err(OperationError::Invalid("files"));
    }
    if files.len() > MAX_FILES {
        return Ok(refused("too_many", None));
    }
    if thread.is_room() {
        return rooms::attach(store, who, &thread, letter, files, input);
    }
    // One at a time: two letters never both take the same draft, nor a sweep a draft being taken.
    let _one = super::api::store::RECORDS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut found = Vec::with_capacity(files.len());
    for f in files {
        let id = f["id"]
            .as_str()
            .filter(|id| media::valid_id(id))
            .ok_or(OperationError::Invalid("files.id"))?;
        let size = f["size"]
            .as_u64()
            .ok_or(OperationError::Invalid("files.size"))?;
        let Some(a) = record(store, &thread, id)? else {
            return Ok(refused("media_not_found", Some(id)));
        };
        if a.size != size {
            return Ok(refused("size_mismatch", Some(id)));
        }
        if a.attached_to.as_deref().is_some_and(|l| l != letter) {
            return Ok(refused("already_attached", Some(id)));
        }
        if found.iter().any(|b: &Attachment| b.id == a.id) {
            return Err(OperationError::Invalid("files.id"));
        }
        found.push(a);
    }
    let mut taken: Vec<String> = Vec::new();
    for a in &mut found {
        if a.attached_to.is_some() {
            continue;
        }
        a.attached_to = Some(letter.to_owned());
        a.pending_since_ms = Some(super::api::now_ms());
        let (_, rel) = paths(&thread, &a.id);
        if store.write_json(&rel, a).is_err() {
            // All or nothing: what this call already bound is a draft again.
            let _ = let_go(store, &thread, letter, &taken);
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

/// The letter that took these files was not written after all: they are drafts again. Only the
/// files bound to exactly this letter change.
/// The letter that took these files was written: they are sent. Only files bound to exactly this
/// letter change.
pub(super) fn confirm(
    store: &SliceStore,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    let Some((thread, letter, ids)) = letter_ids(who, input)? else {
        return Ok(refused("invalid_thread", None));
    };
    if thread.is_room() {
        return rooms::confirm(store, &thread, letter, input["recipient"].as_str(), &ids);
    }
    let _one = super::api::store::RECORDS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut confirmed = Vec::new();
    for id in &ids {
        let Some(mut a) = record(store, &thread, id)? else {
            continue;
        };
        if a.attached_to.as_deref() != Some(letter) {
            continue;
        }
        if a.pending_since_ms.take().is_some() {
            let (_, rel) = paths(&thread, id);
            store
                .write_json(&rel, &a)
                .map_err(|_| OperationError::Internal)?;
        }
        confirmed.push(id.clone());
    }
    Ok(json!({ "outcome": "confirmed", "ids": confirmed }))
}

/// The letter that took these files was not written after all: they are drafts again. Only the
/// files bound to exactly this letter change.
pub(super) fn release(
    store: &SliceStore,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    let Some((thread, letter, ids)) = letter_ids(who, input)? else {
        return Ok(refused("invalid_thread", None));
    };
    if thread.is_room() {
        return rooms::release(store, &thread, letter, input["recipient"].as_str(), &ids);
    }
    let _one = super::api::store::RECORDS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let released = let_go(store, &thread, letter, &ids)?;
    Ok(json!({ "outcome": "released", "ids": released }))
}

/// The thread, the letter and the file ids that confirm and release name.
type LetterIds<'a> = (Thread, &'a str, Vec<String>);

/// `{thread, letter, ids}` of confirm and release, from the same caller as attach.
fn letter_ids<'a>(
    who: &Principal,
    input: &'a Value,
) -> Result<Option<LetterIds<'a>>, OperationError> {
    let Some(thread) = input["thread"].as_str().and_then(Thread::parse) else {
        return Ok(None);
    };
    if !rooms::may_bind(who, &thread) {
        return Err(OperationError::Forbidden);
    }
    let letter = input["letter"]
        .as_str()
        .filter(|l| !l.is_empty())
        .ok_or(OperationError::Invalid("letter"))?;
    let ids: Vec<String> = input["ids"]
        .as_array()
        .ok_or(OperationError::Invalid("ids"))?
        .iter()
        .map(|v| {
            v.as_str()
                .filter(|id| media::valid_id(id))
                .map(str::to_owned)
        })
        .collect::<Option<_>>()
        .ok_or(OperationError::Invalid("ids"))?;
    if ids.len() > MAX_FILES {
        return Err(OperationError::Invalid("ids"));
    }
    Ok(Some((thread, letter, ids)))
}

fn let_go(
    store: &SliceStore,
    thread: &Thread,
    letter: &str,
    ids: &[String],
) -> Result<Vec<String>, OperationError> {
    let mut released = Vec::new();
    for id in ids {
        let Some(mut a) = record(store, thread, id)? else {
            continue;
        };
        if a.attached_to.as_deref() != Some(letter) {
            continue;
        }
        a.attached_to = None;
        a.pending_since_ms = None;
        // The draft's day starts again, so it is not swept right away.
        a.created_at_ms = super::api::now_ms();
        let (_, rel) = paths(thread, id);
        store
            .write_json(&rel, &a)
            .map_err(|_| OperationError::Internal)?;
        released.push(id.clone());
    }
    Ok(released)
}

pub(super) fn export(
    store: &SliceStore,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    let Some(thread) = input["thread"].as_str().and_then(Thread::parse) else {
        return Ok(refused("invalid_thread", None));
    };
    let id = input["id"]
        .as_str()
        .filter(|id| media::valid_id(id))
        .ok_or(OperationError::Invalid("id"))?;
    // The agent's line acts as its crew principal (`crew:<agentId>`, never the owner).
    let agent = match &thread {
        Thread::Direct(agent)
            if !who.owner
                && app_platform::documents::crew_actor(who) == Some(agent.as_str())
                && !app_core::exclusion::is_excluded(agent) =>
        {
            agent.as_str()
        }
        Thread::Direct(_) => return Ok(refused("not_yours", Some(id))),
        // A room's file is asked for in the agent's own direct thread, as every file is.
        Thread::Group(_) | Thread::Meeting(_) => {
            return Ok(refused("invalid_thread", Some(id)));
        }
    };
    let (from, a) = match record(store, &thread, id)? {
        // Only a file whose letter was written: not a draft, not one still being bound.
        Some(a) if a.attached_to.is_none() || a.pending_since_ms.is_some() => {
            return Ok(refused("not_attached", Some(id)));
        }
        Some(a) => (thread.clone(), a),
        None => match rooms::find(store, id)? {
            Some((room, a)) if rooms::receives(who, &room, &a, agent)? => (room, a),
            Some(_) => return Ok(refused("not_yours", Some(id))),
            None => return Ok(refused("media_not_found", Some(id))),
        },
    };
    let (offset, len) = piece_of(input, a.size)?;
    let Some(blob) = super::api::blob_of(&a, &from) else {
        return Ok(refused("media_not_found", Some(id)));
    };
    let Ok(Some((file, total))) = store.open_blob(&blob) else {
        return Ok(refused("media_not_found", Some(id)));
    };
    if total != a.size {
        return Err(OperationError::Internal);
    }
    let bytes = read_piece(file, offset, len).map_err(|_| OperationError::Internal)?;
    Ok(json!({
        "outcome": "exported",
        "name": a.name,
        "type": a.mime,
        "size": a.size,
        "offset": offset,
        "data": STANDARD.encode(&bytes),
    }))
}

/// What a turn of the agent's CLI can come to for one file: closed, anything else is refused.
const OUTCOMES: [&str; 3] = ["received", "voice_file", "not_delivered"];
/// The CLIs providers names, from the agent's profile.
const CLIS: [&str; 5] = ["claude", "kimi", "antigravity", "codex", "opencode"];

/// The agent's line says what its CLI made of a sent file in this turn. Only the agent of the
/// direct conversation writes it (as for `export`); the owner, another agent, anyone else and a
/// group are refused.
pub(super) fn delivered(
    store: &SliceStore,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    let thread = input["thread"]
        .as_str()
        .and_then(Thread::parse)
        .filter(|t| !matches!(t, Thread::Meeting(_)))
        .ok_or(OperationError::Invalid("thread"))?;
    let id = input["id"]
        .as_str()
        .filter(|id| media::valid_id(id))
        .ok_or(OperationError::Invalid("id"))?;
    let agent = match &thread {
        Thread::Direct(agent)
            if !who.owner
                && app_platform::documents::crew_actor(who) == Some(agent.as_str())
                && !app_core::exclusion::is_excluded(agent) =>
        {
            agent.as_str()
        }
        _ => return Err(OperationError::Forbidden),
    };
    let cli = input["cli"]
        .as_str()
        .filter(|c| CLIS.contains(c))
        .ok_or(OperationError::Invalid("cli"))?;
    let outcome = input["outcome"]
        .as_str()
        .filter(|o| OUTCOMES.contains(o))
        .ok_or(OperationError::Invalid("outcome"))?;
    let _one = super::api::store::RECORDS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (from, mut a) = match record(store, &thread, id)? {
        Some(a) if a.attached_to.is_none() || a.pending_since_ms.is_some() => {
            return Ok(refused("not_attached", Some(id)));
        }
        Some(a) => (thread.clone(), a),
        None => match rooms::find(store, id)? {
            Some((room, a)) if rooms::receives(who, &room, &a, agent)? => (room, a),
            Some(_) => return Ok(refused("not_yours", Some(id))),
            None => return Ok(refused("media_not_found", Some(id))),
        },
    };
    a.delivery = Some(Delivery {
        cli: cli.to_owned(),
        outcome: outcome.to_owned(),
        at_ms: super::api::now_ms(),
    });
    let (_, rel) = paths(&from, id);
    store
        .write_json(&rel, &a)
        .map_err(|_| OperationError::Internal)?;
    Ok(json!({ "outcome": "recorded" }))
}

/// The piece of the file an export asks for: `offset` (0 by default) and `len` (1 MiB by default,
/// never more; 0 asks only for the name, type and size). A piece past the end is cut at the end.
fn piece_of(input: &Value, size: u64) -> Result<(u64, u64), OperationError> {
    let offset = match &input["offset"] {
        Value::Null => 0,
        v => v.as_u64().ok_or(OperationError::Invalid("offset"))?,
    };
    let len = match &input["len"] {
        Value::Null => EXPORT_PIECE,
        v => v.as_u64().ok_or(OperationError::Invalid("len"))?,
    };
    if len > EXPORT_PIECE || offset > size {
        return Err(OperationError::Invalid("len"));
    }
    Ok((offset, len.min(size - offset)))
}

/// Reads the piece from the file the platform opened (`SliceStore::open_blob`).
fn read_piece(
    mut file: impl std::io::Read + std::io::Seek,
    offset: u64,
    len: u64,
) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, SeekFrom};
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(len).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != len {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

/// Stand-in for the slices the operations ask (departments, team-log) in a test. One per thread of the test, so
/// that tests running side by side never meet; an operation runs on the thread of its test.
#[cfg(test)]
pub(crate) mod peers {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    /// `(subject, owner slice, operation, input)` → the answer of that slice.
    pub(crate) type Peer =
        Rc<dyn Fn(&Principal, &str, &str, Value) -> Result<Value, OperationError>>;
    thread_local! {
        static STUB: RefCell<Option<Peer>> = const { RefCell::new(None) };
    }

    pub(crate) fn set(peer: Peer) {
        STUB.with(|s| *s.borrow_mut() = Some(peer));
    }

    pub(crate) fn get() -> Option<Peer> {
        STUB.with(|s| s.borrow().clone())
    }
}
