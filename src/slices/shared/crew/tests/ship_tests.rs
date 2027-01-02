//! Writes that go through the real stores: each story runs in a child process with a ship of its own, which the
//! other tests of this binary must not see.

use super::{hire, own};
use app_core::access::Principal;
use app_platform::{documents, operations};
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

/// Whose letter an agent is at is the inbox's to say, and it reads the departments: a selective build may be without
/// them.
fn neighbours() -> bool {
    super::super::ensure_catalog();
    let from = super::super::resources();
    [("shared/inbox", "askers"), ("shared/departments", "roster")]
        .iter()
        .all(|(slice, op)| {
            let said = operations::call(slice, &officer(), op, json!({}), from);
            let here = said != Err(operations::OperationError::UnknownOwner);
            if !here {
                eprintln!("skipped: {slice} is not in this build");
            }
            here
        })
}

#[test]
fn a_refused_write_of_a_hire_is_told_as_refused() {
    in_own_ship("refused_story");
}

#[test]
#[ignore = "run by the test above, in its own ship"]
fn refused_story() {
    if !neighbours() {
        return;
    }
    let answer = hire::tool(
        &officer(),
        "configure_member",
        json!({ "member": "hire-1" }),
    );
    assert_eq!(
        answer,
        Ok(json!({ "refused": "Anna is not aboard: The agent name is already in use" }))
    );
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
    assert_eq!(
        written.err().map(|(status, _)| status),
        Some(StatusCode::CONFLICT)
    );
    assert_eq!(record()["members"][2]["name"], "Vera");
}

/// Nobody's letter is in the turn: the officer acts with the captain's rights.
#[test]
fn the_officer_changes_clears_and_dismisses_with_no_letter_at_work() {
    in_own_ship("officer_story");
}

#[test]
#[ignore = "run by the test above, in its own ship"]
fn officer_story() {
    if !neighbours() {
        return;
    }
    let tool = |op: &str, input: Value| hire::tool(&officer(), op, input).unwrap();
    documents::commit_as(KEY, &captain(), |old| {
        let mut next = old.clone();
        next.as_object_mut()?.remove("hiring");
        next["members"].as_array_mut()?.push(json!({
            "id": "vera", "kind": "agent", "name": "Vera", "role": "Tester", "avatar": 3,
            "subscriptionId": "main", "machineId": "local", "prompt": "Be brief",
        }));
        Some(next)
    })
    .unwrap();
    let was = record()["members"][3].clone();
    let change =
        json!({ "member": "vera", "role": "Writer", "department": "Press", "lead": "Lara" });
    assert_eq!(
        tool("configure_member", change),
        json!({ "done": "Saved: role, department, lead." })
    );
    let mut expected = was;
    expected["role"] = json!("Writer");
    expected["department"] = json!("Press");
    expected["managerId"] = json!("mira");
    assert_eq!(record()["members"][3], expected);

    let cleared = tool("clear_memory", json!({ "member": "Vera" }));
    assert_eq!(cleared, json!({ "done": "The memory of Vera is cleared." }));
    assert!(record()["members"][3]["memoryResetAt"].as_u64().is_some());
    assert_eq!(record()["members"][3]["role"], "Writer");

    let off = super::super::operations::handle(&officer(), "game_mode", json!({ "on": false }));
    assert_eq!(off, Ok(json!({ "done": "The game mode is off." })));
    assert_eq!(record()["gameMode"], false);

    let from = super::super::resources();
    let input = json!({ "member": "Vera" });
    let gone = operations::call(KEY, &officer(), "dismiss_member", input, from);
    assert_eq!(gone, Ok(json!({ "done": "Vera is off the crew." })));
}
