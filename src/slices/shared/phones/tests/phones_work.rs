//! Whose work a phone is lent for and where it stands (V1 queue.ts, presence.ts): the task and the personal
//! assistant it belongs to, an agent that is not in a running turn, the machine of the phone, another project.
//! The owners of the work are a stand-in the test sets. Nothing identifies a real phone.
use super::phones_line::*;
use super::phones_rig::*;
use super::queue::{Reason, Status};
use super::registry;
use super::work::{Machine, Turn};
use super::*;

#[tokio::test]
async fn a_task_of_another_persons_assistant_is_not_lent_the_phone() {
    let l = line();
    l.rig.facts.task("task-mate", &["assistant-mate"]);
    let a1 = agent("a1", registry::LOCAL, true);
    l.rig.facts.run("a1", "turn-a1", Some("task-mate"));
    assert_eq!(
        l.queue.acquire(&a1, &l.phone, None).unwrap_err(),
        Error::NotAllowed
    );
    assert_eq!(
        (l.held(), l.waiting()),
        (false, 0),
        "not even a place in line"
    );
    let own = agent("assistant-mate", registry::LOCAL, true);
    l.rig
        .facts
        .run("assistant-mate", "turn-assistant-mate", Some("task-mate"));
    assert_eq!(l.take(&own).task, "task-mate");
}

#[tokio::test]
async fn the_task_is_the_turns_own_or_the_one_named_and_a_turn_with_none_needs_one() {
    let l = line();
    l.rig.facts.task("task-other", &[]);
    let (a1, a2) = (
        agent("a1", registry::LOCAL, true),
        agent("a2", registry::LOCAL, true),
    );
    l.rig.facts.run("a1", "turn-a1", None);
    assert_eq!(
        l.queue.acquire(&a1, &l.phone, None).unwrap_err(),
        Error::TaskNeeded
    );
    assert_eq!(
        l.queue
            .acquire(&a1, &l.phone, Some("no-such-task"))
            .unwrap_err(),
        Error::TaskNeeded
    );
    assert_eq!(
        l.queue.acquire(&a1, &l.phone, Some("task-1")).unwrap().task,
        "task-1"
    );
    l.rig.facts.run("a2", "turn-a2", Some("task-1"));
    let queued = l.queue.acquire(&a2, &l.phone, Some("task-other")).unwrap();
    assert_eq!(
        queued.task, "task-1",
        "the turn's own task wins over the one named"
    );
}

#[tokio::test]
async fn an_agent_that_is_not_in_a_running_turn_gets_nothing() {
    let l = line();
    let without = agent("a1", registry::LOCAL, false);
    let unknown = agent("a2", registry::LOCAL, true);
    let cancelled = l.works("a3");
    l.turn_ends("a3", Turn::Cancelled);
    for me in [&without, &unknown, &cancelled] {
        assert_eq!(
            l.queue.acquire(me, &l.phone, None).unwrap_err(),
            Error::SessionGone,
            "{}",
            me.id
        );
    }
    assert_eq!((l.held(), l.waiting()), (false, 0));
}

#[tokio::test]
async fn a_machine_that_goes_offline_closes_the_lease_and_the_phone_waits_for_it() {
    let (l, other) = on_machines();
    let (a1, a2, a3) = (l.works("a1"), l.works("a2"), l.works("a3"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    l.rig.facts.machine("m1", Machine::Offline);
    assert_eq!(
        state(&l.seen(&a1, &first)),
        (Status::Ended, 0, Some(Reason::ComputerOffline))
    );
    assert_eq!(
        state(&l.seen(&a2, &second)),
        (Status::Queued, 1, None),
        "not given to the next while it is away"
    );
    assert_eq!(
        l.queue.acquire(&a3, &l.phone, None).unwrap_err(),
        Error::Unavailable
    );
    let elsewhere = l.queue.registry.holds.clone();
    assert_eq!(
        (elsewhere.held(&other), elsewhere.waiting(&other)),
        (false, 0),
        "nobody was moved to the other phone"
    );
    l.rig.facts.machine("m1", Machine::Online);
    assert_eq!(state(&l.seen(&a2, &second)), (Status::Active, 0, None));
}

#[tokio::test]
async fn a_machine_that_is_revoked_closes_the_lease_and_the_line_and_nothing_moves() {
    let (l, other) = on_machines();
    let (a1, a2, a3) = (l.works("a1"), l.works("a2"), l.works("a3"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    l.rig.facts.machine("m1", Machine::Revoked);
    assert_eq!(
        state(&l.seen(&a1, &first)),
        (Status::Ended, 0, Some(Reason::MachineRevoked))
    );
    assert_eq!(
        state(&l.seen(&a2, &second)),
        (Status::Cancelled, 0, Some(Reason::MachineRevoked))
    );
    assert_eq!(
        l.queue.acquire(&a3, &l.phone, None).unwrap_err(),
        Error::Unavailable
    );
    let elsewhere = l.queue.registry.holds.clone();
    assert_eq!(
        (elsewhere.held(&other), elsewhere.waiting(&other)),
        (false, 0)
    );
}

#[tokio::test]
async fn sessions_and_agents_of_another_project_are_apart() {
    let l = line();
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let first = l.take(&a1);
    let there = l.rig.queue("project-b");
    let stranger = agent("b1", "project-b", true);
    l.rig.facts.run("b1", "turn-b1", Some("task-1"));
    // An agent of the other project meets a refusal at every door of this one.
    assert_eq!(
        l.queue.acquire(&stranger, &l.phone, None).unwrap_err(),
        Error::NotAllowed
    );
    assert_eq!(
        l.queue.session(&stranger, &first.id).unwrap_err(),
        Error::NotAllowed
    );
    assert_eq!(
        l.queue.release(&stranger, &first.id).unwrap_err(),
        Error::NotAllowed
    );
    assert_eq!(
        reach(&l, &stranger, &first.id, "tap").await.unwrap_err(),
        Error::NotAllowed
    );
    // The other project's own queue has never heard of the session, and of the phone it refuses.
    assert_eq!(
        there.session(&stranger, &first.id).unwrap_err(),
        Error::Unknown
    );
    assert_eq!(
        there.acquire(&stranger, &l.phone, None).unwrap_err(),
        Error::NotAllowed
    );
    // An agent of this project that is not the holder meets a closed session too.
    assert_eq!(
        l.queue.session(&a2, &first.id).unwrap_err(),
        Error::SessionGone
    );
    assert_eq!(
        l.queue.release(&a2, &first.id).unwrap_err(),
        Error::SessionGone
    );
    assert_eq!(
        reach(&l, &a2, &first.id, "tap").await.unwrap_err(),
        Error::SessionGone
    );
    assert_eq!(l.rig.stand.reached(), 0);
    assert_eq!(
        l.seen(&a1, &first).status,
        Status::Active,
        "the holder is untouched"
    );
    reach(&l, &a1, &first.id, "tap").await.unwrap();
}
