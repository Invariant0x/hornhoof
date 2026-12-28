//! F72: deliver pending mail under the same lease as a browser turn.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use app_platform::documents::CrewSnapshot;
use app_platform::work::{
    AgentBinding, ChatRole, ChatTurn, DeliveryError, Dispatch, Line, TaskReply,
};
use axum::{Json, http::StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::core_turn;
use super::groups::LOUNGE;
use super::off_tab::{self, OffTabRuntime, Seat};
use super::{
    Binding, ClaimMode, ClaimedBatch, DeliveryKind, InboxState, Letter, LetterMeta, claim_inner,
    complete_inner, fail_inner, give_up, keep_hand_in, public_history_for,
};

use super::hire_step;

const MAX_REQUEST_ID_LEN: usize = 80;

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub(in super::super) trait OffTabRunner: Send + Sync + 'static {
    fn current_binding<'a>(&'a self, agent_id: &'a str) -> BoxFuture<'a, Option<Binding>>;
    #[allow(clippy::too_many_arguments)]
    fn deliver<'a>(
        &'a self,
        agent_id: &'a str,
        binding: &'a Binding,
        text: &'a str,
        history: &'a [ChatTurn],
        request_id: &'a str,
        context: &'a str,
        line: Line<'a>,
    ) -> BoxFuture<'a, Result<TaskReply, DeliveryError>>;
}

pub(in super::super) struct DispatchRunner {
    worker: Dispatch,
}

impl DispatchRunner {
    pub(in super::super) fn new(worker: Dispatch) -> Self {
        Self { worker }
    }
}

pub(super) fn normalize_machine(machine: Option<&str>) -> Option<&str> {
    machine.filter(|m| !m.is_empty() && *m != "local")
}

pub(super) fn bindings_match(a: &Binding, b: &Binding) -> bool {
    a.subscription_id == b.subscription_id
        && a.profile_id == b.profile_id
        && normalize_machine(a.machine_id.as_deref()) == normalize_machine(b.machine_id.as_deref())
}

pub(super) fn binding_from_agent(bound: &AgentBinding) -> Binding {
    Binding {
        subscription_id: bound.subscription_id.clone(),
        profile_id: Some(bound.profile_id.clone()),
        machine_id: bound.machine_id.clone(),
    }
}

/// What the crew as the platform sees it now runs the agent on; the computer is the one of `kept`.
pub(super) fn current_binding(
    crew: Option<&CrewSnapshot>,
    agent_id: &str,
    kept: &Binding,
) -> Option<Binding> {
    let crew = crew?;
    let member = crew.members.iter().find(|m| m["id"] == agent_id)?;
    // `boundSubscriptionId` is there only on a reserve, as the platform reads it too.
    let bound = member
        .get("boundSubscriptionId")
        .filter(|id| id.is_string());
    let id = bound.unwrap_or(&member["subscriptionId"]);
    let sub = crew.subscriptions.iter().find(|s| s["id"] == *id)?;
    Some(Binding {
        subscription_id: sub["id"].as_str()?.to_owned(),
        profile_id: sub["profileId"].as_str().map(str::to_owned),
        machine_id: kept.machine_id.clone(),
    })
}

/// Whether the crew runs the agent on this binding.
pub(super) fn crew_runs(crew: Option<&CrewSnapshot>, agent_id: &str, binding: &Binding) -> bool {
    current_binding(crew, agent_id, binding).as_ref() == Some(binding)
}

/// F45: a letter for an agent is kept under the binding the crew bound it to
/// (`boundSubscriptionId`, as `bound_agent` answers), so the queue does not split when the crew moves it.
pub(super) fn as_bound(crew: Option<&CrewSnapshot>, agent_id: &str, binding: Binding) -> Binding {
    let bound = crew.and_then(|crew| {
        let member = crew.members.iter().find(|m| {
            m["id"] == agent_id && m["subscriptionId"] == binding.subscription_id.as_str()
        })?;
        let sub = crew
            .subscriptions
            .iter()
            .find(|s| s["id"] == member["boundSubscriptionId"])?;
        Some((sub["id"].as_str()?, sub["profileId"].as_str()?))
    });
    match bound {
        Some((id, profile)) => Binding {
            subscription_id: id.to_owned(),
            profile_id: Some(profile.to_owned()),
            machine_id: binding.machine_id,
        },
        None => binding,
    }
}

