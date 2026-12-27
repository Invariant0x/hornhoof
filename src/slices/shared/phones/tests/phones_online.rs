//! Only the machines that are online say where a phone is: the last report of a machine that went away or was revoked
//! is old, and a phone that another online machine reports now is plugged in there, not in two places. Machines `m1`
//! (the phone is recorded on it) and `m2` are the stand-in of phones_fleet.rs; keys, models and names are made up.
use super::fleet;
use super::joint;
use super::lending::Machine;
use super::phones_fleet::*;
use super::phones_rig::*;
use serde_json::{Value, json};

#[tokio::test]
async fn a_phone_an_away_or_revoked_machine_still_lists_is_in_the_machine_that_reports_it_now_and_not_in_conflict()
 {
    for gone in [Machine::Offline, Machine::Revoked] {
        let p = pair();
        let l = &p.l;
        let held = l.take("a1").unwrap();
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
            [Some("m2"), Some("ready"), None, Some("busy")],
            "{gone:?}: the agent keeps it"
        );
        assert_eq!(seen.len(), 2, "{gone:?}: the same record");
        let now = l.lending.registry.get(&l.phone).unwrap();
        assert_eq!(
            (now.machine.as_deref(), now.generation),
            (Some("m2"), held.generation + 1),
            "{gone:?}: moved once, a new generation"
        );
        // And an order for it now goes to m2 by its key.
        let work = l.lending.work();
        let order = json!({ "capture": {} });
        fleet::reach(&*p.fleet, &*work, &now, order.clone(), Box::new(|| Ok(())))
            .await
            .unwrap();
        assert_eq!(
            p.fleet.ordered(),
            [("m2".to_owned(), key_of_first(), order)],
            "{gone:?}"
        );
    }
}
