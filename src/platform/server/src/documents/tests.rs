use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request as HttpRequest,
    routing::{get, post, put},
};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc, Barrier, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};
use tower::ServiceExt;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn validator_calls() -> &'static Mutex<BTreeMap<String, usize>> {
    static CALLS: OnceLock<Mutex<BTreeMap<String, usize>>> = OnceLock::new();
    CALLS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn calls_for(user: &Principal) -> usize {
    validator_calls()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&user.id)
        .copied()
        .unwrap_or(0)
}

fn counted_owner(tag: &str) -> Principal {
    Principal {
        id: format!("captain-{tag}"),
        name: "Owner".into(),
        email: format!("owner-{tag}@example.test"),
        owner: true,
    }
}

struct TempDir {
    dir: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hornhoof-docs-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Self { dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn make_access(user: Option<Principal>) -> Access {
    Access {
        user,
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

fn owner_principal() -> Principal {
    Principal {
        id: "captain".into(),
        name: "Owner".into(),
        email: "owner@example.test".into(),
        owner: true,
    }
}

fn member_principal(id: &str) -> Principal {
    Principal {
        id: id.into(),
        name: "Member".into(),
        email: format!("{id}@example.test"),
        owner: false,
    }
}

fn plain_rule(_: &Principal, _: &Value, value: Value) -> Result<Change, &'static str> {
    Ok(Change::set(value))
}

fn guarded(user: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
    if value["n"].as_u64().unwrap_or(0) < old["n"].as_u64().unwrap_or(0) {
        return Err("counter cannot go back");
    }
    if crew_actor(user).is_none() && !user.owner {
        return Err("owner or crew only");
    }
    Ok(Change::set(value))
}

fn charged_rule(_: &Principal, _: &Value, value: Value) -> Result<Change, &'static str> {
    Ok(Change {
        value,
        grants: vec![("starter".into(), 10)],
        cost: 4,
        ..Change::default()
    })
}

fn counted_rule(user: &Principal, _: &Value, value: Value) -> Result<Change, &'static str> {
    *validator_calls()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(user.id.clone())
        .or_default() += 1;
    Ok(Change {
        value,
        grants: vec![("starter".into(), 10)],
        cost: 3,
        ..Change::default()
    })
}

fn module_gated_rule(_: &Principal, _: &Value, value: Value) -> Result<Change, &'static str> {
    Ok(Change {
        value,
        expected_modules: Some(BTreeSet::from([99])),
        ..Change::default()
    })
}

fn panicking_rule(_: &Principal, _: &Value, _: Value) -> Result<Change, &'static str> {
    panic!("simulated slice validator panic");
}

fn shedding_rule(_: &Principal, _: &Value, mut value: Value) -> Result<Change, &'static str> {
    let rows: Vec<Value> = value["rows"]
        .as_array_mut()
        .map(std::mem::take)
        .unwrap_or_default();
    Ok(Change {
        aside: (!rows.is_empty()).then_some(("left", rows)),
        value,
        ..Change::default()
    })
}

fn resolve_test_rule(id: &str) -> Option<(&'static str, Rule)> {
    match id {
        "shared/a" => Some(("shared/a", counted_rule)),
        "shared/b" => Some(("shared/b", counted_rule)),
        _ => None,
    }
}

fn test_router(store: Store) -> Router {
    let s_snap = store.clone();
    let s_a = store.clone();
    let s_b = store.clone();
    let s_tx = store;
    Router::new()
        .route(
            "/api/project",
            get(move |Query(q): Query<Cursor>| {
                let s = s_snap.clone();
                async move { snapshot_in(s, q).await }
            })
            .post(
                move |Extension(access): Extension<Access>,
                      Json(updates): Json<BTreeMap<String, Update>>| {
                    let s = s_tx.clone();
                    async move { transaction_in(s, resolve_test_rule, access, updates).await }
                },
            ),
        )
        .route(
            "/api/shared/a/state",
            put(
                move |Extension(access): Extension<Access>, Json(update): Json<Update>| {
                    let s = s_a.clone();
                    async move {
                        change_in(
                            s,
                            Record {
                                key: "shared/a",
                                rule: counted_rule,
                            },
                            access,
                            update,
                        )
                        .await
                    }
                },
            ),
        )
        .route(
            "/api/shared/b/state",
            put(
                move |Extension(access): Extension<Access>, Json(update): Json<Update>| {
                    let s = s_b.clone();
                    async move {
                        change_in(
                            s,
                            Record {
                                key: "shared/b",
                                rule: counted_rule,
                            },
                            access,
                            update,
                        )
                        .await
                    }
                },
            ),
        )
}