impl OffTabRunner for DispatchRunner {
    fn current_binding<'a>(&'a self, agent_id: &'a str) -> BoxFuture<'a, Option<Binding>> {
        Box::pin(async move {
            self.worker
                .bound_agent(agent_id)
                .ok()
                .flatten()
                .as_ref()
                .map(binding_from_agent)
        })
    }

    fn deliver<'a>(
        &'a self,
        agent_id: &'a str,
        binding: &'a Binding,
        text: &'a str,
        history: &'a [ChatTurn],
        request_id: &'a str,
        context: &'a str,
        line: Line<'a>,
    ) -> BoxFuture<'a, Result<TaskReply, DeliveryError>> {
        Box::pin(async move {
            let bound = self
                .worker
                .bound_agent(agent_id)
                .map_err(DeliveryError::Status)?
                .ok_or(DeliveryError::Status(StatusCode::CONFLICT))?;
            if !bindings_match(binding, &binding_from_agent(&bound)) {
                return Err(DeliveryError::Status(StatusCode::CONFLICT));
            }
            let binding = &bound.binding;
            self.worker
                .deliver(agent_id, binding, text, history, request_id, context, line)
                .await
        })
    }
}

struct RunGuard {
    runtime: Arc<OffTabRuntime>,
    agent_id: String,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.runtime.finish(&self.agent_id);
    }
}

/// A private instruction must be the one saved for this particular kind of turn.
fn instructions(kind: DeliveryKind, saved: &Value) -> Option<&str> {
    let expected = match kind {
        DeliveryKind::Plan => "plan",
        DeliveryKind::Schedule => "schedule",
        DeliveryKind::Action => "action",
        DeliveryKind::Dialogue => "dialogue",
        _ => return None,
    };
    if saved["kind"] != expected {
        return None;
    }
    saved["instructions"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Do not race a client that holds the only copy of a complete prompt. Its visible
/// label alone can never stand in for a command, meeting, greeting or structured call.
pub(super) fn can_deliver(meta: &LetterMeta, letter: &Letter) -> bool {
    let kind = meta.effective_kind();
    if let Some(saved) = &meta.instruction {
        return instructions(kind, saved).is_some();
    }
    meta.is_plain()
        || (kind == DeliveryKind::Command
            && !meta.has_override
            && meta.source == "system"
            && letter.sender.kind == "system")
}

/// The key of the letters that go together, whatever their order: `batch-<sha256(sorted ids joined by '\n')>` capped to 80 chars.
pub(super) fn batch_request_id(request_ids: &[&str]) -> String {
    if request_ids.len() == 1 {
        return request_ids[0].to_owned();
    }
    let mut ids = request_ids.to_vec();
    ids.sort_unstable();
    let hex = app_platform::ports::linking::hex(&Sha256::digest(ids.join("\n").as_bytes()));
    let mut out = format!("batch-{hex}");
    out.truncate(MAX_REQUEST_ID_LEN);
    out
}

fn owner_action_reason_code(kind: Option<&str>) -> &'static str {
    match kind {
        Some("trust") => "owner_action_trust",
        Some("login") => "owner_action_login",
        Some("terms") => "owner_action_terms",
        _ => "owner_action_required",
    }
}

/// Holds one answer or letter of hiring in the running set while a round works on it. A round may wait long for
/// a computer just switched off: the next one leaves that item alone and goes on with the others.
fn hold_hiring(state: &InboxState, item: &str) -> Option<RunGuard> {
    let agent_id = format!("hiring:{item}");
    state.off_tab.try_start(&agent_id).then(|| RunGuard {
        runtime: Arc::clone(&state.off_tab),
        agent_id,
    })
}

/// A start that cannot pass as things stand goes back to the officer with the reason, once per reason, in the
/// talk of whoever said yes. It stays owed: what they mend is picked up by the next try.
async fn tell_stuck(state: &InboxState, officer: &str, owed: &Value, why: &str) {
    let Ok(captain) = serde_json::from_value::<super::Party>(owed["captain"].clone()) else {
        return;
    };
    let request = owed["requestId"].as_str().unwrap_or_default();
    let mark = format!("{:x}", Sha256::digest(format!("{request} {why}")));
    let id = format!("{}{}", super::REPAIR, &mark[..32]);
    let why = format!("The start the captain approved cannot finish: {why}.");
    if !state.has_letter(officer, &id).await
        && !state.put_repair_letter(officer, captain, &id, &why).await
    {
        eprintln!("[inbox] the officer could not be told why the start cannot finish");
    }
}

/// How long a start may fail without saying why before the captain hears of it.
const START_SILENT_MS: u64 = 600_000;

/// Tells the crew the officers' kept answers, then writes into their box, once, the letter that configures
/// each hire of the crew's queue. Neither needs a tab.
pub(in super::super) async fn hire_round(state: InboxState) {
    if state.is_paused() {
        return;
    }
    // Only the first officer's answers order or configure a hire.
    let Some(officer) = state.officer() else {
        return;
    };
    // What the captain approved is owed by the box it was said in, whoever is the first officer by now; the
    // crew itself takes no hire order of a former one.
    let mut owed = Vec::new();
    for holder in state.off_tab.owing(&state).await {
        for answer in state.answers_owed(&holder).await {
            owed.push((holder.clone(), answer));
        }
    }
    // A start approved with the officer of now takes the place of one an earlier officer still owes.
    let replaced = owed
        .iter()
        .any(|(holder, answer)| *holder == officer && answer["do"] == "approve");
    for (holder, answer) in owed {
        if replaced && holder != officer && answer["do"] == "approve" {
            state.answer_told(&holder, &answer).await;
            continue;
        }
        let request = answer["requestId"].as_str().unwrap_or_default();
        let Some(_held) = hold_hiring(&state, request) else {
            continue;
        };
        if state.off_tab.in_cooldown(request) {
            continue;
        }
        let done = hire_step(&state, answer.clone()).await;
        if let Some(why) = done["refused"].as_str() {
            tell_stuck(&state, &officer, &answer, why).await;
            state.off_tab.set_cooldown(request);
        } else if done.is_null() {
            // Only a start waits for so long: it is the answer that says what to approve.
            let pause = state.current_pause_epoch();
            if answer["do"] == "approve"
                && state.now()
                    >= state.off_tab.silent_since(request, pause, state.now()) + START_SILENT_MS
            {
                let why =
                    "it has failed for ten minutes without a reason, and is still being tried";
                tell_stuck(&state, &officer, &answer, why).await;
            }
            state.off_tab.set_cooldown(request);
        } else {
            state.answer_told(&holder, &answer).await;
        }
    }
    let due = hire_step(&state, json!({ "do": "due" })).await;
    for id in due["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let Some(_held) = hold_hiring(&state, id) else {
            continue;
        };
        if state.off_tab.in_cooldown(id) || state.has_letter(&officer, id).await {
            continue;
        }
        let letter = hire_step(&state, json!({ "do": "letter", "id": id })).await;
        let written = match (letter["text"].as_str(), letter["instructions"].as_str()) {
            (Some(text), Some(instructions)) if letter["id"] == id => {
                state
                    .put_plan_letter(&officer, id, text, instructions)
                    .await
            }
            _ => false,
        };
        // The models may not be told yet: ask again in a while, never at once.
        if !written {
            state.off_tab.set_cooldown(id);
        }
    }
}

