//! What message-media offers to other slices (see `contract/operations.json`): a service that carries talk from
//! outside hands over the bytes of a file (`receive`); the inbox binds the
//! files of a letter to it (`attach`) and lets them go if the letter is not written (`release`);
//! the receiving agent's line gets the bytes of a file that was sent to it (`export`) and says what
//! its CLI made of it in the turn (`delivered`).
use app_core::access::Principal;
use app_platform::operations::OperationError;
use app_platform::ports::incoming::MAX_FILES;
use app_platform::storage::{SliceStore, StoreError};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Read;

use super::api::media::{self, Thread};
use super::api::{Attachment, Delivery, known_in_project, paths, refer};

const PASSED: &str = "passed";

pub(super) mod lines;
mod rooms;

/// The most bytes one export answer carries.
pub(super) const EXPORT_PIECE: u64 = 1024 * 1024;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    let store = super::api::configured_store();
    match op {
        "receive" => receive(&store, &known_in_project, who, &input),
        "attach" => attach(&store, who, &input),
        "confirm" => confirm(&store, who, &input),
        "release" => release(&store, who, &input),
        "export" => export(&store, who, &input),
        "hearing" => hearing(&store, &input),
        "delivered" => delivered(&store, who, &input),
        "hand" => hand(&store, &input),
        "pin" => pin_talk(&store, &input),
        "names" => names(&store, &input),
        "made" => made(&store, &input),
        "carry" => carry(&store, &input),
        "line" => input["agent"]
            .as_str()
            .and_then(|agent| lines::open(agent, input["task"].as_str()))
            .ok_or(OperationError::Internal),
        "line_end" => {
            lines::close(input["token"].as_str().unwrap_or_default());
            Ok(json!({}))
        }
        "agent" => lines::of_machine(&store, input),
        _ => Err(OperationError::UnknownOperation),
    }
}

/// `{thread, ids}`: whether one of these files of a conversation is still being recognized.
pub(super) fn hearing(store: &SliceStore, input: &Value) -> Result<Value, OperationError> {
    let thread = input["thread"]
        .as_str()
        .and_then(Thread::parse)
        .ok_or(OperationError::Invalid("thread"))?;
    let ids = input["ids"]
        .as_array()
        .ok_or(OperationError::Invalid("ids"))?;
    super::api::speech::recall(store);
    for id in ids {
        let id = id
            .as_str()
            .filter(|id| media::valid_id(id))
            .ok_or(OperationError::Invalid("ids"))?;
        let blob = record(store, &thread, id)?.and_then(|a| super::api::blob_of(&a, &thread));
        if blob.is_some_and(|blob| super::api::speech::holds(&blob)) {
            return Ok(json!({ "hearing": true }));
        }
    }
    Ok(json!({ "hearing": false }))
}

