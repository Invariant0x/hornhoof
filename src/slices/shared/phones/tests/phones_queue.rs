//! Who holds a phone and who waits for it (V1 queue.ts): a first-in first-out line and nobody displaced, a lease of
//! thirty seconds that an action renews, a turn that ends, Stop by the phone's person. The owners of the work are a
//! stand-in the test sets; adb is a recording stand-in. Nothing identifies a real phone.
use super::phones_line::*;
use super::phones_rig::*;
use super::queue::{Reason, Status};
use super::work::Turn;
use super::*;

#[tokio::test]
async fn the_first_agent_gets_the_phone_and_the_others_wait_in_line_in_order() {
    let l = line();
    let (a1, a2, a3) = (l.works("a1"), l.works("a2"), l.works("a3"));
    let first = l.take(&a1);
    assert_eq!(
        (state(&first), first.task.as_str()),
        ((Status::Active, 0, None), "task-1")
    );
    let (second, third) = (l.take(&a2), l.take(&a3));
    assert_eq!(
        (state(&second), state(&third)),
        ((Status::Queued, 1, None), (Status::Queued, 2, None))
    );
    assert_eq!((l.held(), l.waiting()), (true, 2));
    let done = l.queue.release(&a1, &first.id).unwrap();
    assert_eq!(state(&done), (Status::Ended, 0, Some(Reason::Completed)));
    assert_eq!(state(&l.seen(&a2, &second)), (Status::Active, 0, None));
    assert_eq!(state(&l.seen(&a3, &third)), (Status::Queued, 1, None));
    assert_eq!((l.held(), l.waiting()), (true, 1));
}

#[tokio::test]
async fn the_same_turn_asking_again_gets_the_same_session_or_the_same_place() {
    let l = line();
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    assert_eq!(l.take(&a1).id, first.id);
    let again = l.take(&a2);
    assert_eq!((again.id.as_str(), again.position), (second.id.as_str(), 1));
    assert_eq!(l.waiting(), 1, "it did not join the line twice");
}

#[tokio::test]
async fn an_agent_in_line_cannot_act_and_nothing_reaches_the_phone() {
    let l = line();
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let first = l.take(&a1);
    let second = l.take(&a2);
    for what in ["capture", "tap", "text"] {
        let refused = reach(&l, &a2, &second.id, what).await.unwrap_err();
        assert_eq!(refused, Error::SessionGone, "{what}");
    }
    assert_eq!(l.rig.stand.reached(), 0, "not one call went to adb");
    reach(&l, &a1, &first.id, "tap").await.unwrap();
    assert_eq!(l.rig.stand.reached(), 1, "the holder's action does");
}

#[tokio::test]
async fn a_phone_that_is_not_lent_is_refused_at_once_and_no_one_waits_for_it() {
    let l = line();
    let a1 = l.works("a1");
    let owner = principal("captain", true);
    l.queue
        .registry
        .set_lending(&owner, &l.phone, false)
        .unwrap();
    assert_eq!(
        l.queue.acquire(&a1, &l.phone, None).unwrap_err(),
        Error::Stopped
    );
    assert_eq!((l.held(), l.waiting()), (false, 0));
    l.queue
        .registry
        .set_lending(&owner, &l.phone, true)
        .unwrap();
    assert_eq!(l.take(&a1).status, Status::Active);
}

#[tokio::test]
async fn a_turn_that_is_cancelled_or_over_gives_the_phone_to_the_next() {
    for (how, why) in [
        (Turn::Cancelled, Reason::Cancelled),
        (Turn::Over, Reason::Lost),
    ] {
        let l = line();
        let (a1, a2) = (l.works("a1"), l.works("a2"));
        let (first, second) = (l.take(&a1), l.take(&a2));
        l.turn_ends("a1", how.clone());
        assert_eq!(
            state(&l.seen(&a2, &second)),
            (Status::Active, 0, None),
            "{how:?}"
        );
        assert_eq!(
            state(&l.seen(&a1, &first)),
            (Status::Ended, 0, Some(why)),
            "{how:?}"
        );
        assert_eq!(
            reach(&l, &a1, &first.id, "tap").await.unwrap_err(),
            Error::SessionGone
        );
        assert_eq!(l.rig.stand.reached(), 0);
    }
}

