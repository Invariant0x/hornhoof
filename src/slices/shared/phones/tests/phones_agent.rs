//! What an agent does to a phone: it takes it, one command goes to it, and whoever else asks is refused. The
//! machines and adb are stand-ins the test sets. Every id, name and serial here is made up.
use super::lines::{self, Said};
use super::phones_line::*;
use super::phones_rig::*;
use super::*;
use serde_json::Value;

/// What a line was answered.
#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    /// Done, with whatever the phone printed.
    Done,
    Png(Vec<u8>),
    Json(Value),
    Refused(&'static str),
}
/// One thing asked of the phones by `agent`.
pub(super) async fn asked(bridge: &Bridge, agent: &str, body: &str) -> Outcome {
    let body = serde_json::from_str(body).unwrap();
    match lines::say(bridge, agent, body).await {
        Ok(Said::Png(png)) => Outcome::Png(png),
        Ok(Said::Json(said)) if said == json!({ "done": true }) || said["output"].is_string() => {
            Outcome::Done
        }
        Ok(Said::Json(said)) => Outcome::Json(said),
        Err(no) => Outcome::Refused(no.code),
    }
}
pub(super) fn envelope(id: &str, action: &str, mut args: Value) -> String {
    args["do"] = action.into();
    args["phone"] = id.into();
    args.to_string()
}
pub(super) fn code(outcome: &Outcome) -> Option<&str> {
    match outcome {
        Outcome::Refused(code) => Some(code),
        _ => None,
    }
}
pub(super) fn done(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Done)
}

pub(super) struct Way {
    pub(super) l: Line,
    pub(super) bridge: Bridge,
}
pub(super) fn way() -> Way {
    let l = line();
    let bridge = l.rig.bridge_on(&l.lending);
    Way { l, bridge }
}
pub(super) fn tap_at() -> Value {
    json!({ "command": "input tap 10 20" })
}
impl Way {
    pub(super) async fn ask(&self, agent: &str, body: &str) -> Outcome {
        asked(&self.bridge, agent, body).await
    }
    pub(super) async fn tap(&self, agent: &str) -> Outcome {
        let body = envelope(&self.l.phone, "shell", tap_at());
        self.ask(agent, &body).await
    }
    pub(super) fn inputs(&self) -> usize {
        self.l.rig.stand.inputs().len()
    }
}

#[tokio::test]
async fn any_command_goes_to_the_phone_as_it_was_written_one_call_each() {
    let p = way();
    let id = p.l.phone.clone();
    for command in [
        "input text 'a b'",
        "input keyevent --longpress KEYCODE_APP_SWITCH",
    ] {
        let before = p.l.rig.stand.reached();
        let body = envelope(&id, "shell", json!({ "command": command }));
        assert!(done(&p.ask("a1", &body).await), "{command}");
        assert_eq!(p.l.rig.stand.reached(), before + 1, "{command}");
        assert_eq!(p.l.rig.stand.inputs().last().unwrap(), command);
    }
}

#[tokio::test]
async fn what_is_not_a_request_sends_nothing() {
    let p = way();
    let id = p.l.phone.clone();
    for body in [
        envelope(&id, "shell", json!({})),
        envelope(&id, "shell", json!({ "command": "" })),
        envelope(&id, "tap", json!({ "x": 1, "y": 2 })),
    ] {
        let refused = p.ask("a1", &body).await;
        assert_eq!(code(&refused), Some("invalid_action"), "{body}");
    }
    assert_eq!(p.inputs(), 0);
}

#[tokio::test]
async fn a_command_that_is_not_answered_may_have_been_done_and_the_phone_stays_the_agents() {
    let p = way();
    p.l.rig.stand.stall();
    assert_eq!(code(&p.tap("a1").await), Some("outcome_unknown"));
    assert_eq!(p.inputs(), 1, "not repeated");
    assert!(p.l.lending.has(&p.l.phone, "a1"));
}

#[tokio::test]
async fn a_stop_after_the_command_went_is_outcome_unknown_and_not_a_word_that_nothing_was_done() {
    let p = way();
    let (lending, phone) = (p.l.lending.clone(), p.l.phone.clone());
    p.l.rig.stand.meanwhile(move || lending.stop(&phone));
    assert_eq!(code(&p.tap("a1").await), Some("outcome_unknown"));
    assert_eq!(p.inputs(), 1, "the command went");
}

#[tokio::test]
async fn stop_and_pause_refuse_at_once_and_a_pause_frees_nothing() {
    let p = way();
    assert!(done(&p.tap("a1").await));
    p.bridge.pause.set(true);
    assert_eq!(code(&p.tap("a1").await), Some("paused"));
    p.bridge.pause.set(false);
    assert!(p.l.lending.has(&p.l.phone, "a1"));
    let stop = format!("/phones/{}/stop", p.l.phone);
    let said = call(&p.bridge, captain(), Method::POST, &stop, json!({})).await;
    assert_eq!(said.0, 200);
    assert_eq!(code(&p.tap("a1").await), Some("phone_stopped"));
    assert_eq!(
        p.inputs(),
        1,
        "after the first command nothing else was sent"
    );
}

#[tokio::test]
async fn pause_during_list_refuses_take_and_leaves_phone_free() {
    let mut p = way();
    let pause = p.bridge.pause.clone();
    let inner = p.bridge.adb.mock.take().unwrap();
    p.bridge.adb.mock = Some(std::sync::Arc::new(move |args, stdin| {
        let said = inner(args, stdin)?;
        if args.get(4) == Some(&"devices") {
            pause.set(true);
        }
        Ok(said)
    }));
    let body = envelope(&p.l.phone, "take", json!({}));
    assert_eq!(code(&p.ask("a1", &body).await), Some("paused"));
    assert_eq!(p.l.lending.holder(&p.l.phone), None);
}
