//! A turn of the core's program (`aicore`): the letter hands it over, one loop asks what changed. It is the
//! claim's lease with no term and the claim's id; of the program's record only "accepted" is kept.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::sync::Notify;
use tokio::task::{AbortHandle, JoinHandle, JoinSet};

use app_platform::aicore::{Aicore, Error, State, Turn, known_as, letter_turn};
use app_platform::documents::CrewSnapshot;
use app_platform::work::{DeliveryError, refused_turn};
use serde_json::{Value, json};

use super::{
    ActiveLease, Binding, CUT_NOTE, DeliveryState, InboxState, LetterMeta, MailboxFile, Seat,
    StatusCode, complete_inner, give_up, keep_hand_in, off_tab,
    off_tab_worker::{self, normalize_machine},
    recover, work_task,
};

/// The holder of a lease whose turn the program has.
pub(super) const HOLDER: &str = "core";
/// Turns of one kind are given up after this many.
const TRIES: u32 = 3;

#[derive(Clone)]
pub(super) struct Core {
    pub(super) kinds: &'static [&'static str],
    pub(super) program: Option<Arc<Aicore>>,
    /// The `declare` and `turn_ended` operations of `shared/providers` (a stand-in in tests).
    pub(super) providers: Providers,
    /// The `program` operation of `shared/machines`: the same things asked of another computer.
    pub(super) machines: Providers,
}

/// The program that runs the turns of one computer, and the computer: `None` is this one.
struct At {
    machine: Option<String>,
    program: Arc<Aicore>,
}

fn at(state: &InboxState, machine: Option<String>) -> Option<At> {
    let program = match &machine {
        None => state.core.program.clone()?,
        Some(machine) => {
            let (ask, machine) = (Arc::clone(&state.core.machines), machine.clone());
            let send = move |request| {
                let input = json!({ "machine": machine, "request": request });
                ask("program", "inbox", input).filter(|told| !told.is_null())
            };
            Arc::new(Aicore::elsewhere(Arc::new(send)).ok()?)
        }
    };
    Some(At { machine, program })
}

/// The computer a turn under `binding` runs on.
fn machine_of(binding: &Binding) -> Option<String> {
    normalize_machine(binding.machine_id.as_deref()).map(str::to_owned)
}

/// An operation of `shared/providers` asked as the agent; `None` when it could not be asked.
pub(super) type Providers = Arc<dyn Fn(&str, &str, Value) -> Option<Value> + Send + Sync>;

impl InboxState {
    pub(super) fn through_core(&self, subscription: &str) -> bool {
        let crew = (self.seats)();
        let kind = crew.as_ref().and_then(|crew| {
            let mut all = crew.subscriptions.iter();
            all.find(|s| s["id"] == subscription)?["provider"].as_str()
        });
        kind.is_some_and(|kind| {
            let mut moved = self.core.kinds.iter();
            moved.any(|moved| moved.eq_ignore_ascii_case(kind))
        })
    }
}

