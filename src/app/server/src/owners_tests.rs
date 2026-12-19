//! The slices that used to write another slice's record now ask its owner. Here the real routers and
//! the real catalog of this build run together on one data folder (no stand-in owners): a colonist is
//! awakened into the crew and lost again (ark -> crew), the tasks are put on hold and restored when
//! the crew empties and returns (awakening -> assignments). The owners' documents are read back.
//! One process, one data folder, one story: the steps share the records.

use super::{install_catalog, registry};
use app_core::access::{Access, Principal};
use app_platform::{documents, operations, storage::Store};
use axum::{
    Extension, Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const CRYO_PREFIX: &str = "Cryo-awakened crew member (";
const HOLD_REASON: &str =
    "Suspended automatically: zero active crew aboard. Awaken a colonist to resume.";

fn owner() -> Principal {
    Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    }
}

fn access() -> Access {
    Access {
        user: Some(owner()),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

fn has(id: &str) -> bool {
    registry().iter().any(|(known, _, _)| *known == id)
}

fn app() -> Router {
    let mut routes = Router::new();
    for (id, _, router) in registry() {
        let endpoint = app_core::FeatureId::parse(id).unwrap().endpoint();
        routes = routes.nest(&endpoint, router);
    }
    let ark = app_platform::ports::Port::new(routes.clone());
    routes.layer(Extension(ark))
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1");
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let mut request = builder
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    request.extensions_mut().insert(access());
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A record as its owner holds it right now: `(revision, value)`.
fn record(key: &str) -> (u64, Value) {
    let records = documents::read_records(&[key]).expect("the project is readable");
    (
        records.revisions.get(key).copied().unwrap_or(0),
        records.values.get(key).cloned().unwrap_or(Value::Null),
    )
}

fn members() -> Vec<Value> {
    record("workspace/crew").1["members"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn task<'a>(board: &'a Value, id: &str) -> &'a Value {
    board["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap()
}

fn seed(dir: &std::path::Path) {
    let entry = |value: Value| json!({ "revision": 1, "value": value, "grants": {}, "spent": 0 });
    std::fs::create_dir_all(dir.join("state")).unwrap();
    std::fs::write(
        dir.join("state/project.json"),
        serde_json::to_vec_pretty(
            &json!({
                "revision": 1,
                "records": {
                    "workspace/crew": entry(json!({ "members": [], "machines": [], "subscriptions": [] })),
                    "workspace/assignments": entry(json!({
                        "scope": "voyage",
                        "items": [
                            { "id": "t-1", "title": "Repair scrubber", "detail": "", "ownerIds": [], "status": "active" },
                            { "id": "t-2", "title": "Chart relay", "detail": "", "ownerIds": [], "status": "pending", "reason": "Waiting for telemetry" },
                            { "id": "t-3", "title": "Finished check", "detail": "", "ownerIds": [], "status": "done" }
                        ]
                    })),
                }
            }),
        )
        .unwrap(),
    )
    .unwrap();
}

/// The scenario runs in a child process of its own: it needs `APP_DATA_DIR` before anything reads it, and
/// the other tests of this binary read the same environment in parallel.
#[test]
fn ark_and_awakening_write_through_the_owners_of_crew_and_assignments() {
    let dir = std::env::temp_dir().join(format!("hornhoof-owners-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    seed(&dir);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "owners_tests::scenario",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("APP_DATA_DIR", &dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

/// Run by the test above in a child process (hence `ignore`: never on its own, it needs the data folder).
#[tokio::test]
#[ignore]
async fn scenario() {
    install_catalog();
    for id in [
        "worlds/ship/ark",
        "worlds/ship/awakening",
        "workspace/crew",
        "workspace/assignments",
    ] {
        if !has(id) {
            eprintln!("skipped: {id} is not in this build");
            return;
        }
    }
    let app = app();

    // (d) Zero active crew, the panel is only opened: the tasks are put on hold with the reason.
    let (status, _) = call(&app, "GET", "/api/worlds/ship/awakening", None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, board) = record("workspace/assignments");
    for id in ["t-1", "t-2"] {
        assert_eq!(task(&board, id)["status"], "blocked", "{id} is on hold");
        assert_eq!(
            task(&board, id)["reason"],
            HOLD_REASON,
            "{id} carries the reason"
        );
    }
    assert_eq!(
        task(&board, "t-3")["status"],
        "done",
        "a finished task is not touched"
    );

    // A person edits a held task meanwhile: this must survive the restoration.
    documents::commit_as("workspace/assignments", &owner(), |old| {
        let mut next = old.clone();
        next["items"][1]["status"] = json!("cancelled");
        Some(next)
    })
    .unwrap();

    // (c) The id of the colonist is held by someone else the ark cannot see: 409, nothing joins.
    app_core::aboard::publish(vec![app_core::aboard::Person {
        id: "captain".into(),
        name: "Captain".into(),
        owner: true,
    }]);
    let (_, ark) = call(&app, "GET", "/api/worlds/ship/ark", None).await;
    let next = ark["colonists"]
        .as_array()
        .and_then(|list| list.iter().find(|c| c["status"] == "sleeping"))
        .unwrap_or_else(|| panic!("another sleeping colonist is expected: {ark}"))
        .clone();
    let (next_id, next_pod) = (
        next["id"].as_str().unwrap().to_owned(),
        next["podCode"].as_str().unwrap().to_owned(),
    );
    documents::commit_as("workspace/crew", &owner(), |old| {
        let mut crew = old.clone();
        crew["members"].as_array_mut()?.push(json!({
            "id": next_id, "name": "Somebody Else", "kind": "human", "role": "Guest"
        }));
        Some(crew)
    })
    .unwrap();
    let held = members();
    let (status, answer) = call(
        &app,
        "POST",
        "/api/worlds/ship/ark/awaken",
        Some(json!({ "colonistId": next_id, "confirmed": true, "confirmPodCode": next_pod })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert_eq!(answer["code"], "crew_id_collision", "{answer}");
    assert_eq!(
        members(),
        held,
        "the holder of the id is untouched and no agent was added"
    );
    // The id is free again for the awakening below.
    documents::commit_as("workspace/crew", &owner(), |old| {
        let mut crew = old.clone();
        crew["members"]
            .as_array_mut()?
            .retain(|m| m["id"] != json!(next_id));
        Some(crew)
    })
    .unwrap();

    // (a) A colonist is awakened: the agent appears in the crew record of its owner.
    let (_, ark) = call(&app, "GET", "/api/worlds/ship/ark", None).await;
    let sleeper = ark["colonists"]
        .as_array()
        .and_then(|list| list.iter().find(|c| c["status"] == "sleeping"))
        .unwrap_or_else(|| panic!("a sleeping colonist is expected: {ark}"))
        .clone();
    let (id, pod) = (
        sleeper["id"].as_str().unwrap().to_owned(),
        sleeper["podCode"].as_str().unwrap().to_owned(),
    );
    let before = record("workspace/crew").0;
    let (status, answer) = call(
        &app,
        "POST",
        "/api/worlds/ship/ark/awaken",
        Some(json!({ "colonistId": id, "confirmed": true, "confirmPodCode": pod })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let agents: Vec<Value> = members()
        .into_iter()
        .filter(|m| m["kind"] == "agent")
        .collect();
    assert_eq!(agents.len(), 1, "one agent joined: {agents:?}");
    let agent = agents[0].clone();
    let agent_id = agent["id"].as_str().unwrap().to_owned();
    assert!(agent["prompt"].as_str().unwrap().starts_with(CRYO_PREFIX));
    assert!(
        agent["prompt"]
            .as_str()
            .unwrap()
            .contains(&format!("pod {pod},"))
    );
    let after = record("workspace/crew").0;
    assert!(
        after > before,
        "the crew record moved on through its owner (revision {before} -> {after})"
    );

    // (b) The same request again changes nothing: no second agent, no new revision. The owner
    // answers `exists` for a repeat (`unchanged` is for a document it cannot use), and that is the behaviour.
    let repeat = operations::call(
        "workspace/crew",
        &owner(),
        "enroll_agent",
        json!({ "member": agent, "nameSuffix": pod, "originPrefix": CRYO_PREFIX, "originContains": format!("pod {pod},") }),
    )
    .unwrap();
    assert_eq!(repeat["outcome"], "exists", "{repeat}");
    assert_eq!(members().iter().filter(|m| m["kind"] == "agent").count(), 1);
    assert_eq!(record("workspace/crew").0, after, "nothing was written");

    // (e) With one active person the held tasks come back; the edited one is left alone.
    let (status, _) = call(&app, "GET", "/api/worlds/ship/awakening", None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, board) = record("workspace/assignments");
    assert_eq!(task(&board, "t-1")["status"], "active");
    assert!(
        task(&board, "t-1").get("reason").is_none(),
        "no earlier reason: the key is gone"
    );
    assert_eq!(
        task(&board, "t-2")["status"],
        "cancelled",
        "the manual edit is not overwritten"
    );
    assert_eq!(task(&board, "t-3")["status"], "done");

    // (g) The first colonist is lost: the agent leaves, the people it managed lose the manager.
    documents::commit_as("workspace/crew", &owner(), |old| {
        let mut crew = old.clone();
        let list = crew["members"].as_array_mut()?;
        list.push(json!({
            "id": "deputy", "name": "Deputy", "kind": "agent", "role": "Guest", "prompt": "Deputy", "skills": [], "managerId": agent_id
        }));
        Some(crew)
    })
    .unwrap();
    let (status, answer) = call(
        &app,
        "POST",
        "/api/worlds/ship/ark/record-loss",
        Some(json!({ "personId": agent_id })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let left = members();
    assert!(
        left.iter().all(|m| m["id"] != json!(agent_id)),
        "the agent left the crew: {left:?}"
    );
    let deputy = left
        .iter()
        .find(|m| m["id"] == "deputy")
        .expect("the deputy stays");
    assert!(
        deputy.get("managerId").is_none(),
        "the manager is gone: {deputy}"
    );
}

#[test]
fn legacy_storage_paths_are_scoped_strictly_to_their_registered_slices() {
    crate::install_catalog();
    let dir = std::env::temp_dir().join(format!("hornhoof-legacy-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let base = Store::new(dir.clone(), 4 * 1024 * 1024);

    let welcome = base.for_slice("workspace/welcome").unwrap();
    welcome
        .write_json("state/ship.json", &json!({ "name": "Keel" }))
        .unwrap();
    assert!(matches!(
        welcome.write_json("state/ship-hull.json", &json!({})),
        Err(app_platform::storage::StoreError::OwnershipDenied(_))
    ));
    assert!(matches!(
        welcome.write_json("state/routines.json", &json!({})),
        Err(app_platform::storage::StoreError::OwnershipDenied(_))
    ));
    assert!(matches!(
        welcome.write_json("state/project.json", &json!({})),
        Err(app_platform::storage::StoreError::OwnershipDenied(_))
    ));

    let hulls = base.for_slice("worlds/ship/hulls").unwrap();
    hulls
        .write_json("state/ship-hull.json", &json!({ "hull": "keel" }))
        .unwrap();
    assert!(matches!(
        hulls.write_json("state/ship.json", &json!({})),
        Err(app_platform::storage::StoreError::OwnershipDenied(_))
    ));
    assert!(matches!(
        hulls.write_json("state/ship-ark.json", &json!({})),
        Err(app_platform::storage::StoreError::OwnershipDenied(_))
    ));

    let routines = base.for_slice("worlds/ship/routines").unwrap();
    routines
        .write_json("state/routines.json", &json!({ "ok": true }))
        .unwrap();
    routines
        .write_json(
            "state/routines.broken-1700000000.json",
            &json!({ "bad": 1 }),
        )
        .unwrap();
    assert!(matches!(
        routines.write_json("state/routines.broken-notdigits.json", &json!({})),
        Err(app_platform::storage::StoreError::OwnershipDenied(_))
    ));
    assert!(matches!(
        routines.write_json("state/departments.json", &json!({})),
        Err(app_platform::storage::StoreError::OwnershipDenied(_))
    ));

    let departments = base.for_slice("workspace/departments").unwrap();
    departments
        .write_json("state/departments.json", &json!({ "departments": [] }))
        .unwrap();
    for foreign in [
        "state/ship.json",
        "state/ship-hull.json",
        "state/routines.json",
        "state/routines.broken-1700000000.json",
        "state/project-tools.json",
        "state/project.json",
        "state/installation.json",
        "state/owner-link.json",
        "runtime/sessions/s1.json",
    ] {
        assert!(
            matches!(
                departments.write_json(foreign, &json!({})),
                Err(app_platform::storage::StoreError::OwnershipDenied(_))
            ),
            "departments must not write {foreign}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}
