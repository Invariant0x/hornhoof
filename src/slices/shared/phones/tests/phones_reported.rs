//! A person adds a phone of another machine to the registry by an explicit act, from the list of phones the machines
//! report and the registry does not have (V1 binding.ts). The list names a phone by a reference that tells nothing of
//! its key. What the machines report is a stand-in the test sets; every key, model and name here is made up.
use super::fleet::{Standing, Transport};
use super::phones_fleet::*;
use super::phones_rig::*;
use super::*;
use serde_json::Value;

const THIRD: &str = "third-phone-key-made-up";

/// A third machine, online, that reports a phone nobody has added.
fn third(p: &Pair) {
    p.l.rig.facts.machine("m3", super::lending::Machine::Online);
    p.fleet.report("m3", vec![wifi(THIRD.to_owned())]);
}
async fn offered(p: &Pair, access: Access) -> (u16, Value) {
    call(
        &p.bridge,
        access,
        Method::GET,
        "/phones/reported",
        Value::Null,
    )
    .await
}
async fn add(p: &Pair, access: Access, reference: &str) -> (u16, Value) {
    let body = json!({"device": reference, "name": "Third phone"});
    call(&p.bridge, access, Method::POST, "/phones", body).await
}

#[tokio::test]
async fn the_list_has_the_phones_machines_report_that_are_not_in_the_registry_and_no_key() {
    let p = pair();
    assert_eq!(
        offered(&p, captain()).await,
        (200, json!([])),
        "both are in the registry"
    );
    third(&p);
    let (status, list) = offered(&p, captain()).await;
    assert_eq!(status, 200);
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(
        (
            list[0]["machine"].as_str(),
            list[0]["model"].as_str(),
            list[0]["transport"].as_str()
        ),
        (Some("m3"), Some("Wifi Remote"), Some("wifi"))
    );
    let text = list[0].to_string();
    assert!(
        !text.contains(THIRD) && !text.contains("hardware"),
        "{text}"
    );
    p.l.rig
        .facts
        .machine("m3", super::lending::Machine::Offline);
    assert_eq!(
        offered(&p, captain()).await.1,
        json!([]),
        "its machine is away"
    );
    p.l.rig.facts.machine("m3", super::lending::Machine::Online);
    p.fleet.report(
        "m3",
        vec![seen_as(
            THIRD.to_owned(),
            "Wifi Remote",
            Transport::Wifi,
            Standing::Unauthorized,
        )],
    );
    let waiting = offered(&p, captain()).await.1;
    let waiting = waiting.as_array().unwrap();
    assert_eq!(waiting.len(), 1, "a cable not allowed yet is shown");
    assert_eq!(
        (&waiting[0]["state"], &waiting[0]["model"]),
        (&json!("unauthorized"), &Value::Null)
    );
}

#[tokio::test]
async fn an_owner_adds_a_reported_phone_by_its_reference_and_adding_it_again_is_the_same_record() {
    let p = pair();
    third(&p);
    let reference = offered(&p, captain()).await.1[0]["ref"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, added) = add(&p, captain(), &reference).await;
    assert_eq!(status, 201, "{added}");
    assert_eq!(
        (
            added["machine"].as_str(),
            added["connection"].as_str(),
            added["state"].as_str()
        ),
        (Some("m3"), Some("ready"), Some("available"))
    );
    assert!(!added.to_string().contains(THIRD));
    let (_, again) = add(&p, captain(), &reference).await;
    assert_eq!(again["id"], added["id"], "the same record");
    assert_eq!(p.look().await.len(), 3);
    assert_eq!(
        offered(&p, captain()).await.1,
        json!([]),
        "it is in the registry now"
    );
}

#[tokio::test]
async fn a_project_member_can_choose_a_reported_phone_and_a_phone_nobody_reports_is_refused() {
    let p = pair();
    third(&p);
    let reference = offered(&p, captain()).await.1[0]["ref"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(offered(&p, who("mate", false)).await.0, 200);
    for access in [outsider(), nobody()] {
        assert_eq!(offered(&p, access.clone()).await.0, 403);
        assert_eq!(add(&p, access, &reference).await.0, 403);
    }
    assert_eq!(p.look().await.len(), 2, "nothing was added");
    let nothing = "0".repeat(64);
    assert_eq!(
        add(&p, captain(), &nothing).await.0,
        409,
        "nobody reports it"
    );
    p.fleet.report("m3", vec![]);
    assert_eq!(
        add(&p, captain(), &reference).await.0,
        409,
        "it is not reported any more"
    );
    assert_eq!(p.look().await.len(), 2);
}