/// Asked of providers where the turn is, off the runtime's threads: it may read the disk, run Git or wait for
/// another computer.
async fn providers(
    state: &InboxState,
    at: &At,
    name: &'static str,
    recipient: &str,
    input: Value,
) -> Value {
    let (name, ask, input) = match &at.machine {
        None => (name, Arc::clone(&state.core.providers), input),
        Some(machine) => {
            let mut there = json!({ "machine": machine });
            there[name] = input;
            ("program", Arc::clone(&state.core.machines), there)
        }
    };
    let recipient = recipient.to_owned();
    tokio::task::spawn_blocking(move || ask(name, &recipient, input))
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// The program's own no: the person is told only that the letter waits, so the log says why.
fn told_refused(what: &str, of: &str, refused: String, why: &str) -> DeliveryError {
    eprintln!("inbox: the program refused {what} of {of}: {refused}: {why}");
    DeliveryError::Refused(refused)
}

/// What providers says the agent is, told to the program. `Err`: why the turn cannot be.
async fn declare(
    state: &InboxState,
    at: &At,
    recipient: &str,
    task: Option<&str>,
    claim: &str,
    letter: Option<(&str, Value)>,
) -> Result<Value, DeliveryError> {
    // A turn that goes on has no letter: providers keeps what stands in it.
    let (message, history) = letter.unzip();
    let input = json!({ "agent": recipient, "task": task, "turn": claim, "message": message, "history": history });
    let said = providers(state, at, "declare", recipient, input).await;
    let refused = &said["refused"];
    if refused.is_object() {
        let status = refused["status"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok());
        let status = status.and_then(|n| StatusCode::from_u16(n).ok());
        let status = status.unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
        return Err(refused_turn(status, &refused["body"]));
    }
    if !said["declared"].is_object() {
        return Err(DeliveryError::Status(StatusCode::SERVICE_UNAVAILABLE));
    }
    let agent = known_as(recipient, task);
    match at.program.put_agent(&agent, &said["declared"]).await {
        Ok(()) => Ok(said),
        Err(Error::Refused { refused, why }) => {
            Err(told_refused("an agent", &agent, refused, &why))
        }
        Err(Error::Unreached(_)) => Err(DeliveryError::Away),
    }
}

/// Hands the claimed letters to the program. `Ok`: the turn is out, or may be, and its lease stays.
pub(super) async fn send(
    state: &InboxState,
    recipient: &str,
    claim: &str,
    task: Option<&str>,
    message: String,
    history: Value,
) -> Result<(), DeliveryError> {
    let held = read(state, recipient, |doc| {
        let since = doc.memory.since;
        let held = |of: &Seat| doc.place(*of).as_ref().is_some_and(|l| l.claim_id == claim);
        let line = Seat::ALL.into_iter().find(held)?;
        let machine = machine_of(&doc.place(line).as_ref()?.binding);
        Some((since, line, machine))
    });
    let Some((generation, line, machine)) = held.await.flatten() else {
        return Ok(());
    };
    let Some(at) = at(state, machine) else {
        return Err(DeliveryError::Status(StatusCode::SERVICE_UNAVAILABLE));
    };
    let said = declare(
        state,
        &at,
        recipient,
        task,
        claim,
        Some((&message, history)),
    )
    .await;
    let said = match said {
        Ok(said) => said,
        Err(error) => {
            released(state, &at, recipient, task, claim).await;
            return Err(error);
        }
    };
    let turn = letter_turn(recipient, task, line == Seat::Crew, &said, generation);
    match at.program.put_turn(claim, &turn).await {
        Ok(_) => {
            accepted(state, recipient, claim).await;
            Ok(())
        }
        Err(Error::Refused { refused, why }) => {
            released(state, &at, recipient, task, claim).await;
            Err(told_refused("a turn", recipient, refused, &why))
        }
        // It may have been taken: the next round asks.
        Err(Error::Unreached(_)) => Ok(()),
    }
}

/// The box of `recipient`, held by its lock.
async fn open_box(
    state: &InboxState,
    recipient: &str,
) -> Option<(tokio::sync::OwnedMutexGuard<()>, MailboxFile)> {
    let guard = state.locks.lock(recipient).await.ok()?;
    Some((guard, state.load_doc(recipient).await.ok()?))
}

/// What `of` makes of the box of `recipient`. `None`: it could not be read.
async fn read<T>(
    state: &InboxState,
    recipient: &str,
    of: impl FnOnce(&mut MailboxFile) -> T,
) -> Option<T> {
    let (_guard, mut doc) = open_box(state, recipient).await?;
    Some(of(&mut doc))
}

/// Writes the box of `recipient` if `with` says it changed something. `false`: the box is not as it should be.
async fn change(
    state: &InboxState,
    recipient: &str,
    with: impl FnOnce(&mut MailboxFile) -> bool,
) -> bool {
    let Some((_guard, mut doc)) = open_box(state, recipient).await else {
        return false;
    };
    if !with(&mut doc) {
        return true;
    }
    let saved = state.save_doc(recipient, doc).await;
    if let Err((status, _)) = &saved {
        eprintln!("inbox: a turn of {recipient} was not written ({status})");
    }
    saved.is_ok()
}

/// Does `with` to each of these letters that is not closed yet.
fn each(doc: &mut MailboxFile, ids: &[String], mut with: impl FnMut(&mut LetterMeta)) {
    for id in ids {
        if let Some(m) = doc.meta.get_mut(id)
            && !matches!(
                m.delivery_state,
                DeliveryState::Completed | DeliveryState::Abandoned
            )
        {
            with(m);
        }
    }
}

async fn accepted(state: &InboxState, recipient: &str, claim: &str) -> bool {
    change(state, recipient, |doc| {
        doc.held_mut(claim).map(|l| l.accepted = true).is_some()
    })
    .await
}

/// The letters of the turn say where it stands: at work, or waiting with why and, when the ship is to act,
/// from when.
async fn mark(
    state: &InboxState,
    recipient: &str,
    claim: &str,
    delivery: DeliveryState,
    why: Option<&str>,
    said: Option<&str>,
    at_ms: Option<u64>,
) -> bool {
    change(state, recipient, |doc| {
        let Some(lease) = doc.held(claim).cloned() else {
            return false;
        };
        each(doc, &lease.letter_ids, |m| {
            m.delivery_state = delivery;
            m.error_code = why.map(str::to_owned);
            m.error_said = said.map(str::to_owned);
            m.retry.at_ms = at_ms;
        });
        // The same fact for the chat's page: it opens the way to connect the agent.
        let owner = why.filter(|code| code.starts_with("owner_action_"));
        doc.waiting_owner_action = owner.map(str::to_owned);
        true
    })
    .await
}

/// Waiting, with why, until the ship's next try.
async fn later(state: &InboxState, recipient: &str, claim: &str, why: Option<&str>) -> bool {
    let at = state.now().saturating_add(super::AGENT_PAUSE_MS);
    mark(
        state,
        recipient,
        claim,
        DeliveryState::Pending,
        why,
        None,
        Some(at),
    )
    .await
}

/// The turn is over and left nothing: its letters go back, to be claimed for a new one.
async fn requeue(state: &InboxState, recipient: &str, claim: &str, cut: bool) -> bool {
    change(state, recipient, |doc| {
        let Some(lease) = doc.held(claim).cloned() else {
            return false;
        };
        doc.drop_lease(claim);
        each(doc, &lease.letter_ids, |m| {
            m.delivery_state = DeliveryState::Pending;
            m.error_code = None;
            m.error_said = None;
            m.retry.at_ms = None;
            m.cut = cut;
        });
        doc.waiting_owner_action = None;
        true
    })
    .await
}

/// What the lease's letters are waiting for the ship to do, and since when it is due.
fn due(doc: &MailboxFile, lease: &ActiveLease) -> Option<u64> {
    doc.held(&lease.claim_id)?;
    let mut letters = lease.letter_ids.iter().filter_map(|id| doc.meta.get(id));
    letters.find_map(|m| m.retry.at_ms)
}

fn task_of(doc: &MailboxFile, letter_ids: &[String]) -> Option<String> {
    let letters = doc.load_mailbox().ok()?;
    let letters = letters.chronological_letters();
    let mut held = letters.iter().filter(|l| letter_ids.contains(&l.id));
    held.find_map(work_task).map(str::to_owned)
}

/// Providers is told how the turn ended: it cleans the words, hands a task's work in and lets its copy go,
/// unless the same turn is to go on (`again`).
async fn ended(
    state: &InboxState,
    at: &At,
    recipient: &str,
    task: Option<&str>,
    claim: &str,
    turn: &Turn,
    again: bool,
) -> Option<Value> {
    let input = json!({
        "agent": recipient, "task": task, "turn": claim, "n": (turn.n > 0).then_some(turn.n), "state": turn.state, "again": again,
        "why": turn.why, "said": turn.said, "text": turn.text, "usage": turn.usage, "until": turn.until,
    });
    let said = providers(state, at, "turn_ended", recipient, input).await;
    // Another computer that did not answer has not heard it, nor handed the work in: it is told again.
    (at.machine.is_none() || !said.is_null()).then_some(said)
}

/// A turn the program never took: providers lets go of what `declare` held for it.
async fn released(state: &InboxState, at: &At, recipient: &str, task: Option<&str>, claim: &str) {
    let turn = Turn {
        state: State::Stopped,
        ..Turn::default()
    };
    ended(state, at, recipient, task, claim, &turn, false).await;
}

/// What the letters of a waiting turn say of the program's `why`.
fn code_of(why: Option<&str>) -> Option<&'static str> {
    match why? {
        "limit" => Some("limit"),
        "sign_in" => Some("owner_action_login"),
        "person" => Some("owner_action_required"),
        _ => None,
    }
}

