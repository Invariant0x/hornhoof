//! Integration tests for shared/project-tools (F88).
use super::*;
use app_core::access::{Access, Principal};
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request},
};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tower::ServiceExt;

struct Rig {
    /// The rig's data folder: the store's root, removed with the rig.
    data: Arc<super::super::TempDir>,
    paused: Arc<AtomicBool>,
    deps: Deps,
}

impl Rig {
    fn new(tag: &str) -> Self {
        let data = Arc::new(
            super::super::resources()
                .temp(&format!("project-tools-{tag}"))
                .unwrap(),
        );
        let store_dir = data.path().to_path_buf();
        let own = data.clone();
        let paused = Arc::new(AtomicBool::new(false));
        let clock = Arc::new(AtomicU64::new(1_700_000_000_000));
        let p = paused.clone();
        let deps = Deps {
            store: Arc::new(move || {
                Store::new(store_dir.clone(), 4 * 1024 * 1024).for_slice(SLICE_ID)
            }),
            // Each rig is its own store with its own lock, as production's one store has one.
            lock: Arc::new(Mutex::new(())),
            clock: Arc::new(move || clock.fetch_add(1000, Ordering::SeqCst)),
            paused: Arc::new(move || p.load(Ordering::SeqCst)),
            // The store writes the modules as `project-tools/…` of its root: that is the slice's own folder.
            modules: Arc::new(move || own.sub_create("project-tools", 0o700)),
            runner: Arc::new(|source, input| {
                Box::pin(async move {
                    app_platform::work::module_runner::execute(&source, &input).await
                })
            }),
        };
        Self { data, paused, deps }
    }

    fn with_runner(mut self, runner: RunnerFn) -> Self {
        self.deps.runner = runner;
        self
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
                    }]
                }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let rows_json = tr["trial"]["rows"].to_string();
    assert!(rows_json.contains("Публичный итог"));
    assert!(!rows_json.contains("Секретное название задачи"));
    assert!(!rows_json.contains("secret-owner"));
    rev = tr["revision"].as_u64().unwrap();

    // P1-3: CompletionRate excludes cancelled and aggregates ALL 25 tasks without truncating at 20.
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
                "spec": { "metric": "completion_rate" }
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

    // Active v1 rejects re-trial and preserves lastTrial.
    let (st, active_err) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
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
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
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
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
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

#[tokio::test]
async fn activate_active_version_returns_conflict_without_mutating_history() {
    let rig = Rig::new("double-activate");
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
                "purpose": "Проверка повторной активации",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "Проверить статус",
                "spec": { "metric": "status_counts" }
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let id = created["tool"]["id"].as_str().unwrap().to_owned();
    let mut rev = created["revision"].as_u64().unwrap();

    let (st, tr1) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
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
    let history_len = act1["tool"]["history"].as_array().unwrap().len();
    let activated_at = act1["tool"]["versions"][0]["activatedAt"].clone();

    // Activating an already active version must return 409 already_active without bumping revision or history.
    let (st, dup) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(dup["code"], "already_active");

    let (_, state) = rig.call(Method::GET, "/", None, owner).await;
    assert_eq!(state["revision"].as_u64().unwrap(), rev);
    assert_eq!(
        state["tools"][0]["history"].as_array().unwrap().len(),
        history_len
    );
    assert_eq!(
        state["tools"][0]["versions"][0]["activatedAt"],
        activated_at
    );
}

