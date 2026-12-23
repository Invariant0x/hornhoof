use super::*;
use app_core::access::Principal;
use app_platform::storage::DEFAULT_QUOTA_BYTES;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tower::ServiceExt;

struct Rig {
    dir: std::path::PathBuf,
    clock: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    app: Router,
}

impl Rig {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("hh-f55-{name}-{}-{}", std::process::id(), now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(AtomicU64::new(1_700_000_000_000));
        let paused = Arc::new(AtomicBool::new(false));
        let root = dir.clone();
        let c = clock.clone();
        let p = paused.clone();
        let deps = Deps {
            store: Arc::new(move || {
                Store::new(root.clone(), DEFAULT_QUOTA_BYTES).for_slice(SLICE_ID)
            }),
            clock: Arc::new(move || c.fetch_add(1_000, Ordering::SeqCst)),
            paused: Arc::new(move || p.load(Ordering::SeqCst)),
        };
        Self {
            dir,
            clock,
            paused,
            app: routes(deps),
        }
    }

    async fn call(
        &self,
        method: Method,
        uri: &str,
        access: Option<Access>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        let payload = if let Some(b) = body {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(b.to_string())
        } else {
            Body::empty()
        };
        let mut req = req.body(payload).unwrap();
        if let Some(a) = access {
            req.extensions_mut().insert(a);
        }
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, parsed)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn make_access(id: &str, name: &str, email: &str, owner: bool) -> Access {
    Access {
        user: Some(Principal {
            id: id.into(),
            name: name.into(),
            email: email.into(),
            owner,
        }),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

fn owner_access() -> Access {
    make_access("captain", "Captain", "cap@example.test", true)
}

fn member_access() -> Access {
    make_access("member-1", "Member", "m@example.test", false)
}

#[test]
fn an_order_that_is_over_makes_room_and_only_open_ones_fill_the_queue() {
    use super::model::*;
    let mut store = DepartmentsStore::default();
    let draft = |n: usize| OrderDraft {
        title: format!("Order {n}"),
        detail: String::new(),
        assignee_id: None,
        conflict_group: None,
        incompatible_with: Vec::new(),
    };
    let department = serde_json::from_value(json!({ "name": "Build" })).unwrap();
    let id = create_department(&mut store, department, "captain", 1)
        .unwrap()
        .id;
    for n in 0..MAX_ORDERS_PER_DEPT {
        add_order(&mut store, &id, draft(n), "captain", 1).unwrap();
    }
    assert!(add_order(&mut store, &id, draft(64), "captain", 2).is_err());
    store.departments[0].queue[1].status = OrderStatus::Done;
    store.departments[0].queue[3].status = OrderStatus::Cancelled;
    add_order(&mut store, &id, draft(64), "captain", 3).unwrap();
    let titles: Vec<_> = store.departments[0]
        .queue
        .iter()
        .map(|o| o.title.as_str())
        .collect();
    assert_eq!(titles.len(), MAX_ORDERS_PER_DEPT);
    assert!(!titles.contains(&"Order 1") && titles.contains(&"Order 3"));
    assert_eq!(titles.last(), Some(&"Order 64"));
}

#[tokio::test]
async fn create_shared_resource_run_first_order_and_handoff_lead_preserving_history() {
    let rig = Rig::new("shared-lead");
    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({
                "expectedRevision": 0,
                "department": {
                    "name": "Редакция",
                    "purpose": "Подготовка документации и справочников",
                    "leadId": "editor-1",
                    "resourceMode": "shared",
                    "permissions": {
                        "canExecute": true,
                        "canAssign": true,
                        "allowExternal": false,
                        "scopes": ["docs:read", "docs:write"]
                    },
                    "firstOrder": {
                        "title": "Собрать оглавление",
                        "detail": "Выделить 5 разделов",
                        "conflictGroup": "release-lock"
                    }
                }
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let rev = created["revision"].as_u64().unwrap();
    let dept_id = created["department"]["id"].as_str().unwrap().to_owned();
    let order_id = created["department"]["queue"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(created["department"]["resourceMode"], "shared");

    // First order runs immediately on the shared resource.
    let (st, started) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{order_id}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(started["order"]["status"], "running");
    let rev = started["revision"].as_u64().unwrap();

    // Changing lead keeps every prior history entry and appends lead_changed.
    let (st, handed) = rig
        .call(
            Method::PUT,
            &format!("/{dept_id}"),
            Some(owner_access()),
            Some(json!({
                "expectedRevision": rev,
                "patch": { "leadId": "editor-2" }
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let history = handed["department"]["history"].as_array().unwrap();
    let kinds: Vec<&str> = history
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["created", "order_added", "order_started", "lead_changed"]
    );
    assert_eq!(handed["department"]["leadId"], "editor-2");
    assert_eq!(handed["department"]["queue"].as_array().unwrap().len(), 1);

    // «No lead»: the card sends null, and a patch without the field leaves the lead as it is.
    let (mut rev, mut change) = (handed["revision"].as_u64().unwrap(), Value::Null);
    for (patch, lead) in [
        (json!({ "purpose": "Docs" }), json!("editor-2")),
        (json!({ "leadId": null }), Value::Null),
    ] {
        let body = json!({ "expectedRevision": rev, "patch": patch });
        let (st, answer) = rig
            .call(
                Method::PUT,
                &format!("/{dept_id}"),
                Some(owner_access()),
                Some(body),
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(answer["department"]["leadId"], lead);
        rev = answer["revision"].as_u64().unwrap();
        change = answer;
    }
    assert_eq!(
        change["department"]["history"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["kind"],
        "lead_changed"
    );
}

#[tokio::test]
async fn workstation_loss_holds_queue_for_reassignment_and_blocks_incompatible_tasks() {
    let rig = Rig::new("loss-compat");
    let (_, d) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({
                "expectedRevision": 0,
                "department": {
                    "name": "Контроль релизов",
                    "purpose": "Проверка сборок",
                    "leadId": "agent-a",
                    "firstOrder": {
                        "title": "Проверка ветки A",
                        "conflictGroup": "deploy-slot"
                    }
                }
            })),
        )
        .await;
    let dept_id = d["department"]["id"].as_str().unwrap().to_owned();
    let ord1 = d["department"]["queue"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut rev = d["revision"].as_u64().unwrap();

    // Add an incompatible task in the same conflictGroup.
    let (st, added) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders"),
            Some(owner_access()),
            Some(json!({
                "expectedRevision": rev,
                "order": {
                    "title": "Проверка ветки B",
                    "assigneeId": "agent-a",
                    "conflictGroup": "deploy-slot"
                }
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let ord2 = added["order"]["id"].as_str().unwrap().to_owned();
    rev = added["revision"].as_u64().unwrap();

    // Start order 1 on agent-a.
    let (st, s1) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord1}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = s1["revision"].as_u64().unwrap();

    // Starting incompatible order 2 on the same agent-a MUST fail with 409 incompatible_task.
    let (st, conflict) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord2}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(conflict["code"], "incompatible_task");

    // Different member agent-b can run order 2 cleanly.
    let (st, s2) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord2}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "agent-b" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = s2["revision"].as_u64().unwrap();

    // Losing workstation moves queue into waiting_reassignment and blocks new starts.
    let (st, lost) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/workstation"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "state": "lost" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(lost["department"]["workstationState"], "lost");
    assert_eq!(
        lost["department"]["queue"][0]["status"],
        "waiting_reassignment"
    );
    assert_eq!(
        lost["department"]["queue"][1]["status"],
        "waiting_reassignment"
    );
    rev = lost["revision"].as_u64().unwrap();

    let (st, blocked) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord1}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(blocked["code"], "workstation_lost");

    // Reassigning while workstation is lost keeps it waiting without losing history; restoring allows resume.
    let (st, reassigned) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord1}/reassign"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "agent-c", "resume": false })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(reassigned["order"]["assigneeId"], "agent-c");
    rev = reassigned["revision"].as_u64().unwrap();

    let (st, restored) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/workstation"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "state": "active" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(restored["department"]["queue"][0]["status"], "queued");
}

#[tokio::test]
async fn enforces_owner_access_pause_permissions_and_revision_cas() {
    let rig = Rig::new("guards");
    let (st, _) = rig
        .call(
            Method::POST,
            "/",
            Some(member_access()),
            Some(json!({ "expectedRevision": 0, "department": { "name": "Ops" } })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({
                "expectedRevision": 0,
                "department": {
                    "name": "Аналитика",
                    "leadId": "analyst-1",
                    "permissions": { "canExecute": false, "canAssign": true, "allowExternal": false },
                    "firstOrder": { "title": "Свести отчёт" }
                }
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let dept_id = created["department"]["id"].as_str().unwrap().to_owned();
    let ord_id = created["department"]["queue"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let rev = created["revision"].as_u64().unwrap();

    // Stale revision rejected with 409 revision_conflict.
    let (st, cas) = rig
        .call(
            Method::PUT,
            &format!("/{dept_id}"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": 0, "patch": { "purpose": "new" } })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(cas["code"], "revision_conflict");

    // Disabled canExecute denies start with 403.
    let (st, perm) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord_id}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(perm["code"], "forbidden");

    // Company pause rejects start and resume-reassign with 503 paused, while non-resuming reassign works.
    rig.paused.store(true, Ordering::SeqCst);
    let (st, paused) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord_id}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(paused["code"], "paused");

    let (st, resume_paused) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord_id}/reassign"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "analyst-2", "resume": true })),
        )
        .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(resume_paused["code"], "paused");

    let (st, reassigned) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord_id}/reassign"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "analyst-2", "resume": false })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(reassigned["order"]["assigneeId"], "analyst-2");
    let _ = rig.clock.load(Ordering::SeqCst);
}

#[tokio::test]
async fn monotonic_ids_prevent_collision_and_invariants_reject_double_start_and_newlines() {
    let rig = Rig::new("monotonic-invariants");
    // Pin clock to same timestamp to verify next_seq guarantees uniqueness across delete + create.
    let fixed_now = 1_700_000_000_000_u64;
    let store_dir = rig.dir.clone();
    let deps = Deps {
        store: Arc::new(move || {
            Store::new(store_dir.clone(), DEFAULT_QUOTA_BYTES).for_slice(SLICE_ID)
        }),
        clock: Arc::new(move || fixed_now),
        paused: Arc::new(|| false),
    };
    let fixed_rig = Rig {
        dir: std::env::temp_dir().join(format!("hh-f55-unused-{}", std::process::id())),
        clock: Arc::new(AtomicU64::new(fixed_now)),
        paused: Arc::new(AtomicBool::new(false)),
        app: routes(deps),
    };

    // Single-line department name rejects newline.
    let (st, _) = fixed_rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({ "expectedRevision": 0, "department": { "name": "Line1\nLine2" } })),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (_, a) = fixed_rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({
                "expectedRevision": 0,
                "department": {
                    "name": "Отдел А",
                    "leadId": "a1",
                    "firstOrder": { "title": "Задача 1", "incompatibleWith": ["GroupX", "groupx"] }
                }
            })),
        )
        .await;
    let id_a = a["department"]["id"].as_str().unwrap().to_owned();
    let ord_a = a["department"]["queue"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        a["department"]["queue"][0]["incompatibleWith"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let mut rev = a["revision"].as_u64().unwrap();

    // Starting an already running order returns 409 already_running.
    let (st, started) = fixed_rig
        .call(
            Method::POST,
            &format!("/{id_a}/orders/{ord_a}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = started["revision"].as_u64().unwrap();
    let (st, dup_start) = fixed_rig
        .call(
            Method::POST,
            &format!("/{id_a}/orders/{ord_a}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(dup_start["code"], "already_running");

    // Complete order so department A can be deleted, create B, delete A, create C -> all IDs distinct.
    let (_, done) = fixed_rig
        .call(
            Method::POST,
            &format!("/{id_a}/orders/{ord_a}/complete"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "result": "Готово" })),
        )
        .await;
    rev = done["revision"].as_u64().unwrap();
    let (_, b) = fixed_rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "department": { "name": "Отдел Б" } })),
        )
        .await;
    let id_b = b["department"]["id"].as_str().unwrap().to_owned();
    rev = b["revision"].as_u64().unwrap();

    let (st, del) = fixed_rig
        .call(
            Method::DELETE,
            &format!("/{id_a}?expectedRevision={rev}"),
            Some(owner_access()),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = del["revision"].as_u64().unwrap();

    let (st, c) = fixed_rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "department": { "name": "Отдел В" } })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let id_c = c["department"]["id"].as_str().unwrap().to_owned();
    assert_ne!(id_c, id_b);
    assert_ne!(id_c, id_a);
}

#[tokio::test]
async fn start_order_respects_can_assign_permission_on_override() {
    let rig = Rig::new("start-can-assign");
    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({
                "expectedRevision": 0,
                "department": {
                    "name": "Исполнение без переназначения",
                    "leadId": "agent-a",
                    "permissions": { "canExecute": true, "canAssign": false, "allowExternal": false },
                    "firstOrder": { "title": "Задача с исполнителем", "assigneeId": "agent-a" }
                }
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let dept_id = created["department"]["id"].as_str().unwrap().to_owned();
    let ord1 = created["department"]["queue"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut rev = created["revision"].as_u64().unwrap();

    // Override to a different assignee must be rejected with 403 forbidden.
    let (st, denied) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord1}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "agent-b" })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(denied["code"], "forbidden");

    // Same assignee override is allowed without reassigning.
    let (st, same_ok) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord1}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "agent-a" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(same_ok["order"]["status"], "running");
    rev = same_ok["revision"].as_u64().unwrap();

    // Order inheriting dept lead runs cleanly with no override.
    let (_, added) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "order": { "title": "Задача лида" } })),
        )
        .await;
    let ord2 = added["order"]["id"].as_str().unwrap().to_owned();
    rev = added["revision"].as_u64().unwrap();
    let (st, no_override_ok) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord2}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(no_override_ok["order"]["assigneeId"], "agent-a");
    rev = no_override_ok["revision"].as_u64().unwrap();