/// What the program says of an open turn, done to its letters. Said twice, it changes nothing.
/// `false`: it was not all written, and is to be heard again.
async fn apply(state: &InboxState, at: &At, open: &Open, turn: Turn) -> bool {
    let (recipient, lease) = (open.recipient.as_str(), &open.lease);
    let (claim, task) = (lease.claim_id.as_str(), open.task.as_deref());
    let why = turn.why.as_deref();
    let soon = state.now().saturating_add(super::AGENT_PAUSE_MS);
    let waiting = DeliveryState::Pending;
    match turn.state {
        State::Waiting => {
            // Still the program's turn: providers is not asked yet, so only what looks like a secret is hidden.
            let said = turn.said.as_deref();
            let said = said.map(|said| app_core::secrets::hide(said, "[private]"));
            let said = said.as_deref();
            mark(state, recipient, claim, waiting, code_of(why), said, None).await
        }
        State::Asked => {
            let asked = DeliveryState::Claimed;
            mark(state, recipient, claim, asked, None, None, None).await
        }
        State::Answered => {
            let done = ended(state, at, recipient, task, claim, &turn, false).await;
            let Some(done) = done else {
                return false;
            };
            answer(state, recipient, lease, &done).await
        }
        State::Failed | State::Cut => {
            // Already waiting for its time.
            if open.due_at.is_some() {
                return true;
            }
            // A limit passes by itself and a sign-in waits for the owner: neither uses the letter up.
            let over = !matches!(why, Some("limit" | "sign_in")) && turn.tries >= TRIES;
            let told = ended(state, at, recipient, task, claim, &turn, !over).await;
            let Some(told) = told else {
                return false;
            };
            let said = told["said"].as_str();
            if over {
                // The words stay with the letter that is given up.
                if said.is_some() && !mark(state, recipient, claim, waiting, None, said, None).await
                {
                    return false;
                }
                let why = why.unwrap_or("no_answer");
                return give_up(state, recipient, claim, why).await.is_ok();
            }
            // The loop sends it again when its time has come: a cut turn's at once.
            // The program tells a limit's reset in seconds.
            let until = turn.until.as_ref().and_then(Value::as_u64);
            let until = until.map(|seconds| seconds.saturating_mul(1000));
            let reset = until.unwrap_or(state.now().saturating_add(super::RETRY_MS));
            let (code, at) = match why {
                Some("limit" | "sign_in") => (code_of(why), reset),
                _ if turn.state == State::Cut => (None, state.now()),
                _ => (code_of(why).or(Some("no_answer")), soon),
            };
            mark(state, recipient, claim, waiting, code, said, Some(at)).await
        }
        State::Unknown => {
            let told = ended(state, at, recipient, task, claim, &turn, false).await;
            if told.is_none() {
                return false;
            }
            // The letters keep the turn: its answer may still come.
            let kept = change(state, recipient, |doc| {
                each(doc, &lease.letter_ids, |m| m.turn = Some(claim.to_owned()));
                true
            });
            kept.await
                && give_up(state, recipient, claim, "outcome_unknown")
                    .await
                    .is_ok()
        }
        State::Stopped => {
            let told = ended(state, at, recipient, task, claim, &turn, false).await;
            if told.is_none() {
                return false;
            }
            requeue(state, recipient, claim, why != Some("taken_back")).await
        }
    }
}

