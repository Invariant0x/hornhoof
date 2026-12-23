//! What a request of an agent does to the phone once the checks are passed: the phone is taken for this turn, and one
//! command goes to it, or the agent is told its place in the line. The picture of the screen is looked at for its size
//! (to place a tap) and, when the agent asks for it, kept for its next turn; it is never in what the agent is told. The
//! words of every refusal are here too.
use super::{
    Error, Result,
    actions::{Key, Operation, Size, dimensions},
    adb::{Binding, Device},
    agent::{Status, Verb, Who},
    fleet::{self, Guard, Order},
    frames::Slot,
    launch::Launch,
    listing,
    presence::Problem,
    queue::{Agent, Held, Status as Place},
    registry::Phone,
    session::Bridge,
    view,
    work::Turn,
};
use serde_json::json;
use std::time::Instant;

tokio::task_local! {
    /// When the caller of the operation stops waiting for it: nothing is sent to a phone after that.
    pub(super) static DEADLINE: Instant;
}
/// Whether the caller has stopped waiting; a request that is not run for a caller (a test's) never is late.
fn late() -> bool {
    DEADLINE.try_with(|d| Instant::now() >= *d).unwrap_or(false)
}

/// The word an agent is refused with for what the phone side answered.
fn code(err: Error) -> &'static str {
    match err {
        Error::Unknown | Error::NotAllowed | Error::Denied => "phone_not_allowed",
        Error::PhoneBusy => "phone_busy",
        Error::SessionGone | Error::Gone => "phone_session_gone",
        Error::TaskNeeded => "phone_task_needed",
        Error::Stopped => "phone_stopped",
        Error::App => "phone_app_unavailable",
        Error::NotThere(problem) => problem.code(),
        Error::NoKey => "phone_key_unavailable",
        Error::Delivered => "outcome_unknown",
        Error::Timeout => "timeout",
        Error::Invalid | Error::Text => "invalid_action",
        Error::Stale | Error::Screen => "screen_changed",
        Error::Changed | Error::Unverified => "phone_changed",
        _ => "unavailable",
    }
}
/// What an agent reads of a refusal.
pub(super) fn message(code: &str) -> &'static str {
    if let Some(words) = of_gate(code) {
        return words;
    }
    match code {
        "phone_not_allowed" => "There is no such phone for this agent and task.",
        "phone_stopped" => "The person of the phone stopped lending it.",
        "phone_busy" | "phone_session_gone" => {
            "The phone is not free for this turn. Ask again in the next turn."
        }
        "outcome_unknown" => {
            "The command went to the phone and what became of it is not known: it may have been carried out. Check before repeating it."
        }
        "phone_app_unavailable" => {
            "The phone has no such app, or the browser did not open the address."
        }
        "invalid_action" => "The phone did not accept this action.",
        "screen_changed" | "phone_changed" => {
            "The phone changed since the request was made. Ask again."
        }
        "app_not_allowed" => {
            "The person of this phone has not allowed that app. Ask them to add it to the phone's list."
        }
        "timeout" => "The phone did not answer in time, and nothing was sent to it.",
        _ => "The phone is not there to take it now. Ask again in the next turn.",
    }
}
/// The words of the refusals that come before any phone is looked at.
fn of_gate(code: &str) -> Option<&'static str> {
    Some(match code {
        "paused" => "The server is paused: nothing goes to a phone now. Ask again in a later turn.",
        "no_crew" => "The crew of the project cannot be read now, so nothing goes to a phone.",
        "unbound" | "no_agent" | "foreign" | "offline" | "revoked" => {
            "This agent does not run on this installation, so it has no phone here."
        }
        "turn_not_running" | "turn_task_mismatch" => "The turn is not a running turn of this task.",
        "turn_request_used" => "One request is taken for a turn, and this turn made one already.",
        _ => return None,
    })
}

