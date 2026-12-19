//! Integration tests for workspace/project-tools (F88).
use super::*;
use app_core::access::{Access, Principal};
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request},
};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use tower::ServiceExt;

struct Rig {
    dir: PathBuf,
    paused: Arc<AtomicBool>,
    deps: Deps,
}

impl Rig {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "hornhoof-project-tools-{tag}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store_dir = dir.clone();
        let paused = Arc::new(AtomicBool::new(false));
        let clock = Arc::new(AtomicU64::new(1_700_000_000_000));
        let p = paused.clone();
        let deps = Deps {
            store: Arc::new(move || {
                Store::new(store_dir.clone(), 4 * 1024 * 1024).for_slice(SLICE_ID)
            }),
            clock: Arc::new(move || clock.fetch_add(1000, Ordering::SeqCst)),
            paused: Arc::new(move || p.load(Ordering::SeqCst)),
        };
        Self { dir, paused, deps }
    }

    async fn call(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        access: Access,
    ) -> (StatusCode, Value) {
        let app = routes(self.deps.clone()).layer(Extension(access));
        let mut req = Request::builder().method(method).uri(uri);
        let payload = match body {
            Some(v) => {
                req = req.header("content-type", "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let res = app.oneshot(req.body(payload).unwrap()).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
        let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, parsed)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn make_access(id: &str, owner: bool) -> Access {
    Access {
        user: Some(Principal {
            id: id.into(),
            name: id.into(),
            email: format!("{id}@example.test"),
            owner,
        }),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

fn sample_snapshot() -> Value {
    json!({
        "goalTitle": "Собрать документацию выпуска",
        "subgoals": ["Подготовка", "Публикация"],
        "tasks": [
            { "title": "Черновик", "status": "done", "owners": ["mira"], "subgoal": "Подготовка", "resultText": "Готов черновик" },
            { "title": "Ревью", "status": "blocked", "owners": ["oleg"], "subgoal": "Публикация" }
        ]
    })
}

#[tokio::test]
async fn clean_project_starts_empty_and_requires_trial_and_consent_before_activation() {
    let rig = Rig::new("lifecycle");
    let owner = make_access("captain", true);

    // Clean project has zero foreign extensions.
    let (st, initial) = rig.call(Method::GET, "/", None, owner.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(initial["tools"].as_array().unwrap().len(), 0);

    // Officer initiative creates draft v1.
    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "Контроль прогресса",
                "kind": "dashboard",
                "initiator": "officer",
                "purpose": "Показать процент выполнения задач по цели",
                "inputs": ["goals", "tasks"],
                "permissions": ["read:goals", "read:tasks", "render:summary"],
                "verificationHint": "Сравнить процент с числом закрытых задач",
                "spec": { "metric": "completion_rate" }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let id = created["tool"]["id"].as_str().unwrap().to_owned();
    let mut rev = created["revision"].as_u64().unwrap();
    assert!(created["tool"]["activeVersion"].is_null());

    // Activating without running sandbox trial fails.
    let (st, err) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(err["code"], "trial_required");

    // Run deterministic sandbox trial on allowed project data.
    let (st, trial) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(trial["trial"]["passed"], true);
    assert!(trial["trial"]["summary"].as_str().unwrap().contains("50%"));
    rev = trial["revision"].as_u64().unwrap();

    // Activating without explicit consent fails (consent_required).
    let (st, need_consent) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(need_consent["code"], "consent_required");

    // Activating with explicit consent promotes v1 to Active.
    let (st, active) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(active["tool"]["activeVersion"], 1);
    assert_eq!(active["tool"]["versions"][0]["status"], "active");
}

#[tokio::test]
async fn compare_reject_disable_rollback_and_captain_same_permissions_flow() {
    let rig = Rig::new("versions");
    let owner = make_access("captain", true);

    let (_, created) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "Сводка задач",
                "kind": "tool",
                "initiator": "captain",
                "purpose": "Подсчёт статусов задач",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "render:summary"],
                "verificationHint": "Сверить суммы по статусам",
                "spec": { "metric": "status_counts" }
            })),
            owner.clone(),
        )
        .await;
    let id = created["tool"]["id"].as_str().unwrap().to_owned();
    let mut rev = created["revision"].as_u64().unwrap();

    let (_, t1) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    rev = t1["revision"].as_u64().unwrap();
    let (_, a1) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner.clone(),
        )
        .await;
    rev = a1["revision"].as_u64().unwrap();

    // Direct captain request within ALREADY granted permissions does NOT require repeated consent!
    let (st, v2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Фильтр заблокированных задач",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "render:summary"],
                "verificationHint": "Показать только blocked",
                "spec": { "metric": "blocked_items" }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(v2["tool"]["versions"][1]["consentRequired"], false);
    rev = v2["revision"].as_u64().unwrap();

    // Compare v1 vs v2.
    let (st, diff) = rig
        .call(
            Method::GET,
            &format!("/{id}/compare?from=1&to=2"),
            None,
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(diff["specChanged"], true);
    assert_eq!(diff["addedPermissions"].as_array().unwrap().len(), 0);

    // Trial and activate v2 with consentGranted=false succeeds because captain stayed in granted permissions.
    let (_, t2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    rev = t2["revision"].as_u64().unwrap();
    let (st, a2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(a2["tool"]["activeVersion"], 2);
    rev = a2["revision"].as_u64().unwrap();

    // Propose v3 with NEW permission (read:results) -> requires consent; rejecting v3 leaves active v2 intact.
    let (_, v3) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Дайджест результатов",
                "inputs": ["tasks", "results"],
                "permissions": ["read:tasks", "read:results", "render:summary"],
                "verificationHint": "Проверить фрагменты результатов",
                "spec": { "metric": "result_digest" }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(v3["tool"]["versions"][2]["consentRequired"], true);
    rev = v3["revision"].as_u64().unwrap();

    let (st, rej) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/3/reject"),
            Some(json!({ "expectedRevision": rev, "reason": "Не требуется сейчас" })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rej["tool"]["activeVersion"], 2);
    assert_eq!(rej["tool"]["versions"][2]["status"], "rejected");
    rev = rej["revision"].as_u64().unwrap();

    // Rollback from v2 back to v1 preserves history and reactivates v1.
    let (st, rb) = rig
        .call(
            Method::POST,
            &format!("/{id}/rollback"),
            Some(json!({ "expectedRevision": rev, "targetVersion": 1 })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rb["tool"]["activeVersion"], 1);
    assert_eq!(rb["tool"]["versions"][1]["status"], "rolled_back");
    rev = rb["revision"].as_u64().unwrap();

    // Disable active tool without losing versions or history.
    let (st, dis) = rig
        .call(
            Method::POST,
            &format!("/{id}/disable"),
            Some(json!({ "expectedRevision": rev })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert!(dis["tool"]["activeVersion"].is_null());
    assert!(dis["tool"]["history"].as_array().unwrap().len() >= 6);
}

#[tokio::test]
async fn sandbox_blocks_secrets_other_projects_non_owner_pause_and_stale_revision() {
    let rig = Rig::new("sandbox-guards");
    let owner = make_access("captain", true);
    let member = make_access("member-1", false);

    // Non-owner cannot create tools (403).
    let (st, _) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "Чужой",
                "kind": "tool",
                "initiator": "captain",
                "purpose": "Попытка участника",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "Проверка",
                "spec": { "metric": "status_counts" }
            })),
            member,
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Secrets / vault / other projects / shell / network are rejected with 422 sandbox_violation.
    for bad_perm in [
        "read:secrets",
        "vault:all",
        "other_project:tasks",
        "shell:exec",
        "network:fetch",
    ] {
        let (st, err) = rig
            .call(
                Method::POST,
                "/",
                Some(json!({
                    "expectedRevision": 0,
                    "name": "Опасный",
                    "kind": "extension",
                    "initiator": "officer",
                    "purpose": "Проверка границ песочницы",
                    "inputs": ["tasks"],
                    "permissions": [bad_perm],
                    "verificationHint": "Не должен пройти",
                    "spec": { "metric": "status_counts" }
                })),
                owner.clone(),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::UNPROCESSABLE_ENTITY,
            "expected 422 for {bad_perm}"
        );
        assert_eq!(err["code"], "sandbox_violation");
    }

    // Pause blocks writes with 503 paused.
    rig.paused.store(true, Ordering::SeqCst);
    let (st, paused_res) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "На паузе",
                "kind": "tool",
                "initiator": "captain",
                "purpose": "Проверка паузы",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "Проверка",
                "spec": { "metric": "status_counts" }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(paused_res["code"], "paused");
    rig.paused.store(false, Ordering::SeqCst);

    // Stale expectedRevision fails with 409 revision_conflict.
    let (st, cas) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 99,
                "name": "Конфликт",
                "kind": "tool",
                "initiator": "captain",
                "purpose": "Проверка CAS",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "Проверка",
                "spec": { "metric": "status_counts" }
            })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(cas["code"], "revision_conflict");
}

#[tokio::test]
async fn rollback_blocks_unactivated_or_unconsented_version_and_pause_allows_teardown() {
    let rig = Rig::new("rollback-consent-pause");
    let owner = make_access("captain", true);

    // Create, trial, and activate v1 (captain, read:tasks).
    let (_, c) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "Контроль статуса",
                "kind": "tool",
                "initiator": "captain",
                "purpose": "Статусы задач",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "render:summary"],
                "verificationHint": "Сверить",
                "spec": { "metric": "status_counts" }
            })),
            owner.clone(),
        )
        .await;
    let id = c["tool"]["id"].as_str().unwrap().to_owned();
    let mut rev = c["revision"].as_u64().unwrap();

    let (_, t1) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    rev = t1["revision"].as_u64().unwrap();
    let (_, a1) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner.clone(),
        )
        .await;
    assert!(a1["tool"]["versions"][0]["activatedAt"].as_u64().is_some());
    rev = a1["revision"].as_u64().unwrap();

    // Officer proposes v2 with new permission export:local-report, runs trial, does NOT activate.
    let (_, v2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "officer",
                "purpose": "Экспорт отчёта",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "render:summary", "export:local-report"],
                "verificationHint": "Проверить отчёт",
                "spec": { "metric": "status_counts" }
            })),
            owner.clone(),
        )
        .await;
    rev = v2["revision"].as_u64().unwrap();
    let (_, t2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    rev = t2["revision"].as_u64().unwrap();

    // P0-1: rollback onto never-activated, unconsented v2 MUST fail with 409 invalid_rollback_target.
    let (st, rb_err) = rig
        .call(
            Method::POST,
            &format!("/{id}/rollback"),
            Some(json!({ "expectedRevision": rev, "targetVersion": 2 })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(rb_err["code"], "invalid_rollback_target");

    // Activate v3 (captain, same permissions as v1) so we can verify pause rollback v3 -> v1, then disable revokes all permissions.
    let (_, v3) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Статусы v3",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "render:summary"],
                "verificationHint": "Сверить",
                "spec": { "metric": "completion_rate" }
            })),
            owner.clone(),
        )
        .await;
    rev = v3["revision"].as_u64().unwrap();
    let (_, t3) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/3/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    rev = t3["revision"].as_u64().unwrap();
    let (_, a3) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/3/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    rev = a3["revision"].as_u64().unwrap();

    // P1-2: during pause, activate is blocked with 503 paused, while reject, rollback (v3 -> v1) and disable succeed.
    rig.paused.store(true, Ordering::SeqCst);
    let (st, state_paused) = rig.call(Method::GET, "/", None, owner.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(state_paused["paused"], true);

    let (st, act_paused) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(act_paused["code"], "paused");

    let (st, rej) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/reject"),
            Some(json!({ "expectedRevision": rev, "reason": "На паузе отклонено" })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rej["tool"]["versions"][1]["status"], "rejected");
    rev = rej["revision"].as_u64().unwrap();

    // Rollback onto previously activated & consented v1 remains available during pause.
    let (st, rb_ok) = rig
        .call(
            Method::POST,
            &format!("/{id}/rollback"),
            Some(json!({ "expectedRevision": rev, "targetVersion": 1 })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rb_ok["tool"]["activeVersion"], 1);
    rev = rb_ok["revision"].as_u64().unwrap();

    // Disable succeeds during pause AND revokes granted permissions so rollback cannot silently re-grant them.
    let (st, dis) = rig
        .call(
            Method::POST,
            &format!("/{id}/disable"),
            Some(json!({ "expectedRevision": rev })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert!(dis["tool"]["activeVersion"].is_null());
    assert_eq!(dis["tool"]["grantedPermissions"], json!([]));
    rev = dis["revision"].as_u64().unwrap();

    let (st, rb_after_revoke) = rig
        .call(
            Method::POST,
            &format!("/{id}/rollback"),
            Some(json!({ "expectedRevision": rev, "targetVersion": 1 })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(rb_after_revoke["code"], "invalid_rollback_target");
}

#[tokio::test]
async fn sandbox_enforces_source_isolation_work_item_statuses_and_full_aggregation() {
    let rig = Rig::new("sandbox-isolation-metrics");
    let owner = make_access("captain", true);

    // P1-1: requesting owner_workload with only results/read:results fails 422 sandbox_violation.
    let (st, mismatch) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "Утечка задач",
                "kind": "tool",
                "initiator": "captain",
                "purpose": "Попытка чтения владельцев через results",
                "inputs": ["results"],
                "permissions": ["read:results"],
                "verificationHint": "Не должен пройти",
                "spec": { "metric": "owner_workload" }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(mismatch["code"], "sandbox_violation");

    // P1-1: result_digest with results only MUST NOT leak task titles/owners/statuses.
    let (st, res_tool) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "Только результаты",
                "kind": "tool",
                "initiator": "captain",
                "purpose": "Сводка текстов результатов",
                "inputs": ["results"],
                "permissions": ["read:results"],
                "verificationHint": "Только тексты результатов",
                "spec": { "metric": "result_digest" }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let res_id = res_tool["tool"]["id"].as_str().unwrap().to_owned();
    let mut rev = res_tool["revision"].as_u64().unwrap();

    let (st, tr) = rig
        .call(
            Method::POST,
            &format!("/{res_id}/versions/1/trial"),
            Some(json!({
                "expectedRevision": rev,
                "snapshot": {
                    "goalTitle": "Секретная цель",
                    "subgoals": [],
                    "tasks": [{
                        "title": "Секретное название задачи",
                        "status": "done",
                        "owners": ["secret-owner"],
                        "resultText": "Публичный итог"
                    }],
                    "requestedExtraSources": ["RESULTS", "tasks"]
                }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    // P2-3: "RESULTS" normalized to lowercase matches allowed_inputs, "tasks" is blocked -> passed=false.
    assert_eq!(tr["trial"]["passed"], false);
    assert_eq!(tr["trial"]["blockedSources"], json!(["tasks"]));
    let rows_json = tr["trial"]["rows"].to_string();
    assert!(rows_json.contains("Публичный итог"));
    assert!(!rows_json.contains("Секретное название задачи"));
    assert!(!rows_json.contains("secret-owner"));
    rev = tr["revision"].as_u64().unwrap();

    // Activating a version whose last trial failed (blockedSources) MUST fail with 409 trial_failed.
    let (st, failed_act) = rig
        .call(
            Method::POST,
            &format!("/{res_id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(failed_act["code"], "trial_failed");

    // P1-3: CompletionRate excludes cancelled and aggregates ALL 25 tasks without truncating at 20;
    // filterStatus accepts "handed-off".
    let (st, comp_tool) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": rev,
                "name": "Полный прогресс",
                "kind": "dashboard",
                "initiator": "captain",
                "purpose": "Точный процент выполнения",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "render:summary"],
                "verificationHint": "Проверить по всем задачам",
                "spec": { "metric": "completion_rate", "limit": 5 }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let comp_id = comp_tool["tool"]["id"].as_str().unwrap().to_owned();
    rev = comp_tool["revision"].as_u64().unwrap();

    let mut tasks = Vec::new();
    for i in 0..20 {
        tasks.push(json!({ "title": format!("Pending {i}"), "status": "pending", "owners": [] }));
    }
    for i in 0..5 {
        tasks.push(json!({ "title": format!("Done {i}"), "status": "done", "owners": [] }));
    }
    tasks.push(json!({ "title": "Cancelled", "status": "cancelled", "owners": [] }));

    let (st, comp_trial) = rig
        .call(
            Method::POST,
            &format!("/{comp_id}/versions/1/trial"),
            Some(json!({
                "expectedRevision": rev,
                "snapshot": { "goalTitle": "", "subgoals": [], "tasks": tasks }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    // 5 done out of 25 non-cancelled = 20% (5/25), NOT 0% from taking first 20!
    assert!(
        comp_trial["trial"]["summary"]
            .as_str()
            .unwrap()
            .contains("20% (5/25)")
    );
    assert_eq!(comp_trial["trial"]["totalTasks"], 25);
    rev = comp_trial["revision"].as_u64().unwrap();

    // Filter by "handed-off" is accepted.
    let (st, _) = rig
        .call(
            Method::POST,
            &format!("/{comp_id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Переданные задачи",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "Проверить handed-off",
                "spec": { "metric": "status_counts", "filterStatus": "handed-off" }
            })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
}

#[tokio::test]
async fn rollback_and_disable_revoke_permissions_block_failed_re_rollback_and_isolate_projects() {
    let proj_a = Rig::new("proj-a-revoke");
    let proj_b = Rig::new("proj-b-isolated");
    let owner = make_access("captain", true);

    // Project A: create extension v1 (read:tasks), trial, activate.
    let (_, c) = proj_a
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "Расширение релиза",
                "kind": "extension",
                "initiator": "captain",
                "purpose": "Срез статусов задач",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "Проверить числа по статусам",
                "spec": { "metric": "status_counts" }
            })),
            owner.clone(),
        )
        .await;
    let id = c["tool"]["id"].as_str().unwrap().to_owned();
    let mut rev = c["revision"].as_u64().unwrap();

    // Project B (separate Store) MUST start clean and return 404 for Project A's tool ID.
    let (st, b_state) = proj_b.call(Method::GET, "/", None, owner.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b_state["tools"].as_array().unwrap().len(), 0);
    let (st, b_404) = proj_b
        .call(
            Method::POST,
            &format!("/{id}/disable"),
            Some(json!({ "expectedRevision": 0 })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(b_404["code"], "not_found");

    // Activate v1 in Project A.
    let (_, t1) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    rev = t1["revision"].as_u64().unwrap();
    let (_, a1) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner.clone(),
        )
        .await;
    rev = a1["revision"].as_u64().unwrap();

    // Propose and activate v2 with expanded permission export:local-report.
    let (_, v2) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Экспорт сводки",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "export:local-report"],
                "verificationHint": "Сверить экспорт",
                "spec": { "metric": "status_counts" }
            })),
            owner.clone(),
        )
        .await;
    rev = v2["revision"].as_u64().unwrap();
    let (_, t2) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/versions/2/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    rev = t2["revision"].as_u64().unwrap();
    let (st, a2) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/versions/2/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        a2["tool"]["grantedPermissions"],
        json!(["export:local-report", "read:tasks"])
    );
    rev = a2["revision"].as_u64().unwrap();

    // Rollback v2 -> v1 MUST revoke export:local-report and flip v2.consentRequired back to true.
    let (st, rb1) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/rollback"),
            Some(json!({ "expectedRevision": rev, "targetVersion": 1 })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rb1["tool"]["activeVersion"], 1);
    assert_eq!(rb1["tool"]["grantedPermissions"], json!(["read:tasks"]));
    assert_eq!(rb1["tool"]["versions"][1]["consentRequired"], true);
    rev = rb1["revision"].as_u64().unwrap();

    // Silent rollback back onto revoked v2 MUST fail, and re-activating v2 without consent fails.
    let (st, rb2_err) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/rollback"),
            Some(json!({ "expectedRevision": rev, "targetVersion": 2 })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(rb2_err["code"], "invalid_rollback_target");

    let (st, act2_no_consent) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/versions/2/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(act2_no_consent["code"], "consent_required");

    // Rejecting v2 forbids subsequent trial on rejected v2.
    let (st, rej2) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/versions/2/reject"),
            Some(json!({ "expectedRevision": rev, "reason": "Сбойный экспорт" })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = rej2["revision"].as_u64().unwrap();
    let (st, rej_trial) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/versions/2/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(rej_trial["code"], "version_rejected");

    // Disabling tool clears all grantedPermissions; re-activating v1 requires fresh explicit consent.
    let (st, dis) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/disable"),
            Some(json!({ "expectedRevision": rev })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(dis["tool"]["grantedPermissions"], json!([]));
    assert_eq!(dis["tool"]["versions"][0]["consentRequired"], true);
    rev = dis["revision"].as_u64().unwrap();

    let (st, re_act_denied) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(re_act_denied["code"], "consent_required");

    let (st, re_act_ok) = proj_a
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(re_act_ok["tool"]["activeVersion"], 1);
    assert_eq!(
        re_act_ok["tool"]["grantedPermissions"],
        json!(["read:tasks"])
    );
}

#[tokio::test]
async fn retrial_on_active_rolled_back_or_disabled_version_is_refused_without_overwriting_trial() {
    let rig = Rig::new("immutable-trial");
    let owner = make_access("captain", true);

    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "Сводка",
                "kind": "dashboard",
                "initiator": "captain",
                "purpose": "Проверка неизменяемости пробы",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "Проверить откат",
                "spec": { "metric": "status_counts" }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let id = created["tool"]["id"].as_str().unwrap().to_owned();
    let mut rev = created["revision"].as_u64().unwrap();

    // Draft -> Tested -> Active (v1).
    let (st, tr1) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let original_trial = tr1["trial"].clone();
    assert_eq!(original_trial["passed"], true);
    rev = tr1["revision"].as_u64().unwrap();

    let (st, act1) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = act1["revision"].as_u64().unwrap();

    // Active v1 rejects re-trial (even with blocked extra sources) and preserves lastTrial.
    let mut bad_snapshot = sample_snapshot();
    bad_snapshot["requestedExtraSources"] = json!(["vault"]);
    let (st, active_err) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": bad_snapshot })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(active_err["code"], "version_immutable");

    // Propose, test, and activate v2 -> v1 becomes RolledBack.
    let (st, p2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "v2",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "v2",
                "spec": { "metric": "completion_rate" }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    rev = p2["revision"].as_u64().unwrap();
    let (st, tr2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = tr2["revision"].as_u64().unwrap();
    let (st, act2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = act2["revision"].as_u64().unwrap();

    // RolledBack v1 rejects re-trial and still rolls back cleanly with original passed trial.
    let (st, rb_err) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": bad_snapshot })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(rb_err["code"], "version_immutable");

    let (st, rb_ok) = rig
        .call(
            Method::POST,
            &format!("/{id}/rollback"),
            Some(json!({ "expectedRevision": rev, "targetVersion": 1 })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rb_ok["tool"]["versions"][0]["lastTrial"], original_trial);
    rev = rb_ok["revision"].as_u64().unwrap();

    // Disable tool -> v1 becomes Disabled and rejects re-trial without mutating lastTrial.
    let (st, dis) = rig
        .call(
            Method::POST,
            &format!("/{id}/disable"),
            Some(json!({ "expectedRevision": rev })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = dis["revision"].as_u64().unwrap();
    let (st, dis_err) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": bad_snapshot })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(dis_err["code"], "version_immutable");
    let (_, state) = rig.call(Method::GET, "/", None, owner).await;
    assert_eq!(
        state["tools"][0]["versions"][0]["lastTrial"],
        original_trial
    );
}