/// The words of an ended turn, as providers gave them back, confirm the letters.
async fn answer(state: &InboxState, recipient: &str, lease: &ActiveLease, done: &Value) -> bool {
    let claim = &lease.claim_id;
    if done.is_null() {
        return later(state, recipient, claim, Some("no_answer")).await;
    }
    let text = done["text"].as_str().unwrap_or_default().trim();
    let fits = read(state, recipient, |doc| {
        recover::acceptable(doc, &lease.letter_ids, text)
    });
    let Some(fits) = fits.await else {
        return false;
    };
    // The turn was paid for: words that cannot be shown end the letter, they do not send it again.
    if !fits {
        return give_up(state, recipient, claim, "no_answer").await.is_ok();
    }
    // The computer could not send a received task's work back: it is not answered.
    if let Some(why) = done["refused"].as_str() {
        return give_up(state, recipient, claim, why).await.is_ok();
    }
    if done["handIn"].is_object() {
        let _ = keep_hand_in(state, recipient, claim, done["handIn"].clone()).await;
    }
    if let Err((status, _)) =
        complete_inner(state, recipient, claim, text, lease.binding.clone()).await
        && status != StatusCode::SERVICE_UNAVAILABLE
    {
        // Not written: the lease stays, and the answer is read again.
        return later(state, recipient, claim, Some("no_answer")).await;
    }
    true
}

