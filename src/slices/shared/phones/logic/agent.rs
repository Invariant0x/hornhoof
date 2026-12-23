//! The way of an agent to a phone (F70-AGENT-PATH): the reply of its turn, when it is exactly one strict JSON object, is
//! a request; one request for a turn is one handing out of the phone and one command to it. The identity of the turn
//! comes from providers and never from the text; the crew is the one the caller took just now. A `capture` keeps a
//! picture of the screen in memory for the next turn of that agent on that task (`take`, `frames.rs`), never in a reply.
pub(super) use super::frames::take;
#[path = "book.rs"]
mod book;
use super::{
    actions::{Key, Operation},
    driver,
    launch::{self, Launch},
    listing::{self, Listed},
    queue::Reason,
    session::Bridge,
    work::Turn,
};
use app_platform::{
    documents::{self, CrewSnapshot},
    operations::OperationError,
    storage::Store,
    work::{Liveness, MachineOfMember, Refusal, run_allowed},
};
use base64::{Engine, engine::general_purpose::STANDARD};
pub(super) use book::Book;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How long one swipe of an agent takes on the phone, in milliseconds.
pub(super) const SWIPE_MS: u16 = 300;
/// How many turn tokens (and last results) are kept: the oldest are forgotten, their turns are over and refused anyway.
pub(super) const TOKENS_MAX: usize = 4096;
const REQUEST_MAX: usize = 4096; // the longest reply that can be a request, once trimmed
/// The longest text an agent types in one request.
const TEXT_MAX: usize = 512;

/// The turn of an agent as providers knows it: who, on which task, and its token.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Who {
    pub agent: String,
    pub task: String,
    pub token: String,
}

/// What became of a request: the phone and the verb asked, and how it went. Nothing of the screen.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Outcome {
    pub phone: String,
    #[serde(rename = "do")]
    pub action: String,
    pub status: Status,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Status {
    Done,
    Queued { position: usize },
    Listed(Vec<Listed>),
    Refused { code: String, message: String },
}
impl Status {
    pub(super) fn refused(code: &str) -> Self {
        Self::Refused {
            code: code.to_owned(),
            message: driver::message(code).to_owned(),
        }
    }
}

