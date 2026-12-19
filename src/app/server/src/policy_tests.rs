//! The access policy of the application and the facts the platform reads from the records are pinned
//! down in files next to this test (`testdata/`). Whoever changes who may reach which route, which
//! record is private, or what the working set / crew snapshot / ship modules contain, sees the change
//! as a diff of those files. To accept a deliberate change run the test with `UPDATE_POLICY_BASELINE=1`
//! and commit the new files.
//!
//! The access table needs the whole application (every slice declares its own routes), so it is only
//! compared in a full build; a build with `APP_SLICE` set skips it, and nothing else does.

use super::{install_catalog, registry};
use app_core::access::{Access, Principal, Publication};
use app_platform::{
    documents,
    sessions::{self, Gate, Sessions},
    storage::Store,
    work::pause_test_guard,
};
use axum::{
    Extension, Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
    middleware::from_fn_with_state,
    routing::post,
};
use serde_json::{Value, json};
use std::{fmt::Write as _, path::PathBuf};
use tower::ServiceExt;

const LOGIN: &str = "/api/workspace/membership/login";

/// Every route the platform used to name, its neighbours (`x`, `x/`, `x/y`, `xy`) and a few strangers.
const PATHS: &[&str] = &[
    "/",
    "/index.html",
    "/assets/app.js",
    "/api/features",
    "/api/health",
    "/api/features/x",
    "/api/workspace/crew",
    "/api/workspace/assignments",
    "/api/worlds/ship/ark",
    "/api/worlds/ship/hulls/catalog",
    "/api/worlds/ship/hulls/catalog/x",
    "/api/worlds/ship/hulls",
    "/api/workspace/membership",
    "/api/workspace/membership/",
    "/api/workspace/membership/login",
    "/api/workspace/membership/redeem",
    "/api/workspace/membership/logout",
    "/api/workspace/membership/accept",
    "/api/workspace/membership/setup",
    "/api/workspace/membership/setup/x",
    "/api/workspace/membership/members",
    "/api/workspace/membershipx",
    "/api/workspace/public-link",
    "/api/workspace/public-link/x",
    "/api/workspace/public-linkx",
    "/api/workspace/providers",
    "/api/workspace/providers/",
    "/api/workspace/providers/chat",
    "/api/workspace/providers/chat/x",
    "/api/workspace/providers/login",
    "/api/workspace/providers/cancel",
    "/api/workspace/providersx",
    "/api/workspace/machines",
    "/api/workspace/machines/inbound",
    "/api/workspace/machines/inbound/x",
    "/api/workspace/machines/7",
    "/api/workspace/machines/7/providers/chat",
    "/api/workspace/machines/7/providers/chat/x",
    "/api/workspace/machines//providers/chat",
    "/api/workspace/machines/a/b/providers/chat",
    "/api/workspace/machinesx",
    "/api/workspace/phones",
    "/api/workspace/phones/1",
    "/api/workspace/phones/1/tap",
    "/api/workspace/phones/1/disconnect",
    "/api/workspace/phones/1/unpair",
    "/api/workspace/phonesx",
    "/api/workspace/team-log",
    "/api/workspace/team-log/x",
    "/api/workspace/inbox",
    "/api/workspace/inbox/agent-1/send",
    "/api/workspace/inboxx",
    "/api/workspace/operations",
    "/api/workspace/operations/check",
    "/api/workspace/operations/cancel",
    "/api/workspace/operations/stop/",
    "/api/workspace/operationsx",
    "/api/workspace/schedules",
    "/api/workspace/schedules/",
    "/api/workspace/schedules/x",
    "/api/workspace/schedulesx",
    "/api/workspace/control",
    "/api/workspace/control/pause",
    "/api/workspace/control/resume",
    "/api/workspace/controlx",
    "/api/workspace/settings",
    "/api/workspace/settings/",
    "/api/workspace/settings/version",
    "/api/workspace/settings/version/x",
    "/api/workspace/settingsx",
    "/api/workspace/terminals",
    "/api/workspace/terminals/1/close",
    "/api/workspace/welcome",
    "/api/workspace/welcome/x",
    "/api/workspace/vault",
    "/api/workspace/vault/blob",
    "/api/workspace/vault/blob/x",
    "/api/workspace/vault/other",
    "/api/workspace/vaultx",
    "/api/workspace/departments",
    "/api/workspace/departments/",
    "/api/workspace/departments/1",
    "/api/workspace/departments/1/orders",
    "/api/workspace/departments/1/orders/1/start",
    "/api/workspace/departments/1/orders/1/complete",
    "/api/workspace/departments/1/orders/1/reassign",
    "/api/workspace/departments/1/workstation",
    "/api/workspace/departmentsx",
    "/api/workspace/project-tools",
    "/api/workspace/project-tools/",
    "/api/workspace/project-tools/1/versions",
    "/api/workspace/project-tools/1/versions/1/trial",
    "/api/workspace/project-tools/1/versions/1/activate",
    "/api/workspace/project-tools/1/versions/1/reject",
    "/api/workspace/project-tools/1/disable",
    "/api/workspace/project-tools/1/rollback",
    "/api/workspace/project-tools/1/compare",
    "/api/workspace/project-toolsx",
];