/// `{agent, tasks}`: [`pin`] for the captain's talk with the agent.
fn pin_talk(store: &SliceStore, input: &Value) -> Result<Value, OperationError> {
    let talk = input["agent"]
        .as_str()
        .and_then(|agent| Thread::parse(&format!("direct:{agent}")))
        .ok_or(OperationError::Invalid("agent"))?;
    let tasks = input["tasks"]
        .as_array()
        .and_then(|ids| {
            ids.iter()
                .map(|id| lines::of_task(id.as_str()?))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or(OperationError::Invalid("tasks"))?;
    pin(store, &talk, &tasks, super::api::now_ms()).map_err(|_| OperationError::Internal)?;
    Ok(json!({}))
}

/// `{agent, file, thread}`: the file the agent names (by id or name, of those it may see) as a file of another
/// conversation, the same bytes, there for good: a letter or a task names it next. Passed again, it is the one
/// already there.
pub(super) fn hand(store: &SliceStore, input: &Value) -> Result<Value, OperationError> {
    let word = |key: &'static str| input[key].as_str().ok_or(OperationError::Invalid(key));
    let (agent, wanted) = (word("agent")?, word("file")?);
    let thread = Thread::parse(word("thread")?).ok_or(OperationError::Invalid("thread"))?;
    let Some((from, found)) = lines::named(store, agent, None, wanted) else {
        return Ok(refused("media_not_found", None));
    };
    let person = input["person"].as_str();
    let original = found.original(&from);
    let there = super::api::store::records(store)
        .into_iter()
        .find(|(of, a)| {
            *of == thread
                && a.is_sent()
                && a.key.is_none()
                && a.to.as_deref() == person
                && a.original(of) == original
        });
    let passed = match there {
        Some((_, a)) => a,
        None => {
            let mut copy = refer(
                store,
                &from,
                &found,
                &thread,
                super::api::now_ms(),
                Some(PASSED),
            )
            .map_err(|_| OperationError::Internal)?;
            if let Some(person) = person {
                copy.to = Some(person.to_owned());
                store
                    .write_json(&paths(&thread, &copy.id).1, &copy)
                    .map_err(|_| OperationError::Internal)?;
            }
            copy
        }
    };
    Ok(
        json!({ "outcome": "handed", "id": passed.id, "name": passed.name, "type": passed.mime, "size": passed.size }),
    )
}

/// `{thread}`: the names of the files that are there for good in this conversation.
fn names(store: &SliceStore, input: &Value) -> Result<Value, OperationError> {
    let thread = input["thread"]
        .as_str()
        .and_then(Thread::parse)
        .ok_or(OperationError::Invalid("thread"))?;
    let names: Vec<String> = super::api::store::records(store)
        .into_iter()
        .filter(|(of, a)| *of == thread && a.is_sent())
        .map(|(_, a)| a.name)
        .collect();
    Ok(json!({ "names": names }))
}

/// The files agents made in a conversation, with their bytes up to `most`.
fn made(store: &SliceStore, input: &Value) -> Result<Value, OperationError> {
    let thread = input["thread"]
        .as_str()
        .and_then(Thread::parse)
        .ok_or(OperationError::Invalid("thread"))?;
    let most = input["most"]
        .as_u64()
        .ok_or(OperationError::Invalid("most"))?;
    let mut files = Vec::new();
    for (of, a) in super::api::store::records(store) {
        if of != thread || !a.is_sent() || !super::api::made(&a) {
            continue;
        }
        let bytes = whole(store, &a, &of)?;
        let size = bytes.len() as u64;
        let sha256 = app_platform::ports::linking::hex(&Sha256::digest(&bytes));
        let data = (size <= most).then(|| STANDARD.encode(&bytes));
        files.push(json!({ "name": a.name, "size": size, "sha256": sha256, "data": data }));
    }
    Ok(json!({ "files": files }))
}

/// The bytes of a file.
fn whole(store: &SliceStore, a: &Attachment, of: &Thread) -> Result<Vec<u8>, OperationError> {
    let blob = super::api::blob_of(a, of).ok_or(OperationError::Internal)?;
    let Ok(Some((mut file, _))) = store.open_blob(&blob) else {
        return Err(OperationError::Internal);
    };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|_| OperationError::Internal)?;
    Ok(bytes)
}

/// `{thread, id, most}`: a sent file of a conversation, for who carries its line outside, with its bytes up
/// to `most`.
pub(super) fn carry(store: &SliceStore, input: &Value) -> Result<Value, OperationError> {
    let thread = input["thread"]
        .as_str()
        .and_then(Thread::parse)
        .ok_or(OperationError::Invalid("thread"))?;
    let id = input["id"]
        .as_str()
        .filter(|id| media::valid_id(id))
        .ok_or(OperationError::Invalid("id"))?;
    let most = input["most"]
        .as_u64()
        .ok_or(OperationError::Invalid("most"))?;
    let Some(a) = record(store, &thread, id)?.filter(Attachment::is_sent) else {
        return Ok(refused("media_not_found", Some(id)));
    };
    let data = (a.size <= most)
        .then(|| whole(store, &a, &thread).map(|bytes| STANDARD.encode(bytes)))
        .transpose()?;
    Ok(
        json!({ "outcome": "carried", "name": a.name, "type": a.mime, "size": a.size, "data": data }),
    )
}

/// The captain's files of a talk that stand on no task yet go with these tasks, as references to the same bytes.
pub(super) fn pin(
    store: &SliceStore,
    talk: &Thread,
    tasks: &[Thread],
    now: u64,
) -> Result<(), StoreError> {
    let _one = super::api::store::RECORDS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let all = super::api::store::records(store);
    for (of, file) in &all {
        // An agent's file in the talk, its own or passed by a colleague, is not the captain's.
        let agents = file
            .attached_to
            .as_deref()
            .is_some_and(|mark| mark == PASSED || mark.starts_with(lines::MADE));
        // Nor is a member's: the files of a task are seen by everyone.
        if of != talk || agents || file.by.is_some() || !file.is_sent() {
            continue;
        }
        let original = file.original(talk);
        let on: Vec<&Thread> = all
            .iter()
            .filter(|(at, a)| {
                matches!(at, Thread::Meeting(scope) if scope.starts_with("task/"))
                    && a.source.as_ref() == Some(&original)
            })
            .map(|(at, _)| at)
            .collect();
        // On a task of another plan: it went with that one. On some of these: a repeat finishes the rest.
        if on.iter().any(|at| !tasks.contains(at)) {
            continue;
        }
        for task in tasks.iter().filter(|task| !on.contains(task)) {
            refer(store, talk, file, task, now, Some("task"))?;
        }
    }
    Ok(())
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
    super::api::store::record(store, thread, id).map_err(|_| OperationError::Internal)
}

/// A file a linked person sent to the bot: the same draft an upload makes, of any type.
pub(super) fn receive(
    store: &SliceStore,
    known: &dyn Fn(&Thread) -> bool,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    if who.id.is_empty() {
        return Err(OperationError::Forbidden);
    }
    let Some(thread) = input["thread"].as_str().and_then(Thread::parse) else {
        return Ok(refused("invalid_thread", None));
    };
    if !known(&thread) {
        return Ok(refused("unknown_conversation", None));
    }
    let bytes = input["data"]
        .as_str()
        .and_then(|data| STANDARD.decode(data).ok())
        .ok_or(OperationError::Invalid("data"))?;
    if bytes.is_empty() {
        return Ok(refused("empty_file", None));
    }
    if bytes.len() > media::MAX_BYTES {
        return Ok(refused("media_too_large", None));
    }
    let name = media::clean_name(input["name"].as_str().unwrap_or_default());
    let declared = input["type"].as_str().unwrap_or_default();
    let mime = media::sniff(&bytes, declared, &name);
    let size = bytes.len() as u64;
    let mut a = Attachment::draft(
        &thread,
        name,
        mime.to_owned(),
        size,
        super::api::now_ms(),
        None,
    );
    a.by = (!who.owner).then(|| who.id.clone());
    match super::api::store::write_new(store, &thread, &a, &bytes) {
        Ok(()) => Ok(json!({
            "outcome": "received", "id": a.id, "name": a.name, "type": a.mime, "size": a.size,
        })),
        Err(e) if e.is_quota() => Ok(refused("quota_exceeded", None)),
        Err(_) => Err(OperationError::Internal),
    }
}

/// Whether `who` may bind these files to a letter: a file a person brought, only that person; any other, as the
/// conversation says.
fn may_bind<'a>(
    store: &SliceStore,
    who: &Principal,
    thread: &Thread,
    ids: impl Iterator<Item = &'a str>,
) -> Result<bool, OperationError> {
    let by_rule = rooms::may_bind(who, thread);
    let mut any = false;
    for id in ids.filter(|id| media::valid_id(id)) {
        any = true;
        match record(store, thread, id)?.and_then(|a| a.by) {
            Some(by) if by != who.id => return Ok(false),
            None if !by_rule => return Ok(false),
            _ => {}
        }
    }
    Ok(any || by_rule)
}

