//! The key of the project (contract v2, part 4): the machines give it (`project_key`), the fingerprint of a phone is made
//! here with it by the formula and the vector of F69, and without it no phone is added. Only the service account of the
//! machines gives it, and its value is in no answer and no error. The key is the one of the vector, made up.
use super::super::phones_rig::*;
use super::super::*;
use super::{Joint, joint};
use app_core::access::Principal;
use app_platform::{documents::crew_principal, operations::OperationError};
use serde_json::{Value, json};

/// The key of the vector of F69 (the bytes 0 to 31) and the fingerprint it gives ("Google", "ABC123XYZ").
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
const VECTOR: &str = "954d0dd03a74b058d56197d5b4226a7b018db3f2d681d2d244a631b703b8b6d3";

fn give(bridge: &Bridge, input: Value) -> std::result::Result<Value, OperationError> {
    super::super::joint::at_once(bridge, "project_key", input)
}
/// The joint whose bridge makes its keys as the server does.
async fn keyed() -> Joint {
    let mut j = joint().await;
    j.bridge.keys = Bridge::new(j.rig.stand.adb()).keys.clone();
    j
}

#[tokio::test]
async fn the_key_of_a_phone_is_made_with_the_key_the_machines_give_and_without_it_no_phone_is_added()
 {
    let j = keyed().await;
    assert_eq!(give(&j.bridge, json!({ "key": KEY })), Ok(json!({})));
    let made = j.bridge.keys.key("Google", "ABC123XYZ");
    assert_eq!(made, Ok(VECTOR.to_owned()));
    let added = add_phone(&j.bridge, captain(), "Wifi Two", "Hall phone").await;
    assert_eq!(added.0, 201);
    let kept = j.lending.registry.list().unwrap();
    let here = kept.iter().find(|p| p.machine.is_none()).unwrap();
    let expected = j.bridge.keys.key("maker", "PHONEBBB2");
    assert_eq!(expected, Ok(here.hardware_key.clone()));
    assert_eq!(give(&j.bridge, json!({ "key": null })), Ok(json!({})));
    let refused = add_phone(&j.bridge, captain(), "Usb One", "Kitchen phone").await;
    assert_eq!(
        (refused.0, &refused.1["error"]),
        (503, &json!("phone_key_unavailable"))
    );
}

#[tokio::test]
async fn another_key_or_none_forgets_which_phone_of_adb_is_which_and_a_bad_one_changes_nothing_and_is_not_told()
 {
    let j = keyed().await;
    let names = &j.lending.registry.names;
    give(&j.bridge, json!({ "key": KEY })).unwrap();
    let added = add_phone(&j.bridge, captain(), "Usb One", "Kitchen phone").await;
    assert_eq!(added.0, 201);
    give(&j.bridge, json!({ "key": KEY })).unwrap();
    assert!(names.knows("USBPHONE01"), "the same key changes nothing");
    let secret = "c2VjcmV0LXZhbHVl";
    for input in [
        json!({ "key": secret }),
        json!({ "key": format!("{KEY}AA") }),
        json!({ "key": 7_340_033 }),
        json!({ "key": KEY, "extra": secret }),
        json!({}),
    ] {
        let said = give(&j.bridge, input.clone());
        assert!(matches!(said, Err(OperationError::Invalid(_))), "{input}");
        let told = format!("{said:?}");
        for value in [secret, KEY, "7340033"] {
            assert!(!told.contains(value), "{input}");
        }
    }
    assert!(names.knows("USBPHONE01"), "a bad key changes nothing");
    give(&j.bridge, json!({ "key": "A".repeat(43) })).unwrap();
    assert!(!names.knows("USBPHONE01"), "another key");
    let again = add_phone(&j.bridge, captain(), "Usb One", "Kitchen phone").await;
    assert_eq!(again.0, 201, "a new record, not phone_busy");
    give(&j.bridge, json!({ "key": null })).unwrap();
    assert!(!names.knows("USBPHONE01"), "no key");
}

#[test]
fn only_the_service_account_of_the_machines_gives_the_key_whatever_the_platform_let_through() {
    let say = |who: &Principal| {
        let input = json!({ "key": KEY });
        super::super::super::operations::handle(who, "project_key", input)
    };
    for who in [
        principal("captain", true),
        principal("machines", false),
        crew_principal("a1", "Agent"),
        crew_principal("providers", "Providers"),
    ] {
        assert_eq!(say(&who), Err(OperationError::Forbidden), "{}", who.id);
    }
    // Admitted: it goes on to the operation, whose taking of the key is the tests above.
    let machines = crew_principal("machines", "Machines");
    assert_ne!(say(&machines), Err(OperationError::Forbidden));
}

#[tokio::test]
async fn the_maker_is_trimmed_and_lowered_in_ascii_the_serial_keeps_its_case_and_a_part_that_is_not_whole_is_refused()
 {
    let j = keyed().await;
    give(&j.bridge, json!({ "key": KEY })).unwrap();
    let of = |maker: &str, serial: &str| j.bridge.keys.key(maker, serial);
    for (maker, serial) in [
        (" google\t", "ABC123XYZ"),
        ("GOOGLE", " ABC123XYZ\n"),
        ("Google", "ABC123XYZ "),
    ] {
        assert_eq!(of(maker, serial), Ok(VECTOR.to_owned()), "{maker:?}");
    }
    for (maker, serial) in [
        ("Google", "abc123xyz"),
        ("Goögle", "ABC123XYZ"),
        ("Googl", "ABC123XYZ"),
    ] {
        assert_ne!(of(maker, serial), Ok(VECTOR.to_owned()), "{maker} {serial}");
    }
    // A capital that is not ASCII stays as it is.
    assert_ne!(of("ÄBC", "1"), of("äbc", "1"));
    let (long_maker, long_serial) = ("m".repeat(129), "s".repeat(129));
    for (maker, serial) in [
        ("", "S"),
        ("  ", "S"),
        ("M", ""),
        ("M", " \t "),
        ("M\nN", "S"),
        ("M", "S\rT"),
        ("M", "S\nT"),
        (long_maker.as_str(), "S"),
        ("M", long_serial.as_str()),
    ] {
        assert!(of(maker, serial).is_err(), "{maker:?} {serial:?}");
    }
    assert!(of(&long_maker[1..], &long_serial[1..]).is_ok(), "128 bytes");
}
