//! The phones' side of the joint with the machines of the project (F69): what they tell of their state, the order to a
//! phone of theirs that they take, the two words for an order that took too long, and that a plain look at the phones
//! writes nothing. The machines are the scene of phones_seam.rs; every key, name and machine here is made up.
use super::agent::{self, Book, Outcome, Who};
use super::keys::Keys;
use super::line;
use super::machines::{Joined, ORDER_MAX_MS};
use super::phones_agent::{code, crew_with, done, envelope, way};
use super::phones_fleet::{pair, usb, wifi};
use super::phones_rig::*;
use super::phones_seam::*;
use super::queue::{Queue, Status};
use super::work::Turn;
use super::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};

#[path = "phones_far.rs"]
mod phones_far;
#[path = "phones_key.rs"]
mod phones_key;
#[path = "phones_lost.rs"]
mod phones_lost;
#[path = "phones_orders.rs"]
mod phones_orders;
#[path = "phones_state.rs"]
mod phones_state;

struct Joint {
    rig: Rig,
    scene: Arc<Scene>,
    bridge: Bridge,
    queue: Queue,
    phone: String,
}
/// A project whose phone is on machine `m1` (its owner is `mate`), the bridge asking the machines through the scene.
async fn joint() -> Joint {
    let rig = rig();
    rig.facts.task("task-1", &[]);
    let scene = Scene::new();
    scene.machine("m1", "online", Some("mate"));
    scene.reports("m1", Some(vec![usb(key_of_first())]));
    let linked = scene.linked();
    let work = Joined::new(rig.facts.clone(), linked.clone());
    let queue = rig.queue_over(registry::LOCAL, Arc::new(work));
    let mut bridge = rig.bridge_on(&queue);
    bridge.join(linked);
    scene.serve(&bridge);
    let owner = principal("captain", true);
    let found = found_on("m1", "USBPHONE01");
    let phone = queue.registry.register(&owner, found, "First").unwrap().id;
    Joint {
        rig,
        scene,
        bridge,
        queue,
        phone,
    }
}
impl Joint {
    async fn shown(&self) -> [Option<String>; 2] {
        let seen = views(&self.bridge, captain()).await;
        let phone = seen.iter().find(|v| v["id"] == self.phone.as_str());
        let phone = phone.expect("the phone is listed");
        ["connection", "problem"].map(|k| phone[k].as_str().map(str::to_owned))
    }
    async fn taps(&self, n: u32) -> Option<Outcome> {
        self.asks(n, "tap", json!({"x": 10, "y": 20})).await
    }
    /// An agent of its own, in a turn of its own, asks one thing of the phone; the turn is over after.
    async fn asks(&self, n: u32, verb: &str, args: Value) -> Option<Outcome> {
        let agent = format!("a{n}");
        let token = format!("turn-{agent}");
        self.rig.facts.run(&agent, &token, Some("task-1"));
        let who = Who {
            agent: agent.clone(),
            task: "task-1".into(),
            token: token.clone(),
        };
        let crew = crew_with(&[(agent.as_str(), "agent", "")]);
        let reply = envelope(&self.phone, verb, args);
        let outcome =
            agent::request(&self.bridge, &Book::default(), Some(&crew), &who, &reply).await;
        self.rig.facts.end(&agent, &token, Turn::Over);
        outcome
    }
}
fn key_of_third() -> String {
    format!("{:x}", Sha256::digest("android:maker:PHONECCC3"))
}

#[tokio::test]
async fn a_machine_that_reported_nothing_has_no_phone_listed() {
    let j = joint().await;
    j.scene.reports("m1", None);
    let shown = j.shown().await;
    assert_eq!(
        shown,
        [Some("not_connected".into()), Some("not_listed".into())]
    );
}

#[tokio::test]
async fn a_machine_that_is_offline_takes_no_order_and_its_phone_is_computer_offline() {
    let j = joint().await;
    j.scene.machine("m1", "offline", Some("mate"));
    assert_eq!(j.shown().await, [Some("computer_offline".into()), None]);
    assert!(!done(&j.taps(1).await));
    assert_eq!(j.scene.count(ORDERED), 0);
}

