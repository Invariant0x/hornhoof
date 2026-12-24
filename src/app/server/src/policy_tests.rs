//! The access policy of the application and the facts the platform reads from the records are pinned
//! down in files next to this test (`testdata/`). Whoever changes who may reach which route, which
//! record is private, or what the working set / crew snapshot / ship modules contain, sees the change
//! as a diff of those files. To accept a deliberate change run the test with `UPDATE_POLICY_BASELINE=1`
//! and commit the new files.
//!
//! The access policy and record facts need the whole application to compare the full baselines; a
//! compile-time `APP_SLICE` build checks the shared rules, every selected slice's pinned slice of the
//! baselines, and legacy privacy instead of skipping the tests.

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
use std::{collections::BTreeMap, fmt::Write as _, path::PathBuf};
use tower::ServiceExt;

const LOGIN: &str = "/api/shared/membership/login";

/// Every route the platform used to name, its neighbours (`x`, `x/`, `x/y`, `xy`) and a few strangers.
const PATHS: &[&str] = &[
    "/",
    "/index.html",
    "/assets/app.js",
    "/api/features",
    "/api/health",
    "/api/features/x",
    "/api/shared/crew",
    "/api/shared/assignments",
    "/api/directions/ship/ark",
    "/api/directions/ship/hulls/catalog",
    "/api/directions/ship/hulls/catalog/x",
    "/api/directions/ship/hulls",
    "/api/shared/membership",
    "/api/shared/membership/",
    "/api/shared/membership/login",
    "/api/shared/membership/redeem",
    "/api/shared/membership/logout",
    "/api/shared/membership/accept",
    "/api/shared/membership/setup",
    "/api/shared/membership/setup/x",
    "/api/shared/membership/members",
    "/api/shared/membershipx",
    "/api/shared/public-link",
    "/api/shared/public-link/x",
    "/api/shared/public-linkx",
    "/api/shared/providers",
    "/api/shared/providers/",
    "/api/shared/providers/chat",
    "/api/shared/providers/chat/x",
    "/api/shared/providers/login",
    "/api/shared/providers/cancel",
    "/api/shared/providersx",
    "/api/shared/machines",
    "/api/shared/machines/inbound",
    "/api/shared/machines/inbound/x",
    "/api/shared/machines/sign-in",
    "/api/shared/machines/sign-in/release",
    "/api/shared/machines/7",
    "/api/shared/machines/7/providers/chat",
    "/api/shared/machines/7/providers/chat/x",
    "/api/shared/machines//providers/chat",
    "/api/shared/machines/a/b/providers/chat",
    "/api/shared/machinesx",
    "/api/shared/phones",
    "/api/shared/phones/1",
    "/api/shared/phones/1/tap",
    "/api/shared/phones/1/disconnect",
    "/api/shared/phones/1/unpair",
    "/api/shared/phonesx",
    "/api/shared/team-log",
    "/api/shared/team-log/x",
    "/api/shared/inbox",
    "/api/shared/inbox/agent-1/send",
    "/api/shared/inboxx",
    "/api/shared/operations",
    "/api/shared/operationsx",
    "/api/shared/schedules",
    "/api/shared/schedules/",
    "/api/shared/schedules/x",
    "/api/shared/schedulesx",
    "/api/shared/control",
    "/api/shared/control/pause",
    "/api/shared/control/resume",
    "/api/shared/controlx",
    "/api/shared/settings",
    "/api/shared/settings/",
    "/api/shared/settings/version",
    "/api/shared/settings/version/x",
    "/api/shared/settings/update",
    "/api/shared/settingsx",
    "/api/shared/terminals",
    "/api/shared/terminals/1/close",
    "/api/shared/welcome",
    "/api/shared/welcome/x",
    "/api/shared/vault",
    "/api/shared/vault/blob",
    "/api/shared/vault/blob/x",
    "/api/shared/vault/other",
    "/api/shared/vaultx",
    "/api/shared/repository",
    "/api/shared/repositoryx",
    "/api/shared/departments",
    "/api/shared/departments/",
    "/api/shared/departments/1",
    "/api/shared/departments/1/orders",
    "/api/shared/departments/1/orders/1/start",
    "/api/shared/departments/1/orders/1/complete",
    "/api/shared/departments/1/orders/1/reassign",
    "/api/shared/departments/1/workstation",
    "/api/shared/departmentsx",
    "/api/shared/project-tools",
    "/api/shared/project-tools/",
    "/api/shared/project-tools/1/versions",
    "/api/shared/project-tools/1/versions/1/trial",
    "/api/shared/project-tools/1/versions/1/activate",
    "/api/shared/project-tools/1/versions/1/reject",
    "/api/shared/project-tools/1/disable",
    "/api/shared/project-tools/1/rollback",
    "/api/shared/project-tools/1/compare",
    "/api/shared/project-toolsx",
    // MEDIA: a pause holds only a new upload (POST …/media); viewing and removing a file go on.
    "/api/shared/message-media",
    "/api/shared/message-media/",
    "/api/shared/message-media/direct:mira/media",
    "/api/shared/message-media/direct:mira/media/0123456789abcdef0123456789abcdef",
    "/api/shared/message-mediax",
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

fn app_slice_selection() -> Option<Vec<&'static str>> {
    option_env!("APP_SLICE").map(|raw| {
        let mut ids: Vec<&'static str> = raw.split(',').filter(|id| !id.is_empty()).collect();
        ids.sort();
        ids.dedup();
        ids
    })
}