#[tokio::test]
async fn control_characters_are_rejected_in_tool_and_rejection_text_fields() {
    let rig = Rig::new("control-chars");
    let owner = make_access("captain", true);
    let base = json!({
        "expectedRevision": 0,
        "name": "Инструмент",
        "kind": "tool",
        "initiator": "captain",
        "purpose": "Описание",
        "inputs": ["tasks"],
        "permissions": ["read:tasks"],
        "verificationHint": "Проверка",
        "spec": { "metric": "status_counts" }
    });

    for field in ["name", "purpose", "verificationHint"] {
        let mut bad = base.clone();
        bad[field] = json!("Плохой\u{0007}текст");
        let (st, res) = rig.call(Method::POST, "/", Some(bad), owner.clone()).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "field={field}");
        assert_eq!(res["code"], "invalid_input", "field={field}");
    }

    // Single-line name also rejects newline and tab.
    for ch in ["\n", "\r", "\t"] {
        let mut bad = base.clone();
        bad["name"] = json!(format!("Строка1{ch}Строка2"));
        let (st, _) = rig.call(Method::POST, "/", Some(bad), owner.clone()).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    }

    // Multi-line purpose and verificationHint accept normal newlines/tabs.
    let mut valid = base.clone();
    valid["purpose"] = json!("Строка 1\n\tСтрока 2");
    valid["verificationHint"] = json!("Шаг 1\nШаг 2");
    let (st, created) = rig
        .call(Method::POST, "/", Some(valid), owner.clone())
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let id = created["tool"]["id"].as_str().unwrap().to_owned();
    let rev = created["revision"].as_u64().unwrap();

    // Rejection reason with disallowed control character fails with 422 without rejecting version.
    let (st, bad_rej) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/reject"),
            Some(json!({ "expectedRevision": rev, "reason": "Отказ\u{0000}1" })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad_rej["code"], "invalid_input");

    let (_, state) = rig.call(Method::GET, "/", None, owner).await;
    assert_eq!(state["tools"][0]["versions"][0]["status"], "draft");
}

fn ok_runner(result: Value) -> RunnerFn {
    Arc::new(move |_src, _input| {
        let out = result.clone();
        Box::pin(async move { Ok(out) })
    })
}

async fn create_js_tool(
    rig: &Rig,
    owner: Access,
    name: &str,
    inputs: Value,
    permissions: Value,
    source: &str,
) -> (String, u64) {
    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": name,
                "kind": "dashboard",
                "initiator": "captain",
                "purpose": "JS module test",
                "inputs": inputs,
                "permissions": permissions,
                "verificationHint": "Check output",
                "source": source
            })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    (
        created["tool"]["id"].as_str().unwrap().to_owned(),
        created["revision"].as_u64().unwrap(),
    )
}