/// Delivers the waiting letters: every `every`, and at once when a letter is taken.
pub(in super::super) async fn run(
    state: InboxState,
    runner: Arc<dyn OffTabRunner>,
    every: std::time::Duration,
) {
    let mut ticker = tokio::time::interval(every);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let tick = tokio::select! {
            _ = ticker.tick() => true,
            () = state.off_tab.arrived.notified() => false,
        };
        let _ = tick_once(&state, Arc::clone(&runner)).await;
        // Beside the loop: asking a client for its models takes seconds.
        if tick {
            tokio::spawn(hire_round(state.clone()));
        }
    }
}

/// One worker per agent, with the existing mailbox lease for both ordinary and lounge requests.
pub(in super::super) async fn tick_once(
    state: &InboxState,
    runner: Arc<dyn OffTabRunner>,
) -> Vec<tokio::task::JoinHandle<()>> {
    if state.is_paused() {
        return Vec::new();
    }
    let mut handles = Vec::new();
    for (of, agent_id) in state.off_tab.waiting(state).await {
        // Who asked one that left the crew hears of it.
        if state.is_excluded(&agent_id) {
            super::groups::turn::bounce(state, &agent_id).await;
            continue;
        }
        let seat = off_tab::seat(&agent_id, of);
        if state.off_tab.is_running(&seat) || state.off_tab.in_cooldown(&seat) {
            continue;
        }
        if !state.off_tab.try_start(&seat) {
            continue;
        }
        handles.push(tokio::spawn(process_agent(
            state.clone(),
            Arc::clone(&runner),
            agent_id,
            of,
        )));
    }
    handles
}

