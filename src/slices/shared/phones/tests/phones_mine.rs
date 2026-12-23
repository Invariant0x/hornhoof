//! What the registry tells of whose a phone is: its person is told `mine`, nobody else is (no key, not even a false
//! one). Every id and name here is made up.
use super::phones_rig::*;
use super::*;
use serde_json::Value;

fn entry<'a>(list: &'a Value, id: &str) -> &'a Value {
    let phones = list["phones"].as_array().expect("a list of phones");
    phones.iter().find(|p| p["id"] == id).expect("the phone")
}
/// A phone of the captain, and the bridge it is on.
async fn lent() -> (Rig, Bridge, String) {
    let rig = rig();
    let bridge = rig.local();
    let added = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let id = added.1["id"].as_str().unwrap().to_owned();
    assert_eq!((added.0, &added.1["mine"]), (201, &json!(true)));
    (rig, bridge, id)
}

#[tokio::test]
async fn attribution_stays_personal() {
    let (_rig, bridge, id) = lent().await;
    let list = call(&bridge, captain(), Method::GET, "/phones", json!({})).await;
    assert_eq!((list.0, &entry(&list.1, &id)["mine"]), (200, &json!(true)));
    for path in [format!("/phones/{id}/stop"), format!("/phones/{id}/resume")] {
        let answer = call(&bridge, captain(), Method::POST, &path, json!({})).await;
        assert_eq!((answer.0, &answer.1["mine"]), (200, &json!(true)), "{path}");
    }
    for access in [who("mate", false), who("other", true)] {
        let list = call(&bridge, access, Method::GET, "/phones", json!({})).await;
        assert_eq!(list.0, 200);
        assert!(entry(&list.1, &id).get("mine").is_none(), "{}", list.1);
    }
}