fn text(dir: &str, file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(dir)
        .join(file)
}

/// Compares `actual` with the committed baseline, or rewrites it on request. Returns the diff, if any.
fn pin(file: &str, actual: &str) -> Option<String> {
    let path = text("testdata", file);
    if std::env::var_os("UPDATE_POLICY_BASELINE").is_some() {
        std::fs::write(&path, actual).unwrap();
        return None;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{} is missing: run with UPDATE_POLICY_BASELINE=1", file));
    if expected == actual {
        return None;
    }
    let (old, new): (Vec<_>, Vec<_>) = (expected.lines().collect(), actual.lines().collect());
    let mut diff = String::new();
    for (i, (a, b)) in old.iter().zip(&new).enumerate() {
        if a != b {
            let _ = writeln!(diff, "line {}: baseline `{a}`, now `{b}`", i + 1);
        }
    }
    let _ = writeln!(diff, "(baseline {} lines, now {})", old.len(), new.len());
    Some(diff)
}

fn has(id: &str) -> bool {
    registry().iter().any(|(known, _, _)| *known == id)
}

fn host(remote: bool) -> &'static str {
    if remote {
        "app.example.test"
    } else {
        "127.0.0.1:3000"
    }
}

fn origin(remote: bool) -> &'static str {
    if remote {
        "https://app.example.test"
    } else {
        "http://127.0.0.1:3000"
    }
}

/// The application behind the real guard. Every route answers 200; the one public login route signs
/// the caller in as whoever `x-actor` names, so the tests get real session cookies without a back door
/// into the platform.
fn guarded(sessions: Sessions, remote: bool) -> Router {
    let sign_in = |headers: HeaderMap, Extension(access): Extension<Access>| async move {
        // Only the test's own sign-in names an actor; the table's requests to this path just reach it.
        let Some(actor) = headers.get("x-actor") else {
            return ([(header::SET_COOKIE, String::new())], StatusCode::OK);
        };
        let owner = actor == "owner";
        let cookie = (access.begin)(Principal {
            id: if owner { "captain" } else { "crew-1" }.into(),
            name: if owner { "Owner" } else { "Member" }.into(),
            email: "user@example.test".into(),
            owner,
        })
        .unwrap();
        ([(header::SET_COOKIE, cookie)], StatusCode::OK)
    };
    Router::new()
        .route(LOGIN, post(sign_in))
        .fallback(|| async { StatusCode::OK })
        .layer(from_fn_with_state(
            Gate {
                sessions,
                external: remote,
                publication: Publication::new(0, Some("https://app.example.test".into())),
            },
            sessions::guard,
        ))
}

async fn cookie_for(app: &Router, remote: bool, actor: &str) -> String {
    let request = Request::builder()
        .method(Method::POST)
        .uri(LOGIN)
        .header(header::HOST, host(remote))
        .header(header::ORIGIN, origin(remote))
        .header("x-hornhoof", "bridge")
        .header("x-actor", actor)
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{actor} signs in");
    response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

async fn decide(
    app: &Router,
    remote: bool,
    actor: &str,
    cookie: Option<&str>,
    method: &Method,
    path: &str,
) -> u16 {
    let mut builder = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, host(remote));
    if actor == "machine" {
        builder = builder
            .header("x-hornhoof", "machine/1")
            .header(header::CONTENT_TYPE, "application/json");
    } else {
        builder = builder.header(header::ORIGIN, origin(remote));
        if method != Method::GET {
            builder = builder.header("x-hornhoof", "bridge");
        }
    }
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let response = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status().as_u16();
    let _ = to_bytes(response.into_body(), 1 << 20).await;
    status
}