#[tokio::test]
async fn a_turn_that_ended_while_waiting_is_passed_over() {
    let l = line();
    let (a1, a2, a3) = (l.works("a1"), l.works("a2"), l.works("a3"));
    let first = l.take(&a1);
    let (gone, next) = (l.take(&a2), l.take(&a3));
    l.turn_ends("a2", Turn::Over);
    l.queue.release(&a1, &first.id).unwrap();
    assert_eq!(state(&l.seen(&a3, &next)), (Status::Active, 0, None));
    assert_eq!(
        state(&l.seen(&a2, &gone)),
        (Status::Cancelled, 0, Some(Reason::Lost))
    );
}

#[tokio::test]
async fn a_lease_lasts_thirty_seconds_and_an_action_renews_it() {
    let l = line();
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    l.rig.wait(29_000);
    reach(&l, &a1, &first.id, "tap").await.unwrap();
    l.rig.wait(29_000);
    assert_eq!(
        l.seen(&a1, &first).status,
        Status::Active,
        "58 s in, 29 s after the action"
    );
    assert_eq!(l.seen(&a2, &second).status, Status::Queued);
    l.rig.wait(31_000);
    assert_eq!(
        state(&l.seen(&a1, &first)),
        (Status::Ended, 0, Some(Reason::Lost))
    );
    assert_eq!(state(&l.seen(&a2, &second)), (Status::Active, 0, None));
    assert_eq!(
        reach(&l, &a1, &first.id, "tap").await.unwrap_err(),
        Error::SessionGone
    );
}

#[tokio::test]
async fn stop_by_the_phones_person_cancels_the_line_ends_the_holder_and_refuses_new_ones() {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    let (a1, a2, a3) = (l.works("a1"), l.works("a2"), l.works("a3"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    let stop = format!("/phones/{}/stop", l.phone);
    assert_eq!(
        call(&bridge, captain(), Method::POST, &stop, json!({}))
            .await
            .0,
        200
    );
    assert_eq!(
        state(&l.seen(&a1, &first)),
        (Status::Ended, 0, Some(Reason::Stopped))
    );
    assert_eq!(
        state(&l.seen(&a2, &second)),
        (Status::Cancelled, 0, Some(Reason::Stopped))
    );
    assert_eq!((l.held(), l.waiting()), (false, 0));
    assert_eq!(
        l.queue.acquire(&a3, &l.phone, None).unwrap_err(),
        Error::Stopped
    );
    let resume = format!("/phones/{}/resume", l.phone);
    assert_eq!(
        call(&bridge, captain(), Method::POST, &resume, json!({}))
            .await
            .0,
        200
    );
    let fresh = l.take(&a3);
    assert_eq!(fresh.status, Status::Active);
    assert_ne!(fresh.id, first.id);
}

#[tokio::test]
async fn a_person_cannot_take_the_screen_of_a_phone_an_agent_holds() {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    let a1 = l.works("a1");
    let first = l.take(&a1);
    let device = listed(&bridge, "Usb One").await;
    let open = |device: String| json!({"device": device});
    assert_eq!(
        call(
            &bridge,
            captain(),
            Method::POST,
            "/open",
            open(device.clone())
        )
        .await,
        (409, json!({"error": "busy"}))
    );
    assert_eq!(
        l.seen(&a1, &first).status,
        Status::Active,
        "the agent was not displaced"
    );
    l.queue.release(&a1, &first.id).unwrap();
    let opened = call(&bridge, captain(), Method::POST, "/open", open(device)).await;
    assert_eq!(opened.0, 200);
    assert!(opened.1["session"].is_string());
}
