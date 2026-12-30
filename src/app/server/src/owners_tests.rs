//! The slices that used to write another slice's record now ask its owner. Here the real routers and
//! the real catalog of this build run together on one data folder (no stand-in owners): a colonist is
//! awakened into the crew and lost again (ark -> crew), awakening releases legacy holds through the
//! assignments owner exactly once. An empty crew must never create new holds.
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
    record("shared/crew").1["members"]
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
    // This save predates continuous flight. Only t-1 is still on the old automatic hold.
    std::fs::write(
        dir.join("state/ship-awakening.json"),
        serde_json::to_vec(&json!({
            "revision": 2, "handbookEdition": 1, "handbook": [], "tasksSuspended": true,
            "suspendedTasks": [
                { "taskId": "t-1", "title": "Repair scrubber", "previousStatus": "active" },
                { "taskId": "t-2", "title": "Chart relay", "previousStatus": "pending" }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("state/project.json"),
        serde_json::to_vec_pretty(
            &json!({
                "revision": 1,
                "records": {
                    "shared/crew": entry(json!({ "members": [], "machines": [], "subscriptions": [] })),
                    "shared/assignments": entry(json!({
                        "scope": "voyage",
                        "items": [
                            { "id": "t-1", "title": "Repair scrubber", "detail": "", "ownerIds": [], "status": "blocked", "reason": HOLD_REASON },
                            { "id": "t-2", "title": "Chart relay", "detail": "", "ownerIds": [], "status": "cancelled" },
                            { "id": "t-3", "title": "Finished check", "detail": "", "ownerIds": [], "status": "done" },
                            { "id": "t-4", "title": "Keep running", "detail": "", "ownerIds": [], "status": "active" },
                            { "id": "t-5", "title": "Await input", "detail": "", "ownerIds": [], "status": "pending", "reason": "Waiting for telemetry" }
                        ]
                    })),
                }
            }),
        )
        .unwrap(),
    )
    .unwrap();
}

/// A story runs in a child process of its own: it needs `APP_DATA_DIR` before anything reads it, and
/// the other tests of this binary read the same environment in parallel.
fn in_a_child(story: &str, seed: fn(&std::path::Path)) {
    let dir = std::env::temp_dir().join(format!("hornhoof-{story}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    seed(&dir);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("owners_tests::{story}"),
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

#[test]
fn ark_and_awakening_write_through_the_owners_of_crew_and_assignments() {
    in_a_child("scenario", seed);
}

fn seed_an_officer(dir: &std::path::Path) {
    let crew = json!({
        "members": [
            { "id": "captain", "name": "Captain", "role": "Owner", "kind": "human" },
            { "id": "mira", "name": "Mira", "role": "Coordinator", "kind": "agent", "subscriptionId": "main" }
        ],
        "machines": [{ "id": "local", "name": "Ship", "platform": "Linux", "online": true }],
        "subscriptions": [{ "id": "main", "name": "Main", "provider": "Claude", "ownerId": "captain",
            "machineId": "local", "profileId": "p1", "enabled": true }]
    });
    let record = json!({ "revision": 1, "value": crew, "grants": {}, "spent": 0 });
    let project = json!({ "revision": 1, "records": { "shared/crew": record } });
    std::fs::create_dir_all(dir.join("state")).unwrap();
    std::fs::write(dir.join("state/project.json"), project.to_string()).unwrap();
}

/// Nobody else tells the first officer of a hire of the crew's page: it would wait for its model for ever.
#[test]
fn a_hire_made_on_the_page_is_told_to_the_first_officer_once() {
    in_a_child("page_hires", seed_an_officer);
}

/// Run by the test above in a child process.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn page_hires() {
    install_catalog();
    if !has("shared/crew") || !has("shared/inbox") {
        eprintln!("skipped: the crew or the inbox is not in this build");
        return;
    }
    let app = app();
    super::boot_features(app_platform::work::Dispatch::for_test(
        app.clone(),
        Store::configured(),
    ));
    // The page saves the whole record, with who is hired waiting in it.
    let hire = |id: &str, name: &str| {
        let person = json!({ "id": id, "kind": "agent", "name": name, "role": "Tester",
            "subscriptionId": "main", "machineId": "local" });
        json!({ "id": id, "profileId": "p1", "person": person })
    };
    let save = |added: Option<Value>| {
        let saved = documents::commit_as("shared/crew", &owner(), |old| {
            let mut crew = old.clone();
            let mut queue = crew["hiring"].as_array().cloned().unwrap_or_default();
            queue.extend(added.clone());
            crew["hiring"] = json!(queue);
            Some(crew)
        });
        assert!(saved.unwrap().is_some());
    };
    save(Some(hire("h-1", "Nina")));
    save(None);
    // The server's own hire, on the officer's call: its answer has told them already.
    let joined = tokio::task::spawn_blocking(|| {
        let officer = documents::crew_principal("mira", "Mira");
        let plan =
            json!({ "seed": "x", "software": false, "roles": [{ "id": "x-r1", "role": "Cook" }] });
        let from = super::resource_grants::grant("shared/plan-start");
        operations::call("shared/crew", &officer, "join_plan", plan, from)
    });
    let joined = joined.await.unwrap().unwrap();
    assert!(joined["next"].is_string(), "{joined}");
    save(Some(hire("h-2", "Bo")));
    let mut told = Vec::new();
    for _ in 0..100 {
        let (_, body) = call(&app, "GET", "/api/shared/inbox/letters?box=mira", None).await;
        told = body["letters"].as_array().cloned().unwrap_or_default();
        if told
            .iter()
            .any(|l| l["text"].as_str().unwrap().contains("h-2"))
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let told: Vec<&Value> = told.iter().map(|letter| &letter["text"]).collect();
    assert_eq!(
        told,
        [
            "The captain has added Nina (Tester) to the crew: hire h-1. No model is chosen yet.",
            "The captain has added Bo (Tester) to the crew: hire h-2. No model is chosen yet.",
        ]
    );
}

/// Run by the test above in a child process (hence `ignore`: never on its own, it needs the data folder).
#[tokio::test]
#[ignore]
async fn scenario() {
    install_catalog();
    for id in [
        "directions/ship/ark",
        "directions/ship/awakening",
        "shared/crew",
        "shared/assignments",
    ] {
        if !has(id) {
            eprintln!("skipped: {id} is not in this build");
            return;
        }
    }
    let app = app();

    // A read with no active crew releases the legacy hold and never blocks live work.
    let (revision, original) = record("shared/assignments");
    let (status, _) = call(&app, "GET", "/api/directions/ship/awakening", None).await;
    assert_eq!(status, StatusCode::OK);
    let restored = record("shared/assignments");
    assert!(restored.0 > revision);
    assert_eq!(task(&restored.1, "t-1")["status"], "active");
    assert!(task(&restored.1, "t-1").get("reason").is_none());
    for id in ["t-2", "t-3", "t-4", "t-5"] {
        assert_eq!(
            task(&restored.1, id),
            task(&original, id),
            "{id} was edited"
        );
    }
    let (status, _) = call(&app, "GET", "/api/directions/ship/awakening", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(record("shared/assignments"), restored);

    // The id of the colonist is held by someone else the ark cannot see: 409, nothing joins.
    app_core::aboard::publish(vec![app_core::aboard::Person {
        id: "captain".into(),
        name: "Captain".into(),
        owner: true,
    }]);
    let (_, ark) = call(&app, "GET", "/api/directions/ship/ark", None).await;
    let next = ark["colonists"]
        .as_array()
        .and_then(|list| list.iter().find(|c| c["status"] == "sleeping"))
        .unwrap_or_else(|| panic!("another sleeping colonist is expected: {ark}"))
        .clone();
    let (next_id, next_pod) = (
        next["id"].as_str().unwrap().to_owned(),
        next["podCode"].as_str().unwrap().to_owned(),
    );
    documents::commit_as("shared/crew", &owner(), |old| {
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
        "/api/directions/ship/ark/awaken",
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
    documents::commit_as("shared/crew", &owner(), |old| {
        let mut crew = old.clone();
        crew["members"]
            .as_array_mut()?
            .retain(|m| m["id"] != json!(next_id));
        Some(crew)
    })
    .unwrap();

    // A colonist is awakened: the agent appears in the crew record of its owner.
    let (_, ark) = call(&app, "GET", "/api/directions/ship/ark", None).await;
    let sleeper = ark["colonists"]
        .as_array()
        .and_then(|list| list.iter().find(|c| c["status"] == "sleeping"))
        .unwrap_or_else(|| panic!("a sleeping colonist is expected: {ark}"))
        .clone();
    let (id, pod) = (
        sleeper["id"].as_str().unwrap().to_owned(),
        sleeper["podCode"].as_str().unwrap().to_owned(),
    );
    let before = record("shared/crew").0;
    let (status, answer) = call(
        &app,
        "POST",
        "/api/directions/ship/ark/awaken",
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
    let after = record("shared/crew").0;
    assert!(
        after > before,
        "the crew record moved on through its owner (revision {before} -> {after})"
    );

    // The same request again changes nothing: no second agent, no new revision. The owner
    // answers `exists` for a repeat (`unchanged` is for a document it cannot use), and that is the behaviour.
    let repeat = operations::call(
        "shared/crew",
        &owner(),
        "enroll_agent",
        json!({ "member": agent, "nameSuffix": pod, "originPrefix": CRYO_PREFIX, "originContains": format!("pod {pod},") }),
        super::resource_grants::grant("directions/ship/ark"),
    )
    .unwrap();
    assert_eq!(repeat["outcome"], "exists", "{repeat}");
    assert_eq!(members().iter().filter(|m| m["kind"] == "agent").count(), 1);
    assert_eq!(record("shared/crew").0, after, "nothing was written");

    // A change in the number of people must not alter the board or its revision.
    let (status, _) = call(&app, "GET", "/api/directions/ship/awakening", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(record("shared/assignments"), restored);

    // Only an agent with a subscription is sent work.
    documents::commit_as("shared/crew", &owner(), |old| {
        let mut crew = old.clone();
        crew["machines"] = json!([{ "id": "installation", "name": "Home", "platform": "Linux", "online": true }]);
        crew["subscriptions"] = json!([{ "id": "primary", "name": "Primary", "provider": "Claude",
            "ownerId": owner().id, "machineId": "installation", "profileId": "p123", "enabled": true }]);
        let member = crew["members"].as_array_mut()?.iter_mut().find(|m| m["id"] == agent_id.as_str())?;
        member["subscriptionId"] = json!("primary");
        let members = crew["members"].as_array_mut()?;
        if !members.iter().any(|m| m["id"] == owner().id.as_str()) {
            members.push(json!({ "id": owner().id, "name": owner().name, "role": "Owner", "kind": "human" }));
        }
        Some(crew)
    })
    .unwrap();

    // A goal failed for good wrecks the ship: nobody is aboard, and the agent's work goes on untouched.
    documents::commit_as("shared/assignments", &owner(), |old| {
        let mut board = old.clone();
        board["items"].as_array_mut()?.push(json!({
            "id": "t-6", "title": "Chart the wreck", "detail": "", "ownerIds": [agent_id], "status": "active"
        }));
        Some(board)
    })
    .unwrap();
    let (crew, board) = (record("shared/crew"), record("shared/assignments"));
    // The letter of t-6 is handed out, asked the same way before the wreck and after it.
    let sent = || {
        operations::call(
            "shared/assignments",
            &documents::crew_principal("task-turns", "task-turns"),
            "due",
            json!({}),
            super::resource_grants::grant("shared/task-turns"),
        )
        .unwrap()["letters"]
            .as_array()
            .is_some_and(|l| l.iter().any(|letter| letter["taskId"] == "t-6"))
    };
    documents::commit_as("shared/goals", &owner(), |_| {
        Some(json!({
            "name": "Hornhoof", "title": "Sell", "onboarded": true, "confirmed": true,
            "board": { "v": 2, "label": "", "glyph": "overview", "blocks": [] }
        }))
    })
    .unwrap();
    assert!(sent(), "the task is due before the wreck");
    // The mark the first officer's `fail_goal` writes.
    let goals = app_core::access::Principal {
        id: "goals".into(),
        ..owner()
    };
    documents::commit_as("shared/goals", &goals, |old| {
        let mut next = old.clone();
        next["failed"] = json!({ "title": "Sell", "at": 1 });
        Some(next)
    })
    .unwrap();
    let (_, ark) = call(&app, "GET", "/api/directions/ship/ark", None).await;
    assert_eq!(ark["wreck"]["goal"], "Sell", "{ark}");
    assert!(app_core::ship_crew::lost_ids().contains(&agent_id));
    assert_eq!(record("shared/crew"), crew);
    assert_eq!(record("shared/assignments"), board);
    assert!(sent(), "the work goes on after the wreck");

    // The same goal approved again brings the same crew back, and the work is as it was.
    let again = operations::call(
        "shared/goals",
        &owner(),
        "approved",
        json!({ "title": "Sell", "result": "" }),
        super::resource_grants::grant("shared/plan-start"),
    )
    .unwrap();
    assert_eq!(again, json!({}));
    let (_, ark) = call(&app, "GET", "/api/directions/ship/ark", None).await;
    assert!(ark["wreck"].is_null(), "{ark}");
    assert!(!app_core::ship_crew::lost_ids().contains(&agent_id));
    assert_eq!(record("shared/crew"), crew);
    assert_eq!(record("shared/assignments"), board);
}

#[test]
fn legacy_storage_paths_are_scoped_strictly_to_their_registered_slices() {
    crate::install_catalog();
    let dir = std::env::temp_dir().join(format!("hornhoof-legacy-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let base = Store::new(dir.clone(), 4 * 1024 * 1024);

    std::fs::create_dir_all(dir.join("state")).unwrap();
    for (id, old, current) in [
        (
            "directions/ship/hulls",
            "state/ship-hull.json",
            "state/ship-hulls.json",
        ),
        (
            "directions/ship/routines",
            "state/routines.json",
            "state/ship-routines.json",
        ),
    ] {
        let owner = base.for_slice(id).unwrap();
        assert!(owner.read_json::<Value>(current).unwrap().is_none());
        let previous = json!({ "before": id });
        std::fs::write(dir.join(old), previous.to_string()).unwrap();
        assert_eq!(
            owner.read_json::<Value>(current).unwrap(),
            Some(previous.clone())
        );
        assert_eq!(
            owner.read_json::<Value>(old).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert!(matches!(
            owner.write_json(old, &json!({})),
            Err(app_platform::storage::StoreError::OwnershipDenied(_))
        ));
        let saved = json!({ "now": id });
        owner.write_json(current, &saved).unwrap();
        let reopened = base.for_slice(id).unwrap();
        assert_eq!(reopened.read_json::<Value>(current).unwrap(), Some(saved));
        assert_eq!(
            std::fs::read_to_string(dir.join(old)).unwrap(),
            previous.to_string()
        );
        std::fs::write(dir.join(current), "{").unwrap();
        assert_eq!(
            owner.read_json::<Value>(current).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
    }
    let routines = base.for_slice("directions/ship/routines").unwrap();
    routines
        .write_json(
            "state/ship-routines.broken-1700000000.json",
            &json!({"bad":1}),
        )
        .unwrap();
    for old in [
        "state/routines.broken-1700000000.json",
        "state/routines.broken-notdigits.json",
    ] {
        assert!(matches!(
            routines.write_json(old, &json!({})),
            Err(app_platform::storage::StoreError::OwnershipDenied(_))
        ));
    }

    let departments = base.for_slice("shared/departments").unwrap();
    departments
        .write_json("state/departments.json", &json!({ "departments": [] }))
        .unwrap();
    for foreign in [
        "state/welcome.json",
        "state/ship-hulls.json",
        "state/ship-routines.json",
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
        assert_eq!(
            departments.read_json::<Value>(foreign).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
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

#[test]
fn elapsed_time_crosses_the_boundary_without_its_document() {
    install_catalog();
    let dir = std::env::temp_dir().join(format!("hh-clock-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let base = Store::new(dir.clone(), 1024 * 1024);
    let caller = base.for_slice("directions/ship/ark").unwrap();
    let clock = base.for_slice("shared/control").unwrap();
    assert_eq!(caller.company_elapsed_ms(4_000, false), None);
    clock
        .write_json(
            "state/control.json",
            &json!({
                "paused": false, "elapsed_ms": 1000, "started_at_ms": 2000, "generation": 1
            }),
        )
        .unwrap();
    assert!(caller.read_json::<Value>("state/control.json").is_err());
    if has("shared/control") {
        assert_eq!(caller.company_elapsed_ms(4_000, false), Some(3_000));
        assert_eq!(caller.company_elapsed_ms(4_000, true), Some(1_000));
    } else {
        assert_eq!(caller.company_elapsed_ms(4_000, false), None);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Use actual generated caller grants to check the typed operation at the boundary.
#[test]
fn only_the_execution_service_can_open_a_task_directory() {
    use operations::OperationError::{Forbidden, Invalid, UnknownOperation};
    install_catalog();
    let copies = "shared/task-copies";
    let provider = "shared/providers";
    if !has(copies) || !has(provider) {
        return;
    }
    let from = super::resource_grants::grant(provider);
    let member = documents::crew_principal("mira", "Mira");
    let open = |op, input| operations::open(copies, &member, op, input, from).err();
    assert_eq!(open("open_copy", json!({})), Some(Invalid("invalid_input")));
    let review = json!({ "taskId": "t1", "taskTurn": "review" });
    assert_eq!(
        open("open_copy", review.clone()),
        Some(Invalid("invalid_input"))
    );
    assert_eq!(open("path_of", review.clone()), Some(UnknownOperation));
    assert_eq!(
        operations::call(copies, &member, "open_copy", review, from).err(),
        Some(UnknownOperation)
    );
    assert_eq!(
        operations::open(
            copies,
            &member,
            "open_copy",
            json!({}),
            super::resource_grants::grant(copies)
        )
        .err(),
        Some(Forbidden)
    );
}

/// F69 (the fleet): the host lets the machines slice read exactly the nine variables the launcher sets (the name of
/// the computer, the size of Docker, the share of it, the host's hardware, the door), by exact name and for reading only; its folder grant is
/// as it was, and the one other grant is the port of the door.
#[test]
fn machines_reads_exactly_the_nine_variables_the_launcher_sets_and_keeps_its_folder() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources.json");
    let grants: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let machines = &grants["shared/machines"];
    let mut env: Vec<&str> = machines["env"]
        .as_array()
        .expect("machines is granted environment variables")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    env.sort_unstable();
    let mut expected = [
        "HORNHOOF_MACHINE_NAME",
        "HORNHOOF_HOST_CPUS",
        "HORNHOOF_HOST_HARDWARE",
        "HORNHOOF_HOST_MEMORY",
        "HORNHOOF_CPU_PERCENT",
        "HORNHOOF_RAM_PERCENT",
        "HORNHOOF_DOOR_ADDR",
        "HORNHOOF_DOOR_PORT",
        "HORNHOOF_DOOR_FILTER",
    ];
    expected.sort_unstable();
    assert_eq!(env, expected);
    assert_eq!(
        machines["dirs"],
        json!({ "identity": { "root": "own-private", "sub": "", "write": true } })
    );
    assert_eq!(machines["ports"], json!(["machine-door"]));
    assert_eq!(
        machines.as_object().unwrap().len(),
        3,
        "nothing else is granted: {machines}"
    );
}