async fn call_json(
    app: &Router,
    method: &str,
    path: &str,
    user: Option<Principal>,
    body: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = HttpRequest::builder().method(method).uri(path);
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let mut req = builder
        .body(body.map_or_else(Body::empty, |raw| Body::from(raw.to_owned())))
        .unwrap();
    req.extensions_mut().insert(make_access(user));
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

#[test]
fn snapshot_and_crew_exclude_private_material_and_do_not_create_dir() {
    let fresh = TempDir::new();
    let store = Store::new(fresh.dir.clone(), 4 * 1024 * 1024);
    assert!(snapshot_from(&store, None).unwrap().is_some());
    assert!(crew_snapshot(&store).unwrap().is_none());
    assert!(
        !fresh.dir.exists(),
        "reading fresh store must not create dir"
    );

    store
        .write_json(
            "state/installation.json",
            &json!({"id": "b".repeat(64), "secret": "never-leak"}),
        )
        .unwrap();
    store
        .write_json(
            PATH,
            &json!({
                "revision": 3,
                "records": {
                    "shared/crew": {
                        "revision": 2,
                        "value": {
                            "members": [{
                                "id": "a1",
                                "name": "Mira",
                                "role": "Officer",
                                "kind": "agent",
                                "subscriptionId": "s1",
                                "prompt": "Secret prompt",
                                "skills": ["ops-work-planning", "custom-1"],
                                "customSkills": [{"id": "custom-1", "label": "Check", "instruction": "Verify"}],
                                "photo": "data:image/png;base64,AAA",
                                "token": "bad-secret"
                            }],
                            "subscriptions": [{
                                "id": "s1",
                                "profileId": "prof-1",
                                "provider": "Codex",
                                "ownerId": "owner-1",
                                "machineId": "local",
                                "enabled": true,
                                "limits": {"week": 10}
                            }],
                            "machines": [{"id": "local", "online": true}]
                        },
                        "grants": {"task-1": 100},
                        "spent": 25
                    },
                    "shared/vault": {
                        "revision": 1,
                        "value": {"ciphertext": "private-vault-blob"}
                    },
                    "shared/membership": {
                        "revision": 1,
                        "value": {"inviteCode": "private-invite"}
                    }
                }
            }),
        )
        .unwrap();

    let snap = snapshot_from(&store, None).unwrap().unwrap();
    assert_eq!(snap["revision"], 3);
    assert_eq!(snap["credits"], 75);
    assert!(snap["records"].get("shared/crew").is_some());
    assert!(snap["records"].get("shared/vault").is_none());
    assert!(snap["records"].get("shared/membership").is_none());
    assert!(snap["records"]["shared/crew"].get("grants").is_none());
    assert!(snap["records"]["shared/crew"].get("spent").is_none());
    let serialized = snap.to_string();
    assert!(!serialized.contains("private-vault-blob"));
    assert!(!serialized.contains("private-invite"));
    assert!(!serialized.contains("never-leak"));
    assert!(snapshot_from(&store, Some(3)).unwrap().is_none());

    let crew = crew_snapshot(&store).unwrap().unwrap();
    assert_eq!(crew.members.len(), 1);
    assert_eq!(crew.members[0]["customSkills"][0]["id"], "custom-1");
    assert!(crew.members[0].get("photo").is_none());
    assert!(crew.members[0].get("token").is_none());
    assert!(crew.subscriptions[0].get("limits").is_none());
}

#[test]
fn crew_commit_runs_owning_rule_and_records_are_read_only_and_public() {
    let temp = TempDir::new();
    let store = Store::new(temp.dir.clone(), 4 * 1024 * 1024);
    let record = Record {
        key: "directions/ship/test",
        rule: guarded,
    };
    let crew = crew_principal("a1", "Mira");
    assert_eq!(crew_actor(&crew), Some("a1"));
    assert!(!crew.owner);
    assert_eq!(
        crew_actor(&Principal {
            id: "crew:".into(),
            ..crew.clone()
        }),
        None
    );

    assert_eq!(
        commit_with(&store, record, &crew, |_| Some(json!({"n": 1}))).unwrap(),
        Some(1)
    );
    assert_eq!(commit_with(&store, record, &crew, |_| None).unwrap(), None);
    let refused = commit_with(&store, record, &crew, |_| Some(json!({"n": 0}))).unwrap_err();
    assert_eq!(refused.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.1, "counter cannot go back");
    let stranger = member_principal("u2");
    assert!(
        commit_with(&store, record, &stranger, |old| Some(
            json!({"n": old["n"].as_u64().unwrap() + 1})
        ))
        .is_err()
    );
    assert_eq!(
        commit_with(&store, record, &crew, |old| Some(
            json!({"n": old["n"].as_u64().unwrap() + 1})
        ))
        .unwrap(),
        Some(2)
    );

    store
        .write_json(
            PATH,
            &json!({"revision": 9, "records": {
                "directions/ship/test": {"revision": 2, "value": {"n": 2}},
                "shared/vault": {"revision": 1, "value": {"blob": "private"}}
            }}),
        )
        .unwrap();
    let records =
        read_records_from(&store, &["directions/ship/test", "shared/vault", "missing"]).unwrap();
    assert_eq!(records.revision, 9);
    assert_eq!(records.values["directions/ship/test"]["n"], 2);
    assert_eq!(records.revisions["directions/ship/test"], 2);
    assert!(!records.values.contains_key("shared/vault"));
    assert_eq!(records.modules, BTreeSet::from([1]));
}

#[test]
fn an_old_project_with_records_of_removed_slices_still_opens_and_keeps_every_record() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    store
        .write_json(
            PATH,
            &json!({
                "revision": 5,
                "records": {
                    "shared/crew": {"revision": 2, "value": {"members": [], "subscriptions": [], "machines": []}},
                    "shared/trading-score": {"revision": 1, "value": {"demoNetCents": 5400}, "grants": {"old-1": 40}},
                    "shared/testnet": {"revision": 1, "value": {"anything": true}}
                }
            }),
        )
        .unwrap();
    let snap = snapshot_from(&store, None).unwrap().unwrap();
    assert_eq!(snap["revision"], 5);
    assert_eq!(snap["credits"], 40, "an earlier grant stays");
    assert!(snap["records"].get("shared/crew").is_some());
    assert!(snap["records"].get("shared/testnet").is_none());
    let read = read_records_from(&store, &["shared/testnet", "shared/crew"]).unwrap();
    assert!(!read.values.contains_key("shared/testnet"));
    assert!(read.values.contains_key("shared/crew"));
    assert_eq!(
        snap["records"]["shared/trading-score"]["value"]["demoNetCents"],
        5400
    );
    let user = Principal {
        id: "o".into(),
        name: "O".into(),
        email: String::new(),
        owner: true,
    };
    assert!(commit_as_in(&store, "shared/trading-score", &user, |_| Some(json!({}))).is_err());
    assert!(commit_as_in(&store, "shared/testnet", &user, |_| Some(json!({}))).is_err());
    let after = snapshot_from(&store, None).unwrap().unwrap();
    assert_eq!(
        after["records"]["shared/trading-score"],
        snap["records"]["shared/trading-score"]
    );
}

