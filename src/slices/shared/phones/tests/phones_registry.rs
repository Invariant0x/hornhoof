//! Which phone is which: adding a phone from what adb lists, one record for one physical phone, moving it to another
//! cable, and who may add one (V1 store.ts and binding.ts). On a stand-in adb; nothing identifies a real phone.
use super::phones_rig::*;
use super::registry::{self, Phone, Registry};
use super::*;
use app_platform::storage::{SliceStore, StoreError};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex, atomic::Ordering};

#[tokio::test]
async fn a_phone_is_added_from_what_adb_lists_and_kept_by_its_physical_key() {
    let rig = rig();
    let bridge = rig.local();
    let added = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    assert_eq!(added.0, 201);
    let kept = rig.registry(registry::LOCAL).list().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        kept[0],
        Phone {
            id: added.1["id"].as_str().unwrap().to_owned(),
            project: "local".into(),
            owner: "captain".into(),
            owner_name: "Person captain".into(),
            machine: None,
            serial: "USBPHONE01".into(),
            hardware_key: key_of_first(),
            name: "Kitchen phone".into(),
            lending: true,
            generation: 0,
            removed: false,
            apps: Vec::new(),
        },
        "a new registry object over the same store reads the same record"
    );
}

#[tokio::test]
async fn the_same_phone_added_again_is_the_same_record() {
    let rig = rig();
    let bridge = rig.local();
    let first = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let again = add_phone(&bridge, captain(), "Usb One", "Another name").await;
    assert_eq!((first.0, again.0), (201, 201));
    assert_eq!(first.1["id"], again.1["id"]);
    let kept = rig.registry(registry::LOCAL).list().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].name, "Kitchen phone");
    assert_eq!(
        kept[0].generation, 0,
        "nothing changed, so no new generation"
    );
}

#[tokio::test]
async fn a_phone_moves_to_another_cable_only_while_nobody_holds_it() {
    let rig = rig();
    let bridge = rig.local();
    let first = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    rig.stand.show(MOVED);
    let moved = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    assert_eq!(moved.0, 201);
    assert_eq!(
        moved.1["id"], first.1["id"],
        "one physical phone is one record"
    );
    let kept = rig.registry(registry::LOCAL).list().unwrap();
    assert_eq!(
        (kept.len(), kept[0].serial.as_str(), kept[0].generation),
        (1, "USBPHONE09", 1)
    );
    rig.fixed.held.store(true, Ordering::SeqCst);
    rig.stand.show(MOVED_AGAIN);
    let refused = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    assert_eq!(refused, (409, json!({"error": "phone_busy"})));
    let kept = rig.registry(registry::LOCAL).list().unwrap();
    assert_eq!(
        (kept[0].serial.as_str(), kept[0].generation),
        ("USBPHONE09", 1)
    );
}

#[tokio::test]
async fn another_physical_phone_on_a_registered_serial_is_busy_not_a_replacement() {
    let rig = rig();
    let bridge = rig.local();
    add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    rig.stand.show(SWAPPED);
    let refused = add_phone(&bridge, captain(), "Usb One", "Other phone").await;
    assert_eq!(refused, (409, json!({"error": "phone_busy"})));
    let kept = rig.registry(registry::LOCAL).list().unwrap();
    assert_eq!(
        (kept.len(), kept[0].hardware_key.clone()),
        (1, key_of_first())
    );
}

#[tokio::test]
async fn a_phone_of_another_person_is_not_taken_over_by_adding_it() {
    let rig = rig();
    let (registry, theirs) = mates_phone(&rig);
    let added_again = add_phone(
        &rig.bridge(registry.clone()),
        captain(),
        "Usb One",
        "My phone",
    )
    .await;
    assert_eq!(added_again.0, 201);
    let kept = registry.list().unwrap();
    assert_eq!(
        (kept.len(), kept[0].owner.as_str(), kept[0].name.as_str()),
        (1, "mate", "Mate phone")
    );
    assert_eq!(kept[0].id, theirs.id);
}

#[tokio::test]
async fn a_member_can_add_a_phone_of_this_computer() {
    let rig = rig();
    let bridge = rig.local();
    let added_again = add_phone(&bridge, who("mate", false), "Usb One", "Mate phone").await;
    assert_eq!(added_again.0, 201);
    assert_eq!(rig.registry(registry::LOCAL).list().unwrap().len(), 1);
}