/// The answer of a turn closed as unknown, told after all: it reaches the captain with no second request.
async fn told_late(
    state: &InboxState,
    at: &At,
    recipient: &str,
    claim: &str,
    late: &Late,
    turn: Turn,
) -> bool {
    let (task, letter_ids) = (late.task.as_deref(), &late.letter_ids);
    let done = ended(state, at, recipient, task, claim, &turn, false).await;
    let Some(done) = done.filter(|done| !done.is_null()) else {
        return false;
    };
    let text = done["text"].as_str().unwrap_or_default().trim();
    let Some((_guard, mut doc)) = open_box(state, recipient).await else {
        return false;
    };
    if !recover::acceptable(&doc, letter_ids, text) {
        doc.forget_turn(claim);
        return state.save_doc(recipient, doc).await.is_ok();
    }
    if done["handIn"].is_object() {
        doc.keep_hand_in(letter_ids, &done["handIn"]);
    }
    // A line that is busy: asked again at the next look.
    matches!(
        recover::revive(state, recipient, doc, letter_ids, text).await,
        Ok(true)
    )
}

/// The same turn once more, on the agent as it is declared now.
async fn again(state: &InboxState, at: &At, open: &Open, note: Option<&str>) {
    let (recipient, task) = (open.recipient.as_str(), open.task.as_deref());
    let claim = &open.lease.claim_id;
    let declared = declare(state, at, recipient, task, claim, None).await;
    let told = declared.is_ok() && at.program.again(claim, note).await.is_ok();
    match told {
        true => {
            mark(
                state,
                recipient,
                claim,
                DeliveryState::Claimed,
                None,
                None,
                None,
            )
            .await
        }
        false => later(state, recipient, claim, None).await,
    };
}

/// A turn the program has: whose, on which line, its lease, from when the ship is to act on it, and the task.
struct Open {
    recipient: String,
    line: Seat,
    lease: ActiveLease,
    due_at: Option<u64>,
    task: Option<String>,
}

