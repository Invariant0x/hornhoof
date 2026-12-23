//! The phones of two machines in one list of the project (F69): machine `m1` has a phone on USB, machine `m2` one on
//! Wi-Fi. A machine reports its phones as {key, model, transport, status} and carries out the orders sent to it by
//! the key; this slice never sees their serial or address, and the key is nowhere in an answer. The machines are a
//! stand-in the test sets. What F69 does not say yet (how a machine reports, what an order looks like) is assumed in
//! `fleet.rs`. Every key, model and name here is made up.
use super::fleet::{self, Answer, Fleet, Guard, Order, Reported, Standing, Transport};
use super::joint;
use super::phones_line::*;
use super::phones_rig::*;
use super::presence::Problem;
use super::queue::{Reason, Status};
use super::tests::json_body;
use super::*;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// What the machines of the project report and what they were ordered.
#[derive(Default)]
pub(super) struct Machines {
    reports: Mutex<HashMap<String, Vec<Reported>>>,
    orders: Mutex<Vec<(String, String, Order)>>,
}
impl Machines {
    pub(super) fn report(&self, machine: &str, phones: Vec<Reported>) {
        self.reports.lock().unwrap().insert(machine.into(), phones);
    }
    pub(super) fn ordered(&self) -> Vec<(String, String, Order)> {
        self.orders.lock().unwrap().clone()
    }
}
impl Fleet for Machines {
    fn machines(&self) -> Vec<String> {
        self.reports.lock().unwrap().keys().cloned().collect()
    }
    fn phones(&self, machine: &str) -> Option<Vec<Reported>> {
        self.reports.lock().unwrap().get(machine).cloned()
    }
    fn order<'a>(&'a self, machine: &'a str, key: &'a str, order: Order, _: Guard) -> Answer<'a> {
        Box::pin(async move {
            let said = (machine.to_owned(), key.to_owned(), order);
            self.orders.lock().unwrap().push(said);
            Ok(Vec::new())
        })
    }
}
pub(super) fn seen_as(
    key: String,
    model: &str,
    transport: Transport,
    standing: Standing,
) -> Reported {
    Reported {
        hardware_key: key,
        model: Some(model.to_owned()),
        transport,
        standing,
    }
}
pub(super) fn usb(key: String) -> Reported {
    seen_as(key, "Usb Remote", Transport::Usb, Standing::Device)
}
pub(super) fn wifi(key: String) -> Reported {
    seen_as(key, "Wifi Remote", Transport::Wifi, Standing::Device)
}

pub(super) struct Pair {
    pub l: Line,
    /// The id of the Wi-Fi phone of `m2`; `l.phone` is the USB phone of `m1`.
    pub second: String,
    pub fleet: Arc<Machines>,
    pub bridge: Bridge,
}
pub(super) fn pair() -> Pair {
    let (l, second) = on_machines();
    let fleet = Arc::new(Machines::default());
    fleet.report("m1", vec![usb(key_of_first())]);
    fleet.report("m2", vec![wifi(key_of_second())]);
    let mut bridge = l.rig.bridge(l.queue.registry.clone());
    bridge.queue = l.queue.clone();
    bridge.fleet = fleet.clone();
    bridge.connect();
    Pair {
        l,
        second,
        fleet,
        bridge,
    }
}
impl Pair {
    pub(super) async fn look(&self) -> Vec<Value> {
        views(&self.bridge, captain()).await
    }
}
fn of<'a>(seen: &'a [Value], id: &str) -> &'a Value {
    seen.iter().find(|v| v["id"] == id).expect("it is listed")
}
fn shown(v: &Value) -> [Option<&str>; 5] {
    let text = |k: &str| v[k].as_str();
    [
        text("machine"),
        text("model"),
        text("transport"),
        text("connection"),
        text("state"),
    ]
}

#[tokio::test]
async fn phones_of_two_machines_are_in_one_list_each_with_its_machine_model_and_transport() {
    let p = pair();
    let seen = p.look().await;
    assert_eq!(seen.len(), 2);
    assert_ne!(of(&seen, &p.l.phone)["id"], of(&seen, &p.second)["id"]);
    assert_eq!(
        shown(of(&seen, &p.l.phone)),
        [
            Some("m1"),
            Some("Usb Remote"),
            Some("usb"),
            Some("ready"),
            Some("available")
        ]
    );
    assert_eq!(
        shown(of(&seen, &p.second)),
        [
            Some("m2"),
            Some("Wifi Remote"),
            Some("wifi"),
            Some("ready"),
            Some("available")
        ]
    );
    let again = p.look().await;
    let ids = |v: &[Value]| v.iter().map(|p| p["id"].clone()).collect::<Vec<_>>();
    assert_eq!(ids(&seen), ids(&again), "the same ids at the next look");
}