fn path_belongs_to_slice(path: &str, id: &str) -> bool {
    let base = format!("/api/{id}");
    path == base || path.starts_with(&format!("{base}/"))
}

fn parse_access_baseline(raw: &str) -> BTreeMap<(bool, bool, String, String, String), u16> {
    let mut map = BTreeMap::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((lhs, status_str)) = line.split_once(" -> ") else {
            continue;
        };
        let mut parts = lhs.split_whitespace();
        let (Some(remote), Some(paused), Some(actor), Some(method), Some(path)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        let status: u16 = status_str.trim().parse().unwrap();
        map.insert(
            (
                remote == "remote",
                paused == "paused",
                actor.to_owned(),
                method.to_owned(),
                path.to_owned(),
            ),
            status,
        );
    }
    map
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
    // As the server does: the catalog first, then the routers (`has` builds them all).
    install_catalog();
    if let Some(selected) = app_slice_selection() {
        for id in &selected {
            assert!(has(id), "APP_SLICE requested missing slice {id}");
        }
        let expected_raw =
            std::fs::read_to_string(text("testdata", "access.txt")).expect("access.txt exists");
        let expected = parse_access_baseline(&expected_raw);
        let base_paths = [
            "/",
            "/index.html",
            "/assets/app.js",
            "/api/features",
            "/api/health",
        ];
        let mut checked_paths: Vec<&str> = base_paths.into_iter().collect();
        let mut unmatched_ids = Vec::new();
        for id in &selected {
            let mut matched = false;
            for path in PATHS {
                if path_belongs_to_slice(path, id) {
                    matched = true;
                    if !checked_paths.contains(path) {
                        checked_paths.push(path);
                    }
                }
            }
            if !matched {
                unmatched_ids.push(*id);
            }
        }
        let with_membership = has("shared/membership");
        install_catalog();
        let _guard = pause_test_guard().await;
        for remote in [false, true] {
            let app = guarded(Sessions::default(), remote);
            let sessions = if with_membership {
                Some((
                    cookie_for(&app, remote, "member").await,
                    cookie_for(&app, remote, "owner").await,
                ))
            } else {
                None
            };
            for paused in [false, true] {
                app_core::pause::set(paused);
                app_platform::work::sync_pause_watch();
                let mut actors: Vec<(&str, Option<&str>)> =
                    vec![("anonymous", None), ("machine", None)];
                if let Some((ref member, ref owner)) = sessions {
                    actors.insert(1, ("member", Some(member.as_str())));
                    actors.insert(2, ("owner", Some(owner.as_str())));
                }
                for (actor, cookie) in actors {
                    for method in [Method::GET, Method::POST, Method::DELETE] {
                        for path in &checked_paths {
                            let status = decide(&app, remote, actor, cookie, &method, path).await;
                            let key = (
                                remote,
                                paused,
                                actor.to_owned(),
                                method.to_string(),
                                (*path).to_owned(),
                            );
                            let pinned = expected.get(&key).copied().unwrap_or_else(|| {
                                panic!("missing baseline entry for {key:?}");
                            });
                            assert_eq!(status, pinned, "policy mismatch for {key:?}");
                        }
                    }
                }
                for id in &unmatched_ids {
                    let path = format!("/api/{id}");
                    let status = decide(&app, remote, "anonymous", None, &Method::GET, &path).await;
                    assert!(
                        matches!(status, 401 | 403),
                        "anonymous GET {path} (remote={remote}, paused={paused}) returned {status}"
                    );
                }
            }
            app_core::pause::set(false);
            app_platform::work::sync_pause_watch();
        }
        return;
    }
    for id in [
        "shared/membership",
        "shared/providers",
        "shared/machines",
        "shared/phones",
        "shared/operations",
        "shared/schedules",
        "shared/control",
        "shared/settings",
        "shared/vault",
        "directions/ship/hulls",
        "shared/public-link",
        "shared/team-log",
        "shared/inbox",
        "shared/terminals",
        "shared/welcome",
        "shared/departments",
        "shared/project-tools",
        "shared/message-media",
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
    "shared/vault",
    "shared/membership",
    "shared/providers",
    "shared/machines",
    "shared/schedules",
    "shared/terminals",
    "shared/inbox",
    "shared/team-log",
    "shared/phones",
    "shared/public-link",
    "shared/operations",
    "shared/settings",
    "shared/control",
    "shared/testnet",
    "shared/welcome",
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
        .chain(&["shared/vaultx", "shared/other", "directions/ship/unknown"])
    {
        everything.insert((*key).to_owned(), record(json!({ "marker": *key })));
    }
    let with_crew = |settings: Option<Value>, shipyard: Option<Value>| {
        let mut records = serde_json::Map::new();
        records.insert("shared/crew".into(), record(crew()));
        records.insert(
            "shared/assignments".into(),
            record(json!({ "items": [
                { "id": "t1", "title": "T", "ownerIds": ["mira"], "status": "active", "detail": "no" },
                { "id": "t2", "ownerIds": [], "status": "pending" }
            ] })),
        );
        if let Some(settings) = settings {
            records.insert("shared/settings".into(), record(settings));
        }
        if let Some(shipyard) = shipyard {
            records.insert("directions/ship/shipyard".into(), record(shipyard));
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
            json!({ "revision": 2, "records": { "shared/goals": record(json!({ "onboarded": true })) } }),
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
                "shared/crew": record({ let mut c = crew(); c["locale"] = json!("fr"); c }),
                "shared/settings": record(json!({ "language": "de" })),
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
        "readable": documents::read_records(&PRIVATE.iter().copied().chain(["shared/vaultx", "shared/other", "shared/crew"]).collect::<Vec<_>>())
            .map(|r| r.values.keys().cloned().collect::<Vec<_>>()),
    });
    println!("FACTS>>{facts}<<FACTS");
}

fn run_fixture(name: &str, project: &Value) -> Value {
    let dir = std::env::temp_dir().join(format!("hornhoof-policy-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(dir.join("state")).unwrap();
    std::fs::write(
        dir.join("state/project.json"),
        serde_json::to_vec_pretty(project).unwrap(),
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
    serde_json::from_str(&facts).unwrap()
}

fn contains_str(arr: &Value, key: &str) -> bool {
    arr.as_array()
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(key)))
}

#[test]
fn private_records_working_set_crew_and_ship_modules_are_pinned() {
    // As the server does: the catalog first, then the routers (`has` builds them all).
    install_catalog();
    if let Some(selected) = app_slice_selection() {
        for id in &selected {
            assert!(has(id), "APP_SLICE requested missing slice {id}");
        }
        let baseline: Value = serde_json::from_str(
            &std::fs::read_to_string(text("testdata", "facts.json")).expect("facts.json exists"),
        )
        .unwrap();
        let all_fixtures: BTreeMap<_, _> = fixtures().into_iter().collect();

        let priv_actual = run_fixture(
            "private-and-unknown-keys",
            &all_fixtures["private-and-unknown-keys"],
        );
        let priv_expected = &baseline["private-and-unknown-keys"];
        assert_eq!(priv_actual["snapshot"]["status"], json!(200));
        assert_eq!(
            priv_actual["snapshot"]["body"]["credits"],
            priv_expected["snapshot"]["body"]["credits"]
        );
        let actual_records = priv_actual["snapshot"]["body"]["records"]
            .as_object()
            .unwrap();
        let expected_records = priv_expected["snapshot"]["body"]["records"]
            .as_object()
            .unwrap();
        // Legacy removed slice must stay private even in selective builds.
        assert!(!actual_records.contains_key("shared/testnet"));
        assert!(!contains_str(&priv_actual["readable"], "shared/testnet"));
        // Public control keys remain visible.
        for pub_key in ["shared/other", "shared/vaultx"] {
            assert!(actual_records.contains_key(pub_key), "missing {pub_key}");
            assert!(
                contains_str(&priv_actual["readable"], pub_key),
                "missing readable {pub_key}"
            );
        }
        // Every selected slice present in the fixture must match its pinned privacy.
        let fixture_keys = all_fixtures["private-and-unknown-keys"]["records"]
            .as_object()
            .unwrap();
        for id in &selected {
            if fixture_keys.contains_key(*id) {
                assert_eq!(
                    actual_records.contains_key(*id),
                    expected_records.contains_key(*id),
                    "snapshot privacy mismatch for {id}"
                );
                assert_eq!(
                    contains_str(&priv_actual["readable"], id),
                    contains_str(&priv_expected["readable"], id),
                    "readable privacy mismatch for {id}"
                );
            }
        }
        let expected_modules = if has("directions/ship/shipyard") {
            priv_expected["shipModules"].clone()
        } else {
            json!([1])
        };
        assert_eq!(priv_actual["shipModules"], expected_modules);

        if has("shared/crew") {
            let crew_actual = run_fixture(
                "crew-without-settings",
                &all_fixtures["crew-without-settings"],
            );
            let crew_expected = &baseline["crew-without-settings"];
            assert_eq!(crew_actual["crewSnapshot"], crew_expected["crewSnapshot"]);
            if has("shared/assignments") {
                assert_eq!(crew_actual["workingSet"], crew_expected["workingSet"]);
            }
        }
        if has("directions/ship/shipyard") {
            let ship_actual = run_fixture(
                "crew-settings-locale-and-shipyard",
                &all_fixtures["crew-settings-locale-and-shipyard"],
            );
            assert_eq!(
                ship_actual["shipModules"],
                baseline["crew-settings-locale-and-shipyard"]["shipModules"]
            );
        }
        return;
    }

    for id in PRIVATE
        .iter()
        .copied()
        .filter(|id| *id != "shared/testnet")
        .chain([
            "shared/crew",
            "shared/assignments",
            "directions/ship/shipyard",
        ])
    {
        assert!(has(id), "the full build lost the slice {id}");
    }
    let mut all = serde_json::Map::new();
    for (name, project) in fixtures() {
        all.insert(name.to_owned(), run_fixture(name, &project));
    }
    let mut table = serde_json::to_string_pretty(&Value::Object(all)).unwrap();
    table.push('\n');
    if let Some(diff) = pin("facts.json", &table) {
        panic!("what the platform reads from the records changed:\n{diff}");
    }
}