#[tokio::test]
async fn who_may_reach_which_route_is_pinned() {
    // The table is only meaningful for the whole application. A build of chosen slices says so with
    // `APP_SLICE`; nothing else excuses a missing slice, so a full build that lost one fails here.
    if let Some(selection) = std::env::var_os("APP_SLICE") {
        eprintln!("skipped: APP_SLICE={selection:?} builds only chosen slices");
        return;
    }
    for id in [
        "workspace/membership",
        "workspace/providers",
        "workspace/machines",
        "workspace/phones",
        "workspace/operations",
        "workspace/schedules",
        "workspace/control",
        "workspace/settings",
        "workspace/vault",
        "worlds/ship/hulls",
    ] {
        assert!(has(id), "the full build lost the slice {id}");
    }
    install_catalog();
    let _guard = pause_test_guard().await;
    let mut table =
        String::from("# remote paused actor method path -> status (200 reaches the route)\n");
    for remote in [false, true] {
        let app = guarded(Sessions::default(), remote);
        let owner = cookie_for(&app, remote, "owner").await;
        let member = cookie_for(&app, remote, "member").await;
        for paused in [false, true] {
            app_core::pause::set(paused);
            app_platform::work::sync_pause_watch();
            for (actor, cookie) in [
                ("anonymous", None),
                ("member", Some(member.as_str())),
                ("owner", Some(owner.as_str())),
                ("machine", None),
            ] {
                for method in [Method::GET, Method::POST, Method::DELETE] {
                    for path in PATHS {
                        let status = decide(&app, remote, actor, cookie, &method, path).await;
                        let _ = writeln!(
                            table,
                            "{} {} {actor} {method} {path} -> {status}",
                            if remote { "remote" } else { "local" },
                            if paused { "paused" } else { "running" },
                        );
                    }
                }
            }
        }
        app_core::pause::set(false);
        app_platform::work::sync_pause_watch();
    }
    if let Some(diff) = pin("access.txt", &table) {
        panic!("the access policy changed:\n{diff}");
    }
}

// ---- records: privacy, working set, crew snapshot, ship modules ------------------------------------

const PRIVATE: &[&str] = &[
    "workspace/vault",
    "workspace/membership",
    "workspace/providers",
    "workspace/machines",
    "workspace/schedules",
    "workspace/terminals",
    "workspace/inbox",
    "workspace/team-log",
    "workspace/phones",
    "workspace/public-link",
    "workspace/operations",
    "workspace/settings",
    "workspace/control",
    "workspace/testnet",
    "workspace/welcome",
];

fn record(value: Value) -> Value {
    json!({ "revision": 3, "value": value, "grants": { "g": 5 }, "spent": 1 })
}

fn crew() -> Value {
    json!({
        "members": [
            { "id": "captain", "name": "Captain", "kind": "human", "role": "Owner", "prompt": "secret", "avatar": "x" },
            { "id": "mira", "name": "Mira", "kind": "agent", "role": "Officer", "subscriptionId": "s1", "machineId": "m1",
              "model": "gpt-5", "effort": "high", "prompt": "Be brief.", "skills": ["summary"], "customSkills": [], "locale": "ru",
              "managerId": "captain", "portrait": "p" }
        ],
        "subscriptions": [
            { "id": "s1", "profileId": "p1", "provider": "codex", "ownerId": "captain", "machineId": "m1", "enabled": true, "token": "no" },
            { "id": "s2", "enabled": false }
        ],
        "machines": [ { "id": "m1", "online": true, "address": "10.0.0.1" } ]
    })
}

