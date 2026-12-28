//! F72: before a letter whose turn may have begun is given again, `shared/providers` says how the turn of its
//! request id ended; no model is asked from here.

use std::sync::Arc;

use app_platform::turn_rules::Report;
use app_platform::work::{MachineOfMember, machine_of_member};
use serde_json::{Value, json};

use super::{
    ActiveLease, DeliveryState, Failure, InboxState, MailboxFile, StatusCode, fail, line_of,
    new_claim_id,
    off_tab::Seat,
    off_tab_worker::{self, normalize_machine},
    settle_complete, usable_reply,
};

/// The `turn_outcome` operation of `shared/providers`, or with `machine` in the question that of
/// `shared/machines`, which asks the computer that ran the turn; `None` when it could not be asked.
pub(super) type Outcomes = Arc<dyn Fn(&str, Value) -> Option<Value> + Send + Sync>;

pub(super) fn turn_outcome(recipient: &str, input: Value) -> Option<Value> {
    if input["machine"].is_string() {
        machines("turn_outcome", recipient, input)
    } else {
        providers("turn_outcome", recipient, input)
    }
}

/// The operation `name` of `shared/providers`, asked as `recipient`; `None` when it could not be asked.
pub(super) fn providers(name: &str, recipient: &str, input: Value) -> Option<Value> {
    let who = app_platform::documents::crew_principal(recipient, recipient);
    let resources = super::super::resources();
    app_platform::operations::call("shared/providers", &who, name, input, resources).ok()
}

/// The same of `shared/machines`. Two, not one: the canon reads the owner of an operation as written here.
pub(super) fn machines(name: &str, recipient: &str, input: Value) -> Option<Value> {
    let who = app_platform::documents::crew_principal(recipient, recipient);
    let resources = super::super::resources();
    app_platform::operations::call("shared/machines", &who, name, input, resources).ok()
}

/// The request id of the turn of these letters: a new one for each repeat with an unknown outcome.
pub(super) fn turn_id(doc: &MailboxFile, letter_ids: &[String]) -> String {
    let metas: Vec<_> = letter_ids
        .iter()
        .filter_map(|id| doc.meta.get(id))
        .collect();
    let id = doc.action_id(letter_ids);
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
    // A task's turn is marked under its task: asked without it, providers knows nothing of that turn.
    if let Some(task) = super::work_task(letter) {
        input["request"]["task"] = json!(task);
        input["turn"] = json!("work");
    }
    // When the attempt in question was handed over. An older version noted no such time: the letter was
    // written before it, which is as safe. Without any time providers can only answer `unknown`.
    let since = Some(meta.retry.sent_ms)
        .filter(|at| *at > 0)
        .or(meta.first_claimed_at_ms)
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
    /// What can be proven of the attempt that was out.
    Ended(Report),
    /// Interrupted by a person's own stop: it goes again after a pause, not at once.
    CutByHand,
}

pub(super) async fn ask(
    state: &InboxState,
    recipient: &str,
    doc: &MailboxFile,
    letter_ids: &[String],
) -> Turn {
    let meta = letter_ids.first().and_then(|id| doc.meta.get(id));
    // Never bound to a profile: nothing to ask about.
    let Some(mut input) = question(recipient, doc, letter_ids) else {
        return Turn::Ended(Report::Unknown);
    };
    let Some(mut found) = call(&state.outcomes, recipient, input.clone()).await else {
        return Turn::Wait;
    };
    let machine = letter_ids
        .first()
        .and_then(|id| normalize_machine(doc.meta.get(id)?.binding.machine_id.as_deref()));
    let said = matches!(found["outcome"].as_str(), Some("answered" | "running"));
    // A turn of another computer: what is not an answer here, that computer tells.
    if let Some(machine) = machine.filter(|_| !said) {
        let now = (state.seats)().map(|crew| machine_of_member(&crew, recipient));
        let moved = matches!(now, Some(MachineOfMember::Local))
            || matches!(now, Some(MachineOfMember::Machine(other)) if other != machine);
        // It may run on there while this server restarts. Only that computer saying it has no order of the
        // agent frees the letter, or the agent being moved off it.
        let holds = json!({ "machine": machine, "agent": recipient });
        if !moved
            && call(&state.holds, recipient, holds)
                .await
                .is_none_or(|found| found["holds"] != false)
        {
            return Turn::Wait;
        }
        input["machine"] = json!(machine);
        found = match call(&state.outcomes, recipient, input).await {
            Some(told) if !told.is_null() => told,
            // Nobody waits for the computer the agent has left.
            _ if moved => json!({ "outcome": "unknown" }),
            _ => return Turn::Wait,
        };
    }
    match found["outcome"].as_str() {
        Some("answered") => found["reply"]
            .as_str()
            .and_then(usable_reply)
            .filter(|reply| acceptable(doc, letter_ids, reply))
            .map_or(Turn::Ended(Report::Unknown), Turn::Answered),
        // Cut off with no pause of ours since it was handed over: somebody stopped it in the terminal.
        Some("interrupted")
            if meta.is_some_and(|m| m.retry.epoch == state.current_pause_epoch()) =>
        {
            Turn::CutByHand
        }
        Some("interrupted") => Turn::Ended(Report::Interrupted),
        // A client that is gone with no answer in what it kept.
        Some("no_answer") => Turn::Ended(Report::Failed),
        Some("not_sent") => Turn::Ended(Report::NotSent),
        Some("unknown") => Turn::Ended(Report::Unknown),
        _ => Turn::Wait,
    }
}