#[test]
fn command_retry_and_two_window_race_prevent_lost_updates_and_double_spend() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let owner = owner_principal();
    let rec_a = Record {
        key: "shared/a",
        rule: charged_rule,
    };

    let first = apply(
        &store,
        vec![(
            rec_a,
            Update {
                revision: 0,
                value: json!({"step": 1}),
            },
        )],
        &owner,
    )
    .unwrap();
    assert_eq!((first.revisions["shared/a"], first.credits), (1, 6));

    let replay = apply(
        &store,
        vec![(
            rec_a,
            Update {
                revision: 0,
                value: json!({"step": 1}),
            },
        )],
        &owner,
    );
    let (status, Json(refused)) = replay.err().unwrap();
    assert_eq!(status, StatusCode::CONFLICT);
    // §29: the client shows its own words for the code; the text stays as the fallback.
    assert_eq!(refused["code"], "revision_conflict", "{refused}");
    assert!(
        refused["error"].as_str().is_some_and(|t| !t.is_empty()),
        "{refused}"
    );
    let snap = snapshot_from(&store, None).unwrap().unwrap();
    assert_eq!(snap["records"]["shared/a"]["revision"], 1);
    assert_eq!(snap["credits"], 6);

    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (1..=2u64)
        .map(|win| {
            let (s, o, b) = (store.clone(), owner.clone(), barrier.clone());
            std::thread::spawn(move || {
                b.wait();
                apply(
                    &s,
                    vec![(
                        rec_a,
                        Update {
                            revision: 1,
                            value: json!({"winner": win}),
                        },
                    )],
                    &o,
                )
            })
        })
        .collect();
    let outcomes: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(outcomes.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        outcomes
            .iter()
            .filter(|r| matches!(r, Err((StatusCode::CONFLICT, _))))
            .count(),
        1
    );
    let after_race = snapshot_from(&store, None).unwrap().unwrap();
    assert_eq!(after_race["records"]["shared/a"]["revision"], 2);
    assert_eq!(after_race["credits"], 2);
}