async fn open(state: &InboxState) -> Vec<Open> {
    let mut found = Vec::new();
    for (line, recipient) in state.off_tab.waiting(state).await {
        let held = read(state, &recipient, |doc| {
            let lease = doc.place(line).clone().filter(|l| l.holder == HOLDER)?;
            let (due_at, task) = (due(doc, &lease), task_of(doc, &lease.letter_ids));
            Some((lease, due_at, task))
        });
        if let Some((lease, due_at, task)) = held.await.flatten() {
            found.push(Open {
                recipient,
                line,
                lease,
                due_at,
                task,
            });
        }
    }
    found
}

/// The loop of each program, the ship's own and every computer's alike: up to where it has been heard since
/// this start, held for as long as a look at it lasts.
pub(super) type Looks = BTreeMap<Option<String>, Arc<tokio::sync::Mutex<Option<u64>>>>;

/// A look at every program with a turn that is open, or was closed as unknown, but those still being looked
/// at: one that takes long holds no other. Also: whose programs have such a turn.
pub(super) async fn round(
    state: &InboxState,
    looks: &mut Looks,
) -> (BTreeSet<Option<String>>, Vec<JoinHandle<()>>) {
    let open = open(state).await;
    let mut machines: BTreeSet<_> = open.iter().map(|t| machine_of(&t.lease.binding)).collect();
    machines.extend(late(state).await.into_iter().map(|turn| turn.machine));
    // Nothing to ask about: no program is even started.
    let begun = machines.iter().cloned().filter_map(|machine| {
        let slot = Arc::clone(looks.entry(machine.clone()).or_default());
        let mut after = slot.try_lock_owned().ok()?;
        let state = state.clone();
        Some(tokio::spawn(async move {
            let Some(at) = at(&state, machine) else {
                return;
            };
            if let Some(n) = look(&state, &at, *after).await {
                *after = Some(n);
            }
        }))
    });
    let begun = begun.collect();
    (machines, begun)
}

/// Whether `machine` is no computer of the ship any more. One that is only away still is.
async fn gone(state: &InboxState, machine: &str) -> bool {
    let ask = Arc::clone(&state.core.machines);
    let input = json!({ "machine": machine, "known": true });
    let asked = tokio::task::spawn_blocking(move || ask("program", "inbox", input));
    asked
        .await
        .ok()
        .flatten()
        .is_some_and(|said| said["known"] == false)
}

/// The ship no longer knows the computer: how its turns ended nobody will say.
async fn lost(state: &InboxState, at: &At) {
    if state.is_paused() {
        return;
    }
    for turn in open(state).await {
        let running = off_tab::seat(&turn.recipient, turn.line);
        // An answer that came during a pause is paid for: the box confirms it itself.
        if machine_of(&turn.lease.binding) == at.machine
            && turn.lease.parked_response.is_none()
            && !state.off_tab.is_running(&running)
        {
            let claim = &turn.lease.claim_id;
            let _ = give_up(state, &turn.recipient, claim, "outcome_unknown").await;
        }
    }
    for turn in late(state).await {
        if turn.machine == at.machine {
            change(state, &turn.recipient, |doc| {
                doc.forget_turn(&turn.claim);
                true
            })
            .await;
        }
    }
}

/// A turn closed as unknown, whose answer may still be told.
struct Late {
    recipient: String,
    machine: Option<String>,
    claim: String,
    letter_ids: Vec<String>,
    task: Option<String>,
}

async fn late(state: &InboxState) -> Vec<Late> {
    let mut found = Vec::new();
    for recipient in state.off_tab.late() {
        if state.is_excluded(&recipient) {
            continue;
        }
        let turns = read(state, &recipient, |doc| {
            let of = |(claim, letter_ids): (String, Vec<String>)| {
                let letter = letter_ids.first().and_then(|id| doc.meta.get(id));
                let machine = letter.and_then(|m| machine_of(&m.binding));
                let task = task_of(doc, &letter_ids);
                (claim, machine, letter_ids, task)
            };
            doc.late_turns().into_iter().map(of).collect::<Vec<_>>()
        });
        for (claim, machine, letter_ids, task) in turns.await.unwrap_or_default() {
            found.push(Late {
                recipient: recipient.clone(),
                machine,
                claim,
                letter_ids,
                task,
            });
        }
    }
    found
}