#[tokio::test]
async fn each_phone_has_its_own_lease_line_and_stop() {
    let p = pair();
    let l = &p.l;
    let (a1, a2, a3) = (l.works("a1"), l.works("a2"), l.works("a3"));
    let first = l.take(&a1);
    let second = l.queue.acquire(&a2, &p.second, None).unwrap();
    assert_eq!(
        (state(&first), state(&second)),
        ((Status::Active, 0, None), (Status::Active, 0, None))
    );
    let third = l.take(&a3);
    assert_eq!(state(&third), (Status::Queued, 1, None));
    assert_eq!(
        l.queue.registry.holds.waiting(&p.second),
        0,
        "the other line is empty"
    );
    let stop = format!("/phones/{}/stop", l.phone);
    assert_eq!(
        call(&p.bridge, captain(), Method::POST, &stop, json!({}))
            .await
            .0,
        200
    );
    assert_eq!(
        state(&l.seen(&a1, &first)),
        (Status::Ended, 0, Some(Reason::Stopped))
    );
    assert_eq!(
        state(&l.seen(&a3, &third)),
        (Status::Cancelled, 0, Some(Reason::Stopped))
    );
    assert_eq!(
        state(&l.queue.session(&a2, &second.id).unwrap()),
        (Status::Active, 0, None)
    );
    reach(l, &a2, &second.id, "tap").await.unwrap();
}

#[tokio::test]
async fn a_machine_that_is_away_takes_only_its_phones_and_a_phone_that_comes_back_is_the_same() {
    let p = pair();
    let ids = (p.l.phone.clone(), p.second.clone());
    p.l.rig.facts.machine("m1", super::work::Machine::Offline);
    let seen = p.look().await;
    assert_eq!(
        shown(of(&seen, &ids.0))[3..],
        [Some("computer_offline"), Some("offline")]
    );
    assert_eq!(
        shown(of(&seen, &ids.1))[3..],
        [Some("ready"), Some("available")]
    );
    p.l.rig.facts.machine("m1", super::work::Machine::Online);
    // The Wi-Fi phone drops out of the report of its machine, and later returns.
    p.fleet.report("m2", vec![]);
    let seen = p.look().await;
    let gone = of(&seen, &ids.1);
    assert_eq!(
        (
            gone["connection"].as_str(),
            gone["problem"].as_str(),
            gone["state"].as_str()
        ),
        (Some("not_connected"), Some("not_listed"), Some("offline"))
    );
    assert_eq!(shown(of(&seen, &ids.0))[3], Some("ready"));
    for (standing, problem) in [
        (Standing::Unauthorized, "unauthorized"),
        (Standing::Offline, "offline"),
    ] {
        p.fleet.report(
            "m2",
            vec![seen_as(
                key_of_second(),
                "Wifi Remote",
                Transport::Wifi,
                standing,
            )],
        );
        let seen = p.look().await;
        assert_eq!(of(&seen, &ids.1)["problem"].as_str(), Some(problem));
    }
    p.fleet.report("m2", vec![wifi(key_of_second())]);
    let back = p.look().await;
    assert_eq!(
        shown(of(&back, &ids.1))[3..],
        [Some("ready"), Some("available")]
    );
    assert_eq!(back.len(), 2, "one record, not a new one");
}

#[tokio::test]
async fn a_phone_plugged_into_another_machine_is_the_same_phone_there_and_the_old_session_is_gone()
{
    let p = pair();
    let l = &p.l;
    let a1 = l.works("a1");
    let first = l.take(&a1);
    // It is unplugged from m1 and plugged into m2.
    p.fleet.report("m1", vec![]);
    p.fleet
        .report("m2", vec![wifi(key_of_second()), usb(key_of_first())]);
    joint::moved(&p.bridge);
    let seen = p.look().await;
    let moved = of(&seen, &l.phone);
    assert_eq!(
        (moved["machine"].as_str(), moved["connection"].as_str()),
        (Some("m2"), Some("ready"))
    );
    assert_eq!(seen.len(), 2, "the same record, not a second one");
    assert_eq!(
        reach(l, &a1, &first.id, "tap").await.unwrap_err(),
        Error::SessionGone
    );
    assert_eq!(l.rig.stand.reached(), 0);
    let fresh = l.take(&a1);
    assert_eq!(fresh.status, Status::Active);
    assert_ne!(fresh.id, first.id, "nothing was carried over");
}