async fn process_agent(
    state: InboxState,
    runner: Arc<dyn OffTabRunner>,
    agent_id: String,
    of: Seat,
) {
    let seat = off_tab::seat(&agent_id, of);
    let _guard = RunGuard {
        runtime: Arc::clone(&state.off_tab),
        agent_id: seat.clone(),
    };
    if state.is_paused() || state.is_excluded(&agent_id) {
        return;
    }
    let Some(current) = runner.current_binding(&agent_id).await else {
        return;
    };
    if current.subscription_id.trim().is_empty()
        || current
            .profile_id
            .as_deref()
            .is_none_or(|id| id.trim().is_empty())
    {
        return;
    }
    let stamp = state.stamp(&agent_id, &current);
    if state.off_tab.too_early(&seat, state.now(), &stamp) {
        return;
    }
    let Ok(Some(batch)) = claim_inner(&state, &agent_id, current, ClaimMode::Worker(of)).await
    else {
        return;
    };
    let ctx = BatchCtx {
        state: &state,
        agent_id: &agent_id,
        batch: &batch,
    };
    let generation = state.current_pause_epoch();
    let private = batch
        .letters
        .first()
        .and_then(|l| instructions(l.delivery_kind, l.instruction.as_ref()?));
    let context = super::groups::turn::context(&state, &agent_id, &batch).await;
    let writer = super::writer_note(&state, &agent_id, &batch).await;
    let context = [private, batch.note, writer.as_deref(), context.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n\n");
    let history = match batch.one_person().filter(|_| batch.scope != LOUNGE) {
        Some(person) => public_history_for(&state, &agent_id, person, &batch.scope).await,
        None => Vec::new(),
    };
    let text = batch.message();
    if state.paused_since(generation) || state.is_excluded(&agent_id) {
        ctx.fail(
            "The work was interrupted before sending",
            Some("cancelled_before_send"),
            false,
        )
        .await;
        return;
    }
    if batch.core {
        let message = match context.is_empty() {
            true => text.clone(),
            false => format!("{context}\n\n{text}"),
        };
        let history: Vec<Value> = history
            .iter()
            .map(|t| {
                let role = match t.role {
                    ChatRole::User => "user",
                    ChatRole::Assistant => "assistant",
                };
                json!({ "role": role, "text": t.text })
            })
            .collect();
        let task = batch.task.as_deref();
        let claim = &batch.claim_id;
        let sent = core_turn::send(&state, &agent_id, claim, task, message, json!(history));
        if let Err(error) = sent.await {
            ctx.settle(Err(error)).await;
        }
        return;
    }
    let outcome = runner
        .deliver(
            &agent_id,
            &batch.binding,
            &text,
            &history,
            &batch.request_id,
            &context,
            match (batch.line, batch.task.as_deref()) {
                (Seat::Work, Some(task)) => Line::Task(task),
                (Seat::Crew, _) => Line::Crew,
                _ => Line::Talk,
            },
        )
        .await;
    if outcome.as_ref().is_ok_and(|reply| {
        private.is_some_and(|s| reply.text.contains(s))
            || (!context.is_empty()
                && reply
                    .text
                    .contains(&app_core::standing::sift(&context, |_| true)))
    }) {
        ctx.fail("The answer repeats a service instruction", None, true)
            .await;
        return;
    }
    ctx.settle(outcome).await;
}

/// Why a task's copy cannot be had while the repository or its key is put right: the letter waits for it.
pub(super) const COPY_WAITS: [&str; 8] = [
    "storage",
    "copies_unavailable",
    "copy_key",
    "copy_not_found",
    "copy_branch",
    "copy_silent",
    "invalid_url",
    "too_large",
];

struct BatchCtx<'a> {
    state: &'a InboxState,
    agent_id: &'a str,
    batch: &'a ClaimedBatch,
}