/// What the program of one computer says changed after `after`, and what each of its open turns is due. No
/// `after`: the first look of this start, which asks every turn. Up to where it is heard now.
async fn look(state: &InboxState, at: &At, after: Option<u64>) -> Option<u64> {
    let program = &at.program;
    // The first such request also tells the program that the ship listens.
    let Ok(news) = program.events(after.unwrap_or(0)).await else {
        if let Some(machine) = &at.machine
            && gone(state, machine).await
        {
            lost(state, at).await;
        }
        return None;
    };
    // Read after the events: a turn they tell of is in its box by now.
    let mut turns = open(state).await;
    turns.retain(|t| machine_of(&t.lease.binding) == at.machine);
    let first = after.is_none();
    let changed = |claim: &str| first || news.turns.iter().any(|t| t.turn == claim);
    let crew = (state.seats)();
    // `false` once something told could not be done: the same is asked again.
    let mut heard = true;
    for open in &mut turns {
        let recipient = open.recipient.clone();
        let claim = open.lease.claim_id.clone();
        // The answer is kept for the end of a pause, or the hand-over is still under way.
        if open.lease.parked_response.is_some() {
            continue;
        }
        if state
            .off_tab
            .is_running(&off_tab::seat(&recipient, open.line))
        {
            heard &= !changed(&claim);
            continue;
        }
        let off = state.is_paused() || state.is_excluded(&recipient);
        let moved = match off || !open.lease.accepted {
            true => None,
            false => moved(state, at, crew.as_ref(), open).await,
        };
        let due = !off && open.due_at.is_some_and(|due| due <= state.now());
        if changed(&claim) || due || !open.lease.accepted || moved.is_some() {
            let turn = match program.turn(&claim).await {
                Ok(Some(turn)) => turn,
                // Of one it took and lost nobody knows the end; one it never took is handed again.
                Ok(None) if open.lease.accepted => Turn::default(),
                Ok(None) => {
                    let task = open.task.as_deref();
                    released(state, at, &recipient, task, &claim).await;
                    heard &= requeue(state, &recipient, &claim, false).await;
                    continue;
                }
                Err(_) => {
                    heard = false;
                    continue;
                }
            };
            heard &= accepted(state, &recipient, &claim).await;
            let goes_on = !matches!(
                turn.state,
                State::Answered | State::Stopped | State::Unknown
            );
            // Declared anew after a restart, which alone takes up the mark of the task's copy again, and on
            // another subscription.
            if !off && goes_on && (first || moved.is_some()) {
                let task = open.task.as_deref();
                let declared = declare(state, at, &recipient, task, &claim, None).await;
                if declared.is_ok()
                    && let Some(now) = moved
                {
                    heard &= rebind(state, open, now).await;
                }
            }
            match turn.state {
                State::Failed | State::Cut if due => {
                    let note = (turn.state == State::Cut).then_some(CUT_NOTE);
                    again(state, at, open, note).await;
                }
                _ => heard &= apply(state, at, open, turn).await,
            }
        }
        if off {
            let _ = program.stop(&claim).await;
        }
    }
    // A turn that ended frees its agent: the next letter of the queue is taken now.
    if !news.turns.is_empty() {
        state.off_tab.arrived.notify_one();
    }
    for turn in late(state).await {
        if turn.machine != at.machine || !changed(&turn.claim) {
            continue;
        }
        // Told during a pause: asked again once it is over.
        if state.is_paused() {
            heard = false;
            continue;
        }
        let (recipient, claim) = (&turn.recipient, turn.claim.as_str());
        match program.turn(claim).await {
            Ok(Some(told)) if told.state == State::Answered => {
                heard &= told_late(state, at, recipient, claim, &turn, told).await;
            }
            Ok(None) => {
                heard &= change(state, recipient, |doc| {
                    doc.forget_turn(claim);
                    true
                })
                .await;
            }
            Ok(Some(_)) => {}
            Err(_) => heard = false,
        }
    }
    heard.then_some(news.n)
}