#[tokio::test]
async fn a_phone_that_is_not_there_is_not_found() {
    let rig = rig();
    let bridge = rig.local();
    for path in ["/phones/0123456789abcdef0123456789abcdef", "/phones/x"] {
        assert_eq!(
            call(&bridge, captain(), Method::GET, path, Value::Null).await,
            (404, json!({"error": "phone_unknown"})),
            "{path}"
        );
    }
    assert_eq!(
        call(
            &bridge,
            captain(),
            Method::POST,
            "/phones/x/stop",
            json!({})
        )
        .await,
        (404, json!({"error": "phone_unknown"}))
    );
}

#[tokio::test]
async fn a_store_that_cannot_be_opened_is_unavailable_not_an_empty_list() {
    let rig = rig();
    let broken = Registry::new(
        registry::LOCAL,
        Arc::new(|| Err::<SliceStore, StoreError>(StoreError::OwnershipDenied("made up".into()))),
        rig.fixed.clone(),
    );
    let bridge = rig.bridge(broken);
    assert_eq!(
        call(&bridge, captain(), Method::GET, "/phones", Value::Null).await,
        (503, json!({"error": "unavailable"}))
    );
}

/// A source of keys that notes what it was asked and makes a key of its own.
#[derive(Default)]
struct Spy {
    asked: Mutex<Vec<(String, String)>>,
}
impl keys::Keys for Spy {
    fn key(&self, maker: &str, serial: &str) -> Result<String> {
        self.asked
            .lock()
            .unwrap()
            .push((maker.to_owned(), serial.to_owned()));
        Ok(format!(
            "{:x}",
            Sha256::digest(format!("spy:{maker}:{serial}"))
        ))
    }
}

/// A source of keys that notes what it was asked and makes the key every other test has: the key of a project does
/// not change when the process restarts.
#[derive(Default)]
struct Counting {
    asked: Mutex<Vec<(String, String)>>,
}
impl keys::Keys for Counting {
    fn key(&self, maker: &str, serial: &str) -> Result<String> {
        self.asked
            .lock()
            .unwrap()
            .push((maker.to_owned(), serial.to_owned()));
        keys::Keys::key(&Made, maker, serial)
    }
}

#[tokio::test]
async fn the_key_of_a_record_is_made_by_the_keys_from_the_maker_and_the_hardware_serial() {
    let rig = rig();
    let spy = Arc::new(Spy::default());
    let mut bridge = rig.local();
    bridge.keys = spy.clone();
    assert_eq!(
        add_phone(&bridge, captain(), "Usb One", "Kitchen phone")
            .await
            .0,
        201
    );
    let kept = rig.registry(registry::LOCAL).list().unwrap();
    assert_eq!(
        kept[0].hardware_key,
        format!("{:x}", Sha256::digest("spy:brand:PHONEAAA1"))
    );
    assert_eq!(
        *spy.asked.lock().unwrap(),
        [("brand".to_owned(), "PHONEAAA1".to_owned())],
        "the maker and the serial the phone itself gives, not the name adb lists it by"
    );
}

#[tokio::test]
async fn the_hardware_serial_is_asked_from_ro_serialno_and_when_that_is_empty_from_ro_boot_serialno()
 {
    let rig = rig();
    let bridge = rig.local();
    add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let asked = rig.stand.asked();
    let command = asked
        .iter()
        .find(|c| c.starts_with("getprop"))
        .expect("the phone was asked who it is");
    let (first, second) = (
        command.find("ro.serialno"),
        command.find("ro.boot.serialno"),
    );
    assert!(
        first.is_some() && second.is_some() && first < second,
        "{command}"
    );
}

#[tokio::test]
async fn without_the_operation_of_machines_no_phone_is_added_and_the_reason_is_visible() {
    let rig = rig();
    let mut bridge = rig.local();
    bridge.keys = Bridge::new(rig.stand.adb()).keys.clone();
    let refused = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    assert_eq!(
        refused,
        (
            503,
            json!({
                "error": "phone_key_unavailable",
                "message": "A phone cannot be added yet: its key is made by the machines of the project, and this computer is not connected to them."
            })
        )
    );
    assert!(rig.registry(registry::LOCAL).list().unwrap().is_empty());
}

#[tokio::test]
async fn one_phone_by_usb_by_wifi_and_by_tls_discovery_is_one_record_and_one_id() {
    let rig = rig();
    let bridge = rig.local();
    let mut ids = Vec::new();
    for named in [
        "USBPHONE01 device usb:1-1",
        "203.0.113.7:5555 device",
        "adb-USBPHONE01-aB3dE5._adb-tls-connect._tcp device",
    ] {
        rig.stand.show(&format!(
            "List of devices attached\n{named} model:Usb_One transport_id:7\n\n"
        ));
        let added = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
        assert_eq!(added.0, 201, "{named}");
        ids.push(added.1["id"].as_str().unwrap().to_owned());
    }
    assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
    assert_eq!(rig.registry(registry::LOCAL).list().unwrap().len(), 1);
}

