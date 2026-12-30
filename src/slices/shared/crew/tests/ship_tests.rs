//! Writes that go through the real stores: each story runs in a child process with a ship of its own, which the
//! other tests of this binary must not see.

use super::{hire, own};
use app_core::access::Principal;
use app_platform::{documents, operations::OperationError, storage::Store};
use axum::http::StatusCode;
use serde_json::{Value, json};

const KEY: &str = "shared/crew";

/// A first officer on a connection that names its own model, so a newcomer comes aboard at once; `Anna` waits to,
/// under a name a person has taken since.
fn crew() -> Value {
    json!({
        "machines": [{"id":"local","name":"Office","platform":"Docker","online":true}],
        "members": [
            {"id":"owner","kind":"human","name":"Owner","role":"Captain"},
            {"id":"anna","kind":"human","name":"Anna","role":"Member"},
            {"id":"mira","kind":"agent","role":"Coordinator","name":"Lara","subscriptionId":"main"}
        ],
        "subscriptions": [{"id":"main","provider":"API","name":"Plan","profileId":"p",
            "machineId":"local","ownerId":"owner","enabled":true}],
        "hiring": [{ "id": "hire-1", "profileId": "p", "person": {
            "id": "hire-1", "kind": "agent", "name": "Anna", "role": "Tester", "avatar": 1,
            "subscriptionId": "main", "machineId": "local" } }]
    })
}

fn captain() -> Principal {
    Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    }
}

/// Runs the ignored test `story` of this module against a ship that holds `crew()`.
fn in_own_ship(story: &str) {
    let dir = std::env::temp_dir().join(format!("hornhoof-{story}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("state")).unwrap();
    let record = json!({ "revision": 1, "value": crew(), "grants": {}, "spent": 0 });
    let project = json!({ "revision": 1, "records": { "shared/crew": record } });
    std::fs::write(dir.join("state/project.json"), project.to_string()).unwrap();
    let module = module_path!().split_once("::").unwrap().1;
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("{module}::{story}"), "--ignored"])
        .env("APP_DATA_DIR", &dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

fn record() -> Value {
    let records = documents::read_records(&[KEY]).unwrap();
    records.values[KEY].clone()
}

fn officer() -> Principal {
    documents::crew_principal("mira", "Lara")
}

fn departments(write: Option<Value>) -> Value {
    let store = Store::configured().for_slice("shared/departments").unwrap();
    let path = "state/departments.json";
    if let Some(value) = write {
        store.write_json(path, &value).unwrap();
    }
    store.read_json::<Value>(path).unwrap().unwrap_or_default()
}

fn testers() -> usize {
    let crew = record();
    let members = crew["members"].as_array().unwrap().iter();
    members.filter(|m| m["role"] == "Tester").count()
}

#[test]
fn a_refused_write_of_a_hire_is_told_as_refused() {
    in_own_ship("refused_story");
}

#[test]
#[ignore = "run by the test above, in its own ship"]
fn refused_story() {
    super::super::ensure_catalog();
    let answer = hire::tool(&officer(), "configure_hire", json!({ "hire": "hire-1" }));
    assert_eq!(
        answer,
        Ok(json!({ "refused": "Anna is not aboard: The agent name is already in use" }))
    );
}

/// A plan with no department of its own: the duty officer's is there all the same.
#[test]
fn the_department_of_a_duty_is_there_once_a_plan_starts() {
    in_own_ship("duty_story");
}

#[test]
#[ignore = "run by the test above, in its own ship"]
fn duty_story() {
    super::super::ensure_catalog();
    let plan = json!({ "seed": "x", "software": false, "roles": [] });
    hire::join(&captain(), &plan).unwrap();
    let names: Vec<Value> = departments(None)["departments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| d["name"].clone())
        .collect();
    assert_eq!(names, [json!("Operations")]);
}

#[test]
fn a_hire_told_again_after_a_failure_hires_once() {
    in_own_ship("repeat_story");
}

#[test]
#[ignore = "run by the test above, in its own ship"]
fn repeat_story() {
    super::super::ensure_catalog();
    let order = json!({ "role": "Tester", "department": "Press" });
    let hire = || hire::take_on(&officer(), &record(), &order, None);
    // The departments cannot be read.
    departments(Some(json!("broken")));
    assert_eq!(hire(), Err(OperationError::Internal));
    departments(Some(json!({})));
    hire().unwrap();
    assert_eq!(testers(), 1);
}

#[test]
fn a_record_written_since_the_screen_read_it_is_not_written_over() {
    in_own_ship("stale_story");
}

#[test]
#[ignore = "run by the test above, in its own ship"]
fn stale_story() {
    super::super::ensure_catalog();
    let seen = record();
    let moved = documents::commit_as(KEY, &captain(), |old| {
        let mut next = old.clone();
        next["members"][2]["name"] = json!("Vera");
        Some(next)
    });
    moved.unwrap();
    let written = own::commit_own(&captain(), &seen, &[], Some(&seen));
    assert_eq!(written.err().map(|(status, _)| status), Some(StatusCode::CONFLICT));
    assert_eq!(record()["members"][2]["name"], "Vera");
}