/// The binding the agent has now, when it is not the one its turn was declared on. A turn that is no longer the
/// program's to run there is stopped, and is not one of them.
async fn moved(
    state: &InboxState,
    at: &At,
    crew: Option<&CrewSnapshot>,
    open: &Open,
) -> Option<Binding> {
    let held = &open.lease.binding;
    let now = off_tab_worker::current_binding(crew, &open.recipient, held);
    let now = now.filter(|now| now != held)?;
    let home = crew.and_then(|crew| {
        let mut all = crew.subscriptions.iter();
        all.find(|s| s["id"] == now.subscription_id.as_str())
    });
    let home = normalize_machine(home.and_then(|s| s["machineId"].as_str()));
    if !state.through_core(&now.subscription_id) || home != at.machine.as_deref() {
        // Its letters come back and are claimed for the new kind, or for the new computer.
        let _ = at.program.stop(&open.lease.claim_id).await;
        return None;
    }
    Some(now)
}

/// The turn is on `now`: its lease says so, and what waits for the old subscription waits no more.
async fn rebind(state: &InboxState, open: &mut Open, now: Binding) -> bool {
    open.lease.binding = now.clone();
    let (claim, at) = (&open.lease.claim_id, state.now());
    change(state, &open.recipient, |doc| {
        let Some(held) = doc.held_mut(claim) else {
            return false;
        };
        held.binding = now;
        each(doc, &open.lease.letter_ids, |m| {
            m.retry.at_ms = m.retry.at_ms.map(|_| at);
        });
        true
    })
    .await
}

/// The only one that applies what the program says. It looks every `every`, and at once when the ship's own
/// program has news: the tick is for what cannot wake it.
pub(in super::super) async fn run(state: InboxState, every: std::time::Duration) {
    let mut ticker = tokio::time::interval(every);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut looks = Looks::new();
    let news = Arc::new(Notify::new());
    // Ended with this loop.
    let mut listening = JoinSet::new();
    let mut listeners = BTreeMap::new();
    loop {
        tokio::select! {
            _ = ticker.tick() => {}
            () = news.notified() => {}
        }
        if (state.leaving)() {
            continue;
        }
        let (machines, _) = round(&state, &mut looks).await;
        // A program with a turn to hear of is asked to tell when it has news. The ship's own is asked from
        // then on; a computer only for as long, so that one that is gone is left no requests.
        listeners.retain(|machine: &Option<String>, listener: &mut AbortHandle| {
            let kept = machine.is_none() || machines.contains(machine);
            if !kept {
                listener.abort();
            }
            kept
        });
        for machine in machines {
            if !listeners.contains_key(&machine)
                && let Some(look) = looks.get(&machine)
                && let Some(at) = at(&state, machine.clone())
            {
                let heard = listen(at.program, look.clone(), news.clone(), every);
                listeners.insert(machine, listening.spawn(heard));
            }
        }
        while listening.try_join_next().is_some() {}
    }
}

/// Wakes the loop as soon as the program has something new. A look under way may have asked before it was:
/// it is waited out first. A program that cannot be asked is left for `rest`.
async fn listen(
    program: Arc<Aicore>,
    look: Arc<tokio::sync::Mutex<Option<u64>>>,
    wake: Arc<Notify>,
    rest: std::time::Duration,
) {
    let mut after = 0;
    loop {
        match program.news(after).await {
            Ok(told) if told.n != after => {
                after = told.n;
                drop(look.lock().await);
                wake.notify_one();
            }
            Ok(_) => {}
            Err(_) => tokio::time::sleep(rest).await,
        }
    }
}