#[tokio::test]
async fn js_module_artifact_storage_source_compare_and_orphan_cleanup() {
    let rig = Rig::new("js-artifacts").with_runner(ok_runner(json!({
        "summary": "Live summary",
        "rows": [{ "label": "Tasks", "value": 2 }]
    })));
    let owner = make_access("captain", true);
    let member = make_access("viewer", false);
    let v1_src = "return { summary: 'v1', rows: [{ label: 'count', value: input.tasks.length }] };";
    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "Custom Dashboard",
                "kind": "dashboard",
                "initiator": "captain",
                "purpose": "Track tasks in JS",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "render:summary"],
                "verificationHint": "Check live summary",
                "source": v1_src
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let id = created["tool"]["id"].as_str().unwrap().to_owned();
    let mut rev = created["revision"].as_u64().unwrap();
    let v1_file = created["tool"]["versions"][0]["sourceFile"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(v1_file, format!("project-tools/{id}/v1.json"));
    assert_eq!(created["tool"]["versions"][0]["consentRequired"], false);

    // Local member can read stored module source via GET /{id}/versions/1/source.
    let (st, src_res) = rig
        .call(
            Method::GET,
            &format!("/{id}/versions/1/source"),
            None,
            member.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(src_res["source"], v1_src);

    // Propose v2 with updated JS source and compare v1 vs v2.
    let v2_src = "return { summary: 'v2', rows: [{ label: 'updated', value: 10 }] };";
    let (st, p2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Updated JS",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "render:summary"],
                "verificationHint": "Compare v1 and v2",
                "source": v2_src
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    rev = p2["revision"].as_u64().unwrap();

    let (st, diff) = rig
        .call(
            Method::GET,
            &format!("/{id}/compare?from=1&to=2"),
            None,
            member,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(diff["sourceChanged"], true);

    // Orphan file inside project-tools/ is cleaned up deterministically.
    let (orphan_dir, orphan_file) = (
        "project-tools/orphan-tool",
        "project-tools/orphan-tool/v99.json",
    );
    rig.data.create_dir_all(orphan_dir, 0o700).unwrap();
    rig.data.write(orphan_file, b"{}", 0o600).unwrap();
    let storage = (rig.deps.store)().unwrap();
    let data = load_store(&storage).unwrap();
    let removed = cleanup_orphan_modules(&(rig.deps.modules)().unwrap(), &data);
    assert_eq!(removed, 1);
    assert!(!rig.data.exists(orphan_file));
    assert!(!rig.data.exists(orphan_dir));
    let _ = rev;
}

#[tokio::test]
async fn js_module_limits_web_read_consent_and_request_id_dedup() {
    let rig = Rig::new("js-limits-consent").with_runner(ok_runner(json!({ "ok": true })));
    let owner = make_access("captain", true);

    // Source > 64 KiB rejected.
    let huge = "a".repeat(64 * 1024 + 1);
    let (st, _) = rig
        .call(
            Method::POST,
            "/",
            Some(json!({
                "expectedRevision": 0,
                "name": "Huge",
                "kind": "tool",
                "initiator": "captain",
                "purpose": "Too big",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "Check",
                "source": huge
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);

    // Captain JS module with web:read needs no extra consent checkbox and deduplicates requestId.
    let payload = json!({
        "expectedRevision": 0,
        "name": "Web Digest",
        "kind": "dashboard",
        "initiator": "captain",
        "purpose": "Read public page",
        "inputs": ["tasks"],
        "permissions": ["read:tasks", "web:read"],
        "verificationHint": "Check summary",
        "source": "return { summary: 'ok', rows: [] };",
        "requestId": "req-abc-1"
    });
    let (st, c1) = rig
        .call(Method::POST, "/", Some(payload.clone()), owner.clone())
        .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(c1["tool"]["versions"][0]["consentRequired"], false);
    let id = c1["tool"]["id"].as_str().unwrap().to_owned();
    let mut rev = c1["revision"].as_u64().unwrap();

    // Retry with same requestId returns existing tool without duplicating or bumping revision.
    let (st, c_dup) = rig
        .call(Method::POST, "/", Some(payload), owner.clone())
        .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(c_dup["revision"].as_u64().unwrap(), rev);
    assert_eq!(c_dup["tool"]["id"], id);

    // Trial + activate without consentGranted succeeds for captain standard + web:read module.
    let (_, tr) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    rev = tr["revision"].as_u64().unwrap();
    let (st, act) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = act["revision"].as_u64().unwrap();

    // Extra permission (export:local-report) or officer initiator MUST require consent.
    let (st, p2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Export file",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "export:local-report"],
                "verificationHint": "Check export",
                "source": "return { summary: 'exp', rows: [] };"
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(p2["tool"]["versions"][1]["consentRequired"], true);
    rev = p2["revision"].as_u64().unwrap();

    let (st, p3) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "officer",
                "purpose": "Officer idea",
                "inputs": ["tasks"],
                "permissions": ["read:tasks", "web:read"],
                "verificationHint": "Check idea",
                "source": "return { summary: 'idea', rows: [] };"
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(p3["tool"]["versions"][2]["consentRequired"], true);
    rev = p3["revision"].as_u64().unwrap();

    // Disable revokes permissions -> re-activating captain v1 now requires fresh consent.
    let (_, dis) = rig
        .call(
            Method::POST,
            &format!("/{id}/disable"),
            Some(json!({ "expectedRevision": rev })),
            owner.clone(),
        )
        .await;
    assert_eq!(dis["tool"]["versions"][0]["consentRequired"], true);
    rev = dis["revision"].as_u64().unwrap();

    let (st, blocked) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(blocked["code"], "consent_required");

    // Filtered input > 512 KiB (yet within 600 KiB HTTP body limit) rejected with 422 before runner call.
    let big_tasks: Vec<Value> = (0..1020)
        .map(|i| json!({ "title": format!("t{i}-{}", "x".repeat(500)), "status": "pending", "owners": [] }))
        .collect();
    let (st, big_res) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/trial"),
            Some(json!({
                "expectedRevision": rev,
                "snapshot": { "goalTitle": "Big", "subgoals": [], "tasks": big_tasks }
            })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(big_res["code"], "invalid_input");
}

#[tokio::test]
async fn a_large_project_does_not_stop_a_module_that_reads_none_of_it() {
    let rig = Rig::new("js-large-project").with_runner(ok_runner(json!({ "summary": "ok" })));
    let owner = make_access("captain", true);
    let (id, rev) = create_js_tool(
        &rig,
        owner.clone(),
        "Web",
        json!(["web"]),
        json!(["web:read"]),
        "return 1;",
    )
    .await;
    let tasks =
        vec![json!({ "title": "t", "status": "done", "resultText": "x".repeat(700 * 1024) })];
    let (st, tried) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": { "tasks": tasks } })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{tried}");
    assert_eq!(tried["trial"]["passed"], true);
}

#[tokio::test]
async fn real_module_runner_executes_js_persists_across_reopen_and_preserves_last_good() {
    let owner = make_access("captain", true);
    let member = make_access("viewer", false);
    let rig = Rig::new("real-runner");
    let src = "const done = input.tasks.filter(t => t.status === 'done').length; return { summary: 'Done ' + done, rows: [{ label: 'done', value: done }, { label: 'total', value: input.tasks.length }] };";
    let (id, mut rev) = create_js_tool(
        &rig,
        owner.clone(),
        "Real JS Counter",
        json!(["tasks"]),
        json!(["read:tasks"]),
        src,
    )
    .await;

    // Trial executes real QuickJS subprocess via app_platform::work::module_runner::execute.
    let (st, tr) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(tr["trial"]["passed"], true);
    assert_eq!(tr["trial"]["summary"], "Done 1");
    assert_eq!(tr["trial"]["rows"][0]["value"], "1");
    assert_eq!(tr["trial"]["rows"][1]["value"], "2");
    rev = tr["revision"].as_u64().unwrap();

    let (st, act) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = act["revision"].as_u64().unwrap();
    let good = act["tool"]["lastGoodResult"].clone();

    // Arbitrary JSON module returns empty server summary (localized by UI, no hardcoded Russian).
    let (id2, rev2) = {
        let rig2 = Rig::new("real-runner-raw");
        let (st, c2) = rig2
            .call(
                Method::POST,
                "/",
                Some(json!({
                    "expectedRevision": 0,
                    "name": "Raw Array",
                    "kind": "tool",
                    "initiator": "captain",
                    "purpose": "Arbitrary JSON",
                    "inputs": ["results"],
                    "permissions": ["read:results"],
                    "verificationHint": "Check rawOutput",
                    "source": "return input.results.map(x => x.toUpperCase());"
                })),
                owner.clone(),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED);
        let id2 = c2["tool"]["id"].as_str().unwrap().to_owned();
        let rev2 = c2["revision"].as_u64().unwrap();
        let (st, tr2) = rig2
            .call(
                Method::POST,
                &format!("/{id2}/versions/1/trial"),
                Some(json!({ "expectedRevision": rev2, "snapshot": sample_snapshot() })),
                owner.clone(),
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(tr2["trial"]["summary"], "");
        assert_eq!(tr2["trial"]["rawOutput"], json!(["ГОТОВ ЧЕРНОВИК"]));
        (id2, tr2["revision"].as_u64().unwrap())
    };
    let _ = (id2, rev2);

    // Reopen with a brand-new Deps instance pointing at the same store directory.
    let reopen_dir = rig.data.path().to_path_buf();
    let reopened_deps = Deps {
        store: Arc::new(move || {
            Store::new(reopen_dir.clone(), 4 * 1024 * 1024).for_slice(SLICE_ID)
        }),
        // The same store directory, so the same lock.
        lock: rig.deps.lock.clone(),
        modules: rig.deps.modules.clone(),
        ..Deps::production()
    };
    let reopen_app = routes(reopened_deps).layer(Extension(member));
    let req = Request::builder()
        .method(Method::GET)
        .uri(format!("/{id}/versions/1/source"))
        .body(Body::empty())
        .unwrap();
    let res = reopen_app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(res.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(body["source"], src);

    // Propose & activate a failing v2 -> active run error preserves lastGoodResult.
    let (st, p2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Crash on run",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "Check error preservation",
                "source": "if (input.tasks.length > 0) throw new Error('boom'); return { summary: 'ok', rows: [] };"
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    rev = p2["revision"].as_u64().unwrap();
    let (st, tr_empty) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": { "goalTitle": "", "subgoals": [], "tasks": [] } })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = tr_empty["revision"].as_u64().unwrap();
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
    let v2_good = act2["tool"]["lastGoodResult"].clone();
    let (st, boom) = rig
        .call(
            Method::POST,
            &format!("/{id}/run"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(boom["code"], "module_run_failed");
    assert_eq!(boom["tool"]["lastGoodResult"], v2_good);
    assert!(
        boom["tool"]["lastRunError"]
            .as_str()
            .unwrap()
            .contains("boom")
    );
    let _ = good;
}

#[tokio::test]
async fn lock_free_runner_post_checks_pause_revision_preserves_last_good() {
    let owner = make_access("captain", true);
    let lock_was_free = Arc::new(AtomicBool::new(false));
    let fail_next = Arc::new(AtomicBool::new(false));
    let huge_out = Arc::new(AtomicBool::new(false));
    let pause_during = Arc::new(AtomicBool::new(false));
    let lf = lock_was_free.clone();
    let fn_flag = fail_next.clone();
    let ho_flag = huge_out.clone();
    let rig = Rig::new("lock-free");
    // The lock of this rig's store: other tests' stores have their own and cannot make it look held.
    let store_lock = rig.deps.lock.clone();
    let paused_ref = rig.paused.clone();
    let pd_flag = pause_during.clone();
    let rig = rig.with_runner(Arc::new(move |_src, input| {
        let lf = lf.clone();
        let store_lock = store_lock.clone();
        let fn_flag = fn_flag.clone();
        let ho_flag = ho_flag.clone();
        let pd_flag = pd_flag.clone();
        let paused_ref = paused_ref.clone();
        Box::pin(async move {
            // Confirm the store lock is NOT held while the runner executes.
            if let Ok(_g) = store_lock.try_lock() {
                lf.store(true, Ordering::SeqCst);
            }
            if pd_flag.load(Ordering::SeqCst) {
                paused_ref.store(true, Ordering::SeqCst);
            }
            if fn_flag.load(Ordering::SeqCst) {
                return Err("Module crashed".into());
            }
            if ho_flag.load(Ordering::SeqCst) {
                return Ok(json!({ "summary": "huge", "blob": "x".repeat(130 * 1024) }));
            }
            Ok(json!({ "summary": "Fresh live output", "inputKeys": input.as_object().unwrap().keys().collect::<Vec<_>>() }))
        })
    }));

    let (id, mut rev) = create_js_tool(
        &rig,
        owner.clone(),
        "Live Module",
        json!(["results"]),
        json!(["read:results"]),
        "return input;",
    )
    .await;

    let (st, tr) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        lock_was_free.load(Ordering::SeqCst),
        "the store lock must not be held during runner execution"
    );
    // Only anonymized results allowed (no tasks/owners/subgoal/goalTitle keys).
    assert_eq!(tr["trial"]["rawOutput"]["inputKeys"], json!(["results"]));
    rev = tr["revision"].as_u64().unwrap();

    let (st, act) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    rev = act["revision"].as_u64().unwrap();
    let good_result = act["tool"]["lastGoodResult"].clone();

    // Pause triggered mid-execution -> 503 paused without mutating state.
    pause_during.store(true, Ordering::SeqCst);
    let (st, paused_res) = rig
        .call(
            Method::POST,
            &format!("/{id}/run"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(paused_res["code"], "paused");
    pause_during.store(false, Ordering::SeqCst);
    rig.paused.store(false, Ordering::SeqCst);

    // Runner crash preserves lastGoodResult and records lastRunError.
    fail_next.store(true, Ordering::SeqCst);
    let (st, failed) = rig
        .call(
            Method::POST,
            &format!("/{id}/run"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(failed["code"], "module_run_failed");
    assert_eq!(failed["tool"]["lastGoodResult"], good_result);
    assert_eq!(failed["tool"]["lastRunError"], "Module crashed");
    rev = failed["revision"].as_u64().unwrap();
    fail_next.store(false, Ordering::SeqCst);

    // Output > 128 KiB preserves lastGoodResult and records error.
    huge_out.store(true, Ordering::SeqCst);
    let (st, big) = rig
        .call(
            Method::POST,
            &format!("/{id}/run"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(big["code"], "module_run_failed");
    assert_eq!(big["tool"]["lastGoodResult"], good_result);
    assert!(
        big["tool"]["lastRunError"]
            .as_str()
            .unwrap()
            .contains("128 KiB")
    );
}

#[tokio::test]
async fn rich_and_arbitrary_json_outputs_and_legacy_manifest_compatibility() {
    let rig = Rig::new("outputs-legacy");
    let owner = make_access("captain", true);
    let storage = (rig.deps.store)().unwrap();
    let legacy = json!({
        "revision": 3,
        "nextSeq": 3,
        "tools": [{
            "id": "legacy-tool",
            "name": "Legacy",
            "kind": "dashboard",
            "activeVersion": 1,
            "grantedPermissions": ["read:tasks"],
            "versions": [{
                "version": 1,
                "createdAt": 1,
                "createdBy": "captain",
                "initiator": "captain",
                "purpose": "Old format",
                "inputs": ["tasks"],
                "permissions": ["read:tasks"],
                "verificationHint": "Check",
                "spec": { "metric": "status_counts", "filterStatus": "done", "limit": 5 },
                "status": "active",
                "consentRequired": false,
                "addedPermissions": [],
                "activatedAt": 2,
                "sourceFile": "project-tools/legacy-tool/v1.json",
                "lastTrial": {
                    "passed": true, "checkedAt": 2, "summary": "old", "rows": [],
                    "usedSources": ["tasks"], "blockedSources": [], "totalTasks": 3
                }
            }],
            "history": [],
            "createdAt": 1,
            "updatedAt": 2
        }]
    });
    storage.write_json(STORE_PATH, &legacy).unwrap();
    let artifact = json!({
        "toolId": "legacy-tool", "version": 1, "source": "return 1;", "sha256": "a", "savedAt": 1
    });
    storage
        .write_json("project-tools/legacy-tool/v1.json", &artifact)
        .unwrap();

    let (st, loaded) = rig.call(Method::GET, "/", None, owner.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(loaded["tools"][0]["id"], "legacy-tool");
    let (st, code) = rig
        .call(Method::GET, "/legacy-tool/versions/1/source", None, owner)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(code["source"], "return 1;");

    let rich = module::output_to_trial_report(
        json!({ "summary": "All green", "rows": [{ "label": "Score", "value": 98 }] }),
        vec!["tasks".into()],
        100,
    )
    .unwrap();
    assert_eq!(rich.summary, "All green");
    assert_eq!(rich.rows[0].label, "Score");
    assert_eq!(rich.rows[0].value, "98");
    assert!(rich.raw_output.is_none(), "its rows are what is shown");

    let arbitrary =
        module::output_to_trial_report(json!([1, 2, 3]), vec!["results".into()], 101).unwrap();
    assert_eq!(arbitrary.summary, "");
    assert_eq!(arbitrary.raw_output, Some(json!([1, 2, 3])));

    // Row objects using `title` instead of `label` are preserved cleanly.
    let titled = module::output_to_trial_report(
        json!({ "summary": "ok", "rows": [{ "title": "Время чтения", "value": "80 мин" }] }),
        vec!["web".into()],
        102,
    )
    .unwrap();
    assert_eq!(titled.rows.len(), 1);
    assert_eq!(titled.rows[0].label, "Время чтения");
    assert_eq!(titled.rows[0].value, "80 мин");
}

#[tokio::test]
async fn web_only_js_module_auto_grants_web_read_exposes_web_helpers_and_isolates_failed_v2() {
    let owner = make_access("captain", true);
    let rig = Rig::new("web-only-js");
    // inputs: [] and permissions without web:read -> server adds web:read automatically.
    let (id, mut rev) = create_js_tool(
        &rig,
        owner.clone(),
        "Время чтения",
        json!([]),
        json!(["render:summary"]),
        "const url = 'https://www.rfc-editor.org/rfc/rfc8259.json'; const page_count = 16; return { summary: 'ok', rows: [{ title: 'Время чтения', value: (page_count * 5) + ' мин' }, { label: 'webJson', value: typeof web.json }, { label: 'webText', value: typeof web.text }, { label: 'url', value: url }] };",
    )
    .await;

    let (st, state) = rig.call(Method::GET, "/", None, owner.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        state["tools"][0]["versions"][0]["permissions"],
        json!(["render:summary", "web:read"])
    );
    assert_eq!(state["tools"][0]["versions"][0]["inputs"], json!([]));

    let (st, tr1) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(tr1["trial"]["passed"], true);
    assert_eq!(tr1["trial"]["rows"][0]["label"], "Время чтения");
    assert_eq!(tr1["trial"]["rows"][0]["value"], "80 мин");
    assert_eq!(tr1["trial"]["rows"][1]["value"], "function");
    assert_eq!(tr1["trial"]["rows"][2]["value"], "function");
    rev = tr1["revision"].as_u64().unwrap();

    let (st, act1) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let v1_good = act1["tool"]["lastGoodResult"].clone();
    rev = act1["revision"].as_u64().unwrap();

    // v2 with inputs: ["web"] and broken JS fails trial, leaving active v1 and lastGoodResult untouched.
    let (st, p2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Broken update",
                "inputs": ["web"],
                "permissions": ["render:summary"],
                "verificationHint": "Fix error",
                "source": "return {{{ invalid syntax"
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
    assert_eq!(tr2["trial"]["passed"], false);
    assert_eq!(tr2["tool"]["activeVersion"], 1);
    assert_eq!(tr2["tool"]["lastGoodResult"], v1_good);
    rev = tr2["revision"].as_u64().unwrap();

    // A version whose last trial failed is not activated.
    let (st, refused) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": true })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(refused["code"], "trial_failed");

    // v3 fixes the code, passes trial, and activates cleanly.
    let (st, p3) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Fixed update",
                "inputs": ["web"],
                "permissions": ["web:read", "render:summary"],
                "verificationHint": "Verify v3",
                "source": "return { summary: 'fixed', rows: [{ label: 'pages', value: 16 }] };"
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    rev = p3["revision"].as_u64().unwrap();
    let (st, tr3) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/3/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(tr3["trial"]["passed"], true);
    assert_eq!(tr3["trial"]["usedSources"], json!(["web"]));
    rev = tr3["revision"].as_u64().unwrap();
    let (st, act3) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/3/activate"),
            Some(json!({ "expectedRevision": rev, "consentGranted": false })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(act3["tool"]["activeVersion"], 3);
    assert_eq!(act3["tool"]["lastGoodResult"]["summary"], "fixed");
}

#[tokio::test]
async fn js_module_does_not_receive_task_subgoal_without_read_subgoals() {
    let rig = Rig::new("subgoal-gate");
    let owner = make_access("captain", true);
    let (id, rev) = create_js_tool(
        &rig,
        owner.clone(),
        "Task View",
        json!(["tasks"]),
        json!(["read:tasks"]),
        "return { summary: 'ok', rows: [], tasks: input.tasks };",
    )
    .await;

    let (st, tr) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(tr["trial"]["passed"], true);
    assert_eq!(tr["trial"]["rawOutput"]["tasks"][0]["title"], "Черновик");
    assert!(
        tr["trial"]["rawOutput"]["tasks"][0]
            .get("subgoal")
            .is_none(),
        "task.subgoal must not leak without read:subgoals"
    );
    let rev = tr["revision"].as_u64().unwrap();

    // Granting subgoals + read:subgoals exposes task.subgoal.
    let (st, p2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions"),
            Some(json!({
                "expectedRevision": rev,
                "initiator": "captain",
                "purpose": "Include subgoals",
                "inputs": ["tasks", "subgoals"],
                "permissions": ["read:tasks", "read:subgoals"],
                "verificationHint": "Check task.subgoal",
                "source": "return { summary: 'ok', rows: [], tasks: input.tasks };"
            })),
            owner.clone(),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let rev = p2["revision"].as_u64().unwrap();
    let (st, tr2) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/trial"),
            Some(json!({ "expectedRevision": rev, "snapshot": sample_snapshot() })),
            owner,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(tr2["trial"]["passed"], true);
    assert_eq!(
        tr2["trial"]["rawOutput"]["tasks"][0]["subgoal"],
        "Подготовка"
    );
}
