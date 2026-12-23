//! The apps an agent may start on a phone: a list the phone's person keeps in its record (the browser is an item of it,
//! `com.android.chrome`, and an address is opened only when it is there). It is empty until the person says otherwise, it
//! survives a restart like the rest of the record, it is bounded, and an agent's request reads it every time, so a change
//! is seen by the next request. Every id, name and package here is made up.
use super::launch::package;
use super::phones_agent::*;
use super::phones_launch::{NOTES, RESOLVED, STARTING, open_url, start_app};
use super::phones_line::*;
use super::phones_rig::*;
use super::registry::{self, APPS_MAX, CHROME};
use super::*;
use serde_json::Value;

fn owner() -> Principal {
    principal("captain", true)
}
fn names(apps: &[&str]) -> Vec<String> {
    apps.iter().map(|app| (*app).to_owned()).collect()
}
/// `count` different packages of the rules.
fn many(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("com.example.app{n}")).collect()
}

#[test]
fn the_phones_person_keeps_the_list_and_it_survives_a_restart() {
    let l = line();
    assert_eq!(
        l.queue.registry.get(&l.phone).unwrap().apps,
        Vec::<String>::new()
    );
    let set = l
        .queue
        .registry
        .set_apps(&owner(), &l.phone, &names(&[NOTES, CHROME]));
    assert_eq!(set.unwrap().apps, names(&[NOTES, CHROME]));
    let again = l.rig.registry(registry::LOCAL).get(&l.phone).unwrap();
    assert_eq!(
        again.apps,
        names(&[NOTES, CHROME]),
        "a new registry over the same store"
    );
    assert!(l.rig.stored().contains(NOTES));
}

#[test]
fn members_can_change_the_project_phone_app_list() {
    let l = line();
    for member in [principal("mate", false), principal("other", true)] {
        assert_eq!(
            l.queue
                .registry
                .set_apps(&member, &l.phone, &names(&[NOTES]))
                .unwrap()
                .apps,
            names(&[NOTES])
        );
    }
}

#[test]
fn the_list_is_bounded_and_of_packages_and_a_repeat_is_one() {
    let l = line();
    let set = |apps: &[String]| l.queue.registry.set_apps(&owner(), &l.phone, apps);
    assert_eq!(set(&many(APPS_MAX)).unwrap().apps.len(), APPS_MAX);
    assert_eq!(set(&many(APPS_MAX + 1)).unwrap_err(), Error::Invalid);
    for bad in ["", "single", "a..b", "a.b c", "a.b;id", "1a.b"] {
        assert_eq!(
            set(&names(&[NOTES, bad])).unwrap_err(),
            Error::Invalid,
            "{bad:?}"
        );
    }
    assert_eq!(
        l.queue.registry.get(&l.phone).unwrap().apps,
        many(APPS_MAX),
        "a refusal changes nothing"
    );
    let repeated = names(&["com.example.b", NOTES, "com.example.b"]);
    assert_eq!(
        set(&repeated).unwrap().apps,
        names(&["com.example.b", NOTES])
    );
    assert!(set(&[]).unwrap().apps.is_empty(), "the list can be emptied");
}

#[test]
fn a_package_is_one_of_the_rules_of_v1() {
    for good in [NOTES, "a.b", "A.B", "a_b.c1", "com.android.chrome"] {
        assert!(package(good), "{good}");
    }
    let long = format!("com.{}", "a".repeat(200));
    for bad in [
        "",
        "a",
        "a.",
        ".a",
        "a..b",
        "1a.b",
        "a.1b",
        "a.b-c",
        "a.b c",
        "a.b\n",
        "a.b/c",
        long.as_str(),
    ] {
        assert!(!package(bad), "{bad:?}");
    }
}

#[tokio::test]
async fn the_team_changes_the_list_by_put() {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    let path = format!("/phones/{}/apps", l.phone);
    let put = |who, body| call(&bridge, who, Method::PUT, &path, body);
    let (status, _) = put(captain(), json!({"apps": [NOTES]})).await;
    assert_eq!(status, 200);
    assert_eq!(
        l.queue.registry.get(&l.phone).unwrap().apps,
        names(&[NOTES])
    );
    assert_eq!(put(who("mate", false), json!({"apps": []})).await.0, 200);
    assert_eq!(put(outsider(), json!({"apps": [NOTES]})).await.0, 403);
    assert!(l.queue.registry.get(&l.phone).unwrap().apps.is_empty());
}