impl BatchCtx<'_> {
    fn cool(&self) {
        let seat = off_tab::seat(self.agent_id, self.batch.line);
        self.state.off_tab.set_cooldown(&seat);
    }

    async fn fail(&self, msg: &str, code: Option<&str>, ambiguous: bool) {
        // The record keeps only the code once the letter is back in the queue; the letter's text is not told.
        eprintln!(
            "inbox: a turn of {} failed ({}): {msg}",
            self.agent_id,
            code.unwrap_or("-")
        );
        let _ = fail_inner(
            self.state,
            self.agent_id,
            &self.batch.claim_id,
            Some(msg),
            code,
            ambiguous,
        )
        .await;
    }

    async fn settle(&self, res: Result<TaskReply, DeliveryError>) {
        match res {
            Ok(reply) => self.settle_reply(reply).await,
            Err(DeliveryError::Interrupted) => {
                self.fail(
                    "The turn was interrupted after sending. The result is unknown.",
                    Some("interrupted"),
                    true,
                )
                .await;
            }
            Err(DeliveryError::Lost) => {
                self.fail(
                    "The turn was cut off by a restart. The result is unknown.",
                    Some("outcome_unknown"),
                    true,
                )
                .await;
            }
            Err(DeliveryError::OwnerAction(kind)) => {
                self.cool();
                let code = owner_action_reason_code(kind.as_deref());
                // The kind is told only here: every unknown one has the same code.
                let kind = kind.as_deref().unwrap_or("unsaid");
                let said = format!("owner_action_required: {kind}");
                self.fail(&said, Some(code), false).await;
            }
            // Nothing was asked, and whoever puts the repository right is told: it goes out by itself then.
            Err(DeliveryError::Refused(why))
                if self.batch.task.is_some() && COPY_WAITS.contains(&why.as_str()) =>
            {
                // The line is not cooled: this letter is out of the way until its time, and the others go.
                self.fail(
                    "The copy is unavailable. The message stays in the queue.",
                    Some(&why),
                    false,
                )
                .await;
            }
            // A task's turn that says why it did not start is a failed turn of the task, which its board counts.
            Err(DeliveryError::Refused(why))
                if self.batch.task.is_some() && !app_platform::activity::leaving() =>
            {
                self.cool();
                let claim = &self.batch.claim_id;
                let _ = give_up(self.state, self.agent_id, claim, &why).await;
            }
            Err(DeliveryError::Status(StatusCode::SERVICE_UNAVAILABLE | StatusCode::LOCKED)) => {
                self.fail(
                    "Work is paused. The message stays in the queue.",
                    Some("paused"),
                    false,
                )
                .await;
            }
            // The line is at another turn: nothing was asked. It is asked again in a moment, and not told in the
            // log, which would get a line every time for as long as that turn goes.
            Err(DeliveryError::Busy) => {
                let claim = &self.batch.claim_id;
                let _ =
                    fail_inner(self.state, self.agent_id, claim, None, Some("busy"), false).await;
            }
            // The computer is off or asleep and nothing was asked. The letters wait as they came, so the next
            // try takes all of them in one turn.
            Err(DeliveryError::Away) => {
                self.cool();
                let claim = &self.batch.claim_id;
                let _ =
                    fail_inner(self.state, self.agent_id, claim, None, Some("away"), false).await;
            }
            // Another conflict, or the chat refused the request: no model was asked.
            Err(DeliveryError::Refused(_) | DeliveryError::Status(StatusCode::CONFLICT)) => {
                self.cool();
                self.fail(
                    "The agent is still busy. The message stays in the queue.",
                    app_platform::activity::leaving().then_some("restarting"),
                    false,
                )
                .await;
            }
            // F45: refused at a limit before any model was asked, so it waits and goes out by itself.
            Err(DeliveryError::Status(StatusCode::TOO_MANY_REQUESTS)) => {
                self.cool();
                self.fail(
                    "The subscription limit is reached. The message stays in the queue.",
                    Some("limit"),
                    false,
                )
                .await;
            }
            // Too long to be sent: no model was asked, so no turn is lost.
            Err(DeliveryError::Status(StatusCode::PAYLOAD_TOO_LARGE)) => {
                self.cool();
                self.fail(
                    "The message is too long for a request",
                    Some("too_long"),
                    false,
                )
                .await;
            }
            Err(DeliveryError::Status(status)) => {
                let msg = format!("The agent's background turn failed ({})", status.as_u16());
                self.fail(&msg, Some("no_answer"), true).await;
            }
        }
    }

    async fn settle_reply(&self, reply: TaskReply) {
        let trimmed = reply.text.trim();
        if trimmed.is_empty() {
            self.fail(
                "The agent returned an empty answer",
                Some("empty_reply"),
                true,
            )
            .await;
            return;
        }
        if let Some(hand_in) = reply.hand_in {
            // Not kept, the answer still counts: the hand-in is also on the task itself.
            let _ = keep_hand_in(self.state, self.agent_id, &self.batch.claim_id, hand_in).await;
        }
        let done = complete_inner(
            self.state,
            self.agent_id,
            &self.batch.claim_id,
            trimmed,
            self.batch.binding.clone(),
        )
        .await;
        if let Err((status, Json(err))) = done
            && status != StatusCode::SERVICE_UNAVAILABLE
        {
            let msg = err
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Could not confirm the background answer");
            self.fail(msg, err.get("code").and_then(Value::as_str), true)
                .await;
        }
    }
}