#[test]
fn transaction_rolls_back_atomically_and_recovers_after_quota_error() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let owner = owner_principal();
    let rec_a = Record {
        key: "shared/a",
        rule: charged_rule,
    };
    let rec_b = Record {
        key: "shared/b",
        rule: guarded,
    };

    let rollback = apply(
        &store,
        vec![
            (
                rec_a,
                Update {
                    revision: 0,
                    value: json!({"step": 99}),
                },
            ),
            (
                rec_b,
                Update {
                    revision: 5,
                    value: json!({"n": 1}),
                },
            ),
        ],
        &owner,
    );
    assert_eq!(rollback.err().unwrap().0, StatusCode::CONFLICT);
    assert!(
        snapshot_from(&store, None).unwrap().unwrap()["records"]
            .get("shared/a")
            .is_none()
    );

    // A record is written past the quota: it says what happened, and the quota holds files.
    let full = Store::new(dir.dir.clone(), 8);
    let written = apply(
        &full,
        vec![(
            rec_b,
            Update {
                revision: 0,
                value: json!({"n": 1}),
            },
        )],
        &owner,
    )
    .unwrap();
    assert_eq!(written.revisions["shared/b"], 1);
}

#[test]
fn commit_with_converges_under_contention_and_skips_retry_on_module_conflict() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let owner = owner_principal();
    let record = Record {
        key: "directions/ship/counter",
        rule: guarded,
    };

    let barrier = Arc::new(Barrier::new(4));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let (s, o, b) = (store.clone(), owner.clone(), barrier.clone());
            std::thread::spawn(move || {
                let first_read = std::sync::atomic::AtomicBool::new(true);
                commit_with(&s, record, &o, |old| {
                    if first_read.swap(false, Ordering::SeqCst) {
                        b.wait();
                    }
                    Some(json!({"n": old["n"].as_u64().unwrap_or(0) + 1}))
                })
            })
        })
        .collect();
    for h in handles {
        assert!(h.join().unwrap().is_ok());
    }
    let snap = snapshot_from(&store, None).unwrap().unwrap();
    assert_eq!(snap["records"]["directions/ship/counter"]["revision"], 4);
    assert_eq!(snap["records"]["directions/ship/counter"]["value"]["n"], 4);

    let gated = Record {
        key: "directions/ship/gated",
        rule: module_gated_rule,
    };
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let err = commit_with(&store, gated, &owner, |_| {
        calls.fetch_add(1, Ordering::SeqCst);
        Some(json!({"ok": true}))
    })
    .unwrap_err();
    assert_eq!(err.0, StatusCode::CONFLICT);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn documents_lock_recovers_after_validator_panic() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let owner = owner_principal();
    let bad = Record {
        key: "directions/ship/counter",
        rule: panicking_rule,
    };
    let good = Record {
        key: "directions/ship/counter",
        rule: guarded,
    };
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = apply(
            &store,
            vec![(
                bad,
                Update {
                    revision: 0,
                    value: json!({"n": 1}),
                },
            )],
            &owner,
        );
    }));
    assert!(panicked.is_err());

    let recovered = apply(
        &store,
        vec![(
            good,
            Update {
                revision: 0,
                value: json!({"n": 1}),
            },
        )],
        &owner,
    )
    .expect("documents LOCK must recover cleanly after a validator panic");
    assert_eq!(recovered.revisions["directions/ship/counter"], 1);
}