#[tokio::test]
async fn the_body_takes_a_list_of_packages_and_nothing_else() {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    let path = format!("/phones/{}/apps", l.phone);
    let bodies = [
        json!({"apps": [NOTES], "extra": 1}),
        json!({}),
        json!({"apps": NOTES}),
        json!({"apps": [1]}),
        json!({"apps": ["not a package"]}),
        json!({"apps": many(APPS_MAX + 1)}),
        json!({"apps": null}),
        json!([NOTES]),
        Value::Null,
    ];
    for body in bodies {
        let (status, _) = call(&bridge, captain(), Method::PUT, &path, body.clone()).await;
        assert_eq!(status, 400, "{body}");
    }
    assert!(l.queue.registry.get(&l.phone).unwrap().apps.is_empty());
}

#[tokio::test]
async fn an_empty_list_refuses_every_app_and_every_address_before_anything_reaches_the_phone() {
    let p = way();
    let id = p.l.phone.clone();
    p.l.rig.stand.say("resolve-activity", RESOLVED);
    p.l.rig.stand.say("am start", STARTING);
    let asked = [
        start_app(&id, NOTES),
        open_url(&id, "https://example.test/"),
    ];
    for (n, reply) in (1..).zip(asked) {
        let outcome = p.ask(&p.turn("a1", n), &reply).await;
        assert_eq!(code(&outcome), Some("app_not_allowed"), "{reply}");
    }
    let stand = &p.l.rig.stand;
    assert_eq!(
        (stand.reached(), stand.pictures(), stand.fed().len()),
        (0, 0, 0)
    );
    assert!(!p.l.held());
}

#[tokio::test]
async fn a_listed_package_is_started_and_one_that_is_not_listed_is_refused() {
    let p = way();
    let id = p.l.phone.clone();
    p.l.rig.stand.say("resolve-activity", RESOLVED);
    p.l.rig.stand.say("am start", STARTING);
    p.allow(&[NOTES]);
    assert!(done(&p.ask(&p.turn("a1", 1), &start_app(&id, NOTES)).await));
    let other = p
        .ask(&p.turn("a2", 1), &start_app(&id, "com.example.other"))
        .await;
    assert_eq!(
        code(&other),
        Some("app_not_allowed"),
        "listed is the one that was said"
    );
    let calls = p.l.rig.stand.fed().len();
    assert_eq!(calls, 2, "only the listed app was resolved and started");
}

#[tokio::test]
async fn a_change_of_the_list_is_seen_by_the_next_request() {
    let p = way();
    let id = p.l.phone.clone();
    p.l.rig.stand.say("resolve-activity", RESOLVED);
    p.l.rig.stand.say("am start", STARTING);
    p.allow(&[NOTES]);
    let first = p.turn("a1", 1);
    assert!(done(&p.ask(&first, &start_app(&id, NOTES)).await));
    p.over(&first);
    p.allow(&[]);
    let second = p.turn("a1", 2);
    assert_eq!(
        code(&p.ask(&second, &start_app(&id, NOTES)).await),
        Some("app_not_allowed")
    );
    p.allow(&[NOTES]);
    p.over(&second);
    assert!(done(&p.ask(&p.turn("a1", 3), &start_app(&id, NOTES)).await));
}

#[tokio::test]
async fn the_browser_is_an_item_of_the_list_and_an_address_needs_it() {
    let p = way();
    let id = p.l.phone.clone();
    p.l.rig.stand.say("am start", STARTING);
    let address = open_url(&id, "https://example.test/");
    p.allow(&[NOTES]);
    let without = p.ask(&p.turn("a1", 1), &address).await;
    assert_eq!(
        code(&without),
        Some("app_not_allowed"),
        "an app of the list is not the browser"
    );
    assert!(p.l.rig.stand.fed().is_empty());
    p.allow(&[CHROME]);
    let second = p.turn("a2", 1);
    assert!(done(&p.ask(&second, &address).await));
    p.over(&second);
    let app = p.ask(&p.turn("a1", 2), &start_app(&id, NOTES)).await;
    assert_eq!(
        code(&app),
        Some("app_not_allowed"),
        "the browser is not every app"
    );
}