    // Assigning a brand new assignee on an unassigned order also requires canAssign.
    let (_, no_lead) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({
                "expectedRevision": rev,
                "department": {
                    "name": "Без лида",
                    "permissions": { "canExecute": true, "canAssign": false, "allowExternal": false },
                    "firstOrder": { "title": "Свободная задача" }
                }
            })),
        )
        .await;
    let dept2 = no_lead["department"]["id"].as_str().unwrap().to_owned();
    let ord3 = no_lead["department"]["queue"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    rev = no_lead["revision"].as_u64().unwrap();
    let (st, denied_new) = rig
        .call(
            Method::POST,
            &format!("/{dept2}/orders/{ord3}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "agent-b" })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(denied_new["code"], "forbidden");
}

#[tokio::test]
async fn set_workstation_state_is_idempotent() {
    let rig = Rig::new("ws-idempotent");
    let (_, created) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({
                "expectedRevision": 0,
                "department": { "name": "Дежурство", "leadId": "agent-a" }
            })),
        )
        .await;
    let dept_id = created["department"]["id"].as_str().unwrap().to_owned();
    let rev0 = created["revision"].as_u64().unwrap();
    let hist0 = created["department"]["history"].as_array().unwrap().len();

    // Active -> Active does not append history or bump revision.
    let (st, noop_active) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/workstation"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev0, "state": "active" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(noop_active["revision"].as_u64().unwrap(), rev0);
    assert_eq!(
        noop_active["department"]["history"]
            .as_array()
            .unwrap()
            .len(),
        hist0
    );

    // Active -> Lost appends one event and bumps revision.
    let (st, lost1) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/workstation"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev0, "state": "lost" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let rev_lost = lost1["revision"].as_u64().unwrap();
    let hist_lost = lost1["department"]["history"].as_array().unwrap().len();
    assert_eq!(rev_lost, rev0 + 1);
    assert_eq!(hist_lost, hist0 + 1);

    // Lost -> Lost is idempotent.
    let (st, lost2) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/workstation"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev_lost, "state": "lost" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(lost2["revision"].as_u64().unwrap(), rev_lost);
    assert_eq!(
        lost2["department"]["history"].as_array().unwrap().len(),
        hist_lost
    );

    // Lost -> Active appends one event, then Active -> Active is idempotent.
    let (st, rest1) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/workstation"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev_lost, "state": "active" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let rev_rest = rest1["revision"].as_u64().unwrap();
    let hist_rest = rest1["department"]["history"].as_array().unwrap().len();
    assert_eq!(rev_rest, rev_lost + 1);
    assert_eq!(hist_rest, hist_lost + 1);

    let (st, rest2) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/workstation"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev_rest, "state": "active" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rest2["revision"].as_u64().unwrap(), rev_rest);
    assert_eq!(
        rest2["department"]["history"].as_array().unwrap().len(),
        hist_rest
    );
}

