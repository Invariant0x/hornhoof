//! F70 (providers' side of the agent's way to the phones): an agent's turn on a task may end with one request for
//! the company phone, which only `shared/phones` reads and serves. This file, with turns.rs (which tells phones when
//! the turn opens and closes), is the whole of providers' part: the identity of the turn (agent, task, turn token) is
//! what providers holds, never what the reply says; the answer of phones goes into the turn's answer as `phone`; and
//! the result of the last request goes into the next turn's input as text. Nothing here starts a turn. The one
//! thing of a phone's screen that passes is the picture the agent asked for, to the model that can see it and
//! nowhere else: not into what is shown, kept, answered or logged.
use super::task_copy;
use app_platform::{activity::with_beat, operations::OperationError};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::time::Duration;

#[cfg(not(test))]
const PHONES: &str = "shared/phones";

/// How phones is reached: [`phones_op`] in the server, a stand-in in tests (as task-copies' `Call`).
pub(super) struct Phones(pub(super) task_copy::Call);

#[cfg(not(test))]
impl Default for Phones {
    fn default() -> Self {
        Self(phones_op)
    }
}

/// A test's Bridge has no phones unless the test says so: its catalog carries no slice to call.
#[cfg(test)]
impl Default for Phones {
    fn default() -> Self {
        Self(phone_turn_tests::unavailable)
    }
}

/// An operation of shared/phones, called for real.
#[cfg(not(test))]
fn phones_op(
    who: &app_core::access::Principal,
    op: &str,
    input: Value,
) -> Result<Value, OperationError> {
    app_platform::operations::call(PHONES, who, op, input, super::super::resources())
}

/// The turn as providers knows it: the agent, the task and the turn's token (the copy's mark of this turn).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub(super) agent: String,
    pub(super) task: String,
    pub(super) token: String,
}

/// The way to ask for the phone, given to a task's turn when phones is there: the requests phones reads
/// (its strict parse), with `capture` only where the model can be shown the picture. Plain text asks for nothing.
fn way(screen: bool) -> String {
    let capture = if screen {
        ", capture {} (a picture of the screen, attached to your next turn)"
    } else {
        ""
    };
    let mut way = format!(
        "Phone: your turn on this task may end with one request for the company phone, as exactly one JSON object and nothing else: {{\"phone\":{{\"id\":\"<phone id>\",\"do\":\"<do>\",\"args\":{{...}}}}}}, where do and args are one of: tap {{\"x\",\"y\"}}, swipe {{\"x1\",\"y1\",\"x2\",\"y2\"}}, key {{\"key\":\"back\" or \"home\"}}, text {{\"text\"}} (ASCII, one line), app {{\"package\"}}, url {{\"url\"}}{capture}. To see which phones there are: exactly {{\"phone\":{{\"do\":\"list\"}}}}. Anything else is plain text and does nothing. One request per turn; its result is given to you in your next turn. If a request ends with outcome_unknown, it may have been carried out: check the phone before you repeat it."
    );
    if !screen {
        way.push_str(" The picture of the phone's screen is not available to you with this model.");
    }
    way
}

/// What the input says of a picture the agent asked for: it is with the message, or there is none.
const ATTACHED: &str =
    "The picture of the phone's screen you took is attached to this message, for this turn only.";
const NO_PICTURE: &str =
    "No new picture of the phone's screen is attached; ask for capture if you need one.";

/// The most a picture is taken at, and how every PNG starts.
const PICTURE_MAX: usize = 16 * 1024 * 1024;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The longest result of the last request that is put into an input.
const LAST_MAX: usize = 1_000;

/// One operation of phones, as the agent: `Ok` is its output, `Err` the code of a refusal of the whole call:
/// `timeout`, `outcome_unknown` (phones failed after it had sent the command), or `unavailable` for anything else
/// (another refusal, an error, a task that panicked). The call is blocking, so it runs off the runtime and the turn beats meanwhile as any call does.
async fn ask(
    call: task_copy::Call,
    agent: &str,
    op: &'static str,
    input: Value,
    every: Duration,
) -> Result<Value, &'static str> {
    let who = app_platform::documents::crew_principal(agent, agent);
    let work = tokio::task::spawn_blocking(move || call(&who, op, input));
    match with_beat(Some(agent), every, work).await {
        Ok(Ok(out)) => match out.get("refused").filter(|refused| !refused.is_null()) {
            Some(refused) => Err(match refused["code"].as_str() {
                Some("timeout") => "timeout",
                Some("outcome_unknown") => "outcome_unknown",
                _ => "unavailable",
            }),
            None => Ok(out),
        },
        _ => Err("unavailable"),
    }
}

