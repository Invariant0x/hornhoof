//! The turns of agents as providers tells them (`turn_opened`, `turn_closed`): a turn that was opened on its task is
//! served until it is closed; a closed one stays closed; a turn nobody told of is not running; and a command does not
//! go to a phone once its turn is closed. providers is played by the test. Every id, token and task is made up.
use super::agent::{self, Book, Who};
use super::phones_agent::{code, crew_with, done, envelope};
use super::phones_line::{Line, line};
use super::registry;
use super::turns::Turns;
use super::*;
use serde_json::Value;
use std::{sync::Arc, time::Duration};

/// A project with one phone whose queue and bridge go by what is told of the turns; `a1` is the agent of the crew.
fn world() -> (Arc<Turns>, Line, Bridge) {
    let turns = Arc::new(Turns::default());
    let mut l = line();
    l.queue = l.rig.queue_over(registry::LOCAL, turns.clone());
    let bridge = l.rig.bridge_on(&l.queue);
    (turns, l, bridge)
}
type Told = std::result::Result<Value, OperationError>;
fn opened(turns: &Turns, agent: &str, task: &str, token: &str) -> Told {
    let input = json!({"agent": agent, "task": task, "turnToken": token});
    turns.told("turn_opened", input)
}
fn closed(turns: &Turns, token: &str, state: &str) -> Told {
    turns.told("turn_closed", json!({"turnToken": token, "state": state}))
}
/// `a1` asks for a tap in its turn `token` of `task-1`.
async fn tap(l: &Line, bridge: &Bridge, token: &str) -> Option<agent::Outcome> {
    let who = Who {
        agent: "a1".into(),
        task: "task-1".into(),
        token: token.into(),
    };
    let crew = crew_with(&[("a1", "agent", "")]);
    let reply = envelope(&l.phone, "tap", json!({"x": 10, "y": 20}));
    agent::request(bridge, &Book::default(), Some(&crew), &who, &reply).await
}

#[tokio::test]
async fn a_turn_providers_opened_for_the_task_is_served() {
    let (turns, l, bridge) = world();
    assert_eq!(opened(&turns, "a1", "task-1", "tok-1"), Ok(json!({})));
    assert!(done(&tap(&l, &bridge, "tok-1").await));
}

#[tokio::test]
async fn a_turn_that_is_cancelled_or_over_or_was_never_opened_is_not_a_running_turn() {
    let (turns, l, bridge) = world();
    for (token, state) in [("tok-cancelled", "cancelled"), ("tok-over", "over")] {
        opened(&turns, "a1", "task-1", token).unwrap();
        assert_eq!(closed(&turns, token, state), Ok(json!({})));
    }
    for token in ["tok-cancelled", "tok-over", "tok-never"] {
        let outcome = tap(&l, &bridge, token).await;
        assert_eq!(code(&outcome), Some("turn_not_running"), "{token}");
    }
    assert_eq!(l.rig.stand.inputs().len(), 0);
}

#[tokio::test]
async fn told_again_or_out_of_order_or_after_a_panic_the_first_word_of_a_turn_stays() {
    let (turns, l, bridge) = world();
    assert_eq!(closed(&turns, "early", "over"), Ok(json!({})));
    assert_eq!(opened(&turns, "a1", "task-1", "early"), Ok(json!({})));
    let outcome = tap(&l, &bridge, "early").await;
    assert_eq!(code(&outcome), Some("turn_not_running"), "closed stays");
    opened(&turns, "a1", "task-1", "tok").unwrap();
    assert_eq!(opened(&turns, "a1", "task-1", "tok"), Ok(json!({})));
    for (agent, task) in [("a2", "task-1"), ("a1", "task-2")] {
        let other = opened(&turns, agent, task, "tok");
        assert!(matches!(other, Err(OperationError::Invalid(_))));
    }
    assert!(done(&tap(&l, &bridge, "tok").await), "the first stays");
    let extra = json!({"turnToken": "tok", "state": "over", "agent": "a1"});
    for bad in [
        closed(&turns, "tok", "running"),
        turns.told("turn_closed", extra),
    ] {
        assert!(matches!(bad, Err(OperationError::Invalid(_))));
    }
    turns.poison();
    assert_eq!(closed(&turns, "tok", "cancelled"), Ok(json!({})));
    let outcome = tap(&l, &bridge, "tok").await;
    assert_eq!(code(&outcome), Some("turn_not_running"));
}

#[tokio::test]
async fn a_turn_closed_between_the_request_and_the_command_sends_nothing() {
    let (turns, l, bridge) = world();
    opened(&turns, "a1", "task-1", "tok").unwrap();
    let (open, knock) = l.rig.stand.shut();
    let told = turns.clone();
    // The request has passed its checks and asks the phone who it is: the turn ends before the command goes.
    let meanwhile = std::thread::spawn(move || {
        knock.recv_timeout(Duration::from_secs(10)).unwrap();
        closed(&told, "tok", "over").unwrap();
        open.send(()).unwrap();
    });
    let outcome = tap(&l, &bridge, "tok").await;
    meanwhile.join().unwrap();
    assert!(!done(&outcome));
    assert_eq!(l.rig.stand.inputs().len(), 0);
}