#[tokio::test]
async fn http_change_and_transaction_reject_crew_and_unauthorized_callers() {
    let app = Router::new()
        .nest("/doc", resource("shared/a", charged_rule))
        .route("/tx", post(transaction));

    for user in [None, Some(crew_principal("mira", "Mira"))] {
        let (status, _) = call_json(
            &app,
            "PUT",
            "/doc/state",
            user,
            Some(r#"{"revision":0,"value":{}}"#),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    for user in [
        None,
        Some(member_principal("u2")),
        Some(crew_principal("mira", "Mira")),
    ] {
        let (status, _) = call_json(
            &app,
            "POST",
            "/tx",
            user,
            Some(r#"{"shared/a":{"revision":0,"value":{}}}"#),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    let (status, _) = call_json(&app, "POST", "/tx", Some(owner_principal()), Some("{}")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn scope_upgrade_preserves_revisions_and_values_and_never_leaks_a_legacy_private_record() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let before = json!({
        "schema_version":"1.0", "revision":8,
        "records":{
            "workspace/a":{"revision":2,"value":{"name":"workspace/a"}},
            "worlds/ship/b":{"revision":3,"value":{"value":6},"grants":{"first":4},"spent":1},
            "workspace/vault":{"revision":1,"value":{"opaque":true},"grants":{},"spent":0}
        }
    });
    store.write_json(PATH, &before).unwrap();
    let snap = snapshot_from(&store, None).unwrap().unwrap();
    assert_eq!(snap["revision"], 8);
    assert_eq!(snap["records"]["shared/a"]["value"]["name"], "workspace/a");
    assert_eq!(snap["records"]["directions/ship/b"]["revision"], 3);
    assert_eq!(snap["records"].as_object().unwrap().len(), 2);
    assert_eq!(store.read_json::<Value>(PATH).unwrap().unwrap(), before);

    let app = test_router(store.clone());
    let (status, _) = call_json(
        &app,
        "PUT",
        "/api/shared/a/state",
        Some(owner_principal()),
        Some(r#"{"revision":2,"value":{"x":4}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let raw: Value = store.read_json(PATH).unwrap().unwrap();
    assert_eq!(raw["records"]["shared/a"]["revision"], 3);
    assert!(raw["records"].get("workspace/a").is_none());
    assert_eq!(
        raw["records"]["shared/vault"],
        before["records"]["workspace/vault"]
    );
    assert_eq!(
        raw["records"]["directions/ship/b"],
        before["records"]["worlds/ship/b"]
    );
    assert_eq!(
        snapshot_from(&store, None).unwrap().unwrap()["records"]["shared/a"]["value"]["x"],
        4
    );
}

#[test]
fn colliding_scope_names_refuse_to_load_without_replacing_either_document() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let before = json!({"revision":1,"records":{
        "workspace/a":{"revision":1,"value":1},"shared/a":{"revision":2,"value":2}
    }});
    store.write_json(PATH, &before).unwrap();
    assert_eq!(
        snapshot_from(&store, None).unwrap_err().0,
        StatusCode::CONFLICT
    );
    assert_eq!(store.read_json::<Value>(PATH).unwrap().unwrap(), before);
}

#[tokio::test]
async fn legacy_project_reads_without_extra_fields_and_first_write_stamps_schema_version() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    store
        .write_json(
            PATH,
            &json!({ "revision": 2, "journal_seq": 1, "journal": [{ "seq": 1 }],
                "records": { "shared/a": { "revision": 1, "value": { "x": 1 } } } }),
        )
        .unwrap();
    let app = test_router(store.clone());

    let (status, snap) = call_json(&app, "GET", "/api/project", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let obj = snap.as_object().unwrap();
    assert!(!obj.contains_key("schema_version"));
    assert!(!obj.contains_key("journal"));
    assert!(!obj.contains_key("journal_seq"));
    assert_eq!(snap["revision"], 2);

    let (status, receipt) = call_json(
        &app,
        "PUT",
        "/api/shared/a/state",
        Some(owner_principal()),
        Some(r#"{"revision":1,"value":{"x":2}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(receipt["revision"], 2);

    let raw: Value = store.read_json(PATH).unwrap().unwrap();
    assert_eq!(raw["schema_version"], "1.0");
    assert!(raw.get("journal").is_none() && raw.get("journal_seq").is_none());
    let (status, after) = call_json(&app, "GET", "/api/project", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(after.get("schema_version").is_none());
    assert!(after.get("journal").is_none());
}

#[tokio::test]
async fn incompatible_or_malformed_schema_version_fails_closed_without_touching_disk() {
    let bad_versions = [
        json!("2.0"),
        json!("1.1"),
        json!("01.0"),
        json!(""),
        json!("bad"),
        Value::Null,
        json!(123),
        json!({}),
    ];
    let mut payloads: Vec<(String, Value)> = bad_versions
        .into_iter()
        .map(|bad| {
            let label = format!("schema={bad}");
            let body = json!({
                "schema_version": bad,
                "revision": 1,
                "records": { "shared/a": { "revision": 1, "value": { "x": 1 } } }
            });
            (label, body)
        })
        .collect();
    payloads.push((
        "future-shape-v2".to_owned(),
        json!({ "schema_version": "2.0", "documents": {} }),
    ));
    // Not an object: never read field by field.
    payloads.push(("array".to_owned(), json!(["2.0", 1, {}])));
    let owner = counted_owner("schema");
    for (label, payload) in payloads {
        let dir = TempDir::new();
        let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
        let original = serde_json::to_vec_pretty(&payload).unwrap();
        let file = dir.dir.join(PATH);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, &original).unwrap();
        let app = test_router(store.clone());

        let before = calls_for(&owner);
        let (get_status, _) = call_json(&app, "GET", "/api/project", None, None).await;
        assert_eq!(get_status, StatusCode::CONFLICT, "GET {label}");
        let (put_status, _) = call_json(
            &app,
            "PUT",
            "/api/shared/a/state",
            Some(owner.clone()),
            Some(r#"{"revision":1,"value":{"x":2}}"#),
        )
        .await;
        assert_eq!(put_status, StatusCode::CONFLICT, "PUT {label}");
        let (tx_status, _) = call_json(
            &app,
            "POST",
            "/api/project",
            Some(owner.clone()),
            Some(r#"{"shared/a":{"revision":1,"value":{"x":2}}}"#),
        )
        .await;
        assert_eq!(tx_status, StatusCode::CONFLICT, "POST {label}");
        let commit_err = commit_with(
            &store,
            Record {
                key: "shared/a",
                rule: counted_rule,
            },
            &owner,
            |_| Some(json!({"x": 3})),
        )
        .unwrap_err();
        assert_eq!(commit_err.0, StatusCode::CONFLICT, "commit {label}");
        assert_eq!(
            crew_snapshot(&store).unwrap_err(),
            StatusCode::CONFLICT,
            "crew_snapshot {label}"
        );
        assert_eq!(
            ship_modules(&store),
            BTreeSet::from([1]),
            "ship_modules {label}"
        );
        assert_eq!(calls_for(&owner), before);
        assert_eq!(
            fs::read(&file).unwrap(),
            original,
            "disk mutated for {label}"
        );
    }
}

// The parsed project kept in memory.

fn add_one(store: &Store) {
    try_add_one(store).unwrap();
}

fn try_add_one(store: &Store) -> Result<Option<u64>, (StatusCode, String)> {
    commit_with(
        store,
        Record {
            key: "shared/a",
            rule: plain_rule,
        },
        &owner_principal(),
        |old| Some(json!({"n": old["n"].as_u64().unwrap_or(0) + 1})),
    )
}

fn loaded(store: &Store) -> Arc<Project> {
    cache::load(store).ok().unwrap().unwrap()
}

fn count(project: &Project) -> u64 {
    project.records["shared/a"].value["n"].as_u64().unwrap()
}

fn same_as_file(store: &Store) {
    let file = parse(&fs::read(store.data_dir().join(PATH)).unwrap())
        .ok()
        .unwrap();
    assert_eq!(
        serde_json::to_value(&*loaded(store)).unwrap(),
        serde_json::to_value(file).unwrap()
    );
}

#[test]
fn an_unchanged_project_is_parsed_once_for_every_reader() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 1 << 20);
    add_one(&store);
    let first = loaded(&store);
    assert!(snapshot_from(&store, Some(1)).unwrap().is_none());
    assert!(snapshot_from(&store, Some(0)).unwrap().is_some());
    read_records_from(&store, &["shared/a"]).unwrap();
    assert!(Arc::ptr_eq(&first, &loaded(&store)));
}

#[test]
fn a_committed_change_is_kept_as_the_file_holds_it() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 1 << 20);
    add_one(&store);
    let before = loaded(&store);
    add_one(&store);
    // Kept by the write itself: the next reader parses nothing.
    let kept = cache::kept(&store).unwrap();
    assert!(Arc::ptr_eq(&kept, &loaded(&store)));
    assert_eq!((kept.revision, count(&kept)), (2, 2));
    // A reader that still holds the earlier copy sees it whole.
    assert_eq!((before.revision, count(&before)), (1, 1));
    same_as_file(&store);
}

#[test]
fn a_refused_write_leaves_memory_as_the_file_is() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 1 << 20);
    add_one(&store);
    let before = loaded(&store);
    // The disk refuses: nothing of it can be written.
    let folder = dir.dir.join("state");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    let refused = commit_with(
        &store,
        Record {
            key: "shared/a",
            rule: plain_rule,
        },
        &owner_principal(),
        |_| Some(json!({"n": 100, "text": "x".repeat(10_000)})),
    );
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    // Not a full disk: a client would wait out a 507 without end.
    assert_eq!(refused.unwrap_err().0, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(Arc::ptr_eq(&before, &loaded(&store)));
    same_as_file(&store);
}

#[test]
fn a_file_replaced_from_outside_is_read_again() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 1 << 20);
    add_one(&store);
    let path = dir.dir.join(PATH);
    let first = fs::read_to_string(&path).unwrap();
    assert_eq!(count(&loaded(&store)), 1);

    // A restored backup: another file moved into place, even with the same revision and length.
    let restored = first.replace("\"n\": 1", "\"n\": 7");
    assert_ne!(restored, first);
    let beside = dir.dir.join("state/restored.json");
    fs::write(&beside, &restored).unwrap();
    fs::rename(&beside, &path).unwrap();
    assert_eq!(count(&loaded(&store)), 7);

    // Rewritten in place.
    fs::write(&path, first.replace("\"n\": 1", "\"n\": 1234")).unwrap();
    assert_eq!(count(&loaded(&store)), 1234);

    // Damaged, then whole again: the last good copy does not stand in for a file that is not.
    fs::write(&path, "{").unwrap();
    assert!(cache::load(&store).is_err());
    assert!(snapshot_from(&store, Some(1)).is_err());
    fs::write(&path, &first).unwrap();
    assert_eq!(count(&loaded(&store)), 1);

    fs::remove_file(&path).unwrap();
    assert!(cache::load(&store).ok().unwrap().is_none());
    assert!(cache::kept(&store).is_none());
}

#[test]
fn writers_and_readers_at_once_agree_with_the_file() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 1 << 20);
    add_one(&store);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            // Under load a writer may lose all its attempts to the others; it asks again.
            scope.spawn(|| {
                for _ in 0..5 {
                    while let Err(refused) = try_add_one(&store) {
                        assert_eq!(refused.0, StatusCode::CONFLICT);
                    }
                }
            });
            scope.spawn(|| {
                let mut seen = 0;
                for _ in 0..200 {
                    let project = loaded(&store);
                    // One version whole, and never an older one than already seen.
                    assert_eq!(count(&project), project.revision);
                    assert!(project.revision >= seen);
                    seen = project.revision;
                }
            });
        }
    });
    assert_eq!(count(&loaded(&store)), 21);
    same_as_file(&store);
}

