//! One holder per phone, whoever it is (the owner's decision): a person's screen on a phone of this computer holds
//! it like an agent's session does. An agent that asks for such a phone stands in line, is not refused and does not
//! displace the person; when the screen is closed the first in line has the phone. (An agent that holds a phone
//! makes a person's screen Busy: phones_queue.rs. The same person choosing another phone: tests.rs.)
//! The owners of the work and adb are stand-ins the test sets. Nothing identifies a real phone.
use super::phones_line::*;
use super::phones_rig::*;
use super::queue::Status;
use super::*;

#[tokio::test]
async fn an_agent_asking_for_a_phone_a_person_controls_waits_in_line_and_does_not_touch_it() {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    let usb = listed(&bridge, "Usb One").await;
    let screen = bridge.open("a", &usb, false).await.unwrap().session;
    let reached = l.rig.stand.reached();
    let a1 = l.works("a1");
    let asked = l.take(&a1);
    assert_eq!(
        state(&asked),
        (Status::Queued, 1, None),
        "in line, not active and not refused"
    );
    assert_eq!((l.held(), l.waiting()), (false, 1));
    assert_eq!(
        reach(&l, &a1, &asked.id, "tap").await.unwrap_err(),
        Error::SessionGone
    );
    assert_eq!(
        l.rig.stand.reached(),
        reached,
        "not one call from the agent went to adb"
    );
    assert_ne!(
        bridge.frame("a", &screen).await.err(),
        Some(Error::Gone),
        "the person's screen was not interrupted"
    );
}

#[tokio::test]
async fn when_the_person_closes_the_screen_the_first_in_line_has_the_phone() {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    let usb = listed(&bridge, "Usb One").await;
    let screen = bridge.open("a", &usb, false).await.unwrap().session;
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    assert_eq!(
        (l.seen(&a1, &first).position, l.seen(&a2, &second).position),
        (1, 2)
    );
    bridge.stop("a", &screen).unwrap();
    assert_eq!(state(&l.seen(&a1, &first)), (Status::Active, 0, None));
    assert_eq!(state(&l.seen(&a2, &second)), (Status::Queued, 1, None));
    reach(&l, &a1, &first.id, "tap").await.unwrap();
}

#[tokio::test]
async fn a_persons_screen_on_one_phone_does_not_hold_the_agents_of_another() {
    let l = line();
    let second_phone = l
        .queue
        .registry
        .register(
            &principal("captain", true),
            found_second_here("192.0.2.7:5555"),
            "Second",
        )
        .unwrap()
        .id;
    let bridge = l.rig.bridge_on(&l.queue);
    let usb = listed(&bridge, "Usb One").await;
    bridge.open("a", &usb, false).await.unwrap();
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let elsewhere = l.queue.acquire(&a1, &second_phone, None).unwrap();
    assert_eq!(
        state(&elsewhere),
        (Status::Active, 0, None),
        "the other phone is free"
    );
    assert_eq!(state(&l.take(&a2)).0, Status::Queued, "this one is not");
}
