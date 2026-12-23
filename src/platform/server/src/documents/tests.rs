use super::*;
use crate::sessions::{self, Gate, Sessions};
use app_core::access::Publication;
use axum::{
    body::{Body, to_bytes},
    http::{Request as HttpRequest, header},
    middleware::from_fn_with_state,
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
                      headers: HeaderMap,
                      Json(updates): Json<BTreeMap<String, Update>>| {
                    let s = s_tx.clone();
                    async move { transaction_in(s, resolve_test_rule, access, headers, updates).await }
                },
            ),
        )
        .route(
            "/api/shared/a/state",
            put(
                move |Extension(access): Extension<Access>,
                      headers: HeaderMap,
                      Json(update): Json<Update>| {
                    let s = s_a.clone();
                    async move {
                        change_in(
                            s,
                            Record {
                                key: "shared/a",
                                rule: counted_rule,
                            },
                            access,
                            headers,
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
                move |Extension(access): Extension<Access>,
                      headers: HeaderMap,
                      Json(update): Json<Update>| {
                    let s = s_b.clone();
                    async move {
                        change_in(
                            s,
                            Record {
                                key: "shared/b",
                                rule: counted_rule,
                            },
                            access,
                            headers,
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
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = HttpRequest::builder().method(method).uri(path);
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value);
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
fn snapshot_and_working_set_exclude_private_material_and_do_not_create_dir() {
    let fresh = TempDir::new();
    let store = Store::new(fresh.dir.clone(), 4 * 1024 * 1024);
    assert!(snapshot_from(&store, None).unwrap().is_some());
    assert!(working_set_from(&store).is_none());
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

    let ws = working_set_from(&store).unwrap();
    let ws_text = ws.to_string();
    assert!(!ws_text.contains("Secret prompt"));
    assert!(!ws_text.contains("customSkills"));
    assert!(!ws_text.contains("prof-1"));
    assert!(!ws_text.contains("bad-secret"));
    assert!(!ws_text.contains("data:image/png"));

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
        None,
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
        None,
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
                    None,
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
        None,
    );
    assert_eq!(rollback.err().unwrap().0, StatusCode::CONFLICT);
    assert!(
        snapshot_from(&store, None).unwrap().unwrap()["records"]
            .get("shared/a")
            .is_none()
    );

    let tiny_store = Store::new(dir.dir.clone(), 8);
    let quota_err = apply(
        &tiny_store,
        vec![(
            rec_b,
            Update {
                revision: 0,
                value: json!({"n": 1}),
            },
        )],
        &owner,
        None,
    );
    assert_eq!(quota_err.err().unwrap().0, StatusCode::INSUFFICIENT_STORAGE);

    let reopened = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    assert!(
        snapshot_from(&reopened, None).unwrap().unwrap()["records"]
            .get("shared/b")
            .is_none()
    );
    let recovered = apply(
        &reopened,
        vec![(
            rec_b,
            Update {
                revision: 0,
                value: json!({"n": 1}),
            },
        )],
        &owner,
        None,
    )
    .unwrap();
    assert_eq!(recovered.revisions["shared/b"], 1);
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
            None,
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
        None,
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
            &[],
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
            &[],
            Some(r#"{"shared/a":{"revision":0,"value":{}}}"#),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    let (status, _) = call_json(
        &app,
        "POST",
        "/tx",
        Some(owner_principal()),
        &[],
        Some("{}"),
    )
    .await;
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
        &[],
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
async fn earlier_journal_receipt_is_replayed_with_the_current_public_id() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let owner = counted_owner("scope-retry");
    let key = "before-the-move";
    let request = journal::build_request(
        &owner,
        "put:workspace/a",
        &app_core::protocol::CommandId::parse(key).unwrap(),
        &[("workspace/a", 0, &json!({"x":2}))],
    );
    let before = json!({"revision":1,"records":{"workspace/a":{"revision":1,"value":{"x":2}}},
        "journal_seq":1,"journal":[{"seq":1,"scope_hash":request.scope_hash,
        "request_hash":request.request_hash,"project_revision":1,
        "receipt":{"revisions":{"workspace/a":1},"credits":0,"milestones":0}}]});
    store.write_json(PATH, &before).unwrap();
    let app = test_router(store.clone());
    let calls = calls_for(&owner);
    let (status, receipt) = call_json(
        &app,
        "PUT",
        "/api/shared/a/state",
        Some(owner.clone()),
        &[("Idempotency-Key", key)],
        Some(r#"{"revision":0,"value":{"x":2}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(receipt["revision"], 1);
    assert_eq!(calls_for(&owner), calls);
    assert_eq!(store.read_json::<Value>(PATH).unwrap().unwrap(), before);
    let (status, _) = call_json(
        &app,
        "PUT",
        "/api/shared/a/state",
        Some(owner),
        &[("Idempotency-Key", key)],
        Some(r#"{"revision":0,"value":{"x":7}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn legacy_project_reads_without_extra_fields_and_first_write_stamps_schema_version() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    store
        .write_json(
            PATH,
            &json!({ "revision": 2, "records": { "shared/a": { "revision": 1, "value": { "x": 1 } } } }),
        )
        .unwrap();
    let app = test_router(store.clone());

    let (status, snap) = call_json(&app, "GET", "/api/project", None, &[], None).await;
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
        &[],
        Some(r#"{"revision":1,"value":{"x":2}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(receipt["revision"], 2);

    let raw: Value = store.read_json(PATH).unwrap().unwrap();
    assert_eq!(raw["schema_version"], "1.0");
    assert!(raw.get("journal").is_none());
    let (status, after) = call_json(&app, "GET", "/api/project", None, &[], None).await;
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
        let (get_status, _) = call_json(&app, "GET", "/api/project", None, &[], None).await;
        assert_eq!(get_status, StatusCode::CONFLICT, "GET {label}");
        let (put_status, _) = call_json(
            &app,
            "PUT",
            "/api/shared/a/state",
            Some(owner.clone()),
            &[("Idempotency-Key", "cmd-schema-1")],
            Some(r#"{"revision":1,"value":{"x":2}}"#),
        )
        .await;
        assert_eq!(put_status, StatusCode::CONFLICT, "PUT {label}");
        let (tx_status, _) = call_json(
            &app,
            "POST",
            "/api/project",
            Some(owner.clone()),
            &[("Idempotency-Key", "cmd-schema-2")],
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

#[tokio::test]
async fn idempotency_rejects_invalid_and_duplicate_headers_without_calling_validator() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let app = test_router(store.clone());
    let owner = counted_owner("invalid-hdr");
    let before = calls_for(&owner);

    for bad_key in ["", "   ", "../evil", "bad key", "a..b", "-leading"] {
        let (status, _) = call_json(
            &app,
            "PUT",
            "/api/shared/a/state",
            Some(owner.clone()),
            &[("Idempotency-Key", bad_key)],
            Some(r#"{"revision":0,"value":{"x":1}}"#),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "bad key {bad_key:?}");
    }
    let mut non_utf8_req = HttpRequest::put("/api/shared/a/state")
        .header("content-type", "application/json")
        .header(
            "Idempotency-Key",
            axum::http::HeaderValue::from_bytes(&[0xff, 0xfe]).unwrap(),
        )
        .body(Body::from(r#"{"revision":0,"value":{"x":1}}"#))
        .unwrap();
    non_utf8_req
        .extensions_mut()
        .insert(make_access(Some(owner.clone())));
    assert_eq!(
        app.clone().oneshot(non_utf8_req).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let (dup_status, _) = call_json(
        &app,
        "POST",
        "/api/project",
        Some(owner.clone()),
        &[("Idempotency-Key", "cmd-1"), ("Idempotency-Key", "cmd-2")],
        Some(r#"{"shared/a":{"revision":0,"value":{"x":1}}}"#),
    )
    .await;
    assert_eq!(dup_status, StatusCode::BAD_REQUEST);
    assert_eq!(calls_for(&owner), before);
    assert!(!dir.dir.join(PATH).exists());
}

#[tokio::test]
async fn idempotency_replays_across_restart_and_json_key_reordering_and_rejects_mismatch() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let app = test_router(store.clone());
    let owner = counted_owner("replay");
    let start_calls = calls_for(&owner);

    let (status1, first) = call_json(
        &app,
        "PUT",
        "/api/shared/a/state",
        Some(owner.clone()),
        &[("Idempotency-Key", "put-key-1")],
        Some(r#"{"revision":0,"value":{"b":2,"a":1}}"#),
    )
    .await;
    assert_eq!(status1, StatusCode::OK);
    assert_eq!(first["revision"], 1);
    let after_first = fs::read(dir.dir.join(PATH)).unwrap();
    let calls_after_first = calls_for(&owner);
    assert_eq!(calls_after_first, start_calls + 1);

    // Reopen fresh Store to simulate process restart; JSON keys reordered.
    let restarted = test_router(Store::new(dir.dir.clone(), 4 * 1024 * 1024));
    let (status2, replay) = call_json(
        &restarted,
        "PUT",
        "/api/shared/a/state",
        Some(owner.clone()),
        &[("Idempotency-Key", "put-key-1")],
        Some(r#"{"revision":0,"value":{"a":1,"b":2}}"#),
    )
    .await;
    assert_eq!(status2, StatusCode::OK);
    assert_eq!(replay, first);
    assert_eq!(calls_for(&owner), calls_after_first);
    assert_eq!(fs::read(dir.dir.join(PATH)).unwrap(), after_first);

    // Mismatched value or revision with same key -> 409 without disk mutation.
    for body in [
        r#"{"revision":0,"value":{"a":1,"b":3}}"#,
        r#"{"revision":1,"value":{"a":1,"b":2}}"#,
    ] {
        let (st, _) = call_json(
            &restarted,
            "PUT",
            "/api/shared/a/state",
            Some(owner.clone()),
            &[("Idempotency-Key", "put-key-1")],
            Some(body),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT, "mismatch {body}");
    }
    assert_eq!(calls_for(&owner), calls_after_first);
    assert_eq!(fs::read(dir.dir.join(PATH)).unwrap(), after_first);

    // POST /api/project replay and slice-set mismatch.
    let (tx_st1, tx_first) = call_json(
        &restarted,
        "POST",
        "/api/project",
        Some(owner.clone()),
        &[("Idempotency-Key", "tx-key-1")],
        Some(r#"{"shared/a":{"revision":1,"value":{"k":1}},"shared/b":{"revision":0,"value":{"k":2}}}"#),
    )
    .await;
    assert_eq!(tx_st1, StatusCode::OK);
    let calls_after_tx = calls_for(&owner);
    assert_eq!(calls_after_tx, calls_after_first + 2);
    let file_after_tx = fs::read(dir.dir.join(PATH)).unwrap();

    let (tx_st2, tx_replay) = call_json(
        &test_router(Store::new(dir.dir.clone(), 4 * 1024 * 1024)),
        "POST",
        "/api/project",
        Some(owner.clone()),
        &[("Idempotency-Key", "tx-key-1")],
        Some(r#"{"shared/b":{"revision":0,"value":{"k":2}},"shared/a":{"revision":1,"value":{"k":1}}}"#),
    )
    .await;
    assert_eq!(tx_st2, StatusCode::OK);
    assert_eq!(tx_replay, tx_first);
    assert_eq!(calls_for(&owner), calls_after_tx);
    assert_eq!(fs::read(dir.dir.join(PATH)).unwrap(), file_after_tx);

    let (tx_mismatch, _) = call_json(
        &restarted,
        "POST",
        "/api/project",
        Some(owner),
        &[("Idempotency-Key", "tx-key-1")],
        Some(r#"{"shared/a":{"revision":1,"value":{"k":1}}}"#),
    )
    .await;
    assert_eq!(tx_mismatch, StatusCode::CONFLICT);
    assert_eq!(fs::read(dir.dir.join(PATH)).unwrap(), file_after_tx);
}

#[tokio::test]
async fn idempotency_isolates_auth_users_roles_ops_projects_and_respects_session_logout() {
    let dir1 = TempDir::new();
    let dir2 = TempDir::new();
    let store1 = Store::new(dir1.dir.clone(), 4 * 1024 * 1024);
    let store2 = Store::new(dir2.dir.clone(), 4 * 1024 * 1024);
    let app1 = test_router(store1.clone());
    let app2 = test_router(store2.clone());
    let owner = owner_principal();
    let mut demoted = owner_principal();
    demoted.owner = false;
    let other_user = member_principal("u2");

    // Seed shared/a with shared key.
    let (st, r1) = call_json(
        &app1,
        "PUT",
        "/api/shared/a/state",
        Some(owner.clone()),
        &[("Idempotency-Key", "shared-key")],
        Some(r#"{"revision":0,"value":{"n":1}}"#),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(r1["revision"], 1);

    // Auth runs before idempotency checks.
    let (unauth, _) = call_json(
        &app1,
        "PUT",
        "/api/shared/a/state",
        None,
        &[("Idempotency-Key", "shared-key")],
        Some(r#"{"revision":0,"value":{"n":1}}"#),
    )
    .await;
    assert_eq!(unauth, StatusCode::UNAUTHORIZED);
    let (forbid, _) = call_json(
        &app1,
        "POST",
        "/api/project",
        Some(other_user.clone()),
        &[("Idempotency-Key", "shared-key")],
        Some(r#"{"shared/a":{"revision":0,"value":{"n":1}}}"#),
    )
    .await;
    assert_eq!(forbid, StatusCode::FORBIDDEN);

    // Different user, demoted role, different op, and different project do not replay r1.
    let (st_demoted, _) = call_json(
        &app1,
        "PUT",
        "/api/shared/a/state",
        Some(demoted),
        &[("Idempotency-Key", "shared-key")],
        Some(r#"{"revision":0,"value":{"n":1}}"#),
    )
    .await;
    assert_eq!(st_demoted, StatusCode::CONFLICT);
    let (st_user, _) = call_json(
        &app1,
        "PUT",
        "/api/shared/a/state",
        Some(other_user),
        &[("Idempotency-Key", "shared-key")],
        Some(r#"{"revision":0,"value":{"n":1}}"#),
    )
    .await;
    assert_eq!(st_user, StatusCode::CONFLICT);
    let (st_b, rb) = call_json(
        &app1,
        "PUT",
        "/api/shared/b/state",
        Some(owner.clone()),
        &[("Idempotency-Key", "shared-key")],
        Some(r#"{"revision":0,"value":{"n":1}}"#),
    )
    .await;
    assert_eq!(st_b, StatusCode::OK);
    assert_eq!(rb["revision"], 1);
    let (st_tx, _) = call_json(
        &app1,
        "POST",
        "/api/project",
        Some(owner.clone()),
        &[("Idempotency-Key", "shared-key")],
        Some(r#"{"shared/b":{"revision":1,"value":{"n":2}}}"#),
    )
    .await;
    assert_eq!(st_tx, StatusCode::OK);
    let (st_p2, rp2) = call_json(
        &app2,
        "PUT",
        "/api/shared/a/state",
        Some(owner.clone()),
        &[("Idempotency-Key", "shared-key")],
        Some(r#"{"revision":0,"value":{"n":1}}"#),
    )
    .await;
    assert_eq!(st_p2, StatusCode::OK);
    assert_eq!(rp2["revision"], 1);

    // Real sessions::guard (external listener): machine-policy test login issues a genuine cookie,
    // logout revokes it (replay with same Idempotency-Key -> 401), and re-login replays cleanly
    // without re-running the validator.
    let guarded_dir = TempDir::new();
    let guard_owner = counted_owner("guard");
    let guard_owner_login = guard_owner.clone();
    let guard_calls_before = calls_for(&guard_owner);
    let guarded_app = Router::new()
        .route(
            "/api/shared/machines/inbound",
            post(move |Extension(access): Extension<Access>| {
                let p = guard_owner_login.clone();
                async move {
                    let cookie = (access.begin)(p).unwrap();
                    ([(header::SET_COOKIE, cookie)], StatusCode::OK)
                }
            }),
        )
        .route(
            "/api/test/logout",
            post(|Extension(access): Extension<Access>| async move {
                let _ = (access.end)();
                StatusCode::OK
            }),
        )
        .merge(test_router(Store::new(
            guarded_dir.dir.clone(),
            4 * 1024 * 1024,
        )))
        .layer(from_fn_with_state(
            Gate {
                sessions: Sessions::default(),
                external: true,
                publication: Publication::new(443, Some("https://example.test".into())),
            },
            sessions::guard,
        ));
    let issue_cookie = || async {
        let login = guarded_app
            .clone()
            .oneshot(
                HttpRequest::post("/api/shared/machines/inbound")
                    .header(header::HOST, "example.test")
                    .header("x-hornhoof", "machine/1")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login.status(), StatusCode::OK);
        login.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    };
    let send_put = |cookie: Option<&str>| {
        let mut builder = HttpRequest::put("/api/shared/a/state")
            .header(header::HOST, "example.test")
            .header(header::ORIGIN, "https://example.test")
            .header("x-hornhoof", "bridge")
            .header(header::CONTENT_TYPE, "application/json")
            .header("Idempotency-Key", "session-cmd-1");
        if let Some(c) = cookie {
            builder = builder.header(header::COOKIE, c);
        }
        builder
            .body(Body::from(r#"{"revision":0,"value":{"n":1}}"#))
            .unwrap()
    };

    // No cookie / bogus cookie -> 401.
    assert_eq!(
        guarded_app
            .clone()
            .oneshot(send_put(None))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        guarded_app
            .clone()
            .oneshot(send_put(Some(
                "__Host-hh_session=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            )))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    let cookie1 = issue_cookie().await;
    let first_res = guarded_app
        .clone()
        .oneshot(send_put(Some(&cookie1)))
        .await
        .unwrap();
    assert_eq!(first_res.status(), StatusCode::OK);
    let first_bytes = to_bytes(first_res.into_body(), 1 << 20).await.unwrap();
    let first_json: Value = serde_json::from_slice(&first_bytes).unwrap();
    assert_eq!(calls_for(&guard_owner), guard_calls_before + 1);

    let logout_res = guarded_app
        .clone()
        .oneshot(
            HttpRequest::post("/api/test/logout")
                .header(header::HOST, "example.test")
                .header(header::ORIGIN, "https://example.test")
                .header("x-hornhoof", "bridge")
                .header(header::COOKIE, &cookie1)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    // `(access.end)()` revokes the token in-handler, so `run_authenticated` sees `!is_live`
    // and answers 401 on the way out (confirming revocation took effect immediately).
    assert_eq!(logout_res.status(), StatusCode::UNAUTHORIZED);

    // Revoked cookie + same Idempotency-Key -> 401 (auth runs before replay).
    assert_eq!(
        guarded_app
            .clone()
            .oneshot(send_put(Some(&cookie1)))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    // Fresh login for same user + same Idempotency-Key -> 200 cached receipt, validator not re-run.
    let cookie2 = issue_cookie().await;
    let replay_res = guarded_app.oneshot(send_put(Some(&cookie2))).await.unwrap();
    assert_eq!(replay_res.status(), StatusCode::OK);
    let replay_bytes = to_bytes(replay_res.into_body(), 1 << 20).await.unwrap();
    let replay_json: Value = serde_json::from_slice(&replay_bytes).unwrap();
    assert_eq!(replay_json, first_json);
    assert_eq!(calls_for(&guard_owner), guard_calls_before + 1);
}

#[tokio::test]
async fn journal_omits_secrets_and_is_bounded_with_monotonic_seq() {
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let s_put = store.clone();
    let app = Router::new().route(
        "/api/shared/a/state",
        put(
            move |Extension(access): Extension<Access>,
                  headers: HeaderMap,
                  Json(update): Json<Update>| {
                let s = s_put.clone();
                async move {
                    change_in(
                        s,
                        Record {
                            key: "shared/a",
                            rule: plain_rule,
                        },
                        access,
                        headers,
                        update,
                    )
                    .await
                }
            },
        ),
    );
    let owner = owner_principal();
    let secret = "super-secret-payload-xyz";
    let raw_key = "raw-idempotency-key-token-99";

    let total = (journal::MAX_JOURNAL_ENTRIES + 10) as u64;
    for rev in 0..total {
        let key = if rev == 0 {
            raw_key.to_owned()
        } else {
            format!("cmd-{rev}")
        };
        let (st, _) = call_json(
            &app,
            "PUT",
            "/api/shared/a/state",
            Some(owner.clone()),
            &[("Idempotency-Key", &key)],
            Some(&format!(
                r#"{{"revision":{rev},"value":{{"secret":"{secret}","n":{rev}}}}}"#
            )),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "step {rev}");
    }

    let raw: Value = store.read_json(PATH).unwrap().unwrap();
    let journal = raw["journal"].as_array().unwrap();
    assert_eq!(journal.len(), journal::MAX_JOURNAL_ENTRIES);
    assert_eq!(raw["journal_seq"], total);
    assert_eq!(journal.first().unwrap()["seq"], 11);
    assert_eq!(journal.last().unwrap()["seq"], total);
    let journal_text = serde_json::to_string(journal).unwrap();
    assert!(!journal_text.contains(secret));
    assert!(!journal_text.contains(raw_key));
    assert!(!journal_text.contains(&owner.email));

    // If `journal_seq` is missing from disk, the next seq still advances past existing entries.
    let mut seq = 0u64;
    let mut entries = vec![JournalEntry {
        seq: 42,
        scope_hash: "s0".into(),
        request_hash: "r0".into(),
        project_revision: 1,
        receipt: StoredReceipt {
            revisions: BTreeMap::new(),
            credits: 0,
            milestones: 0,
            values: BTreeMap::new(),
        },
    }];
    journal::record(
        &mut seq,
        &mut entries,
        IdempotencyRequest {
            scope_hash: "s1".into(),
            request_hash: "r1".into(),
        },
        2,
        StoredReceipt {
            revisions: BTreeMap::new(),
            credits: 0,
            milestones: 0,
            values: BTreeMap::new(),
        },
    );
    assert_eq!(seq, 43);
    assert_eq!(entries.last().unwrap().seq, 43);
}

#[tokio::test]
async fn quota_failure_commits_nothing_and_allows_retry_with_same_key() {
    let dir = TempDir::new();
    let tiny = Store::new(dir.dir.clone(), 8);
    let tiny_app = test_router(tiny);
    let owner = owner_principal();

    let (st_err, _) = call_json(
        &tiny_app,
        "PUT",
        "/api/shared/a/state",
        Some(owner.clone()),
        &[("Idempotency-Key", "quota-cmd-1")],
        Some(r#"{"revision":0,"value":{"n":1}}"#),
    )
    .await;
    assert_eq!(st_err, StatusCode::INSUFFICIENT_STORAGE);
    assert!(!dir.dir.join(PATH).exists());

    let normal = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
    let normal_app = test_router(normal.clone());
    let (st_ok, receipt1) = call_json(
        &normal_app,
        "PUT",
        "/api/shared/a/state",
        Some(owner.clone()),
        &[("Idempotency-Key", "quota-cmd-1")],
        Some(r#"{"revision":0,"value":{"n":1}}"#),
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK);
    assert_eq!(receipt1["revision"], 1);

    let (st_rep, receipt2) = call_json(
        &normal_app,
        "PUT",
        "/api/shared/a/state",
        Some(owner),
        &[("Idempotency-Key", "quota-cmd-1")],
        Some(r#"{"revision":0,"value":{"n":1}}"#),
    )
    .await;
    assert_eq!(st_rep, StatusCode::OK);
    assert_eq!(receipt2, receipt1);
}

#[test]
fn concurrent_race_with_distinct_and_identical_idempotency_keys() {
    // (a) Two distinct keys at revision 0 -> 1 ok, 1 conflict, 1 journal entry.
    let dir_a = TempDir::new();
    let store_a = Store::new(dir_a.dir.clone(), 4 * 1024 * 1024);
    let owner = owner_principal();
    let rec = Record {
        key: "shared/a",
        rule: counted_rule,
    };
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = ["k1", "k2"]
        .into_iter()
        .map(|k| {
            let (s, o, b) = (store_a.clone(), owner.clone(), barrier.clone());
            std::thread::spawn(move || {
                let cmd = app_core::protocol::CommandId::parse(k).unwrap();
                let val = json!({"k": k});
                let idem =
                    journal::build_request(&o, "put:shared/a", &cmd, &[("shared/a", 0, &val)]);
                b.wait();
                apply(
                    &s,
                    vec![(
                        rec,
                        Update {
                            revision: 0,
                            value: val,
                        },
                    )],
                    &o,
                    Some(idem),
                )
            })
        })
        .collect();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err((StatusCode::CONFLICT, _))))
            .count(),
        1
    );
    let raw_a: Value = store_a.read_json(PATH).unwrap().unwrap();
    assert_eq!(raw_a["journal"].as_array().unwrap().len(), 1);

    // (b) Two concurrent identical retries -> validator runs once, both receive same receipt, rev = 1.
    let dir_b = TempDir::new();
    let store_b = Store::new(dir_b.dir.clone(), 4 * 1024 * 1024);
    let owner_b = counted_owner("race-b");
    let calls_before = calls_for(&owner_b);
    let barrier_b = Arc::new(Barrier::new(2));
    let handles_b: Vec<_> = (0..2)
        .map(|_| {
            let (s, o, b) = (store_b.clone(), owner_b.clone(), barrier_b.clone());
            std::thread::spawn(move || {
                let cmd = app_core::protocol::CommandId::parse("same-k").unwrap();
                let val = json!({"n": 7});
                let idem =
                    journal::build_request(&o, "put:shared/a", &cmd, &[("shared/a", 0, &val)]);
                b.wait();
                apply(
                    &s,
                    vec![(
                        rec,
                        Update {
                            revision: 0,
                            value: val,
                        },
                    )],
                    &o,
                    Some(idem),
                )
            })
        })
        .collect();
    let res_b: Vec<_> = handles_b
        .into_iter()
        .map(|h| h.join().unwrap().unwrap())
        .collect();
    assert_eq!(res_b[0], res_b[1]);
    assert_eq!(res_b[0].revisions["shared/a"], 1);
    let raw_b: Value = store_b.read_json(PATH).unwrap().unwrap();
    assert_eq!(raw_b["revision"], 1);
    assert_eq!(raw_b["journal"].as_array().unwrap().len(), 1);
    assert_eq!(
        calls_for(&owner_b),
        calls_before + 1,
        "validator must run exactly once for concurrent identical keys"
    );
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
    let dir = TempDir::new();
    let store = Store::new(dir.dir.clone(), 1 << 20);
    add_one(&store);
    let before = loaded(&store);
    let full = Store::new(
        dir.dir.clone(),
        fs::metadata(dir.dir.join(PATH)).unwrap().len(),
    );
    let refused = commit_with(
        &full,
        Record {
            key: "shared/a",
            rule: plain_rule,
        },
        &owner_principal(),
        |_| Some(json!({"n": 100, "text": "x".repeat(10_000)})),
    );
    assert_eq!(refused.unwrap_err().0, StatusCode::INSUFFICIENT_STORAGE);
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

// Замер на выдуманных данных: доска из 500 задач по ~4,6 КБ.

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
#[ignore = "замер, а не проверка: cargo test --release -p app-platform measure_five_hundred -- --ignored --nocapture"]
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
    let put = |revision: u64, value: Value, key: &'static str| {
        let mut headers = HeaderMap::new();
        headers.insert(journal::IDEMPOTENCY_HEADER, key.parse().unwrap());
        let record = Record {
            key: "shared/a",
            rule: stamping_rule,
        };
        change_in(
            store.clone(),
            record,
            make_access(Some(owner_principal())),
            headers,
            Update { revision, value },
        )
    };
    let Json(kept) = put(0, json!({"stamp": false}), "cmd-kept").await.unwrap();
    assert!(kept.get("value").is_none());
    let Json(changed) = put(1, json!({"stamp": true}), "cmd-changed").await.unwrap();
    assert_eq!(changed["value"], json!({"stamp": true, "at": 42}));
    // The same command again answers the same, and the value is not kept in the journal.
    let Json(replayed) = put(1, json!({"stamp": true}), "cmd-changed").await.unwrap();
    assert_eq!(replayed, changed);
    let project = read(&store).unwrap();
    assert!(
        project
            .journal
            .iter()
            .all(|entry| entry.receipt.values.is_empty())
    );
}
