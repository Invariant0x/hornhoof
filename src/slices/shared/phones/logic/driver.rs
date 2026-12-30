//! What an agent does to a phone: a command of its shell, the screen, or an apk file. The phone is taken for the agent
//! when it is free. The words of every refusal are here too.
use super::{
    Error, Result,
    actions::dimensions,
    adb::Device,
    fleet::{self, Guard},
    keys,
    presence::Problem,
    registry::Phone,
    session::Bridge,
    view,
};
use serde_json::json;
use std::time::{Duration, Instant};

/// What is asked of a phone.
pub(super) enum Verb {
    Shell(String),
    Type(String),
    Capture,
    Install(axum::body::Bytes),
}
/// What came of it: what the phone printed, or its screen.
pub(super) enum Reached {
    Output(String),
    Png(Vec<u8>),
}

tokio::task_local! {
    /// When the caller of the operation stops waiting for it: nothing is sent to a phone after that.
    pub(super) static DEADLINE: Instant;
}
/// Whether the caller has stopped waiting; a request that is not run for a caller (a test's) never is late.
fn late() -> bool {
    DEADLINE.try_with(|d| Instant::now() >= *d).unwrap_or(false)
}

/// The word an agent is refused with for what the phone side answered.
pub(super) fn code(err: Error) -> &'static str {
    match err {
        Error::Unknown | Error::NotAllowed | Error::Denied => "phone_not_allowed",
        Error::PhoneBusy => "phone_busy",
        Error::Stopped => "phone_stopped",
        Error::NotThere(problem) => problem.code(),
        Error::NoKey => "phone_key_unavailable",
        Error::Delivered => "outcome_unknown",
        Error::Timeout => "timeout",
        Error::Invalid | Error::Text => "invalid_action",
        Error::SessionGone => "phone_session_gone",
        _ => "unavailable",
    }
}
/// What an agent reads of a refusal.
pub(super) fn message(code: &str) -> &'static str {
    match code {
        "paused" => "The server is paused: nothing goes to a phone now.",
        "phone_not_allowed" => "There is no such phone.",
        "phone_stopped" => "The person of the phone stopped lending it.",
        "phone_session_gone" => "The phone is not yours any more. Take it again.",
        "outcome_unknown" => "The command may have been carried out: look before you repeat it.",
        "invalid_action" => "This is not a request the phones take.",
        "timeout" => "The phone did not answer in time.",
        "phone_key_unavailable" => keys::WORDS,
        code => Problem::ALL
            .iter()
            .find(|problem| problem.code() == code)
            .map_or("The phone is not there to take it now.", |p| p.message()),
    }
}

/// Takes the phone for the agent. adb of this computer is looked at first, for any phone: one carried here by cable
/// from another computer is found so, and the taking goes by what is there now and by the name adb has for it now.
/// The devices of that look come with the record.
pub(super) async fn take(bridge: &Bridge, agent: &str, id: &str) -> Result<(Phone, Vec<Device>)> {
    let epoch = bridge.pause.epoch();
    let devices = view::listed(bridge, true).await.devices;
    if bridge.pause.paused_since(epoch) {
        return Err(Error::Gone);
    }
    Ok((bridge.lending.take(agent, id)?, devices))
}