#[tokio::test]
async fn all_team_members_can_add_reported_phones() {
    let j = joint().await;
    let seen = vec![usb(key_of_first()), wifi(key_of_second())];
    j.scene.reports("m1", Some(seen));
    j.scene.machine("m2", "online", None);
    j.scene.reports("m2", Some(vec![usb(key_of_third())]));
    let (mate, other) = (who("mate", false), who("other", false));
    let offers = |access: Access| {
        call(
            &j.bridge,
            access,
            Method::GET,
            "/phones/reported",
            json!({}),
        )
    };
    let (status, mine) = offers(mate.clone()).await;
    assert_eq!((status, mine.as_array().map(Vec::len)), (200, Some(2)));
    assert_eq!(mine[0]["machine"], "m1");
    assert_eq!(offers(other.clone()).await.1, mine);
    let add = |access: Access, offer: &Value| {
        let body = json!({"device": offer["ref"], "name": "Second"});
        call(&j.bridge, access, Method::POST, "/phones", body)
    };
    assert_eq!(add(other, &mine[0]).await.0, 201);
    assert_eq!(add(mate, &mine[0]).await.0, 201);
    let (_, rest) = offers(captain()).await;
    assert_eq!(
        rest[0]["machine"], "m2",
        "the second phone is still available"
    );
    assert_eq!(add(captain(), &rest[0]).await.0, 201);
}

#[tokio::test]
async fn an_order_goes_to_the_machine_by_the_key_with_a_limit_and_done_is_done() {
    let j = joint().await;
    assert!(done(&j.taps(1).await));
    let orders: Vec<_> = j
        .scene
        .calls()
        .into_iter()
        .filter(|c| c.op == ORDERED)
        .collect();
    assert_eq!(orders.len(), 1);
    let input = &orders[0].input;
    assert_eq!(input["machine"], "m1");
    assert_eq!(input["hardwareKey"], key_of_first());
    assert_eq!(input["order"], json!({"tap": {"x": 10, "y": 20}}));
    let limit = input["limitMs"].as_u64().unwrap_or(0);
    assert!((1..=ORDER_MAX_MS).contains(&limit), "{input}");
}

#[tokio::test]
async fn an_order_that_timed_out_is_a_timeout_and_one_that_may_have_gone_is_outcome_unknown_and_not_repeated()
 {
    let j = joint().await;
    j.scene
        .orders_say(json!({"status": {"refused": {"code": "timeout"}}}));
    assert_eq!(code(&j.taps(1).await), Some("timeout"));
    j.scene.clear();
    j.scene
        .orders_say(json!({"status": {"refused": {"code": "timeout_delivered"}}}));
    assert_eq!(code(&j.taps(2).await), Some("outcome_unknown"));
    assert_eq!(j.scene.count(ORDERED), 1, "no second order");
}

#[tokio::test]
async fn a_look_at_the_phones_writes_nothing_though_a_phone_is_reported_somewhere_else() {
    let p = pair();
    let l = &p.l;
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    let before = l.queue.registry.get(&l.phone).unwrap();
    p.fleet.report("m1", vec![]);
    p.fleet
        .report("m2", vec![wifi(key_of_second()), usb(key_of_first())]);
    assert_eq!(p.look().await.len(), 2);
    let now = l.queue.registry.get(&l.phone).unwrap();
    assert_eq!(
        (&now.machine, now.generation),
        (&before.machine, before.generation)
    );
    assert_eq!(l.seen(&a1, &first).status, Status::Active);
    assert_eq!(l.seen(&a2, &second).status, Status::Queued);
    assert!(p.fleet.ordered().is_empty());
}

#[tokio::test]
async fn a_job_nobody_waits_for_is_answered_at_once_and_left_to_the_line() {
    let (reached, mut jobs) = tokio::sync::mpsc::unbounded_channel::<String>();
    let work = move |op: String, _: Value| {
        let reached = reached.clone();
        async move {
            let _ = reached.send(op);
            std::future::pending::<()>().await;
            Ok(json!({}))
        }
    };
    let line = line::Line::start(work).unwrap();
    let said = line::post(Some(&line), "fleet_moved", json!({}));
    assert_eq!(said, Ok(json!({})));
    let reached = tokio::time::timeout(Duration::from_secs(5), jobs.recv()).await;
    assert_eq!(reached.unwrap(), Some("fleet_moved".to_owned()));
}

/// The keys of a test whose machines cannot make the key of a phone of maker `brand` (the identity of adb lowercases the maker).
struct Picky;
impl Keys for Picky {
    fn key(&self, maker: &str, serial: &str) -> Result<String> {
        match maker {
            "brand" => Err(Error::NoKey),
            _ => Made.key(maker, serial),
        }
    }
}
async fn local_phones(p: &super::phones_agent::Way) -> Value {
    let store = p.l.rig.store();
    let told = agent::operate(&p.bridge, &p.book, &store, "local_phones", json!({})).await;
    told.unwrap()
}