#[tokio::test]
async fn two_machines_that_report_one_key_are_a_conflict_that_takes_no_orders_until_one_is_left() {
    let p = pair();
    let l = &p.l;
    let (a1, a3) = (l.works("a1"), l.works("a3"));
    let first = l.take(&a1);
    p.fleet
        .report("m2", vec![wifi(key_of_second()), usb(key_of_first())]);
    let seen = p.look().await;
    let both = of(&seen, &l.phone);
    assert_eq!(
        (
            both["connection"].as_str(),
            both["problem"].as_str(),
            both["state"].as_str()
        ),
        (Some("conflict"), Some("conflict"), Some("offline"))
    );
    assert_eq!(
        l.queue.acquire(&a3, &l.phone, None).unwrap_err(),
        Error::NotThere(Problem::Conflict)
    );
    let fleet = p.fleet.clone();
    let work = l.queue.work();
    let order = |fleet: Arc<Machines>| {
        let work = work.clone();
        move |held| async move {
            fleet::reach(
                &*fleet,
                &*work,
                &held,
                Order::Tap(1, 1),
                Box::new(|| Ok(())),
            )
            .await
        }
    };
    let refused = l.queue.act(&a1, &first.id, order(fleet.clone())).await;
    assert_eq!(refused.unwrap_err(), Error::NotThere(Problem::Conflict));
    assert!(p.fleet.ordered().is_empty(), "no order was sent");
    p.fleet.report("m2", vec![wifi(key_of_second())]);
    assert_eq!(shown(of(&p.look().await, &l.phone))[3], Some("ready"));
    l.queue.act(&a1, &first.id, order(fleet)).await.unwrap();
    assert_eq!(
        p.fleet.ordered(),
        [("m1".to_owned(), key_of_first(), Order::Tap(1, 1))]
    );
}

#[tokio::test]
async fn an_order_for_a_phone_of_a_machine_goes_to_that_machine_by_its_key_and_not_to_the_local_adb()
 {
    let p = pair();
    let a2 = p.l.works("a2");
    let held = p.l.queue.acquire(&a2, &p.second, None).unwrap();
    let fleet = p.fleet.clone();
    let work = p.l.queue.work();
    let sent =
        p.l.queue
            .act(&a2, &held.id, |held| async move {
                fleet::reach(
                    &*fleet,
                    &*work,
                    &held,
                    Order::Tap(10, 20),
                    Box::new(|| Ok(())),
                )
                .await
            })
            .await;
    assert!(sent.is_ok());
    assert_eq!(
        p.fleet.ordered(),
        [("m2".to_owned(), key_of_second(), Order::Tap(10, 20))]
    );
    assert_eq!(
        p.l.rig.stand.reached(),
        0,
        "not one call went to the adb of this computer"
    );
}

#[tokio::test]
async fn the_panel_of_this_computer_lists_only_its_own_phones_and_no_answer_has_a_key() {
    let p = pair();
    let (status, panel) = call(&p.bridge, captain(), Method::GET, "/", Value::Null).await;
    assert_eq!(status, 200);
    let models: Vec<_> = panel["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["model"].as_str().unwrap())
        .collect();
    assert_eq!(
        models,
        ["Usb One", "Wifi Two"],
        "not the phones of the machines"
    );
    let mut said = vec![panel.to_string()];
    p.fleet
        .report("m2", vec![wifi(key_of_second()), usb(key_of_first())]);
    for path in [
        "/phones".to_owned(),
        format!("/phones/{}", p.l.phone),
        format!("/phones/{}", p.second),
    ] {
        said.push(
            call(
                &p.bridge,
                who("mate", false),
                Method::GET,
                &path,
                Value::Null,
            )
            .await
            .1
            .to_string(),
        );
    }
    let refused = Error::NotThere(Problem::Conflict).into_response();
    said.push(json_body(refused).await.to_string());
    for text in said {
        for secret in [key_of_first(), key_of_second()] {
            assert!(
                !text.contains(&secret) && !text.contains("hardware"),
                "{text}"
            );
        }
    }
}
