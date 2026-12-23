//! What an agent sees of a phone's screen (F70-AGENT-PATH, P3): `capture` takes one picture and keeps it in memory for
//! the next turn of the same agent and task, which gets it once; Stop, a move or time end it first. Nothing of the
//! picture is in what the agent is told. The picture here is a made-up one.
use super::agent::{self, Who};
use super::phones_agent::*;
use super::phones_found::*;
use super::phones_rig::*;
use super::queue::LEASE_MS;
use super::*;

/// How long a picture may wait for the next turn: two minutes, and a millisecond more.
const TOO_LONG_MS: u64 = 2 * 60 * 1000 + 1;

fn capture(p: &Way) -> String {
    envelope(&p.l.phone, "capture", json!({}))
}
async fn take(p: &Way, who: &Who) -> Option<Vec<u8>> {
    agent::take(&p.bridge, p.crew.as_ref(), who).await
}
/// An agent captures in its first turn, which is over, and its next turn on the same task begins.
async fn captured(p: &Way) -> Who {
    let first = p.turn("a1", 1);
    assert!(done(&p.ask(&first, &capture(p)).await));
    assert_eq!(p.l.rig.stand.pictures(), 1);
    p.over(&first);
    p.turn("a1", 2)
}

#[tokio::test]
async fn a_picture_the_agent_took_is_given_once_to_its_next_turn_on_the_same_task() {
    let p = way();
    let next = captured(&p).await;
    assert_eq!(take(&p, &next).await, Some(screen_png()));
    assert_eq!(take(&p, &next).await, None, "the second time there is none");
}

#[tokio::test]
async fn stop_or_a_move_between_the_capture_and_the_turn_ends_the_picture_even_when_all_is_as_before()
 {
    for what in ["stop", "move"] {
        let p = way();
        let next = captured(&p).await;
        let (owner, id) = (principal("captain", true), p.l.phone.clone());
        let registry = &p.bridge.queue.registry;
        if what == "stop" {
            registry.set_lending(&owner, &id, false).unwrap();
            registry.set_lending(&owner, &id, true).unwrap();
        } else {
            registry.attach(&id, "m2").unwrap();
        }
        assert_eq!(take(&p, &next).await, None, "{what}");
    }
}

#[tokio::test]
async fn a_picture_older_than_two_minutes_is_not_given() {
    let p = way();
    let next = captured(&p).await;
    p.l.rig.wait(TOO_LONG_MS);
    assert_eq!(take(&p, &next).await, None);
}

#[tokio::test]
async fn a_picture_is_not_given_once_another_agent_has_had_the_phone() {
    let p = way();
    let next = captured(&p).await;
    p.l.rig.wait(LEASE_MS + 1);
    assert!(
        done(&p.tap(&p.turn("a2", 1)).await),
        "the second agent has it now"
    );
    assert_eq!(take(&p, &next).await, None);
}