#[test]
fn private_records_stay_out_of_every_answer_from_the_kept_copy() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 1 << 20);
    store
        .write_json(
            PATH,
            &json!({"revision": 1, "records": {
                "shared/vault": {"revision": 1, "value": {"blob": "private-vault-blob"}},
                "shared/a": {"revision": 1, "value": {"n": 1}}
            }}),
        )
        .unwrap();
    assert!(loaded(&store).records.contains_key("shared/vault"));
    for _ in 0..2 {
        let answer = snapshot_from(&store, None).unwrap().unwrap().to_string();
        assert!(!answer.contains("private-vault-blob"));
        let records = read_records_from(&store, &["shared/vault", "shared/a"]).unwrap();
        assert!(!records.values.contains_key("shared/vault"));
    }
}

// Measured on made-up data: a board of 500 tasks of ~4.6 KB each.

fn board() -> Value {
    let items: Vec<Value> = (0..500)
        .map(|i| {
            json!({"id": format!("t-{i}"), "goalId": "g-1", "title": format!("Проверить расчёт {i}"),
                "detail": "д".repeat(500), "ownerIds": ["agent-12345678"], "status": "done",
                "output": {"text": "р".repeat(1500), "agentId": "agent-12345678", "at": 1}})
        })
        .collect();
    json!({"scope": "bench", "items": items})
}