/// Takes the phone `id` for the turn of `who` and carries `operation` out on it, or says where the agent stands.
pub(super) async fn serve(
    bridge: &Bridge,
    who: &Who,
    id: &str,
    verb: Verb,
) -> std::result::Result<Status, &'static str> {
    if matches!(verb, Verb::List) {
        return listing::of(bridge).await.map_err(code);
    }
    let record = bridge.queue.registry.get(id).map_err(code)?;
    // The list of the phone's person is read at every request, before the phone is looked at at all.
    if let Verb::Launch(launch) = &verb
        && !record.apps.iter().any(|app| app == launch.needs())
    {
        return Err("app_not_allowed");
    }
    if late() {
        return Err("timeout");
    }
    // The look at adb that tells whether the phone is there, and which transport it has now.
    let device = match record.machine {
        Some(_) => None,
        None => view::listed(bridge, true)
            .await
            .devices
            .into_iter()
            .find(|d| d.serial == record.serial && d.status == "device"),
    };
    let me = Agent {
        id: who.agent.clone(),
        project: bridge.queue.registry.project().to_owned(),
        turn: Some(who.token.clone()),
    };
    let receipt = bridge
        .queue
        .acquire(&me, id, Some(who.task.as_str()))
        .map_err(code)?;
    match receipt.status {
        Place::Queued => Ok(Status::Queued {
            position: receipt.position,
        }),
        Place::Active if matches!(verb, Verb::Capture) => {
            keep_frame(bridge, who, &me, &receipt.id, &record, device).await?;
            Ok(Status::Done)
        }
        Place::Active => {
            let run = |held: Held| carry_out(bridge, held, device, verb, who);
            bridge
                .queue
                .act(&me, &receipt.id, run)
                .await
                .map_err(code)?;
            Ok(Status::Done)
        }
        Place::Ended | Place::Cancelled => Err("phone_session_gone"),
    }
}