pub(super) fn attach(
    store: &SliceStore,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    let Some(thread) = input["thread"].as_str().and_then(Thread::parse) else {
        return Ok(refused("invalid_thread", None));
    };
    let named = input["files"].as_array().into_iter().flatten();
    if !may_bind(store, who, &thread, named.filter_map(|f| f["id"].as_str()))? {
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

/// The letter that took these files was written: they are sent. Only files bound to exactly this
/// letter change.
pub(super) fn confirm(
    store: &SliceStore,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    let Some((thread, letter, ids)) = letter_ids(store, who, input)? else {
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
    let Some((thread, letter, ids)) = letter_ids(store, who, input)? else {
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
    store: &SliceStore,
    who: &Principal,
    input: &'a Value,
) -> Result<Option<LetterIds<'a>>, OperationError> {
    let Some(thread) = input["thread"].as_str().and_then(Thread::parse) else {
        return Ok(None);
    };
    let named = input["ids"].as_array().into_iter().flatten();
    if !may_bind(store, who, &thread, named.filter_map(Value::as_str))? {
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

/// The agent of this direct conversation, when `who` is its line: the crew principal `crew:<agentId>`, never the
/// owner, of an agent who was not excluded.
fn lane_agent<'a>(who: &Principal, thread: &'a Thread) -> Option<&'a str> {
    let Thread::Direct(agent) = thread else {
        return None;
    };
    let own = !who.owner
        && app_platform::documents::crew_actor(who) == Some(agent.as_str())
        && !app_core::exclusion::is_excluded(agent);
    own.then_some(agent.as_str())
}

/// A file that was sent to the agent, with the conversation that holds it: its own, or a room's. `Err`: why not.
fn sent_to(
    store: &SliceStore,
    who: &Principal,
    thread: &Thread,
    id: &str,
    agent: &str,
) -> Result<Result<(Thread, Attachment), &'static str>, OperationError> {
    Ok(match record(store, thread, id)? {
        // Only a file whose letter was written: not a draft, not one still being bound.
        Some(a) if !a.is_sent() => Err("not_attached"),
        Some(a) => Ok((thread.clone(), a)),
        None => match rooms::find(store, id)? {
            Some((room, a)) if rooms::receives(who, &room, &a, agent)? => Ok((room, a)),
            Some(_) => Err("not_yours"),
            None => Err("media_not_found"),
        },
    })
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
    let Some(agent) = lane_agent(who, &thread) else {
        // A room's file is asked for in the agent's own direct thread, as every file is.
        let reason = if thread.is_room() {
            "invalid_thread"
        } else {
            "not_yours"
        };
        return Ok(refused(reason, Some(id)));
    };
    let (from, a) = match sent_to(store, who, &thread, id, agent)? {
        Ok(found) => found,
        Err(reason) => return Ok(refused(reason, Some(id))),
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
        "text": super::api::speech::words(store, &blob),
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
    let agent = lane_agent(who, &thread).ok_or(OperationError::Forbidden)?;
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
    let (from, mut a) = match sent_to(store, who, &thread, id, agent)? {
        Ok(found) => found,
        Err(reason) => return Ok(refused(reason, Some(id))),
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
