//! The mailbox as other slices see it (`contract/operations.json`).

use super::*;
use app_core::access::Principal;
use app_platform::words::said_from;
use app_platform::{documents::crew_actor, operations::OperationError, work::written_machine};
use std::collections::HashSet;

pub(in super::super) fn operation(
    who: &Principal,
    op: &str,
    input: &Value,
) -> Result<Value, OperationError> {
    on_own_thread(&shared(), who, op, input)
}

/// Operations are synchronous and called from anywhere, an async task under the caller's own lock included:
/// the mailbox, which is not, runs on a thread and runtime of its own.
pub(super) fn on_own_thread(
    state: &InboxState,
    who: &Principal,
    op: &str,
    input: &Value,
) -> Result<Value, OperationError> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| OperationError::Internal)?
                    .block_on(run(state, who, op, input))
            })
            .join()
            .unwrap_or(Err(OperationError::Internal))
    })
}

pub(super) async fn run(
    state: &InboxState,
    who: &Principal,
    op: &str,
    input: &Value,
) -> Result<Value, OperationError> {
    // The duty engineer works as the person, a timer as its service account.
    let sender = crew_actor(who).unwrap_or("operations");
    let field = |name: &'static str, ok: fn(&str) -> bool| {
        input[name]
            .as_str()
            .filter(|v| ok(v))
            .ok_or(OperationError::Invalid(name))
    };
    let request = |id: &str| id.len() <= 80 && valid_request_token(id);
    match op {
        "send" => {
            let agent = field("agent", valid_agent_id)?;
            let id = input["id"]
                .as_str()
                .filter(|id| request(id))
                .ok_or(OperationError::Invalid("id"))?;
            let text = field("text", |t| !t.trim().is_empty())?;
            let task = &input["task"];
            let task = if task.is_null() {
                None
            } else {
                let responsible = &task["responsible"];
                let id = task["id"].as_str().filter(|id| request(id));
                let turn = task["turn"].as_str().filter(|t| *t == "work");
                let (Some(id), Some(turn)) = (id, turn) else {
                    return Err(OperationError::Invalid("task"));
                };
                Some(json!({ "id": id, "turn": turn, "responsible": responsible }))
            };
            // A task changed while its letter waits: the letter says what the task says now.
            if let Some(task) = &task {
                retext(state, agent, id, text).await?;
                // Asked anew under another number, it is one turn still: the letter under the old one goes, also one whose
                // turn began and was cut off.
                let scope = format!("task:{}", task["id"].as_str().unwrap_or_default());
                take_back(state, agent, |m| {
                    m.sender_id == sender && m.scope == scope && m.request_id != id
                })
                .await?;
            }
            send(state, sender, agent, id, text, task).await?;
            Ok(answers(state, sender, agent, &[id]).await?.remove(0))
        }
        "answer" => {
            let agent = field("agent", valid_agent_id)?;
            let ids = input["requestIds"]
                .as_array()
                .and_then(|ids| {
                    ids.iter()
                        .map(|id| id.as_str().filter(|id| valid_request_token(id)))
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or(OperationError::Invalid("requestIds"))?;
            Ok(json!({ "answers": answers(state, sender, agent, &ids).await? }))
        }
        "tell" => {
            let agent = field("agent", valid_agent_id)?;
            let person = field("person", valid_agent_id)?;
            let id = input["id"]
                .as_str()
                .filter(|id| request(id))
                .ok_or(OperationError::Invalid("id"))?;
            let text = field("text", |t| {
                !t.trim().is_empty() && !has_disallowed_control(t)
            })?;
            to_person(state, agent, person, id, text).await?;
            Ok(json!({}))
        }
        "waiting" => waiting(state).await,
        // Asked as the person: the platform names them and says whether they own the project.
        "reach" => {
            let crew = (state.seats)().ok_or(OperationError::Internal)?;
            let officer = state.officer();
            let mut agents = Vec::new();
            let mut orchestrator = None;
            // Asked about one agent, only that one is looked at: the others' mailboxes stay closed.
            let only = input["agent"].as_str();
            let aboard = |m: &&Value| {
                m["kind"] == "agent"
                    && m["excluded"].is_null()
                    && only.is_none_or(|id| m["id"] == id)
            };
            for member in crew.members.iter().filter(aboard) {
                let Some(id) = member["id"].as_str() else {
                    continue;
                };
                // A box that cannot be read fails the whole answer: it is not a no.
                if (state.excluded)(&who.id)
                    || !super::read::allows(state, who, id).await.map_err(failed)?
                {
                    continue;
                }
                if officer.as_deref() == Some(id) {
                    orchestrator = Some(id);
                }
                agents.push(json!({ "id": id, "name": member["name"].as_str().unwrap_or(id) }));
            }
            Ok(json!({ "agents": agents, "orchestrator": orchestrator }))
        }
        "withdraw" => {
            let agent = field("agent", valid_agent_id)?;
            let ids = input["ids"]
                .as_array()
                .and_then(|ids| ids.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                .ok_or(OperationError::Invalid("ids"))?;
            let theirs =
                |m: &LetterMeta| m.sender_id == sender && ids.contains(&m.request_id.as_str());
            Ok(json!({ "withdrawn": take_back(state, agent, theirs).await? }))
        }
        "drop" => {
            let agent = field("agent", valid_agent_id)?;
            let id = field("id", valid_request_token)?;
            Ok(json!({ "dropped": drop_waiting(state, agent, id).await? }))
        }
        "taken" => {
            let agent = field("agent", valid_agent_id)?;
            let id = field("id", valid_request_token)?;
            Ok(json!({ "taken": taken(state, sender, agent, id).await? }))
        }
        "note" => {
            let id = input["id"]
                .as_str()
                .filter(|id| request(id))
                .ok_or(OperationError::Invalid("id"))?;
            let text = field("text", |t| {
                !t.trim().is_empty() && t.len() <= 16 * 1024 && !has_disallowed_control(t)
            })?;
            let locale = (state.seats)().and_then(|crew| crew.locale);
            let name = name_of(sender, locale.as_deref());
            groups::note(state, sender, &name, id, text.trim())
                .await
                .map_err(failed)?;
            Ok(json!({}))
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// F102: what an agent writes to a person with `direct`: a message of its own in their chat, unread and carried
/// to Telegram and Slack as any other. No model is called; the same id again puts none.
pub(super) async fn to_person(
    state: &InboxState,
    agent: &str,
    person: &str,
    id: &str,
    text: &str,
) -> Result<(), OperationError> {
    let (binding, _) = bound_now(state, agent)?;
    let name = (state.seats)()
        .and_then(|crew| {
            let row = crew.members.into_iter().find(|m| m["id"] == person)?;
            Some(row["name"].as_str()?.to_owned())
        })
        .ok_or(OperationError::Invalid("person"))?;
    let _guard = state.locks.lock(agent).await.map_err(failed)?;
    let mut doc = state.load_doc(agent).await.map_err(failed)?;
    if doc.meta.values().any(|meta| meta.request_id == id) {
        return Ok(());
    }
    let from = Party {
        kind: "person".into(),
        id: person.to_owned(),
        name,
        role: None,
        department: None,
    };
    let like = serde_json::from_value(json!({
        "requestId": id,
        "senderId": person,
        "source": "captain",
        "scope": format!("direct:{person}"),
        "binding": binding,
        "deliveryState": DeliveryState::Completed,
    }))
    .map_err(|_| OperationError::Internal)?;
    super::groups::turn::speak(&mut doc, id.to_owned(), from, like, text, state.now())
        .ok_or(OperationError::Internal)?;
    state.save_doc(agent, doc).await.map_err(failed)
}

async fn retext(
    state: &InboxState,
    agent: &str,
    id: &str,
    text: &str,
) -> Result<(), OperationError> {
    let _guard = state.locks.lock(agent).await.map_err(failed)?;
    let mut doc = state.load_doc(agent).await.map_err(failed)?;
    let mut mailbox = doc.load_mailbox().map_err(failed)?;
    // A turn that may have begun is asked about by the words it was given.
    let taken = |letter: &str| {
        doc.meta.get(letter).is_some_and(|m| m.retry.check)
            || doc
                .leases()
                .any(|lease| lease.letter_ids.iter().any(|id| id == letter))
    };
    if !mailbox.retext(id, text, taken) {
        return Ok(());
    }
    doc.sync_mailbox(&mailbox);
    state.save_doc(agent, doc).await.map_err(failed)
}

fn failed(_: Failure) -> OperationError {
    OperationError::Internal
}

/// The subscription the crew gives the agent now, and the owner's language.
fn bound_now(state: &InboxState, agent: &str) -> Result<(Binding, Option<String>), OperationError> {
    let gone = OperationError::Invalid("agent");
    let crew = (state.seats)()
        .filter(|_| !state.is_excluded(agent))
        .ok_or(OperationError::Invalid("agent"))?;
    let member = crew.members.iter().find(|m| m["id"] == agent).ok_or(gone)?;
    let subscription = crew
        .subscriptions
        .iter()
        .find(|s| s["id"] == member["subscriptionId"])
        .ok_or(OperationError::Invalid("agent"))?;
    let text_of = |v: &Value| v.as_str().map(str::to_owned);
    let binding = Binding {
        subscription_id: text_of(&subscription["id"]).unwrap_or_default(),
        profile_id: text_of(&subscription["profileId"]),
        machine_id: written_machine(subscription, member),
    }
    .normalized()
    .map_err(failed)?;
    Ok((binding, crew.locale))
}

/// One letter on the subscription the crew gives the agent now; a repeat of the id puts none.
pub(super) async fn send(
    state: &InboxState,
    sender: &str,
    agent: &str,
    id: &str,
    text: &str,
    task: Option<Value>,
) -> Result<(), OperationError> {
    let (binding, locale) = bound_now(state, agent)?;
    let name = name_of(sender, locale.as_deref());
    let letter = Delivery {
        step: 0,
        origin: None,
        request: id.to_owned(),
        text: text.to_owned(),
        sender: Party {
            kind: "system".into(),
            name,
            id: sender.to_owned(),
            role: None,
            department: None,
        },
        source: "system".into(),
        scope: task
            .as_ref()
            .and_then(|task| task["id"].as_str())
            .map_or_else(|| format!("system:{sender}"), |task| format!("task:{task}")),
        binding,
        delivery_kind: DeliveryKind::Plain,
        has_override: false,
        instruction: None,
        task,
        once: true,
        owners_word: false,
    };
    match deliver(state, agent, letter).await {
        Ok(_) => Ok(()),
        Err((status, _)) if status == StatusCode::BAD_REQUEST => {
            Err(OperationError::Invalid("text"))
        }
        Err(error) => Err(failed(error)),
    }
}

impl InboxState {
    pub(super) async fn answers_owed(&self, agent: &str) -> Vec<Value> {
        let Ok(_guard) = self.locks.lock(agent).await else {
            return Vec::new();
        };
        self.load_doc(agent)
            .await
            .map_or_else(|_| Vec::new(), |doc| doc.answers_owed)
    }

    /// The crew has heard it; not saved, it is told again, which the crew takes once.
    pub(super) async fn answer_told(&self, agent: &str, answer: &Value) {
        let Ok(_guard) = self.locks.lock(agent).await else {
            return;
        };
        if let Ok(mut doc) = self.load_doc(agent).await {
            doc.answers_owed.retain(|owed| owed != answer);
            let _ = self.save_doc(agent, doc).await;
        }
    }

    /// Whether the box already holds a letter of this request id.
    pub(super) async fn has_letter(&self, agent: &str, id: &str) -> bool {
        let Ok(_guard) = self.locks.lock(agent).await else {
            return true;
        };
        self.load_doc(agent)
            .await
            .and_then(|doc| doc.load_mailbox())
            .map_or(true, |mailbox| mailbox.has_request(id))
    }

    /// One turn of the officer under its private instructions, on the subscription the crew gives them now.
    pub(super) async fn put_plan_letter(
        &self,
        agent: &str,
        id: &str,
        text: &str,
        instructions: &str,
    ) -> bool {
        let Ok((binding, _)) = bound_now(self, agent) else {
            return false;
        };
        let letter = Delivery {
            step: 0,
            origin: None,
            request: id.to_owned(),
            text: text.to_owned(),
            sender: Party {
                kind: "system".into(),
                name: name_of("crew", None),
                id: "crew".into(),
                role: None,
                department: None,
            },
            source: "plan".into(),
            scope: format!("plan:hire:{id}"),
            binding,
            delivery_kind: DeliveryKind::Plan,
            has_override: false,
            instruction: Some(json!({ "kind": "plan", "instructions": instructions })),
            task: None,
            once: true,
            owners_word: false,
        };
        deliver(self, agent, letter).await.is_ok()
    }
}

impl InboxState {
    /// A letter in the captain's own talk that only the officer reads: what did not come of their last answer.
    pub(super) async fn put_repair_letter(
        &self,
        agent: &str,
        captain: Party,
        id: &str,
        why: &str,
    ) -> bool {
        let Ok((binding, _)) = bound_now(self, agent) else {
            return false;
        };
        let letter = Delivery {
            step: 0,
            origin: None,
            request: id.to_owned(),
            text: "About your last answer.".to_owned(),
            scope: format!("direct:{}", captain.id),
            sender: captain,
            source: "captain".into(),
            binding,
            delivery_kind: DeliveryKind::Dialogue,
            has_override: true,
            instruction: Some(json!({ "kind": "dialogue", "instructions": why })),
            task: None,
            once: true,
            owners_word: false,
        };
        deliver(self, agent, letter).await.is_ok()
    }
}

/// The scope of the letters `directions/ship/routines` sends for a moment of one's own, as `world`.
pub(super) const WORLD: &str = "system:world";

pub(super) const SAID: &str = include_str!("../contract/said.json");

/// The sender's name in the owner's language.
fn name_of(sender: &str, locale: Option<&str>) -> String {
    let name = match sender {
        "schedules" => "Schedule",
        "world" => "World",
        "task-turns" => "Task",
        _ => "Duty engineer",
    };
    said_from(SAID, name, locale.unwrap_or_default(), &[])
}

/// What became of the sender's own letters, from one reading of the box.
async fn answers(
    state: &InboxState,
    sender: &str,
    agent: &str,
    requests: &[&str],
) -> Result<Vec<Value>, OperationError> {
    let _guard = state.locks.lock(agent).await.map_err(failed)?;
    let doc = state.load_doc(agent).await.map_err(failed)?;
    let now = state.now();
    Ok(requests
        .iter()
        .map(|request| answer(&doc, sender, request, now))
        .collect())
}

/// A letter waits (with the agent included), was answered, is gone (taken out unanswered), or is absent
/// (no such letter lies in the box).
fn answer(doc: &MailboxFile, sender: &str, request: &str, now: u64) -> Value {
    let found = doc
        .meta
        .iter()
        .find(|(_, m)| m.sender_id == sender && m.request_id == request);
    let Some((id, meta)) = found else {
        return json!({ "state": "absent" });
    };
    // Given up in the turn that finishes what this letter asked for, the letter is given up too.
    let asked = meta.awaits.is_some();
    let lost = asked.then(|| {
        doc.meta.iter().find(|(other, m)| {
            m.origin.as_ref() == Some(id)
                && doc.shown_state(other, m, now) == DeliveryState::Abandoned
        })
    });
    let (state, meta) = match lost.flatten() {
        Some((_, lost)) => (DeliveryState::Abandoned, lost),
        None if asked => (DeliveryState::Pending, meta),
        None => (doc.shown_state(id, meta, now), meta),
    };
    let (word, said) = match state {
        DeliveryState::Completed => (
            "completed",
            [
                ("text", meta.response_text.clone().map(Value::from)),
                ("handIn", meta.hand_in.clone()),
            ],
        ),
        DeliveryState::Abandoned => (
            "gone",
            [
                ("reason", meta.error_code.clone().map(Value::from)),
                ("handIn", None),
            ],
        ),
        _ => (
            "waiting",
            [
                (
                    "reason",
                    meta.error_code
                        .clone()
                        .filter(|why| off_tab_worker::COPY_WAITS.contains(&why.as_str()))
                        .map(Value::from),
                ),
                ("handIn", None),
            ],
        ),
    };
    let mut out = json!({ "state": word });
    for (key, value) in said {
        if let Some(value) = value {
            out[key] = value;
        }
    }
    out
}

async fn waiting(state: &InboxState) -> Result<Value, OperationError> {
    let mut letters = Vec::new();
    for agent in read::recipients(state).await.map_err(failed)? {
        if state.is_excluded(&agent) {
            continue;
        }
        let _guard = state.locks.lock(&agent).await.map_err(failed)?;
        let doc = state.load_doc(&agent).await.map_err(failed)?;
        if doc.waiting_owner_action.is_some() {
            continue;
        }
        let now = state.now();
        for letter in doc.load_mailbox().map_err(failed)?.chronological_letters() {
            let Some(meta) = doc.meta.get(&letter.id) else {
                continue;
            };
            let shown = doc.shown_state(&letter.id, meta, now);
            if doc.of_the_world(&letter.id)
                || matches!(shown, DeliveryState::Completed | DeliveryState::Abandoned)
            {
                continue;
            }
            letters.push(json!({
                "agent": agent,
                "id": letter.id,
                "sender": meta.sender_id,
                "sinceMs": read::received_ms(&letter.received_at).unwrap_or(0),
                "busy": shown == DeliveryState::Claimed,
            }));
        }
    }
    Ok(json!({ "letters": letters }))
}

/// The sender has kept the answer of its letter: only the receipt stays (id, state, time), so the same id
/// puts no second letter.
async fn taken(
    state: &InboxState,
    sender: &str,
    agent: &str,
    request: &str,
) -> Result<bool, OperationError> {
    let _guard = state.locks.lock(agent).await.map_err(failed)?;
    let mut doc = state.load_doc(agent).await.map_err(failed)?;
    let Some(meta) = doc.meta.values_mut().find(|m| {
        m.sender_id == sender
            && m.request_id == request
            && m.delivery_state == DeliveryState::Completed
    }) else {
        return Ok(false);
    };
    meta.response_text = None;
    meta.hand_in = None;
    state.save_doc(agent, doc).await.map_err(failed)?;
    Ok(true)
}

/// The sender takes its own waiting letters back: they leave the box whole, so the same id may be sent again.
async fn take_back(
    state: &InboxState,
    agent: &str,
    theirs: impl Fn(&LetterMeta) -> bool,
) -> Result<usize, OperationError> {
    let _guard = state.locks.lock(agent).await.map_err(failed)?;
    let mut doc = state.load_doc(agent).await.map_err(failed)?;
    let now = state.now();
    doc.transition_expired_lease(now, state.current_pause_epoch());
    let ids: HashSet<String> = doc
        .meta
        .iter()
        // One whose turn is out stays: taken back, its id could never be asked again.
        .filter(|(id, m)| theirs(m) && doc.shown_state(id, m, now) == DeliveryState::Pending)
        .filter(|(id, _)| !doc.out(id))
        .map(|(id, _)| id.clone())
        .collect();
    if ids.is_empty() {
        return Ok(0);
    }
    let mut mailbox = doc.load_mailbox().map_err(failed)?;
    mailbox.remove(&ids);
    doc.meta.retain(|id, _| !ids.contains(id));
    doc.forget_records();
    doc.sync_mailbox(&mailbox);
    state.save_doc(agent, doc).await.map_err(failed)?;
    Ok(ids.len())
}

async fn drop_waiting(state: &InboxState, agent: &str, id: &str) -> Result<bool, OperationError> {
    let _guard = state.locks.lock(agent).await.map_err(failed)?;
    let mut doc = state.load_doc(agent).await.map_err(failed)?;
    let now = state.now();
    doc.transition_expired_lease(now, state.current_pause_epoch());
    let waits = doc.waiting_owner_action.is_none()
        && doc
            .meta
            .get(id)
            .is_some_and(|m| doc.shown_state(id, m, now) == DeliveryState::Pending);
    if waits {
        let mut mailbox = doc.load_mailbox().map_err(failed)?;
        close(&mut doc, &mut mailbox, &[id.to_owned()], now, None).map_err(failed)?;
        state.save_doc(agent, doc).await.map_err(failed)?;
    }
    drop(_guard);
    if waits {
        // Here and now: this runtime ends with the operation, what is spawned on it never runs.
        groups::turn::bounce(state, agent).await;
    }
    Ok(waits)
}
