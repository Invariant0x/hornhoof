//! F72: before a letter whose turn may have begun is given again, `shared/providers` says how the turn of its
//! request id ended; no model is asked from here.

use std::sync::Arc;

use app_platform::work::{MachineOfMember, machine_of_member};
use serde_json::{Value, json};

use super::{
    ActiveLease, Failure, InboxState, MailboxFile, StatusCode, fail, groups, new_claim_id,
    off_tab_worker, settle_complete, usable_reply, work_task,
};

/// The `turn_outcome` operation of `shared/providers`; `None` when it could not be asked.
pub(super) type Outcomes = Arc<dyn Fn(&str, Value) -> Option<Value> + Send + Sync>;

pub(super) fn turn_outcome(recipient: &str, input: Value) -> Option<Value> {
    let who = app_platform::documents::crew_principal(recipient, recipient);
    app_platform::operations::call(
        "shared/providers",
        &who,
        "turn_outcome",
        input,
        super::super::resources(),
    )
    .ok()
}

/// The `holds_turn` operation of `shared/machines`; `None` when it could not be asked.
pub(super) fn holds_turn(recipient: &str, input: Value) -> Option<Value> {
    let who = app_platform::documents::crew_principal(recipient, recipient);
    app_platform::operations::call(
        "shared/machines",
        &who,
        "holds_turn",
        input,
        super::super::resources(),
    )
    .ok()
}

/// The request id of the turn of these letters: a new one for each repeat with an unknown outcome.
pub(super) fn turn_id(doc: &MailboxFile, letter_ids: &[String]) -> String {
    let metas: Vec<_> = letter_ids
        .iter()
        .filter_map(|id| doc.meta.get(id))
        .collect();
    let requests: Vec<&str> = metas.iter().map(|m| m.request_id.as_str()).collect();
    let id = off_tab_worker::batch_request_id(&requests);
    match metas.iter().map(|m| m.retry.again).max() {
        Some(again) if again > 0 => off_tab_worker::batch_request_id(&[&id, &format!("r{again}")]),
        _ => id,
    }
}

/// What `turn_outcome` is asked about these letters; `None` when they were never bound to a profile.
fn question(recipient: &str, doc: &MailboxFile, letter_ids: &[String]) -> Option<Value> {
    let letters = doc.load_mailbox().ok()?.chronological_letters();
    let of_batch: Vec<_> = letters
        .iter()
        .filter(|l| letter_ids.contains(&l.id))
        .filter_map(|l| Some((l, doc.meta.get(&l.id)?)))
        .collect();
    let (letter, meta) = *of_batch.first()?;
    // The instruction of a turn is what was pasted; the letter's own words are only its label then.
    let text = meta
        .instruction
        .as_ref()
        .and_then(|saved| saved["instructions"].as_str())
        .unwrap_or(&letter.text)
        .trim();
    let mut input = json!({
        "agent": recipient,
        "profile": meta.binding.profile_id.as_deref()?,
        "request": { "id": turn_id(doc, letter_ids) },
        "letter": text,
    });
    // A letter claimed by an older version has no claim time: it was written before that claim, which is as
    // safe. Without any time providers can only answer `unknown`.
    let since = meta
        .first_claimed_at_ms
        .or_else(|| super::read::received_ms(&letter.received_at));
    if let Some(since) = since {
        input["since"] = json!(since);
    }
    Some(input)
}

pub(super) enum Turn {
    Answered(String),
    /// Running, or providers could not be asked.
    Wait,
    NotSent,
    Unknown,
}

pub(super) async fn ask(
    state: &InboxState,
    recipient: &str,
    doc: &MailboxFile,
    letter_ids: &[String],
) -> Turn {
    // Never bound to a profile: nothing to ask about.
    let Some(input) = question(recipient, doc, letter_ids) else {
        return Turn::Unknown;
    };
    let Some(found) = call(&state.outcomes, recipient, input).await else {
        return Turn::Wait;
    };
    match found["outcome"].as_str() {
        Some("answered") => found["reply"]
            .as_str()
            .and_then(usable_reply)
            .filter(|reply| acceptable(doc, letter_ids, reply))
            .map_or(Turn::Unknown, |reply| Turn::Answered(reply.to_owned())),
        Some(lost @ ("not_sent" | "unknown")) => {
            if runs_away(state, recipient, doc, letter_ids).await {
                Turn::Wait
            } else if lost == "not_sent" {
                Turn::NotSent
            } else {
                Turn::Unknown
            }
        }
        _ => Turn::Wait,
    }
}

async fn call(port: &Outcomes, recipient: &str, input: Value) -> Option<Value> {
    let (port, agent) = (Arc::clone(port), recipient.to_owned());
    tokio::task::spawn_blocking(move || port(&agent, input))
        .await
        .ok()
        .flatten()
}

/// A turn on another computer runs on there while this server restarts, and nothing kept here tells of it.
/// Only that computer saying it has no order of the agent frees the letter, or the agent being moved off it.
async fn runs_away(
    state: &InboxState,
    recipient: &str,
    doc: &MailboxFile,
    letter_ids: &[String],
) -> bool {
    let machine = letter_ids
        .first()
        .and_then(|id| doc.meta.get(id)?.binding.machine_id.as_deref())
        .filter(|machine| !machine.is_empty() && *machine != "local");
    let Some(machine) = machine else {
        return false;
    };
    let now = (state.seats)().map(|crew| machine_of_member(&crew, recipient));
    if matches!(now, Some(MachineOfMember::Local))
        || matches!(now, Some(MachineOfMember::Machine(other)) if other != machine)
    {
        return false;
    }
    let input = json!({ "machine": machine, "agent": recipient });
    call(&state.holds, recipient, input)
        .await
        .is_none_or(|found| found["holds"] != false)
}

/// An answer the turn would have been refused with is no answer: one that cannot be published, or that
/// repeats the instruction. Taken as unknown, the letter is given again after its pause.
fn acceptable(doc: &MailboxFile, letter_ids: &[String], reply: &str) -> bool {
    let echoes = letter_ids
        .iter()
        .filter_map(|id| doc.meta.get(id)?.instruction.as_ref()?["instructions"].as_str())
        .map(str::trim)
        .any(|private| !private.is_empty() && reply.contains(private));
    !echoes && groups::turn::split(doc, letter_ids, reply).is_ok()
}

/// The found answer, confirmed for the letters as an answer of their own claim.
pub(super) async fn answer(
    state: &InboxState,
    recipient: &str,
    mut doc: MailboxFile,
    letter_ids: &[String],
    reply: &str,
) -> Result<(), Failure> {
    let Some(meta) = letter_ids.first().and_then(|id| doc.meta.get(id)) else {
        return Err(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The batch has no letters",
        ));
    };
    let (binding, scope) = (meta.binding.clone(), meta.scope.clone());
    let now = state.now();
    let letters = doc.load_mailbox()?.chronological_letters();
    let work = letters
        .iter()
        .any(|l| letter_ids.contains(&l.id) && work_task(l).is_some());
    let claim_id = new_claim_id()?;
    *doc.place(work) = Some(ActiveLease {
        claim_id: claim_id.clone(),
        holder: "recover".into(),
        letter_ids: letter_ids.to_vec(),
        binding,
        scope,
        claimed_at_ms: now,
        expires_at_ms: u64::MAX,
        pause_epoch: None,
        parked_response: None,
    });
    settle_complete(state, recipient, doc, &claim_id, reply, now).await?;
    Ok(())
}