/// Takes the phone `id` for `agent` and carries `verb` out on it.
pub(super) async fn serve(
    bridge: &Bridge,
    agent: &str,
    id: &str,
    verb: Verb,
) -> std::result::Result<Reached, &'static str> {
    let (phone, devices) = take(bridge, agent, id).await.map_err(code)?;
    if late() {
        return Err("timeout");
    }
    let changes = !matches!(verb, Verb::Capture);
    let done = match phone.machine {
        Some(_) => far(bridge, agent, &phone, verb).await,
        None => {
            // The look of the taking tells which transport the phone has now.
            let device = devices
                .into_iter()
                .find(|d| d.serial == phone.serial && d.status == "device");
            let held = guard(bridge, agent, &phone.id);
            if held().is_err() {
                Err(Error::Gone)
            } else {
                // Dropping the command kills its adb. One that changes the phone may have reached it by then.
                tokio::select! {
                    done = on_adb(bridge, device, verb) => done,
                    () = lapsed(held) => Err(if changes { Error::Delivered } else { Error::Gone }),
                }
            }
        }
    };
    // What a phone that was stopped meanwhile answered is not given; a command that has gone is not said undone.
    if !bridge.lending.has(id, agent) {
        if changes && matches!(done, Ok(_) | Err(Error::Delivered)) {
            return Err("outcome_unknown");
        }
        // The person's Stop is on the record; else another line of the agent released it, or the agent was removed.
        let stopped = bridge.lending.registry.get(id).is_ok_and(|p| !p.lending);
        return Err(code(if stopped {
            Error::Stopped
        } else {
            Error::SessionGone
        }));
    }
    done.map_err(code)
}

/// A phone of another machine: the order that machine takes, answered within its own limit.
async fn far(bridge: &Bridge, agent: &str, phone: &Phone, verb: Verb) -> Result<Reached> {
    let capture = matches!(verb, Verb::Capture);
    let order = match verb {
        Verb::Shell(command) => json!({ "shell": { "command": command } }),
        Verb::Type(text) => json!({ "type": { "text": text } }),
        Verb::Capture => json!({ "capture": {} }),
        Verb::Install(_) => return Err(Error::Invalid),
    };
    let (machines, work) = (&*bridge.fleet, bridge.lending.work());
    let guard = guard(bridge, agent, &phone.id);
    let said = fleet::reach(machines, &*work, phone, order, guard).await?;
    if capture {
        dimensions(&said)?;
        return Ok(Reached::Png(said));
    }
    Ok(Reached::Output(String::from_utf8_lossy(&said).into_owned()))
}
/// What must still hold when an order is given out to its machine, and while a command goes through adb of this
/// computer: no pause since it was asked, the phone is the agent's still.
fn guard(bridge: &Bridge, agent: &str, phone: &str) -> Guard {
    let (bridge, agent, phone) = (bridge.clone(), agent.to_owned(), phone.to_owned());
    let epoch = bridge.pause.epoch();
    Box::new(move || {
        let held = !bridge.pause.paused_since(epoch) && bridge.lending.has(&phone, &agent);
        held.then_some(()).ok_or(Error::SessionGone)
    })
}

/// Returns when `held` no longer holds; looked at only while a command is going.
async fn lapsed(held: Guard) {
    while held().is_ok() {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The command through adb of this computer, to the device of the phone; also what an order of the server does here.
/// One call to the phone and nothing around it, so that a tap costs a tap.
pub(super) async fn on_adb(bridge: &Bridge, device: Option<Device>, verb: Verb) -> Result<Reached> {
    let transport = device.ok_or(Error::NotThere(Problem::NotListed))?.transport;
    if late() {
        return Err(Error::Timeout);
    }
    if bridge.pause.is_paused() {
        return Err(Error::Gone);
    }
    let adb = &bridge.adb;
    match verb {
        Verb::Shell(command) => sent(adb.agent_shell(transport, &command)).await,
        Verb::Type(text) => sent(adb.type_text(transport, &text)).await,
        Verb::Install(apk) => sent(adb.install(transport, &apk)).await,
        Verb::Capture => {
            let png = within(adb.image(transport)).await?;
            dimensions(&png)?;
            Ok(Reached::Png(png))
        }
    }
}
/// A command that has started may have reached the phone: whatever fails from then on, the time or adb itself (a cable
/// pulled under the command), is `Delivered`, never a word that says nothing was done.
async fn sent(work: impl Future<Output = Result<String>>) -> Result<Reached> {
    let said = within(work).await.map_err(|err| match err {
        Error::Timeout | Error::Unavailable => Error::Delivered,
        err => err,
    });
    said.map(Reached::Output)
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
