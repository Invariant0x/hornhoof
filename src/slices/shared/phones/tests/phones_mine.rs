//! What the registry tells of a phone's apps: the person of the phone is told `mine` and the list of apps it allows,
//! nobody else is told either of them (no key, not even an empty one). Every id, name and package here is made up.
use super::phones_rig::*;
use super::*;
use serde_json::Value;

const NOTES: &str = "com.example.notes";
const CHROME: &str = "com.android.chrome";

fn entry<'a>(list: &'a Value, id: &str) -> &'a Value {
    let phones = list["phones"].as_array().expect("a list of phones");
    phones.iter().find(|p| p["id"] == id).expect("the phone")
}
/// A phone of the captain with the apps allowed, and the bridge it is on.
async fn lent() -> (Rig, Bridge, String) {
    let rig = rig();
    let bridge = rig.local();
    let added = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let id = added.1["id"].as_str().unwrap().to_owned();
    let path = format!("/phones/{id}/apps");
    let put = call(
        &bridge,
        captain(),
        Method::PUT,
        &path,
        json!({"apps": [NOTES, CHROME]}),
    )
    .await;
    assert_eq!(put.0, 200);
    (rig, bridge, id)
}

#[tokio::test]
async fn the_person_of_the_phone_is_told_mine_and_the_apps_in_every_answer_about_it() {
    let (_rig, bridge, id) = lent().await;
    let apps = json!([NOTES, CHROME]);
    let list = call(&bridge, captain(), Method::GET, "/phones", json!({})).await;
    assert_eq!((list.0, &entry(&list.1, &id)["mine"]), (200, &json!(true)));
    assert_eq!(entry(&list.1, &id)["apps"], apps);
    let one = call(
        &bridge,
        captain(),
        Method::GET,
        &format!("/phones/{id}"),
        json!({}),
    )
    .await;
    assert_eq!((&one.1["mine"], &one.1["apps"]), (&json!(true), &apps));
    for (method, path, body) in [
        (
            Method::PUT,
            format!("/phones/{id}/apps"),
            json!({"apps": [NOTES, CHROME]}),
        ),
        (Method::POST, format!("/phones/{id}/stop"), json!({})),
        (Method::POST, format!("/phones/{id}/resume"), json!({})),
    ] {
        let answer = call(&bridge, captain(), method, &path, body).await;
        assert_eq!(answer.0, 200, "{path}");
        assert_eq!(
            (&answer.1["mine"], &answer.1["apps"]),
            (&json!(true), &apps),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_phone_just_added_is_mine_with_no_apps_yet() {
    let rig = rig();
    let bridge = rig.local();
    let added = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    assert_eq!(added.0, 201);
    assert_eq!(
        (&added.1["mine"], &added.1["apps"]),
        (&json!(true), &json!([]))
    );
}

#[tokio::test]
async fn the_team_sees_apps_and_attribution_stays_personal() {
    let (_rig, bridge, id) = lent().await;
    for access in [who("mate", false), who("other", true)] {
        let list = call(&bridge, access.clone(), Method::GET, "/phones", json!({})).await;
        let one = call(
            &bridge,
            access,
            Method::GET,
            &format!("/phones/{id}"),
            json!({}),
        )
        .await;
        for (status, shown) in [(list.0, entry(&list.1, &id).clone()), (one.0, one.1)] {
            assert_eq!(status, 200);
            let object = shown.as_object().unwrap();
            assert!(
                !object.contains_key("mine") && object.contains_key("apps"),
                "{shown}"
            );
            assert!(shown.to_string().contains(NOTES), "{shown}");
        }
        assert!(list.1.to_string().contains(CHROME), "{}", list.1);
    }
}

#[tokio::test]
async fn an_unauthenticated_request_cannot_change_the_apps() {
    let (_rig, bridge, id) = lent().await;
    let path = format!("/phones/{id}/apps");
    for access in [nobody(), outsider()] {
        let put = call(
            &bridge,
            access.clone(),
            Method::PUT,
            &path,
            json!({"apps": []}),
        )
        .await;
        let stop = call(
            &bridge,
            access,
            Method::POST,
            &format!("/phones/{id}/stop"),
            json!({}),
        )
        .await;
        for (status, body) in [put, stop] {
            assert_eq!(status, 403);
            assert!(
                !body.to_string().contains(NOTES) && body.get("apps").is_none(),
                "{body}"
            );
        }
    }
}
