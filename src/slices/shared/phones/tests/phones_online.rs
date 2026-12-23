//! Only the machines that are online say where a phone is: the last report of a machine that went away or was revoked
//! is old, and a phone that another online machine reports now is plugged in there, not in two places. Machines `m1`
//! (the phone is recorded on it) and `m2` are the stand-in of phones_fleet.rs; keys, models and names are made up.
use super::fleet::{self, Order};
use super::joint;
use super::phones_fleet::*;
use super::phones_line::*;
use super::phones_rig::*;
use super::queue::{Reason, Status};
use super::work::Machine;
use super::*;
use serde_json::Value;

#[tokio::test]
async fn a_phone_an_away_or_revoked_machine_still_lists_is_in_the_machine_that_reports_it_now_and_not_in_conflict()
 {
    for gone in [Machine::Offline, Machine::Revoked] {
        let p = pair();
        let l = &p.l;
        let a1 = l.works("a1");
        let first = l.take(&a1);
        let before = l.queue.registry.get(&l.phone).unwrap().generation;
        // m1 goes away with the phone still in its last report; the phone shows up on m2.
        l.rig.facts.machine("m1", gone);
        p.fleet
            .report("m2", vec![wifi(key_of_second()), usb(key_of_first())]);
        joint::moved(&p.bridge);
        let seen: Vec<Value> = p.look().await;
        let phone = seen.iter().find(|v| v["id"] == l.phone.as_str()).unwrap();
        let shown = ["machine", "connection", "problem", "state"].map(|k| phone[k].as_str());
        assert_eq!(
            shown,
            [Some("m2"), Some("ready"), None, Some("available")],
            "{gone:?}"
        );
        assert_eq!(seen.len(), 2, "{gone:?}: the same record");
        let now = l.queue.registry.get(&l.phone).unwrap();
        assert_eq!(
            (now.machine.as_deref(), now.generation),
            (Some("m2"), before + 1),
            "{gone:?}: moved once, a new generation"
        );
        assert_eq!(
            reach(l, &a1, &first.id, "tap").await.unwrap_err(),
            Error::SessionGone,
            "{gone:?}"
        );
        assert_eq!(l.rig.stand.reached(), 0, "{gone:?}");
        // And an order for it now goes to m2 by its key.
        let again = l.take(&a1);
        let fleet = p.fleet.clone();
        let work = l.queue.work();
        let sent = l
            .queue
            .act(&a1, &again.id, |held| async move {
                fleet::reach(
                    &*fleet,
                    &*work,
                    &held,
                    Order::Tap(1, 1),
                    Box::new(|| Ok(())),
                )
                .await
            })
            .await;
        assert!(sent.is_ok(), "{gone:?}: {sent:?}");
        assert_eq!(
            p.fleet.ordered(),
            [("m2".to_owned(), key_of_first(), Order::Tap(1, 1))],
            "{gone:?}"
        );
    }
}

#[tokio::test]
async fn a_move_ends_the_holder_at_once_and_the_next_in_line_has_the_phone() {
    let p = pair();
    let l = &p.l;
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    assert_eq!(state(&second), (Status::Queued, 1, None));
    let before = l.queue.registry.get(&l.phone).unwrap().generation;
    p.fleet.report("m1", vec![]);
    p.fleet
        .report("m2", vec![wifi(key_of_second()), usb(key_of_first())]);
    // The report of the machine does it, in the worker of the line; the look that follows only reads.
    joint::moved(&p.bridge);
    let seen = p.look().await;
    let moved = seen.iter().find(|v| v["id"] == l.phone.as_str()).unwrap();
    assert_eq!(
        ["machine", "state"].map(|k| moved[k].as_str()),
        [Some("m2"), Some("busy")],
        "held again, by the next in line"
    );
    assert_eq!(
        state(&l.seen(&a1, &first)),
        (Status::Ended, 0, Some(Reason::Lost))
    );
    assert_eq!(state(&l.seen(&a2, &second)), (Status::Active, 0, None));
    let now = l.queue.registry.get(&l.phone).unwrap().generation;
    assert_eq!(now, before + 2, "the move, then the new holder");
    assert_eq!(l.rig.stand.reached(), 0);
}
