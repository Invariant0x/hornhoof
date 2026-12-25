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
        serial_mark: None,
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
    let mut bridge = l.rig.bridge(l.lending.registry.clone());
    bridge.lending = l.lending.clone();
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
async fn each_phone_has_its_own_holder_and_stop() {
    let p = pair();
    let l = &p.l;
    l.take("a1").unwrap();
    l.lending.take("a2", &p.second).unwrap();
    assert_eq!(l.take("a3").map(drop), Err(Error::PhoneBusy));
    let stop = format!("/phones/{}/stop", l.phone);
    let said = call(&p.bridge, captain(), Method::POST, &stop, json!({})).await;
    assert_eq!(said.0, 200);
    assert!(!l.held());
    assert!(l.lending.has(&p.second, "a2"), "the other one stays");
}

#[tokio::test]
async fn a_machine_that_is_away_takes_only_its_phones_and_a_phone_that_comes_back_is_the_same() {
    let p = pair();
    // The phone is on its machine: the adb of this computer does not list it.
    p.l.rig.stand.show(NO_PHONE);
    let ids = (p.l.phone.clone(), p.second.clone());
    p.l.rig
        .facts
        .machine("m1", super::lending::Machine::Offline);
    let seen = p.look().await;
    assert_eq!(
        shown(of(&seen, &ids.0))[3..],
        [Some("computer_offline"), Some("offline")]
    );
    assert_eq!(
        shown(of(&seen, &ids.1))[3..],
        [Some("ready"), Some("available")]
    );
    p.l.rig.facts.machine("m1", super::lending::Machine::Online);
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
async fn a_phone_plugged_into_another_machine_is_the_same_phone_there_and_the_agent_keeps_it() {
    let p = pair();
    let l = &p.l;
    l.take("a1").unwrap();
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
    assert!(l.lending.has(&l.phone, "a1"));
}

#[tokio::test]
async fn two_machines_that_report_one_key_are_a_conflict_that_takes_no_orders_until_one_is_left() {
    let p = pair();
    let l = &p.l;
    let phone = l.take("a1").unwrap();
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
        l.take("a1").map(drop),
        Err(Error::NotThere(Problem::Conflict))
    );
    let work = l.lending.work();
    let order: Order = json!({ "capture": {} });
    let send = || {
        fleet::reach(
            &*p.fleet,
            &*work,
            &phone,
            order.clone(),
            Box::new(|| Ok(())),
        )
    };
    assert_eq!(
        send().await.unwrap_err(),
        Error::NotThere(Problem::Conflict)
    );
    assert!(p.fleet.ordered().is_empty(), "no order was sent");
    p.fleet.report("m2", vec![wifi(key_of_second())]);
    assert_eq!(shown(of(&p.look().await, &l.phone))[3], Some("ready"));
    send().await.unwrap();
    assert_eq!(
        p.fleet.ordered(),
        [("m1".to_owned(), key_of_first(), order.clone())]
    );
}

#[tokio::test]
async fn an_order_for_a_phone_of_a_machine_goes_to_that_machine_by_its_key_and_not_to_the_local_adb()
 {
    let p = pair();
    let phone = p.l.lending.take("a2", &p.second).unwrap();
    let work = p.l.lending.work();
    let order: Order = json!({ "shell": { "command": "input tap 10 20" } });
    let sent = fleet::reach(
        &*p.fleet,
        &*work,
        &phone,
        order.clone(),
        Box::new(|| Ok(())),
    )
    .await;
    assert!(sent.is_ok());
    assert_eq!(
        p.fleet.ordered(),
        [("m2".to_owned(), key_of_second(), order)]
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

/// The phone of `line()` on the ship, with the machines of the test beside it.
fn shipped() -> (Line, Arc<Machines>, Bridge) {
    let l = line();
    l.rig.facts.machine("m1", super::lending::Machine::Online);
    let fleet = Arc::new(Machines::default());
    let mut bridge = l.rig.bridge_on(&l.lending);
    bridge.fleet = fleet.clone();
    bridge.connect();
    (l, fleet, bridge)
}
async fn place(bridge: &Bridge, id: &str) -> (Option<String>, String) {
    let seen = views(bridge, captain()).await;
    let phone = of(&seen, id);
    let text = |k: &str| phone[k].as_str().map(str::to_owned);
    (text("machine"), text("connection").unwrap())
}
fn on(machine: Option<&str>) -> (Option<String>, String) {
    (machine.map(str::to_owned), "ready".to_owned())
}

/// The machine of the record after a look at the adb of the ship.
async fn looked(bridge: &Bridge, id: &str) -> Option<String> {
    super::view::listed(bridge, true).await;
    bridge.registry.get(id).unwrap().machine
}

#[tokio::test]
async fn a_phone_carried_by_cable_from_the_ship_to_a_computer_and_back_stays_one_record() {
    let (l, fleet, bridge) = shipped();
    assert_eq!(looked(&bridge, &l.phone).await, None);
    l.take("a1").unwrap();
    l.rig.stand.show(NO_PHONE);
    fleet.report("m1", vec![usb(key_of_first())]);
    assert_eq!(looked(&bridge, &l.phone).await.as_deref(), Some("m1"));
    assert!(l.lending.has(&l.phone, "a1"), "the agent keeps it");
    fleet.report("m1", vec![]);
    l.rig.stand.show(TWO);
    assert_eq!(looked(&bridge, &l.phone).await, None);
    assert!(l.lending.has(&l.phone, "a1"));
    let kept = l.lending.registry.list().unwrap();
    assert_eq!((kept.len(), kept[0].generation), (1, 2));
}

#[tokio::test]
async fn an_agent_that_takes_a_phone_carried_back_to_the_ship_finds_it_here() {
    let (l, fleet, bridge) = shipped();
    l.lending.registry.attach(&l.phone, Some("m1")).unwrap();
    fleet.report("m1", vec![]);
    l.rig.stand.show(TWO);
    let taken = super::driver::take(&bridge, "a1", &l.phone).await;
    assert_eq!(taken.unwrap().0.machine, None);
}

#[tokio::test]
async fn a_phone_both_the_ship_and_a_computer_see_stays_where_it_is_recorded() {
    let (l, fleet, mut bridge) = shipped();
    fleet.report("m1", vec![wifi(key_of_first())]);
    // Also by a process that has just started and has no name for it yet.
    bridge.lending.registry.names = Default::default();
    bridge.registry = bridge.lending.registry.clone();
    for _ in 0..2 {
        assert_eq!(place(&bridge, &l.phone).await, on(None));
    }
    l.lending.registry.attach(&l.phone, Some("m1")).unwrap();
    for _ in 0..2 {
        assert_eq!(place(&bridge, &l.phone).await, on(Some("m1")));
    }
}
