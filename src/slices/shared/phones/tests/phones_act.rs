//! The machine's side of an order (F69 step 4e): `phone_act {hardwareKey, verb, args, limitMs}` does on a phone of this
//! computer what an agent of the server asked, with the verbs and rules of the local agent, and answers in the words
//! `finish_order` takes. A phone that is not there, stopped here or on a person's screen, and an order that is not whole, send
//! nothing to it. The phone, its key and the picture are made up.
use super::super::agent;
use super::super::keys::Keys;
use super::super::phones_agent::{Way, way};
use super::super::phones_rig::*;
use super::super::registry::Found;
use super::super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::time::Duration;

/// The key of the USB phone of the stand (`Brand`, `PHONEAAA1`), as the keys of the test make it.
fn usb_key() -> String {
    Made.key("brand", "PHONEAAA1").unwrap()
}
async fn act(p: &Way, key: &str, verb: &str, args: Value, limit: u64) -> Value {
    let store = p.l.rig.store();
    let input = json!({"hardwareKey": key, "verb": verb, "args": args, "limitMs": limit});
    let said = agent::operate(&p.bridge, &p.book, &store, "phone_act", input).await;
    said.unwrap()
}
fn refused(code: &str) -> Value {
    json!({"status": {"refused": {"code": code}}})
}

#[tokio::test]
async fn an_order_from_the_server_is_done_on_the_phone_with_that_key_and_a_capture_comes_back_with_its_picture()
 {
    let p = way();
    let done = json!({"status": "done"});
    let orders = [
        ("tap", json!({"x": 10, "y": 20})),
        ("swipe", json!({"x1": 1, "y1": 2, "x2": 3, "y2": 4})),
        ("key", json!({"key": "back"})),
        ("text", json!({"text": "hello"})),
        ("url", json!({"url": "https://example.test/"})),
    ];
    for (verb, args) in orders {
        assert_eq!(act(&p, &usb_key(), verb, args, 5_000).await, done, "{verb}");
    }
    assert_eq!(p.inputs(), 4, "one command of input for each of the four");
    assert_eq!(p.l.rig.stand.fed().len(), 1, "the address was started");
    let taken = act(&p, &usb_key(), "capture", json!({}), 5_000).await;
    let picture = STANDARD.encode(screen_png());
    let frame = json!({"mime": "image/png", "base64": picture});
    assert_eq!(taken, json!({"status": "done", "frame": frame}));
}

#[tokio::test]
async fn an_order_for_a_phone_that_is_not_there_stopped_or_on_a_screen_or_not_whole_sends_nothing()
{
    let p = way();
    let tap = json!({"x": 10, "y": 20});
    let unknown = act(&p, &"0".repeat(64), "tap", tap.clone(), 5_000).await;
    assert_eq!(unknown, refused("not_connected"));
    for (verb, args, limit) in [
        ("tap", tap.clone(), 0),
        ("tap", json!({"x": 10}), 5_000),
        ("list", json!({}), 5_000),
        ("reboot", json!({}), 5_000),
    ] {
        let said = act(&p, &usb_key(), verb, args, limit).await;
        assert_eq!(said, refused("invalid"), "{verb} {limit}");
    }
    let usb = listed(&p.bridge, "Usb One").await;
    let session = p.bridge.open("captain", &usb, false).await.unwrap().session;
    let held = act(&p, &usb_key(), "tap", tap.clone(), 5_000).await;
    assert_eq!(held, refused("not_connected"), "a person has its screen");
    p.bridge.stop("captain", &session).unwrap();
    let registry = &p.bridge.queue.registry;
    let owner = principal("captain", true);
    let found = Found {
        machine: None,
        serial: "USBPHONE01".into(),
        hardware_key: usb_key(),
    };
    let here = registry.register(&owner, found, "Here").unwrap();
    registry.set_lending(&owner, &here.id, false).unwrap();
    let stopped = act(&p, &usb_key(), "tap", tap, 5_000).await;
    assert_eq!(
        stopped,
        refused("not_connected"),
        "stopped on this computer"
    );
    assert_eq!((p.inputs(), p.l.rig.stand.pictures()), (0, 0));
}

#[tokio::test]
async fn an_order_says_timeout_when_nothing_went_to_the_phone_and_timeout_delivered_when_it_may_have()
 {
    let mut p = way();
    p.l.rig.stand.stall();
    let tap = json!({"x": 10, "y": 20});
    let sent = act(&p, &usb_key(), "tap", tap.clone(), 5_000).await;
    assert_eq!(sent, refused("timeout_delivered"));
    assert_eq!(p.inputs(), 1, "not repeated");
    p.bridge.adb.delay = Some(Duration::from_millis(20));
    let late = act(&p, &usb_key(), "tap", tap, 1).await;
    assert_eq!(late, refused("timeout"));
    assert_eq!(p.inputs(), 1, "nothing more went to the phone");
}