fn resident_kb() -> u64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

#[test]
#[ignore = "a measurement, not a check: cargo test --release -p app-platform measure_five_hundred -- --ignored --nocapture"]
fn measure_five_hundred_tasks() {
    let dir = std::env::temp_dir().join(format!("hornhoof-docs-bench-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let store = Store::new(dir.clone(), 1 << 30);
    let record = Record {
        key: "shared/a",
        rule: plain_rule,
    };
    let user = owner_principal();
    commit_with(&store, record, &user, |_| Some(board())).unwrap();
    let revision = snapshot_from(&store, None).unwrap().unwrap()["revision"]
        .as_u64()
        .unwrap();
    let ms = |from: Instant, n: u32| from.elapsed().as_secs_f64() * 1000.0 / f64::from(n);

    let from = Instant::now();
    for _ in 0..200 {
        assert!(snapshot_from(&store, Some(revision)).unwrap().is_none());
    }
    println!("since без новостей: {:.4} мс", ms(from, 200));

    let from = Instant::now();
    for i in 0..50 {
        commit_with(&store, record, &user, |old| {
            let mut next = old.clone();
            next["items"][i]["status"] = json!("active");
            Some(next)
        })
        .unwrap();
    }
    println!("одно изменение: {:.2} мс", ms(from, 50));

    let from = Instant::now();
    for _ in 0..50 {
        assert!(snapshot_from(&store, None).unwrap().is_some());
    }
    println!("полный снимок: {:.2} мс", ms(from, 50));

    println!(
        "файл: {} КБ",
        fs::metadata(dir.join(PATH)).unwrap().len() / 1024
    );
    let data = fs::read(dir.join(PATH)).unwrap();
    let before = resident_kb();
    let held: Vec<_> = (0..40).map(|_| parse(&data).ok().unwrap()).collect();
    println!(
        "память на один разобранный проект: {} КБ",
        resident_kb().saturating_sub(before) / held.len() as u64
    );
    let _ = fs::remove_dir_all(&dir);
}

fn stamping_rule(_: &Principal, _: &Value, mut value: Value) -> Result<Change, &'static str> {
    if value["stamp"] == true {
        value["at"] = json!(42);
    }
    Ok(Change::set(value))
}

#[tokio::test]
async fn a_receipt_names_the_stored_value_only_when_it_differs_from_the_sent_one() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let put = |revision: u64, value: Value| {
        let record = Record {
            key: "shared/a",
            rule: stamping_rule,
        };
        change_in(
            store.clone(),
            record,
            make_access(Some(owner_principal())),
            Update { revision, value },
        )
    };
    let Json(kept) = put(0, json!({"stamp": false})).await.unwrap();
    assert!(kept.get("value").is_none());
    let Json(changed) = put(1, json!({"stamp": true})).await.unwrap();
    assert_eq!(changed["value"], json!({"stamp": true, "at": 42}));
}