/// A late answer: a letter closed with an unknown end is asked about once more when a computer comes back and
/// when this server starts. `false`: an answer waits for a free line, and the look is to be made again.
/// A computer that still holds the turn as it comes back is not asked again until its next return.
pub(in super::super) async fn late(state: &InboxState) -> bool {
    if state.is_paused() {
        return false;
    }
    let members = (state.seats)().map(|crew| crew.members);
    let mut all = true;
    for agent in members.iter().flatten().filter_map(|m| m["id"].as_str()) {
        if !state.is_excluded(agent) {
            all &= late_of(state, agent).await.unwrap_or(false);
        }
    }
    all
}

async fn late_of(state: &InboxState, recipient: &str) -> Result<bool, Failure> {
    let _guard = state.locks.lock(recipient).await?;
    let mut all = true;
    for letters in state.load_doc(recipient).await?.unheard() {
        let doc = state.load_doc(recipient).await?;
        let Turn::Answered(reply) = ask(state, recipient, &doc, &letters).await else {
            continue;
        };
        all &= revive(state, recipient, doc, &letters, &reply).await?;
    }
    Ok(all)
}

/// Letters that were closed unanswered take the answer after all. `false`: their line is busy.
pub(super) async fn revive(
    state: &InboxState,
    recipient: &str,
    mut doc: MailboxFile,
    letters: &[String],
    reply: &str,
) -> Result<bool, Failure> {
    let all = doc.load_mailbox()?.chronological_letters();
    let first = all.iter().find(|l| letters.contains(&l.id));
    if doc.place(first.map_or(Seat::Talk, line_of)).is_some() {
        return Ok(false);
    }
    let mut mailbox = doc.load_mailbox()?;
    mailbox.revive(letters);
    doc.sync_mailbox(&mailbox);
    for id in letters {
        if let Some(m) = doc.meta.get_mut(id) {
            m.delivery_state = DeliveryState::Pending;
            m.abandoned_at_ms = None;
            m.error_code = None;
            m.error_said = None;
            m.turn = None;
        }
    }
    answer(state, recipient, doc, letters, reply).await?;
    Ok(true)
}

async fn call(port: &Outcomes, recipient: &str, input: Value) -> Option<Value> {
    let (port, agent) = (Arc::clone(port), recipient.to_owned());
    tokio::task::spawn_blocking(move || port(&agent, input))
        .await
        .ok()
        .flatten()
}

/// An answer the turn would have been refused with is no answer: one that cannot be shown, or that repeats the
/// instruction. It is taken as unknown.
pub(super) fn acceptable(doc: &MailboxFile, letter_ids: &[String], reply: &str) -> bool {
    let echoes = letter_ids
        .iter()
        .filter_map(|id| doc.meta.get(id)?.instruction.as_ref()?["instructions"].as_str())
        .map(str::trim)
        .any(|private| !private.is_empty() && reply.contains(private));
    !echoes && super::usable_reply(reply).is_some()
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
    let first = letters.iter().find(|l| letter_ids.contains(&l.id));
    // A task's work is handed in by its line at the turn's end, which did not live to do it. Of a turn of
    // another computer its own line alone can.
    let here = normalize_machine(binding.machine_id.as_deref()).is_none();
    if let Some(task) = first.and_then(super::work_task).filter(|_| here) {
        let input = json!({ "agent": recipient, "taskId": task });
        let done = call(&state.hand_ins, recipient, input).await;
        let told = done.as_ref().map(|d| &d["handIn"]);
        if let Some(hand_in) = told.filter(|h| h.is_object()) {
            doc.keep_hand_in(letter_ids, hand_in);
        }
    }
    let line = first.map_or(Seat::Talk, line_of);
    let claim_id = new_claim_id()?;
    *doc.place(line) = Some(ActiveLease {
        claim_id: claim_id.clone(),
        holder: "recover".into(),
        letter_ids: letter_ids.to_vec(),
        binding,
        scope,
        claimed_at_ms: now,
        expires_at_ms: u64::MAX,
        pause_epoch: None,
        parked_response: None,
        accepted: false,
    });
    settle_complete(state, recipient, doc, &claim_id, reply, now).await?;
    Ok(())
}