#[tokio::test]
async fn local_phones_tells_the_machines_each_phone_of_this_computer_once_by_key_model_and_transport_and_nothing_else()
 {
    let p = way();
    let list = "List of devices attached\n\
        USBPHONE01 device usb:1-1 model:Usb_One transport_id:7\n\
        192.0.2.7:5555 device model:Wifi_Two transport_id:11\n\
        emulator-5554 device transport_id:9\n\
        USBPHONE02 device usb:1-3 model:Usb_One transport_id:8\n\n";
    p.l.rig.stand.show(list);
    let key = |maker: &str, serial: &str| Made.key(maker, serial).unwrap();
    let told = local_phones(&p).await;
    let usb = json!({"hardwareKey": key("brand", "PHONEAAA1"), "model": "Usb One", "transport": "usb", "status": "device"});
    let wifi = json!({"hardwareKey": key("maker", "PHONEBBB2"), "model": "Wifi Two", "transport": "wifi", "status": "device"});
    assert_eq!(
        told,
        json!([usb, wifi]),
        "the emulator and the same phone again are not there"
    );
    let text = told.to_string();
    for private in [
        "USBPHONE0",
        "192.0.2.7",
        "PHONEAAA1",
        "PHONEBBB2",
        "brand",
        "maker",
    ] {
        assert!(!text.contains(private), "{private}");
    }
}

#[tokio::test]
async fn local_phones_leaves_out_a_phone_whose_key_cannot_be_made_and_tells_no_more_than_thirty_two()
 {
    let mut p = way();
    p.bridge.keys = Arc::new(Picky);
    let list = "List of devices attached\n\
        USBPHONE01 device usb:1-1 model:Usb_One transport_id:7\n\
        192.0.2.7:5555 device model:Wifi_Two transport_id:11\n\n";
    p.l.rig.stand.show(list);
    let told = local_phones(&p).await;
    assert_eq!(told.as_array().map(Vec::len), Some(1), "no key, no phone");
    assert_eq!(told[0]["model"], "Wifi Two");
    let crowd: String = (100..140)
        .map(|n| format!("CROWD{n} device model:M{n} transport_id:{n}\n"))
        .collect();
    p.l.rig
        .stand
        .show(&format!("List of devices attached\n{crowd}\n"));
    p.bridge.keys = Arc::new(Made);
    assert_eq!(local_phones(&p).await.as_array().map(Vec::len), Some(32));
}

const NOTES: &str = "com.example.notes";

#[tokio::test]
async fn every_verb_but_a_capture_goes_to_the_machine_of_the_phone_as_its_contract_takes_it() {
    let j = joint().await;
    let apps = [NOTES.to_owned(), "com.android.chrome".to_owned()];
    let owner = principal("captain", true);
    j.queue.registry.set_apps(&owner, &j.phone, &apps).unwrap();
    let asked = [
        ("swipe", json!({"x1": 1, "y1": 2, "x2": 3, "y2": 4})),
        ("key", json!({"key": "home"})),
        ("text", json!({"text": "hello"})),
        ("app", json!({"package": NOTES})),
        ("url", json!({"url": "https://example.test/"})),
    ];
    for (n, (verb, args)) in (1..).zip(&asked) {
        assert!(done(&j.asks(n, verb, args.clone()).await), "{verb}");
    }
    let calls = j.scene.calls();
    let orders = calls.iter().filter(|c| c.op == ORDERED);
    let sent: Vec<_> = orders.map(|c| c.input["order"].clone()).collect();
    let expected = asked.map(|(verb, args)| json!({ verb: args }));
    assert_eq!(sent, expected);
}

#[tokio::test]
async fn an_app_the_phones_person_did_not_allow_is_refused_before_anything_is_sent_to_its_machine()
{
    let j = joint().await;
    for (n, verb, args) in [
        (1, "app", json!({"package": NOTES})),
        (2, "url", json!({"url": "https://example.test/"})),
    ] {
        let outcome = j.asks(n, verb, args).await;
        assert_eq!(code(&outcome), Some("app_not_allowed"), "{verb}");
    }
    assert_eq!(j.scene.count(ORDERED), 0);
}