/// The one command, to the phone the session holds: through adb of this computer, or to the machine that reports it.
async fn carry_out(
    bridge: &Bridge,
    held: Held,
    device: Option<Device>,
    verb: Verb,
    who: &Who,
) -> Result<()> {
    if held.phone.machine.is_some() {
        let order = order_of(verb).ok_or(Error::Invalid)?;
        let (machines, work) = (&*bridge.fleet, bridge.queue.work());
        let guard = guard(bridge, who, &held);
        return fleet::reach(machines, &*work, &held, order, guard)
            .await
            .map(drop);
    }
    on_adb(bridge, device, verb, Some(who)).await
}
/// The turn of `who` still runs on its task: asked again right before its command goes to the phone. An order of the
/// server (`None`) has no turn here.
fn still_runs(bridge: &Bridge, who: Option<&Who>) -> Result<()> {
    let Some(who) = who else {
        return Ok(());
    };
    match bridge.queue.work().turn(&who.agent, &who.token) {
        Turn::Running { task } if task.as_deref() == Some(who.task.as_str()) => Ok(()),
        _ => Err(Error::SessionGone),
    }
}
/// What must still hold when an order for a phone of another machine is given out: no pause since it was asked, the
/// turn runs, the phone is held as it was.
fn guard(bridge: &Bridge, who: &Who, held: &Held) -> Guard {
    let (bridge, who, held) = (bridge.clone(), who.clone(), held.clone());
    let epoch = bridge.pause.epoch();
    Box::new(move || {
        if bridge.pause.paused_since(epoch) {
            return Err(Error::SessionGone);
        }
        still_runs(&bridge, Some(&who))?;
        bridge.queue.unchanged(&held)
    })
}
/// The order for a phone of another machine; `None`: what such a phone does not take.
fn order_of(verb: Verb) -> Option<Order> {
    let said = match verb {
        Verb::Input(Operation::Tap { x, y }) => return Some(Order::Tap(x.into(), y.into())),
        Verb::Input(Operation::Swipe {
            x, y, to_x, to_y, ..
        }) => json!({ "swipe": { "x1": x, "y1": y, "x2": to_x, "y2": to_y } }),
        Verb::Input(Operation::Key { key }) => {
            let key = match key {
                Key::Back => "back",
                Key::Home => "home",
            };
            json!({ "key": { "key": key } })
        }
        Verb::Input(Operation::Text { text }) => json!({ "text": { "text": text } }),
        Verb::Launch(Launch::App { package }) => json!({ "app": { "package": package } }),
        Verb::Launch(Launch::Url { url }) => json!({ "url": { "url": url } }),
        Verb::Input(Operation::Draft { .. }) | Verb::Capture | Verb::List => return None,
    };
    Some(Order::Do(said))
}
/// The command through adb of this computer, to the device of the phone; also what an order of the server does here.
pub(super) async fn on_adb(
    bridge: &Bridge,
    device: Option<Device>,
    verb: Verb,
    who: Option<&Who>,
) -> Result<()> {
    let adb = &bridge.adb;
    let binding = adb
        .bind_device(device.ok_or(Error::NotThere(Problem::NotListed))?)
        .await?;
    let operation = match verb {
        Verb::Input(operation) => operation,
        Verb::Launch(launch) => return launch_on(bridge, &binding, launch, who).await,
        Verb::Capture | Verb::List => return Err(Error::Invalid),
    };
    let size = match operation {
        Operation::Tap { .. } | Operation::Swipe { .. } => {
            dimensions(&adb.image(binding.device.transport).await?)?
        }
        _ => Size(0, 0),
    };
    let epoch = bridge.pause.epoch();
    let ready = within(adb.ready(&binding, size, operation, &bridge.pause, epoch)).await?;
    // Right before the command: whoever asked may have stopped waiting, or the turn may have closed, while the phone
    // was being looked at. Then it is not sent now, and not later.
    if late() {
        return Err(Error::Timeout);
    }
    still_runs(bridge, who)?;
    let work = async {
        adb.go(&binding, ready).await?;
        // The command has gone: a check that fails now does not say what became of it.
        adb.verify(&binding).await.map_err(|_| Error::Delivered)
    };
    sent(work).await
}
/// A command that has started may have reached the phone: whatever fails from then on, the time or adb itself (a cable
/// pulled under the command), is `Delivered`, never a word that says nothing was done; so is a check of the phone that
/// fails after the command (the callers).
async fn sent(work: impl Future<Output = Result<()>>) -> Result<()> {
    within(work).await.map_err(|err| match err {
        Error::Timeout | Error::Unavailable => Error::Delivered,
        err => err,
    })
}
/// One picture of the screen for the next turn of the agent: taken while the session holds the phone, and kept only once
/// it still does after the work.
async fn keep_frame(
    bridge: &Bridge,
    who: &Who,
    me: &Agent,
    session: &str,
    phone: &Phone,
    device: Option<Device>,
) -> std::result::Result<(), &'static str> {
    let pause = bridge.pause.epoch();
    let shot = |held: Held| picture(bridge, held, device, who);
    let png = bridge.queue.act(me, session, shot).await.map_err(code)?;
    bridge.queue.registry.frames.put(Slot {
        agent: who.agent.clone(),
        task: who.task.clone(),
        phone: phone.id.clone(),
        key: phone.hardware_key.clone(),
        png,
        at: bridge.queue.now(),
        pause,
    });
    Ok(())
}
/// The picture for an agent: of the phone on this computer, or ordered from the machine that has it, which answers
/// within its own limit. Either way it is kept only when it is a picture.
async fn picture(
    bridge: &Bridge,
    held: Held,
    device: Option<Device>,
    who: &Who,
) -> Result<Vec<u8>> {
    if held.phone.machine.is_none() {
        return within(shoot(bridge, device, Some(who))).await;
    }
    let order = Order::Do(json!({ "capture": {} }));
    let (machines, work) = (&*bridge.fleet, bridge.queue.work());
    let guard = guard(bridge, who, &held);
    let png = fleet::reach(machines, &*work, &held, order, guard).await?;
    dimensions(&png)?;
    Ok(png)
}
/// The picture of the screen of a phone of this computer, as a picture and not just any bytes.
pub(super) async fn shoot(
    bridge: &Bridge,
    device: Option<Device>,
    who: Option<&Who>,
) -> Result<Vec<u8>> {
    let device = device.ok_or(Error::NotThere(Problem::NotListed))?;
    let binding = bridge.adb.bind_device(device).await?;
    if late() {
        return Err(Error::Timeout);
    }
    still_runs(bridge, who)?;
    let png = bridge.adb.image(binding.device.transport).await?;
    dimensions(&png)?;
    Ok(png)
}
/// An app or an address: no picture and no size, for nothing here is placed on the screen.
async fn launch_on(
    bridge: &Bridge,
    binding: &Binding,
    launch: Launch,
    who: Option<&Who>,
) -> Result<()> {
    let epoch = bridge.pause.epoch();
    let adb = &bridge.adb;
    let ready = within(adb.ready_to_launch(binding, launch, &bridge.pause, epoch)).await?;
    // As before a command of input: asked right before the start.
    if late() {
        return Err(Error::Timeout);
    }
    still_runs(bridge, who)?;
    sent(adb.start(binding, ready)).await
}
/// The work of the phone, cut short when whoever asked has stopped waiting.
async fn within<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    match DEADLINE.try_with(|d| *d) {
        Ok(deadline) => tokio::time::timeout_at(deadline.into(), work)
            .await
            .map_err(|_| Error::Timeout)?,
        Err(_) => work.await,
    }
}
