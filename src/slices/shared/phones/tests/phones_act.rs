//! The machine's side of an order (F69 step 4e): `phone_act {hardwareKey, verb, args, limitMs}` does on a phone of this
//! computer what an agent of the server asked, with the verbs and rules of the local agent, and answers in the words
//! `finish_order` takes. A phone that is not there or stopped here, and an order that is not whole, send
//! nothing to it. The phone, its key and the picture are made up.
use super::super::keys::Keys;
use super::super::line;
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
    let input = json!({"hardwareKey": key, "verb": verb, "args": args, "limitMs": limit});
    let said = line::operate(&p.bridge, "phone_act", input).await;
    said.unwrap()
}
fn refused(code: &str) -> Value {
    json!({"status": {"refused": {"code": code}}})
}

#[tokio::test]
async fn an_order_from_the_server_is_done_on_the_phone_with_that_key_and_a_capture_comes_back_with_its_picture()
 {
    let p = way();
    let shell = json!({"command": "input tap 10 20"});
    let sent = act(&p, &usb_key(), "shell", shell, 5_000).await;
    assert_eq!(sent, json!({"status": "done", "output": ""}));
    assert_eq!(p.inputs(), 1);
    let taken = act(&p, &usb_key(), "capture", json!({}), 5_000).await;
    let picture = STANDARD.encode(screen_png());
    let frame = json!({"mime": "image/png", "base64": picture});
    assert_eq!(taken, json!({"status": "done", "frame": frame}));
}

#[tokio::test]
async fn an_order_to_pair_is_done_here_and_says_the_phone_or_that_the_code_is_wrong() {
    let p = way();
    let stand = &p.l.rig.stand;
    stand.announce("adb-NET-abc\t_adb-tls-pairing._tcp\t192.168.1.9:40000\n");
    stand.takes(
        "123456",
        "List of devices attached\nadb-NET-abc._adb-tls-connect._tcp device model:Net_One transport_id:7\n\n",
    );
    let nobody = "0".repeat(64);
    let wrong = act(&p, &nobody, "pair", json!({"code": "000000"}), 10_000).await;
    assert_eq!(wrong, json!({"status": "done", "output": "code"}));
    let right = act(&p, &nobody, "pair", json!({"code": "123456"}), 10_000).await;
    let joined = format!("{} Net One", usb_key());
    assert_eq!(right, json!({"status": "done", "output": joined}));
}

#[tokio::test]
async fn what_is_near_and_not_ready_is_told_without_how_adb_names_it() {
    let p = way();
    p.l.rig.stand.show(UNAUTHORIZED);
    p.l.rig
        .stand
        .announce("adb-OTHER-x\t_adb-tls-connect._tcp\t192.168.1.7:37215\n");
    let said = line::operate(&p.bridge, "local_phones", json!({})).await;
    let said = said.unwrap();
    let states: Vec<&Value> = said
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["status"])
        .collect();
    assert_eq!(states, ["unauthorized", "unpaired"]);
    let text = said.to_string();
    for hidden in ["USBPHONE01", "OTHER", "192.168"] {
        assert!(!text.contains(hidden), "{text}");
    }
}

#[tokio::test]
async fn an_order_for_a_phone_that_is_not_there_stopped_or_not_whole_sends_nothing() {
    let p = way();
    let tap = json!({"command": "input tap 10 20"});
    let unknown = act(&p, &"0".repeat(64), "shell", tap.clone(), 5_000).await;
    assert_eq!(unknown, refused("not_connected"));
    for (verb, args, limit) in [
        ("shell", tap.clone(), 0),
        ("shell", json!({"x": 10}), 5_000),
        ("list", json!({}), 5_000),
        ("tap", json!({"x": 1, "y": 1}), 5_000),
    ] {
        let said = act(&p, &usb_key(), verb, args, limit).await;
        assert_eq!(said, refused("invalid"), "{verb} {limit}");
    }
    let registry = &p.bridge.lending.registry;
    let owner = principal("captain", true);
    let found = Found {
        machine: None,
        serial: "USBPHONE01".into(),
        hardware_key: usb_key(),
    };
    let here = registry.register(&owner, found, "Here").unwrap();
    registry.set_lending(&here.id, false).unwrap();
    let stopped = act(&p, &usb_key(), "shell", tap, 5_000).await;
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
    let tap = json!({"command": "input tap 10 20"});
    let sent = act(&p, &usb_key(), "shell", tap.clone(), 5_000).await;
    assert_eq!(sent, refused("timeout_delivered"));
    assert_eq!(p.inputs(), 1, "not repeated");
    p.bridge.adb.delay = Some(Duration::from_millis(20));
    let late = act(&p, &usb_key(), "shell", tap, 1).await;
    assert_eq!(late, refused("timeout"));
    assert_eq!(p.inputs(), 1, "nothing more went to the phone");
}

#[tokio::test]
async fn pair_timeout_before_pairing_returns_timeout_not_paired_unseen() {
    let p = way();
    let nobody = "0".repeat(64);
    let said = act(&p, &nobody, "pair", json!({"code": "123456"}), 500).await;
    assert_eq!(said, refused("timeout"));
}