/// What an agent asks to do to a phone: a command of input, an address or an app, a picture, or the list of the phones.
pub(super) enum Verb {
    Input(Operation),
    Launch(Launch),
    Capture,
    List,
}
/// What the reply asks, once it is read: the phone as the agent named it, the verb and what to do.
pub(super) struct Asked {
    id: String,
    action: &'static str,
    pub verb: Verb,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    phone: Call,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    id: String,
    #[serde(rename = "do")]
    action: String,
    args: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    x: u16,
    y: u16,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Drag {
    x1: u16,
    y1: u16,
    x2: u16,
    y2: u16,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pressed {
    key: Key,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Typed {
    text: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    package: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Addressed {
    url: String,
}

/// The reply as the request it is: the trimmed text is exactly one object `{"phone":{"id","do","args"}}`, with no other
/// field anywhere, doing one of the verbs below with the arguments below. Anything else is plain text.
pub(super) fn parse(reply: &str) -> Option<Asked> {
    let reply = reply.trim();
    if reply.len() > REQUEST_MAX {
        return None;
    }
    if listing::asked(reply) {
        let (id, action, verb) = (String::new(), "list", Verb::List);
        return Some(Asked { id, action, verb });
    }
    let Envelope { phone } = serde_json::from_str(reply).ok()?;
    let Call { id, action, args } = phone;
    let (action, verb) = match action.as_str() {
        "app" | "url" => launch_of(&action, args)?,
        "capture" => {
            serde_json::from_value::<Empty>(args).ok()?;
            ("capture", Verb::Capture)
        }
        _ => input_of(&action, args)?,
    };
    Some(Asked { id, action, verb })
}
/// The verbs of the panel: a tap, a swipe, a key of back and home, a short text of ASCII on one line.
fn input_of(action: &str, args: Value) -> Option<(&'static str, Verb)> {
    Some(match action {
        "tap" => {
            let Point { x, y } = serde_json::from_value(args).ok()?;
            ("tap", Verb::Input(Operation::Tap { x, y }))
        }
        "swipe" => {
            let Drag { x1, y1, x2, y2 } = serde_json::from_value(args).ok()?;
            let (x, y, to_x, to_y, ms) = (x1, y1, x2, y2, SWIPE_MS);
            (
                "swipe",
                Verb::Input(Operation::Swipe {
                    x,
                    y,
                    to_x,
                    to_y,
                    ms,
                }),
            )
        }
        "key" => {
            let Pressed { key } = serde_json::from_value(args).ok()?;
            ("key", Verb::Input(Operation::Key { key }))
        }
        "text" => {
            let Typed { text } = serde_json::from_value(args).ok()?;
            let single = text.bytes().all(|b| (b' '..=b'~').contains(&b));
            if !single || !(1..=TEXT_MAX).contains(&text.len()) {
                return None;
            }
            ("text", Verb::Input(Operation::Text { text }))
        }
        _ => return None,
    })
}
/// The verbs of the agent alone: an app by its package, an address in the browser; both by the rules of V1.
fn launch_of(action: &str, args: Value) -> Option<(&'static str, Verb)> {
    Some(match action {
        "app" => {
            let Named { package } = serde_json::from_value(args).ok()?;
            launch::package(&package).then_some(())?;
            ("app", Verb::Launch(Launch::App { package }))
        }
        _ => {
            let Addressed { url } = serde_json::from_value(args).ok()?;
            launch::address(&url).then_some(())?;
            ("url", Verb::Launch(Launch::Url { url }))
        }
    })
}

/// May this agent run here at all, by the crew as the caller took it just now; `Err` is the word that says why.
fn allowed(crew: Option<&CrewSnapshot>, who: &Who) -> Result<(), &'static str> {
    let crew = crew.ok_or("no_crew")?;
    // The turn runs on this installation; a machine's liveness is asked of nobody here (no agent is on another one).
    let here = MachineOfMember::Local;
    run_allowed(crew, &who.agent, &here, |_| Liveness::Revoked).map_err(|unfit| match unfit {
        Refusal::Unbound => "unbound",
        Refusal::NotAnAgent => "no_agent",
        Refusal::Foreign => "foreign",
        Refusal::Offline => "offline",
        Refusal::Revoked => "revoked",
    })
}

/// The checks that come before any phone: a pause, the crew, the turn running and of that task.
pub(super) fn gate(
    bridge: &Bridge,
    crew: Option<&CrewSnapshot>,
    who: &Who,
) -> Result<(), &'static str> {
    if bridge.pause.is_paused() {
        return Err("paused");
    }
    allowed(crew, who)?;
    match bridge.queue.work().turn(&who.agent, &who.token) {
        Turn::Running { task } if task.as_deref() == Some(who.task.as_str()) => Ok(()),
        Turn::Running { .. } => Err("turn_task_mismatch"),
        _ => Err("turn_not_running"),
    }
}

/// The reply of the turn `who`, as the request it is, or `None` when it is plain text. `crew` is the crew document as
/// the caller took it just now (`None`: it could not be had, which refuses).
pub(super) async fn request(
    bridge: &Bridge,
    book: &Book,
    crew: Option<&CrewSnapshot>,
    who: &Who,
    reply: &str,
) -> Option<Outcome> {
    let Asked { id, action, verb } = parse(reply)?;
    let made = |status| Outcome {
        phone: id.clone(),
        action: action.to_owned(),
        status,
    };
    if !book.claim(who) {
        return Some(made(Status::refused("turn_request_used")));
    }
    // A pause since the last request ends what every agent holds: a lease from before it is not one after it.
    if book.paused_since_last(bridge.pause.epoch()) {
        bridge.queue.ledger.end_all(Reason::Stopped);
    }
    let status = match gate(bridge, crew, who) {
        Err(code) => Status::refused(code),
        Ok(()) => {
            // Work that is lost leaves that nobody knows, never the result before it. A list sends nothing.
            if !matches!(verb, Verb::List) {
                book.record(who, &made(Status::refused("outcome_unknown")));
            }
            driver::serve(bridge, who, &id, verb)
                .await
                .unwrap_or_else(Status::refused)
        }
    };
    let outcome = made(status);
    book.record(who, &outcome);
    Some(outcome)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Asking {
    agent: String,
    task: String,
    turn_token: String,
    reply: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Taking {
    agent: String,
    task: String,
    turn_token: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    agent: String,
    task: String,
}

/// The turn as providers names it, and the crew as taken just now.
fn named(store: &Store, agent: String, task: String, token: String) -> (Who, Option<CrewSnapshot>) {
    let crew = documents::crew_snapshot(store).ok().flatten();
    (Who { agent, task, token }, crew)
}

/// The operations of `contract/operations.json`; `store` is where the crew document is read from (a test gives its own).
pub(super) async fn operate(
    bridge: &Bridge,
    book: &Book,
    store: &Store,
    op: &str,
    input: Value,
) -> Result<Value, OperationError> {
    let invalid = |_: serde_json::Error| OperationError::Invalid("the input of the operation");
    match op {
        "agent_turn_request" => {
            let Asking {
                agent,
                task,
                turn_token,
                reply,
            } = serde_json::from_value(input).map_err(invalid)?;
            let (who, crew) = named(store, agent, task, turn_token);
            let outcome = request(bridge, book, crew.as_ref(), &who, &reply).await;
            Ok(json!({ "phone": outcome }))
        }
        "take_frame" => {
            let Taking {
                agent,
                task,
                turn_token,
            } = serde_json::from_value(input).map_err(invalid)?;
            let (who, crew) = named(store, agent, task, turn_token);
            let png = take(bridge, crew.as_ref(), &who).await;
            Ok(json!({ "png": png.map(|bytes| STANDARD.encode(bytes)) }))
        }
        "fleet_moved" => Ok(super::joint::moved(bridge)),
        "local_phones" => super::local::phones(bridge, input).await,
        "phone_act" => Ok(super::local::act(bridge, input).await),
        "last_result" => {
            let Which { agent, task } = serde_json::from_value(input).map_err(invalid)?;
            Ok(json!({ "phone": book.last_result(&agent, &task) }))
        }
        _ => Err(OperationError::UnknownOperation),
    }
}