#[tokio::test]
async fn no_answer_of_phones_has_an_endpoint_a_serial_an_address_or_the_key() {
    let rig = rig();
    let bridge = rig.local();
    let usb = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let wifi = add_phone(&bridge, captain(), "Wifi Two", "Hall phone").await;
    let (one, mate) = (usb.1["id"].as_str().unwrap().to_owned(), who("mate", false));
    let mut said = vec![usb.1.to_string(), wifi.1.to_string()];
    for (access, method, path) in [
        (captain(), Method::GET, "/phones".to_owned()),
        (mate.clone(), Method::GET, "/phones".to_owned()),
        (captain(), Method::GET, format!("/phones/{one}")),
        (mate, Method::GET, format!("/phones/{one}")),
        (captain(), Method::POST, format!("/phones/{one}/stop")),
        (captain(), Method::POST, format!("/phones/{one}/resume")),
    ] {
        said.push(
            call(&bridge, access, method, &path, json!({}))
                .await
                .1
                .to_string(),
        );
    }
    let secrets = [
        "USBPHONE01",
        "PHONEAAA1",
        "PHONEBBB2",
        "192.0.2.7",
        "5555",
        "endpoint",
        "serial",
        "hardware",
    ];
    for text in said {
        for secret in secrets.iter().copied().chain([key_of_first().as_str()]) {
            assert!(!text.contains(secret), "{secret} is in {text}");
        }
    }
}

#[tokio::test]
async fn the_store_keeps_the_hardware_key_and_not_how_adb_names_the_phone() {
    let rig = rig();
    let bridge = rig.local();
    add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    add_phone(&bridge, captain(), "Wifi Two", "Hall phone").await;
    let stored = rig.stored();
    assert!(stored.contains(&key_of_first()), "{stored}");
    for named in ["USBPHONE01", "192.0.2.7", "5555", "\"serial\""] {
        assert!(!stored.contains(named), "{named} is in {stored}");
    }
    // After a restart (a new bridge over the same store) the phones are kept but away: nothing names them for adb until
    // the person adds each again, and a look asks nothing of a phone and nothing of the keys.
    let spy = Arc::new(Counting::default());
    let mut again = rig.bridge(rig.cold(registry::LOCAL));
    again.keys = spy.clone();
    let before = rig.stand.reached();
    let mut ids = Vec::new();
    for _ in 0..2 {
        let seen = views(&again, captain()).await;
        assert_eq!(seen.len(), 2);
        ids = seen.iter().map(|p| p["id"].clone()).collect();
        for phone in &seen {
            let shown = ["connection", "problem"].map(|k| phone[k].as_str());
            assert_eq!(shown, [Some("not_connected"), Some("unrecognized")]);
            assert_eq!(phone["online"], false);
        }
    }
    assert_eq!(
        rig.stand.reached(),
        before,
        "a look sends nothing to a phone"
    );
    assert!(spy.asked.lock().unwrap().is_empty(), "and asks no key");
    // Added again: the same record (same id), the phone asked to bind and to check the binding, one key, then ready.
    let (status, back) = add_phone(&again, captain(), "Usb One", "Kitchen phone").await;
    assert_eq!(status, 201);
    assert!(ids.contains(&back["id"]), "the same record");
    assert_eq!(
        rig.stand.reached() - before,
        2,
        "bind and verify of that phone only"
    );
    assert_eq!(
        spy.asked.lock().unwrap().len(),
        1,
        "one key, for the added phone"
    );
    assert_eq!(back["connection"], "ready");
    assert_eq!(views(&again, captain()).await.len(), 2);
}

#[tokio::test]
async fn an_emulator_is_never_added() {
    let rig = rig();
    let bridge = rig.local();
    rig.stand.show(
        "List of devices attached\nEMUPHONE01 device model:Emu_One transport_id:9\nemulator-5554 device transport_id:5\n\n",
    );
    let refused = add_phone(&bridge, captain(), "Emu One", "Emulator").await;
    assert_eq!(refused, (409, json!({"error": "unverified"})));
    assert!(rig.registry(registry::LOCAL).list().unwrap().is_empty());
}