#[test]
fn rows_that_leave_a_record_are_in_a_file_before_the_record_is_without_them() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let owner = counted_owner("shed");
    let record = Record {
        key: "shared/a",
        rule: shedding_rule,
    };
    let save = |value: Value| commit_with(&store, record, &owner, |_| Some(value.clone())).unwrap();
    let file = |revision: u64| dir.dir.join(format!("state/left/{revision}.json"));
    let read = |path: PathBuf| serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap();
    assert_eq!(save(json!({"rows": [1, 2]})), Some(1));
    assert_eq!(read(file(1)), json!([1, 2]));
    assert_eq!(
        read(dir.dir.join(PATH))["records"]["shared/a"]["value"],
        json!({"rows": []})
    );
    // Nothing leaves, nothing is written.
    save(json!({"rows": [], "n": 1}));
    assert!(!file(2).exists());
    // Killed after its file and before the record: the same save writes the file again.
    fs::write(file(3), b"[3]").unwrap();
    save(json!({"rows": [3, 4]}));
    assert_eq!(read(file(3)), json!([3, 4]));
}

/// A newcomer may be called as the id of another is, or as somebody who has left.
#[test]
fn somebody_aboard_is_found_by_the_id_or_by_the_name() {
    let crew = json!({ "members": [
        { "id": "mark", "name": "Boris" },
        { "id": "anna", "name": "Anna", "excluded": { "at": 1 } },
        { "id": "agent-3", "name": "Mark" },
        { "id": "agent-4", "name": "Anna" },
    ] });
    let found = |word| member_named(&crew, word).map(|m| m["id"].as_str().unwrap());
    assert_eq!(found("mark"), Some("mark"));
    assert_eq!(found("@Mark"), Some("agent-3"));
    assert_eq!(found(" ANNA "), Some("agent-4"));
    assert_eq!(found("anna"), Some("agent-4"));
    assert_eq!(found("Nobody"), None);
}
