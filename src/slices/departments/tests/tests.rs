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