fn refusal(code: &str) -> Value {
    json!({ "refused": { "code": code } })
}

/// What phones says of the turn's reply, for the answer's `phone`: `None` when the turn has no task (phones is
/// not asked); `null` when the reply is no request; the request's result `{phone, do, status}`; or a refusal
/// `{refused: {code}}` when the call as a whole was refused. The turn's identity is the one given, never the reply's.
pub(super) async fn after_reply(
    call: task_copy::Call,
    who: Option<&Identity>,
    reply: &str,
    every: Duration,
) -> Option<Value> {
    let who = who?;
    let input = json!({
        "agent": who.agent, "task": who.task, "turnToken": who.token, "reply": reply,
    });
    let shown = match ask(call, &who.agent, "agent_turn_request", input, every).await {
        Ok(out) => match out.get("phone") {
            None => Value::Null,
            Some(phone) if phone.is_null() || phone.is_object() => phone.clone(),
            Some(_) => refusal("unavailable"),
        },
        Err(code) => refusal(code),
    };
    Some(shown)
}

/// The text for the input of a task's next turn: the way to ask and the result of the last request of this agent
/// on this task, and whether that was a picture taken; `None` when phones took no part (then the agent is not told
/// of a way it does not have).
pub(super) async fn brief(
    call: task_copy::Call,
    agent: &str,
    task: &str,
    screen: bool,
    every: Duration,
) -> Option<(String, bool)> {
    let input = json!({ "agent": agent, "task": task });
    let out = ask(call, agent, "last_result", input, every).await.ok()?;
    let mut text = way(screen);
    let mut captured = false;
    if let Some(last) = out.get("phone").filter(|phone| phone.is_object()) {
        captured = last["do"] == "capture" && last["status"] == "done";
        let last: String = last.to_string().chars().take(LAST_MAX).collect();
        text.push_str("\n\nResult of your last phone request on this task: ");
        text.push_str(&last);
    }
    Some((text, captured))
}

/// The picture phones holds for this turn, once; `None` for none, a refusal, or anything that is not a PNG of a
/// size a turn takes.
async fn take(call: task_copy::Call, who: &Identity, every: Duration) -> Option<Vec<u8>> {
    let input = json!({ "agent": who.agent, "task": who.task, "turnToken": who.token });
    let out = ask(call, &who.agent, "take_frame", input, every)
        .await
        .ok()?;
    let coded = out["png"].as_str()?;
    if coded.len() > PICTURE_MAX.div_ceil(3) * 4 {
        return None;
    }
    let png = STANDARD.decode(coded).ok()?;
    (png.len() <= PICTURE_MAX && png.starts_with(PNG)).then_some(png)
}

/// The request of a task's work turn with the brief after its message (nothing when the turn has no identity, phones
/// took no part, or the message would pass the longest one), and the picture that goes with it: taken only where
/// the model can see it (`screen`), after a capture that was done, and only when the brief that names it fits.
pub(super) async fn with_brief(
    call: task_copy::Call,
    who: Option<&Identity>,
    screen: bool,
    mut request: Value,
    every: Duration,
) -> (Value, Option<Vec<u8>>) {
    let Some(who) = who else {
        return (request, None);
    };
    let Some((mut text, captured)) = brief(call, &who.agent, &who.task, screen, every).await else {
        return (request, None);
    };
    let message = request["message"].as_str().unwrap_or_default().to_owned();
    let fits =
        |text: &str| message.chars().count() + 2 + text.chars().count() <= super::MAX_MESSAGE;
    let mut picture = None;
    // The longer of the two sentences is what must fit: nothing is taken that could not then be told.
    if screen && captured && fits(&format!("{text}\n\n{ATTACHED}")) {
        picture = take(call, who, every).await;
        text.push_str("\n\n");
        text.push_str(if picture.is_some() {
            ATTACHED
        } else {
            NO_PICTURE
        });
    }
    if fits(&text) {
        request["message"] = json!(format!("{message}\n\n{text}"));
    }
    (request, picture)
}

#[cfg(test)]
#[path = "../tests/phone_turn_tests.rs"]
mod phone_turn_tests;