fn fixtures() -> Vec<(&'static str, Value)> {
    let mut everything = serde_json::Map::new();
    for key in PRIVATE
        .iter()
        .chain(&["workspace/vaultx", "workspace/other", "worlds/ship/unknown"])
    {
        everything.insert((*key).to_owned(), record(json!({ "marker": *key })));
    }
    let with_crew = |settings: Option<Value>, shipyard: Option<Value>| {
        let mut records = serde_json::Map::new();
        records.insert("workspace/crew".into(), record(crew()));
        records.insert(
            "workspace/assignments".into(),
            record(json!({ "items": [
                { "id": "t1", "title": "T", "ownerIds": ["mira"], "status": "active", "detail": "no" },
                { "id": "t2", "ownerIds": [], "status": "pending" }
            ] })),
        );
        if let Some(settings) = settings {
            records.insert("workspace/settings".into(), record(settings));
        }
        if let Some(shipyard) = shipyard {
            records.insert("worlds/ship/shipyard".into(), record(shipyard));
        }
        records
    };
    vec![
        ("empty", json!({ "revision": 1, "records": {} })),
        (
            "private-and-unknown-keys",
            json!({ "revision": 7, "records": everything }),
        ),
        (
            "no-crew",
            json!({ "revision": 2, "records": { "workspace/goals": record(json!({ "onboarded": true })) } }),
        ),
        (
            "crew-without-settings",
            json!({ "revision": 4, "records": with_crew(None, None) }),
        ),
        (
            "crew-settings-locale-and-shipyard",
            json!({ "revision": 9, "records": with_crew(
                Some(json!({ "locale": "de" })),
                Some(json!({ "ids": [1, 2, 10, 300, "x"] })),
            ) }),
        ),
        (
            "crew-own-locale-beats-settings",
            json!({ "revision": 9, "records": {
                "workspace/crew": record({ let mut c = crew(); c["locale"] = json!("fr"); c }),
                "workspace/settings": record(json!({ "language": "de" })),
            } }),
        ),
    ]
}

/// The child process: its data folder holds one fixture. Prints what the platform makes of it.
#[tokio::test]
#[ignore]
async fn facts_of_one_fixture() {
    install_catalog();
    let dir = PathBuf::from(std::env::var_os("POLICY_FIXTURE_DIR").expect("run by the test above"));
    let store = Store::new(dir, 8 * 1024 * 1024);
    let snapshot = {
        let app = Router::new().route("/", axum::routing::get(documents::snapshot));
        let response = app
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), 1 << 22).await.unwrap();
        json!({ "status": status, "body": serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null) })
    };
    let crew = documents::crew_snapshot(&store).map(|snapshot| {
        snapshot.map(|s| json!({ "members": s.members, "subscriptions": s.subscriptions, "locale": s.locale }))
    });
    let facts = json!({
        "snapshot": snapshot,
        "workingSet": documents::working_set(),
        "crewSnapshot": crew.map_err(|code| code.as_u16()),
        "shipModules": documents::ship_modules(&store),
        "readable": documents::read_records(&PRIVATE.iter().copied().chain(["workspace/vaultx", "workspace/other", "workspace/crew"]).collect::<Vec<_>>())
            .map(|r| r.values.keys().cloned().collect::<Vec<_>>()),
    });
    println!("FACTS>>{facts}<<FACTS");
}

#[test]
fn private_records_working_set_crew_and_ship_modules_are_pinned() {
    let mut all = serde_json::Map::new();
    for (name, project) in fixtures() {
        let dir =
            std::env::temp_dir().join(format!("hornhoof-policy-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(dir.join("state")).unwrap();
        std::fs::write(
            dir.join("state/project.json"),
            serde_json::to_vec_pretty(&project).unwrap(),
        )
        .unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "policy_tests::facts_of_one_fixture",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("APP_DATA_DIR", &dir)
            .env("POLICY_FIXTURE_DIR", &dir)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let facts = stdout
            .split_once("FACTS>>")
            .and_then(|(_, rest)| rest.split_once("<<FACTS"))
            .map(|(json, _)| json.to_owned())
            .unwrap_or_else(|| {
                panic!(
                    "{name}: no facts in\n{stdout}{}",
                    String::from_utf8_lossy(&out.stderr)
                )
            });
        all.insert(name.to_owned(), serde_json::from_str(&facts).unwrap());
    }
    let mut table = serde_json::to_string_pretty(&Value::Object(all)).unwrap();
    table.push('\n');
    if let Some(diff) = pin("facts.json", &table) {
        panic!("what the platform reads from the records changed:\n{diff}");
    }
}