#[tokio::test]
async fn incompatible_tasks_are_blocked_across_departments_and_on_reassign() {
    let rig = Rig::new("cross-dept-compat");
    let (_, dept_a) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({
                "expectedRevision": 0,
                "department": {
                    "name": "Отдел A",
                    "leadId": "shared-agent",
                    "firstOrder": { "title": "Миграция базы", "conflictGroup": "db-lock" }
                }
            })),
        )
        .await;
    let id_a = dept_a["department"]["id"].as_str().unwrap().to_owned();
    let ord_a = dept_a["department"]["queue"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut rev = dept_a["revision"].as_u64().unwrap();

    // Start order A1 on shared-agent.
    let (st, s_a) = rig
        .call(
            Method::POST,
            &format!("/{id_a}/orders/{ord_a}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = s_a["revision"].as_u64().unwrap();

    // Dept B with conflictGroup match and incompatibleWith explicit ID match.
    let (_, dept_b) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({
                "expectedRevision": rev,
                "department": {
                    "name": "Отдел B",
                    "leadId": "other-agent",
                    "firstOrder": { "title": "Резервная копия", "assigneeId": "shared-agent", "conflictGroup": "db-lock" }
                }
            })),
        )
        .await;
    let id_b = dept_b["department"]["id"].as_str().unwrap().to_owned();
    let ord_b1 = dept_b["department"]["queue"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    rev = dept_b["revision"].as_u64().unwrap();

    // Starting B1 (same conflictGroup) on shared-agent across departments fails.
    let (st, conflict_group) = rig
        .call(
            Method::POST,
            &format!("/{id_b}/orders/{ord_b1}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(conflict_group["code"], "incompatible_task");

    // Add B2 referencing A1 by ID in incompatibleWith -> starting on shared-agent fails.
    let (_, added_b2) = rig
        .call(
            Method::POST,
            &format!("/{id_b}/orders"),
            Some(owner_access()),
            Some(json!({
                "expectedRevision": rev,
                "order": {
                    "title": "Чистка индексов",
                    "assigneeId": "shared-agent",
                    "incompatibleWith": [ord_a]
                }
            })),
        )
        .await;
    let ord_b2 = added_b2["order"]["id"].as_str().unwrap().to_owned();
    rev = added_b2["revision"].as_u64().unwrap();

    let (st, conflict_ref) = rig
        .call(
            Method::POST,
            &format!("/{id_b}/orders/{ord_b2}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(conflict_ref["code"], "incompatible_task");

    // Reassign B2 with resume: true onto shared-agent fails.
    let (st, reassign_resume_conflict) = rig
        .call(
            Method::POST,
            &format!("/{id_b}/orders/{ord_b2}/reassign"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "shared-agent", "resume": true })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(reassign_resume_conflict["code"], "incompatible_task");

    // Start B1 on other-agent, then try reassigning running B1 onto shared-agent -> fails.
    let (st, started_b1) = rig
        .call(
            Method::POST,
            &format!("/{id_b}/orders/{ord_b1}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "other-agent" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = started_b1["revision"].as_u64().unwrap();

    let (st, reassign_running_conflict) = rig
        .call(
            Method::POST,
            &format!("/{id_b}/orders/{ord_b1}/reassign"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "shared-agent", "resume": false })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(reassign_running_conflict["code"], "incompatible_task");
}

#[tokio::test]
async fn history_events_include_structured_meta_and_preserve_legacy_records() {
    let rig = Rig::new("history-meta-legacy");
    let worker_id = "3fa85f64-5717-4562-b3fc-2c963f66afa6";
    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({
                "expectedRevision": 0,
                "department": {
                    "name": "Editorial",
                    "leadId": worker_id,
                    "resourceMode": "dedicated",
                    "firstOrder": { "title": "Draft release notes" }
                }
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let dept_id = created["department"]["id"].as_str().unwrap().to_owned();
    let ord1 = created["department"]["queue"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut rev = created["revision"].as_u64().unwrap();

    let (_, started) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord1}/start"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev })),
        )
        .await;
    rev = started["revision"].as_u64().unwrap();
    let (_, done) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord1}/complete"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "result": "Done" })),
        )
        .await;
    rev = done["revision"].as_u64().unwrap();
    let (_, added) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "order": { "title": "Review copy" } })),
        )
        .await;
    let ord2 = added["order"]["id"].as_str().unwrap().to_owned();
    rev = added["revision"].as_u64().unwrap();
    let (_, lead) = rig
        .call(
            Method::PUT,
            &format!("/{dept_id}"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "patch": { "leadId": "mira" } })),
        )
        .await;
    rev = lead["revision"].as_u64().unwrap();
    let (_, lost) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/workstation"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "state": "lost" })),
        )
        .await;
    rev = lost["revision"].as_u64().unwrap();
    let (_, rest) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/workstation"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "state": "active" })),
        )
        .await;
    rev = rest["revision"].as_u64().unwrap();
    let (st, reassigned) = rig
        .call(
            Method::POST,
            &format!("/{dept_id}/orders/{ord2}/reassign"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "assigneeId": "mira", "resume": false })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let rev = reassigned["revision"].as_u64().unwrap();
    let history = reassigned["department"]["history"].as_array().unwrap();
    assert_eq!(history.len(), 9);
    assert_eq!(
        history[0]["meta"],
        json!({ "departmentName": "Editorial", "memberId": worker_id })
    );
    assert_eq!(
        history[1]["meta"],
        json!({ "orderTitle": "Draft release notes" })
    );
    assert_eq!(
        history[2]["meta"],
        json!({
            "orderTitle": "Draft release notes",
            "memberId": worker_id,
            "resourceMode": "dedicated"
        })
    );
    assert_eq!(
        history[3]["meta"],
        json!({ "orderTitle": "Draft release notes" })
    );
    assert_eq!(history[4]["meta"], json!({ "orderTitle": "Review copy" }));
    assert_eq!(
        history[5]["meta"],
        json!({ "fromMemberId": worker_id, "toMemberId": "mira" })
    );
    assert_eq!(history[6]["meta"], json!({ "count": 1 }));
    assert!(history[7].get("meta").is_none());
    assert_eq!(
        history[8]["meta"],
        json!({
            "orderTitle": "Review copy",
            "fromMemberId": worker_id,
            "toMemberId": "mira"
        })
    );

    // Legacy store without `meta` loads cleanly and keeps old events after a new mutation.
    let legacy_store = Store::new(rig.dir.clone(), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    let legacy_json = json!({
        "revision": 2,
        "nextSeq": 2,
        "departments": [{
            "id": "dept-legacy",
            "name": "Legacy",
            "purpose": "Old",
            "leadId": worker_id,
            "resourceMode": "shared",
            "workstationState": "active",
            "permissions": { "canExecute": true, "canAssign": true, "allowExternal": false, "scopes": [] },
            "queue": [],
            "history": [{
                "id": "ev-legacy-1",
                "kind": "created",
                "actor": "captain",
                "at": 1000,
                "detail": format!("Создан отдел «Legacy» (ответственный: {worker_id})")
            }],
            "createdAt": 1000,
            "updatedAt": 1000
        }]
    });
    legacy_store.write_json(STORE_PATH, &legacy_json).unwrap();

    let (st, loaded) = rig.call(Method::GET, "/", Some(owner_access()), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        loaded["departments"][0]["history"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (st, updated) = rig
        .call(
            Method::PUT,
            "/dept-legacy",
            Some(owner_access()),
            Some(json!({ "expectedRevision": 2, "patch": { "leadId": "mira" } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let hist = updated["department"]["history"].as_array().unwrap();
    assert_eq!(hist.len(), 2);
    assert_eq!(hist[0]["id"], "ev-legacy-1");
    assert!(hist[0].get("meta").is_none());
    assert_eq!(
        hist[1]["meta"],
        json!({ "fromMemberId": worker_id, "toMemberId": "mira" })
    );
    let _ = rev;
}

// ── Repositories of a department (F55→F07, V2 department-repositories.test.ts) ─────────────

async fn new_department(rig: &Rig, name: &str, rev: u64) -> (String, u64) {
    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "department": { "name": name } })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    (
        created["department"]["id"].as_str().unwrap().to_owned(),
        created["revision"].as_u64().unwrap(),
    )
}

async fn add_repo(rig: &Rig, dept: &str, rev: u64, repository: Value) -> (StatusCode, Value) {
    rig.call(
        Method::POST,
        &format!("/{dept}/repositories"),
        Some(owner_access()),
        Some(json!({ "expectedRevision": rev, "repository": repository })),
    )
    .await
}

#[tokio::test]
async fn a_base_branch_with_a_lock_ending_segment_is_refused_like_any_other_bad_name() {
    let rig = Rig::new("repos-lock-branch");
    let (dev, rev) = new_department(&rig, "Разработка", 0).await;
    let (st, res) = add_repo(
        &rig,
        &dev,
        rev,
        json!({ "url": "https://github.com/acme/app.git", "branch": "a.lock/b" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{res}");
    assert!(
        res.to_string()
            .contains("repo_invalid: use a plain branch name"),
        "{res}"
    );
}

#[tokio::test]
async fn a_department_keeps_several_repositories_each_in_its_own_folder_and_no_secret() {
    let rig = Rig::new("repos-list");
    let (dev, rev) = new_department(&rig, "Разработка", 0).await;
    let (st, added) = add_repo(
        &rig,
        &dev,
        rev,
        json!({ "url": "https://github.com/acme/shop.git", "name": "Магазин" }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{added}");
    let repo = &added["repository"];
    assert_eq!(repo["url"], "https://github.com/acme/shop.git");
    assert_eq!(repo["branch"], "main");
    assert_eq!(repo["folder"], "shop");
    assert_eq!(repo["name"], "Магазин");
    assert!(repo["id"].as_str().unwrap().starts_with("repo-"));
    let rev = added["revision"].as_u64().unwrap();

    // A second site of the same department, named after its address and on its own base branch.
    let (st, second) = add_repo(
        &rig,
        &dev,
        rev,
        json!({ "url": "https://gitlab.com/acme/landing", "branch": "release/2" }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{second}");
    assert_eq!(second["repository"]["name"], "landing");
    assert_eq!(second["repository"]["branch"], "release/2");
    let rev = second["revision"].as_u64().unwrap();

    // The same folder under another address, in any case, is refused and adds nothing.
    for url in [
        "https://github.com/other/shop.git",
        "https://github.com/other/Shop",
    ] {
        let (st, clash) = add_repo(&rig, &dev, rev, json!({ "url": url })).await;
        assert_eq!(st, StatusCode::CONFLICT, "{url}");
        assert_eq!(clash["code"], "repo_folder_taken", "{url}");
    }
    // The same repository under another spelling is one repository.
    let (st, again) = add_repo(
        &rig,
        &dev,
        rev,
        json!({ "url": "https://GitHub.com/acme/shop/" }),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(again["code"], "repo_duplicate");

    // Another department keeps a repository with that folder in folders of its own.
    let (mkt, rev) = new_department(&rig, "Маркетинг", rev).await;
    let (st, other) = add_repo(
        &rig,
        &mkt,
        rev,
        json!({ "url": "https://github.com/other/shop.git" }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{other}");
    let rev = other["revision"].as_u64().unwrap();

    // No credentials: not in the address, not as a field; wrong addresses and branches are refused.
    for (body, why) in [
        (json!({ "url": "http://github.com/acme/app.git" }), "http"),
        (
            json!({ "url": "https://user:secret@github.com/acme/app.git" }),
            "credentials",
        ),
        (
            json!({ "url": "https://github.com/acme/app.git?x=1" }),
            "query",
        ),
        (json!({ "url": "https://github.com/" }), "no folder"),
        (
            json!({ "url": "https://github.com/acme/app.git", "token": "ghp_1111" }),
            "token",
        ),
        (
            json!({ "url": "https://github.com/acme/app.git", "branch": "../main" }),
            "branch dots",
        ),
        (
            json!({ "url": "https://github.com/acme/app.git", "branch": "-x" }),
            "branch dash",
        ),
        (
            json!({ "url": "https://github.com/acme/app.git", "branch": "a b" }),
            "branch space",
        ),
        (
            json!({ "url": "https://github.com/acme/app.git", "branch": "HEAD" }),
            "branch head",
        ),
    ] {
        let (st, res) = add_repo(&rig, &dev, rev, body).await;
        assert!(
            st == StatusCode::BAD_REQUEST || st == StatusCode::UNPROCESSABLE_ENTITY,
            "{why}: {st} {res}"
        );
        assert!(!res.to_string().contains("secret"), "{why}");
    }

    // Everyone signed in reads the list; the history tells what was added.
    let (st, state) = rig
        .call(Method::GET, "/", Some(member_access()), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    let dev_state = state["departments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == dev.as_str())
        .unwrap();
    let folders: Vec<&str> = dev_state["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["folder"].as_str().unwrap())
        .collect();
    assert_eq!(folders, ["shop", "landing"]);
    assert!(
        dev_state["history"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "repository_added")
    );
    assert!(!state.to_string().contains("ghp_"));
}

#[tokio::test]
async fn only_the_owner_changes_repositories_and_a_repository_keeps_its_address() {
    let rig = Rig::new("repos-rights");
    let (dev, rev) = new_department(&rig, "Разработка", 0).await;
    let (st, denied) = rig
        .call(
            Method::POST,
            &format!("/{dev}/repositories"),
            Some(member_access()),
            Some(json!({ "expectedRevision": rev, "repository": { "url": "https://github.com/acme/app.git" } })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{denied}");
    let (st, added) = add_repo(
        &rig,
        &dev,
        rev,
        json!({ "url": "https://github.com/acme/app.git" }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let rev = added["revision"].as_u64().unwrap();
    let repo = added["repository"]["id"].as_str().unwrap().to_owned();

    // Name and base branch change; the address is the repository itself and does not.
    let (st, changed) = rig
        .call(
            Method::PUT,
            &format!("/{dev}/repositories/{repo}"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "patch": { "name": "Приложение", "branch": "develop" } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{changed}");
    assert_eq!(changed["repository"]["name"], "Приложение");
    assert_eq!(changed["repository"]["branch"], "develop");
    assert_eq!(
        changed["repository"]["url"],
        "https://github.com/acme/app.git"
    );
    let rev = changed["revision"].as_u64().unwrap();
    let (st, _) = rig
        .call(
            Method::PUT,
            &format!("/{dev}/repositories/{repo}"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "patch": { "url": "https://github.com/acme/x.git" } })),
        )
        .await;
    assert!(st == StatusCode::BAD_REQUEST || st == StatusCode::UNPROCESSABLE_ENTITY);

    // A stale revision changes nothing; the member may not remove; the owner removes it.
    let (st, _) = rig
        .call(
            Method::DELETE,
            &format!("/{dev}/repositories/{repo}?expectedRevision={}", rev - 1),
            Some(owner_access()),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (st, _) = rig
        .call(
            Method::DELETE,
            &format!("/{dev}/repositories/{repo}?expectedRevision={rev}"),
            Some(member_access()),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, removed) = rig
        .call(
            Method::DELETE,
            &format!("/{dev}/repositories/{repo}?expectedRevision={rev}"),
            Some(owner_access()),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{removed}");
    assert_eq!(removed["department"]["repositories"], json!([]));
    let kinds: Vec<&str> = removed["department"]["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.ends_with(&[
        "repository_added",
        "repository_changed",
        "repository_removed"
    ]));
    let (st, _) = rig
        .call(
            Method::DELETE,
            &format!(
                "/{dev}/repositories/{repo}?expectedRevision={}",
                removed["revision"]
            ),
            Some(owner_access()),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_department_written_before_repositories_reads_with_none() {
    let rig = Rig::new("repos-legacy");
    let store = Store::new(rig.dir.clone(), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    store
        .write_json(
            STORE_PATH,
            &json!({ "revision": 3, "nextSeq": 1, "departments": [{
                "id": "dept-1", "name": "Старый", "purpose": "", "createdAt": 1, "updatedAt": 1
            }] }),
        )
        .unwrap();
    let (st, state) = rig
        .call(Method::GET, "/", Some(member_access()), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(state["departments"][0]["repositories"], json!([]));
    assert_eq!(state["departments"][0]["agentIds"], json!([]));
    assert_eq!(state["departments"][0]["personIds"], json!([]));
    assert_eq!(
        read_roster(&rig, &Value::Null),
        json!([{ "id": "dept-1", "name": "Старый", "agentIds": [], "personIds": [] }])
    );
}

#[tokio::test]
async fn a_task_may_be_given_only_a_repository_its_department_keeps() {
    let rig = Rig::new("repos-allowed");
    let (dev, rev) = new_department(&rig, "Разработка", 0).await;
    let (mkt, rev) = new_department(&rig, "Маркетинг", rev).await;
    let (_, added) = add_repo(
        &rig,
        &dev,
        rev,
        json!({ "url": "https://github.com/acme/shop.git", "branch": "develop" }),
    )
    .await;
    let repo = added["repository"]["id"].as_str().unwrap().to_owned();
    let rev = added["revision"].as_u64().unwrap();
    let read = || {
        let store = Store::new(rig.dir.clone(), DEFAULT_QUOTA_BYTES)
            .for_slice(SLICE_ID)
            .unwrap();
        load_store(&store).ok().unwrap()
    };

    let allowed = repository_answer(&read(), &dev, &repo);
    assert_eq!(allowed["outcome"], "allowed");
    assert_eq!(allowed["departmentName"], "Разработка");
    assert_eq!(
        allowed["repository"],
        json!({ "id": repo, "name": "shop", "url": "https://github.com/acme/shop.git", "branch": "develop", "folder": "shop" })
    );
    // Another department's task may not take it; an unknown department is named as such.
    assert_eq!(
        repository_answer(&read(), &mkt, &repo),
        json!({ "outcome": "refused", "reason": "not_allowed" })
    );
    assert_eq!(
        repository_answer(&read(), "dept-x", &repo),
        json!({ "outcome": "refused", "reason": "unknown_department" })
    );

    // Once removed from the department, it is no longer allowed.
    let (st, _) = rig
        .call(
            Method::DELETE,
            &format!("/{dev}/repositories/{repo}?expectedRevision={rev}"),
            Some(owner_access()),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        repository_answer(&read(), &dev, &repo)["outcome"],
        "refused"
    );
}

// ── Roster of a department (D1): agents and people of its group ───────────────────────────────

fn crew_with_lead_agent() -> Value {
    json!({ "members": [
        { "id": "lead-agent", "name": "Mira", "role": "Lead", "kind": "agent" },
        { "id": "lead-person", "name": "Ann", "role": "Lead", "kind": "human" }
    ] })
}

fn read_roster(rig: &Rig, crew: &Value) -> Value {
    let store = Store::new(rig.dir.clone(), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    roster_answer(&load_store(&store).ok().unwrap(), crew)
}

#[tokio::test]
async fn a_department_keeps_its_agents_and_people_and_the_roster_shows_only_them() {
    let rig = Rig::new("roster");
    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({ "expectedRevision": 0, "department": {
                "name": "Разработка", "purpose": "секретное назначение", "leadId": "lead-agent",
                "agentIds": ["a1", " a2 ", "a1"], "personIds": ["p1"]
            } })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    let dept = &created["department"];
    assert_eq!(
        dept["agentIds"],
        json!(["a1", "a2"]),
        "trimmed, without repeats"
    );
    assert_eq!(dept["personIds"], json!(["p1"]));
    let kinds: Vec<&str> = dept["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["created", "members_changed"]);
    assert_eq!(dept["history"][1]["meta"]["count"], 3);
    let dev = dept["id"].as_str().unwrap().to_owned();
    let (mkt, rev) = new_department(&rig, "Маркетинг", created["revision"].as_u64().unwrap()).await;

    // The lead, when an agent, is always in the group; a person lead is only the lead.
    let roster = read_roster(&rig, &crew_with_lead_agent());
    assert_eq!(
        roster,
        json!([
            { "id": dev, "name": "Разработка", "leadId": "lead-agent", "agentIds": ["a1", "a2", "lead-agent"], "personIds": ["p1"] },
            { "id": mkt, "name": "Маркетинг", "agentIds": [], "personIds": [] }
        ])
    );
    for private in [
        "секретное",
        "history",
        "queue",
        "permissions",
        "repositories",
        "Mira",
    ] {
        assert!(!roster.to_string().contains(private), "{private}");
    }

    // Changing the roster is recorded; the same roster again records nothing.
    let (st, changed) = rig
        .call(
            Method::PUT,
            &format!("/{dev}"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "patch": { "agentIds": ["a2"], "personIds": ["p1", "p2"] } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{changed}");
    let history = changed["department"]["history"].as_array().unwrap();
    assert_eq!(history.last().unwrap()["kind"], "members_changed");
    assert_eq!(history.last().unwrap()["meta"]["count"], 3);
    let rev = changed["revision"].as_u64().unwrap();
    let (st, same) = rig
        .call(
            Method::PUT,
            &format!("/{dev}"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "patch": { "agentIds": ["a2"] } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        same["department"]["history"].as_array().unwrap().len(),
        history.len()
    );
    assert_eq!(
        read_roster(&rig, &Value::Null)[0]["agentIds"],
        json!(["a2"]),
        "without crew the lead is not guessed an agent"
    );
}

#[tokio::test]
async fn a_roster_has_at_most_150_valid_ids_and_only_the_owner_changes_it() {
    let rig = Rig::new("roster-limits");
    let (dev, rev) = new_department(&rig, "Разработка", 0).await;
    let many: Vec<String> = (0..151).map(|i| format!("a{i}")).collect();
    let full: Vec<String> = (0..150).map(|i| format!("a{i}")).collect();
    for (patch, why) in [
        (json!({ "agentIds": many }), "151 agents"),
        (json!({ "personIds": many }), "151 people"),
        (json!({ "agentIds": ["a b"] }), "space"),
        (json!({ "personIds": ["../x"] }), "path"),
        (json!({ "agentIds": [""] }), "empty"),
    ] {
        let (st, _) = rig
            .call(
                Method::PUT,
                &format!("/{dev}"),
                Some(owner_access()),
                Some(json!({ "expectedRevision": rev, "patch": patch })),
            )
            .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{why}");
    }
    let (st, _) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "department": { "name": "Много", "agentIds": many } })),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // 150 repeated ids are 150 ids.
    let mut repeated = full.clone();
    repeated.extend(full.iter().cloned());
    let (st, ok) = rig
        .call(
            Method::PUT,
            &format!("/{dev}"),
            Some(owner_access()),
            Some(json!({ "expectedRevision": rev, "patch": { "agentIds": repeated } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{ok}");
    assert_eq!(ok["department"]["agentIds"].as_array().unwrap().len(), 150);
    let rev = ok["revision"].as_u64().unwrap();

    for (method, uri, body) in [
        (
            Method::PUT,
            format!("/{dev}"),
            json!({ "expectedRevision": rev, "patch": { "personIds": ["me"] } }),
        ),
        (
            Method::POST,
            "/".to_owned(),
            json!({ "expectedRevision": rev, "department": { "name": "Свой", "personIds": ["me"] } }),
        ),
    ] {
        let (st, _) = rig
            .call(method, &uri, Some(member_access()), Some(body))
            .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }
    assert_eq!(read_roster(&rig, &Value::Null)[0]["personIds"], json!([]));
}

#[test]
fn the_roster_is_refused_to_a_principal_without_an_id() {
    let nobody = Principal {
        id: " ".into(),
        name: String::new(),
        email: String::new(),
        owner: true,
    };
    let answer = super::super::operations::handle(&nobody, "roster", json!({}));
    assert!(matches!(
        answer,
        Err(app_platform::operations::OperationError::Forbidden)
    ));
}

#[tokio::test]
async fn conversations_are_the_groups_in_roster_order_with_only_id_and_name() {
    let rig = Rig::new("conversations");
    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({ "expectedRevision": 0, "department": {
                "name": "Разработка", "purpose": "секретное назначение", "leadId": "lead-agent",
                "agentIds": ["a1"], "personIds": ["p1"]
            } })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    let dev = created["department"]["id"].as_str().unwrap().to_owned();
    let (mkt, _) = new_department(&rig, "Маркетинг", created["revision"].as_u64().unwrap()).await;
    let store = Store::new(rig.dir.clone(), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    let answer = conversations_answer(&load_store(&store).ok().unwrap());
    assert_eq!(
        answer,
        json!([
            [format!("group:{dev}"), "Разработка"],
            [format!("group:{mkt}"), "Маркетинг"]
        ])
    );
    let roster: Vec<String> = read_roster(&rig, &crew_with_lead_agent())
        .as_array()
        .unwrap()
        .iter()
        .map(|d| format!("group:{}", d["id"].as_str().unwrap()))
        .collect();
    let ids: Vec<&str> = answer
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c[0].as_str())
        .collect();
    assert_eq!(ids, roster, "the order of roster");
    let text = answer.to_string();
    for private in [
        "a1",
        "p1",
        "lead-agent",
        "секретное",
        "agentIds",
        "personIds",
        "leadId",
    ] {
        assert!(!text.contains(private), "{private}");
    }
}

#[test]
fn conversations_are_refused_to_a_principal_without_an_id() {
    let nobody = Principal {
        id: " ".into(),
        name: String::new(),
        email: String::new(),
        owner: true,
    };
    let answer = super::super::operations::handle(&nobody, "conversations", json!({}));
    assert!(matches!(
        answer,
        Err(app_platform::operations::OperationError::Forbidden)
    ));
}

#[path = "check_tests.rs"]
mod check_tests;

#[path = "ensure_tests.rs"]
mod ensure_tests;
