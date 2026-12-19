//! Axum HTTP interface for workspace/schedules (universal per-employee timers).
//!
//! Persists plans, deduplication records, and a bounded run journal in
//! `Store::configured()` (`state/schedules.json`). The background scheduling
//! loop is started once by sibling `boot.rs` during real server startup and
//! never spawned in unit tests.

#[path = "model.rs"]
mod model;
#[path = "runner.rs"]
mod runner;

use std::sync::{Arc, OnceLock};

use app_core::access::Access;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(super) use model::WorkerInfo;
use model::{
    CreatePlanInput, IntentInput, JournalEntry, ModelError, PlanView, StaffSummary,
    UpdatePlanInput, apply_schedule_intent, create_task_plan, delete_plan, plan_to_view,
    sync_ops_watch, update_plan, validate_id,
};
pub(super) use runner::WorkerDispatch;
use runner::{Runtime, StoreAccessError};

#[cfg(test)]
const SLICE_ID: &str = "workspace/schedules";
const MAX_BODY: usize = 16 * 1024;
type Failure = (StatusCode, &'static str);

fn shared_runtime() -> &'static Arc<Runtime> {
    static RUNTIME: OnceLock<Arc<Runtime>> = OnceLock::new();
    RUNTIME.get_or_init(|| Arc::new(Runtime::production()))
}

pub(super) fn start_live(dispatcher: Arc<dyn WorkerDispatch>) {
    shared_runtime().start_once(dispatcher);
}

pub(super) fn router() -> Router {
    routes(Arc::clone(shared_runtime()))
}

fn routes(runtime: Arc<Runtime>) -> Router {
    Router::new()
        .route("/", get(list_schedules).post(create_schedule))
        .route("/intent", post(propose_intent))
        .route("/{id}", patch(patch_schedule).delete(remove_schedule))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::map_response(no_store))
        .with_state(runtime)
}

async fn no_store(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
}

fn fail((status, message): Failure) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn require_local_owner(access: Option<Extension<Access>>) -> Result<(), Failure> {
    let Some(Extension(access)) = access else {
        return Err((StatusCode::UNAUTHORIZED, "Требуется локальный вход"));
    };
    if access.external {
        return Err((
            StatusCode::FORBIDDEN,
            "Расписания доступны только в локальном интерфейсе",
        ));
    }
    let Some(user) = access.user else {
        return Err((StatusCode::UNAUTHORIZED, "Войдите в проект"));
    };
    if !user.owner {
        return Err((
            StatusCode::FORBIDDEN,
            "Управлять расписаниями может только капитан (владелец)",
        ));
    }
    Ok(())
}

fn map_model_error(err: ModelError) -> Failure {
    match err {
        ModelError::Invalid(msg) => (StatusCode::UNPROCESSABLE_ENTITY, msg),
        ModelError::Forbidden(msg) => (StatusCode::FORBIDDEN, msg),
        ModelError::NotFound(msg) => (StatusCode::NOT_FOUND, msg),
        ModelError::Conflict(msg) => (StatusCode::CONFLICT, msg),
    }
}

fn map_store_error(err: StoreAccessError<ModelError>) -> Failure {
    match err {
        StoreAccessError::Domain(e) => map_model_error(e),
        StoreAccessError::Quota => (
            StatusCode::INSUFFICIENT_STORAGE,
            "Недостаточно места для сохранения расписаний",
        ),
        StoreAccessError::Io => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось обновить хранилище расписаний",
        ),
    }
}

fn load_staff(runtime: &Runtime) -> Result<Vec<WorkerInfo>, Failure> {
    let dispatcher = runtime.dispatcher().ok_or((
        StatusCode::SERVICE_UNAVAILABLE,
        "Исполнитель сотрудников ещё не подключён",
    ))?;
    dispatcher.staff().map_err(|status| match status {
        StatusCode::SERVICE_UNAVAILABLE => (
            StatusCode::SERVICE_UNAVAILABLE,
            "Служба сотрудников временно недоступна",
        ),
        _ => (
            StatusCode::BAD_GATEWAY,
            "Не удалось получить список активных сотрудников",
        ),
    })
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    member_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateRequest {
    agent_id: String,
    order: String,
    request_id: Option<String>,
    minutes: Option<u32>,
    at: Option<String>,
    time_zone: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IntentRequest {
    request_id: String,
    actor_id: String,
    target_agent_id: Option<String>,
    user_instruction: String,
    order: String,
    minutes: Option<u32>,
    at: Option<String>,
    time_zone: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateRequest {
    enabled: Option<bool>,
    order: Option<String>,
    minutes: Option<u32>,
    at: Option<String>,
    time_zone: Option<String>,
    #[serde(default)]
    rebind: bool,
    #[serde(default)]
    clear_hold: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotResponse {
    paused: bool,
    worker_connected: bool,
    can_manage: bool,
    server_now_ms: i64,
    staff: Vec<StaffSummary>,
    plans: Vec<PlanView>,
    journal: Vec<JournalEntry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MutationResponse {
    #[serde(flatten)]
    plan: PlanView,
    deduplicated: bool,
}

async fn list_schedules(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    Query(query): Query<ListQuery>,
) -> Response {
    if let Err(err) = require_local_owner(access) {
        return fail(err);
    }
    let can_manage = true;
    let member_id = match query.member_id.as_deref() {
        Some(raw) => match validate_id(raw, "Некорректный идентификатор сотрудника")
        {
            Ok(id) => Some(id.to_owned()),
            Err(err) => return fail(map_model_error(err)),
        },
        None => None,
    };

    let (staff, worker_connected) = match load_staff(&runtime) {
        Ok(list) => (list, true),
        Err(_) => (Vec::new(), false),
    };
    let now_ms = runtime.now_ms();
    let running = runtime.running_plans();

    let result = runtime.with_store(|data| {
        let dirty = if worker_connected {
            sync_ops_watch(data, &staff, now_ms)
        } else {
            false
        };
        let plans: Vec<PlanView> = data
            .plans
            .iter()
            .filter(|p| member_id.as_deref().is_none_or(|id| p.agent_id == id))
            .map(|p| plan_to_view(p, &staff, running.contains(&p.id)))
            .collect();
        let mut journal: Vec<JournalEntry> = data
            .journal
            .iter()
            .filter(|j| member_id.as_deref().is_none_or(|id| j.agent_id == id))
            .cloned()
            .collect();
        journal.reverse();
        journal.truncate(50);
        Ok::<_, ModelError>(((plans, journal), dirty))
    });

    let (plans, journal) = match result {
        Ok(pair) => pair,
        Err(err) => return fail(map_store_error(err)),
    };

    let staff_summary = staff
        .iter()
        .map(|w| StaffSummary {
            id: w.id.clone(),
            name: w.name.clone(),
            role: w.role.clone(),
            has_ops_watch: w.has_ops_watch_skill(),
        })
        .collect();

    Json(SnapshotResponse {
        paused: runtime.is_paused(),
        worker_connected,
        can_manage,
        server_now_ms: now_ms,
        staff: staff_summary,
        plans,
        journal,
    })
    .into_response()
}

async fn create_schedule(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(err) = require_local_owner(access) {
        return fail(err);
    }
    let req: CreateRequest = match serde_json::from_slice(&body) {
        Ok(parsed) => parsed,
        Err(_) => {
            return fail((
                StatusCode::UNPROCESSABLE_ENTITY,
                "Некорректные параметры расписания",
            ));
        }
    };
    let staff = match load_staff(&runtime) {
        Ok(list) => list,
        Err(err) => return fail(err),
    };
    let now_ms = runtime.now_ms();
    let running = runtime.running_plans();

    let result = runtime.with_store(|data| {
        let (plan, deduplicated) = create_task_plan(
            data,
            &staff,
            CreatePlanInput {
                agent_id: req.agent_id,
                order: req.order,
                request_id: req.request_id,
                minutes: req.minutes,
                at: req.at,
                time_zone: req.time_zone,
                created_by_actor: None,
            },
            now_ms,
        )?;
        Ok::<_, ModelError>((
            (
                plan_to_view(&plan, &staff, running.contains(&plan.id)),
                deduplicated,
            ),
            !deduplicated,
        ))
    });

    match result {
        Ok((plan, deduplicated)) => {
            let status = if deduplicated {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            (status, Json(MutationResponse { plan, deduplicated })).into_response()
        }
        Err(err) => fail(map_store_error(err)),
    }
}

async fn propose_intent(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(err) = require_local_owner(access) {
        return fail(err);
    }
    let req: IntentRequest = match serde_json::from_slice(&body) {
        Ok(parsed) => parsed,
        Err(_) => {
            return fail((
                StatusCode::UNPROCESSABLE_ENTITY,
                "Некорректная структура намерения расписания",
            ));
        }
    };
    let staff = match load_staff(&runtime) {
        Ok(list) => list,
        Err(err) => return fail(err),
    };
    let now_ms = runtime.now_ms();
    let running = runtime.running_plans();

    let result = runtime.with_store(|data| {
        let (plan, deduplicated) = apply_schedule_intent(
            data,
            &staff,
            IntentInput {
                request_id: req.request_id,
                actor_id: req.actor_id,
                target_agent_id: req.target_agent_id,
                user_instruction: req.user_instruction,
                order: req.order,
                minutes: req.minutes,
                at: req.at,
                time_zone: req.time_zone,
            },
            now_ms,
        )?;
        Ok::<_, ModelError>((
            (
                plan_to_view(&plan, &staff, running.contains(&plan.id)),
                deduplicated,
            ),
            !deduplicated,
        ))
    });

    match result {
        Ok((plan, deduplicated)) => {
            let status = if deduplicated {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            (status, Json(MutationResponse { plan, deduplicated })).into_response()
        }
        Err(err) => fail(map_store_error(err)),
    }
}

async fn patch_schedule(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(err) = require_local_owner(access) {
        return fail(err);
    }
    let req: UpdateRequest = match serde_json::from_slice(&body) {
        Ok(parsed) => parsed,
        Err(_) => {
            return fail((
                StatusCode::UNPROCESSABLE_ENTITY,
                "Некорректные параметры обновления расписания",
            ));
        }
    };
    let staff = load_staff(&runtime).unwrap_or_default();
    let now_ms = runtime.now_ms();
    let running = runtime.running_plans();

    let result = runtime.with_store(|data| {
        let updated = update_plan(
            data,
            &staff,
            &id,
            UpdatePlanInput {
                enabled: req.enabled,
                order: req.order,
                minutes: req.minutes,
                at: req.at,
                time_zone: req.time_zone,
                rebind: req.rebind,
                clear_hold: req.clear_hold,
            },
            now_ms,
        )?;
        Ok::<_, ModelError>((
            plan_to_view(&updated, &staff, running.contains(&updated.id)),
            true,
        ))
    });

    match result {
        Ok(plan) => Json(plan).into_response(),
        Err(err) => fail(map_store_error(err)),
    }
}

async fn remove_schedule(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
) -> Response {
    if let Err(err) = require_local_owner(access) {
        return fail(err);
    }
    let result = runtime.with_store(|data| {
        delete_plan(data, &id)?;
        Ok::<_, ModelError>(((), true))
    });

    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => fail(map_store_error(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        future::Future,
        path::PathBuf,
        pin::Pin,
        sync::{
            Mutex,
            atomic::{AtomicI64, AtomicU64, Ordering},
        },
    };

    use app_core::{
        access::Principal,
        activity::{Source, State as ActivityState},
    };
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::Value;
    use tokio::sync::Notify;
    use tower::ServiceExt;

    use app_platform::storage::Store;
    use model::{
        ActiveRun, HoldReason, MAX_JOURNAL_ENTRIES, PlanKind, RunOutcome, ScheduleSpec,
        next_due_after, sanitize_summary,
    };
    use runner::{PauseGate, STORE_PATH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "hornhoof-schedules-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct FakePause(AtomicU64, AtomicI64);

    impl FakePause {
        fn new(paused: bool) -> Self {
            Self(
                AtomicU64::new(if paused { 1 } else { 0 }),
                AtomicI64::new(i64::MIN),
            )
        }

        fn set_last_resumed(&self, ms: i64) {
            self.1.store(ms, Ordering::Release);
        }

        fn set(&self, paused: bool) -> u64 {
            let mut cur = self.0.load(Ordering::Acquire);
            loop {
                if ((cur & 1) != 0) == paused {
                    return cur;
                }
                let next = cur.wrapping_add(1);
                match self
                    .0
                    .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                {
                    Ok(_) => return next,
                    Err(actual) => cur = actual,
                }
            }
        }
    }

    impl PauseGate for FakePause {
        fn is_paused(&self) -> bool {
            (self.0.load(Ordering::Acquire) & 1) != 0
        }

        fn epoch(&self) -> u64 {
            self.0.load(Ordering::Acquire)
        }

        fn paused_since(&self, generation: u64) -> bool {
            let cur = self.0.load(Ordering::Acquire);
            (cur & 1) != 0 || cur != generation
        }

        // Requires the new default method PauseGate::last_resumed_at_ms in runner.rs.
        fn last_resumed_at_ms(&self) -> Option<i64> {
            let ms = self.1.load(Ordering::Acquire);
            if ms == i64::MIN { None } else { Some(ms) }
        }
    }

    struct FakeClock(AtomicI64);

    impl FakeClock {
        fn new(ms: i64) -> Self {
            Self(AtomicI64::new(ms))
        }

        fn now(&self) -> i64 {
            self.0.load(Ordering::Acquire)
        }

        fn set(&self, ms: i64) {
            self.0.store(ms, Ordering::Release);
        }

        fn advance_ms(&self, delta: i64) {
            self.0.fetch_add(delta, Ordering::AcqRel);
        }
    }

    type AskCall = (String, String, String);
    type InspectCall = (String, String);

    struct MockDispatch {
        staff: Mutex<Result<Vec<WorkerInfo>, StatusCode>>,
        ask_results: Mutex<VecDeque<Result<String, StatusCode>>>,
        inspect_results: Mutex<VecDeque<Result<Value, StatusCode>>>,
        ask_calls: Mutex<Vec<AskCall>>,
        inspect_calls: Mutex<Vec<InspectCall>>,
        gate_entered: Arc<Notify>,
        gate_release: Arc<Notify>,
        block_ask: std::sync::atomic::AtomicBool,
    }

    impl MockDispatch {
        fn new(workers: Vec<WorkerInfo>) -> Self {
            Self {
                staff: Mutex::new(Ok(workers)),
                ask_results: Mutex::new(VecDeque::new()),
                inspect_results: Mutex::new(VecDeque::new()),
                ask_calls: Mutex::new(Vec::new()),
                inspect_calls: Mutex::new(Vec::new()),
                gate_entered: Arc::new(Notify::new()),
                gate_release: Arc::new(Notify::new()),
                block_ask: std::sync::atomic::AtomicBool::new(false),
            }
        }

        fn set_staff(&self, workers: Vec<WorkerInfo>) {
            *self.staff.lock().unwrap() = Ok(workers);
        }

        fn push_ask(&self, result: Result<String, StatusCode>) {
            self.ask_results.lock().unwrap().push_back(result);
        }

        fn push_inspect(&self, result: Result<Value, StatusCode>) {
            self.inspect_results.lock().unwrap().push_back(result);
        }

        fn ask_calls(&self) -> Vec<AskCall> {
            self.ask_calls.lock().unwrap().clone()
        }

        fn inspect_calls(&self) -> Vec<InspectCall> {
            self.inspect_calls.lock().unwrap().clone()
        }
    }

    impl WorkerDispatch for MockDispatch {
        fn staff(&self) -> Result<Vec<WorkerInfo>, StatusCode> {
            self.staff.lock().unwrap().clone()
        }

        fn ask<'a>(
            &'a self,
            agent: &'a str,
            binding: &'a str,
            order: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<String, StatusCode>> + Send + 'a>> {
            self.ask_calls.lock().unwrap().push((
                agent.to_owned(),
                binding.to_owned(),
                order.to_owned(),
            ));
            Box::pin(async move {
                if self.block_ask.load(Ordering::Acquire) {
                    self.gate_entered.notify_one();
                    self.gate_release.notified().await;
                }
                self.ask_results
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or_else(|| Ok("ok".to_owned()))
            })
        }

        fn inspect<'a>(
            &'a self,
            agent: &'a str,
            binding: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<Value, StatusCode>> + Send + 'a>> {
            self.inspect_calls
                .lock()
                .unwrap()
                .push((agent.to_owned(), binding.to_owned()));
            Box::pin(async move {
                self.inspect_results
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or_else(|| Ok(json!({ "status": "ok", "issues": [] })))
            })
        }
    }

    fn worker(id: &str, role: &str, binding: &str, skills: &[&str]) -> WorkerInfo {
        WorkerInfo {
            id: id.to_owned(),
            name: id.to_owned(),
            role: role.to_owned(),
            binding: binding.to_owned(),
            skills: skills.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn owner_access(external: bool, owner: bool) -> Access {
        Access {
            user: Some(Principal {
                id: "u1".to_owned(),
                name: "Captain".to_owned(),
                email: "cap@local".to_owned(),
                owner,
            }),
            external,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    struct Harness {
        _dir: Option<TempDir>,
        store_path: PathBuf,
        clock: Arc<FakeClock>,
        pause: Arc<FakePause>,
        dispatch: Arc<MockDispatch>,
        activities: Arc<Mutex<Vec<(Source, String, ActivityState)>>>,
        runtime: Arc<Runtime>,
        excluded: Arc<Mutex<Vec<String>>>,
    }

    impl Harness {
        fn new_at(
            store_path: PathBuf,
            dir: Option<TempDir>,
            now_ms: i64,
            workers: Vec<WorkerInfo>,
        ) -> Self {
            let clock = Arc::new(FakeClock::new(now_ms));
            let pause = Arc::new(FakePause::new(false));
            let dispatch = Arc::new(MockDispatch::new(workers));
            let activities = Arc::new(Mutex::new(Vec::new()));

            let store_path_clone = store_path.clone();
            let clock_clone = Arc::clone(&clock);
            let activities_clone = Arc::clone(&activities);
            let excluded: Arc<Mutex<Vec<String>>> = Arc::default();
            let excluded_port = Arc::clone(&excluded);

            let runtime = Arc::new(
                Runtime::new(
                    Arc::new(move || {
                        Store::new(store_path_clone.clone(), 10 * 1024 * 1024)
                            .for_slice(SLICE_ID)
                            .unwrap()
                    }),
                    Arc::new(move || clock_clone.now()),
                    Arc::clone(&pause) as Arc<dyn PauseGate>,
                    Arc::new(move |src, subj, st| {
                        activities_clone
                            .lock()
                            .unwrap()
                            .push((src, subj.to_owned(), st));
                    }),
                    Some(Arc::clone(&dispatch) as Arc<dyn WorkerDispatch>),
                )
                .with_excluded(Arc::new(move |id| {
                    excluded_port.lock().unwrap().iter().any(|e| e == id)
                })),
            );

            Self {
                _dir: dir,
                store_path,
                clock,
                pause,
                dispatch,
                activities,
                runtime,
                excluded,
            }
        }

        fn new(label: &str, now_ms: i64, workers: Vec<WorkerInfo>) -> Self {
            let dir = TempDir::new(label);
            let store_path = dir.0.clone();
            Self::new_at(store_path, Some(dir), now_ms, workers)
        }

        /// Simulates a full server restart against the same isolated store
        /// with a fresh in-memory runtime and reset pause epoch.
        fn reopen(&self, now_ms: i64, workers: Vec<WorkerInfo>) -> Self {
            Self::new_at(self.store_path.clone(), None, now_ms, workers)
        }

        fn router(&self) -> Router {
            routes(Arc::clone(&self.runtime))
        }

        fn read_persisted(&self) -> model::SchedulesStore {
            Store::new(self.store_path.clone(), 10 * 1024 * 1024)
                .read_json(STORE_PATH)
                .unwrap()
                .unwrap_or_default()
        }
    }

    async fn send(
        app: Router,
        method: &str,
        uri: &str,
        access: Option<Access>,
        body: Option<Value>,
    ) -> (StatusCode, axum::http::HeaderMap, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        if body.is_some() {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
        }
        let raw_body = body
            .map(|v| Body::from(serde_json::to_vec(&v).unwrap()))
            .unwrap_or_else(Body::empty);
        let mut req = builder.body(raw_body).unwrap();
        if let Some(acc) = access {
            req.extensions_mut().insert(acc);
        }
        let res = app.oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
        let json_val = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        (status, headers, json_val)
    }

    #[tokio::test]
    async fn enforces_auth_headers_and_never_exposes_bindings() {
        let h = Harness::new(
            "auth",
            1_700_000_000_000,
            vec![worker("dev-1", "developer", "sha256-secret-bind-1", &[])],
        );

        let (status, headers, _) = send(h.router(), "GET", "/", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(headers.get(header::CACHE_CONTROL).unwrap(), "no-store");
        assert_eq!(
            headers.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
            "nosniff"
        );

        let (status, _, _) =
            send(h.router(), "GET", "/", Some(owner_access(true, true)), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let (status, _, _) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, false)),
            Some(json!({ "agentId": "dev-1", "order": "Run tests", "minutes": 5 })),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let (status, _, created) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({
                "agentId": "dev-1",
                "order": "Check metrics",
                "requestId": "req-1",
                "minutes": 1
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(created["deduplicated"], false);
        assert!(!created.to_string().contains("sha256-secret-bind-1"));
    }

    #[tokio::test]
    async fn supports_multiple_timers_dedupe_and_daily_iana_timezone() {
        // 2026-06-15T05:00:00Z = 08:00 Europe/Moscow (UTC+3)
        let now_ms = 1_781_500_800_000i64 - 3 * 3600 * 1000;
        let h = Harness::new(
            "multi",
            now_ms,
            vec![worker("dev-1", "developer", "bind-1", &[])],
        );

        let (s1, _, p1) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({
                "agentId": "dev-1",
                "order": "Check inbox",
                "requestId": "req-a",
                "minutes": 1
            })),
        )
        .await;
        assert_eq!(s1, StatusCode::CREATED);

        // Same requestId + same payload -> idempotent 200 OK
        let (s_dup, _, p_dup) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({
                "agentId": "dev-1",
                "order": "Check inbox",
                "requestId": "req-a",
                "minutes": 1
            })),
        )
        .await;
        assert_eq!(s_dup, StatusCode::OK);
        assert_eq!(p_dup["id"], p1["id"]);
        assert_eq!(p_dup["deduplicated"], true);

        // Same requestId + different payload -> 409 CONFLICT
        let (s_conflict, _, _) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({
                "agentId": "dev-1",
                "order": "Different order",
                "requestId": "req-a",
                "minutes": 1
            })),
        )
        .await;
        assert_eq!(s_conflict, StatusCode::CONFLICT);

        // Second custom timer on same agent: daily HH:MM in IANA timezone
        let (s2, _, p2) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({
                "agentId": "dev-1",
                "order": "Morning standup",
                "requestId": "req-b",
                "at": "09:30",
                "timeZone": "Europe/Moscow"
            })),
        )
        .await;
        assert_eq!(s2, StatusCode::CREATED);
        assert_eq!(p2["at"], "09:30");
        assert_eq!(p2["timeZone"], "Europe/Moscow");

        // Invalid interval (<1m) and invalid timezone rejected
        let (s_zero, _, _) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({ "agentId": "dev-1", "order": "x", "minutes": 0 })),
        )
        .await;
        assert_eq!(s_zero, StatusCode::UNPROCESSABLE_ENTITY);

        let (s_tz, _, _) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({ "agentId": "dev-1", "order": "x", "at": "09:00", "timeZone": "Mars/Phobos" })),
        )
        .await;
        assert_eq!(s_tz, StatusCode::UNPROCESSABLE_ENTITY);

        let (_, _, snap) = send(
            h.router(),
            "GET",
            "/?memberId=dev-1",
            Some(owner_access(false, true)),
            None,
        )
        .await;
        assert_eq!(snap["plans"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn daily_schedule_handles_dst_spring_forward_and_fall_back() {
        // US Eastern spring forward: 2026-03-08 02:00 jumps to 03:00.
        // Start at 2026-03-08T06:00:00Z (01:00 EST). Asking for 02:30 America/New_York
        // must land cleanly on the first valid instant (03:00 EDT = 07:00Z).
        let before_gap = chrono::DateTime::parse_from_rfc3339("2026-03-08T06:00:00Z")
            .unwrap()
            .timestamp_millis();
        let spec = ScheduleSpec::Daily {
            at: "02:30".to_owned(),
            time_zone: "America/New_York".to_owned(),
        };
        let next = next_due_after(&spec, before_gap).unwrap();
        let expected = chrono::DateTime::parse_from_rfc3339("2026-03-08T07:00:00Z")
            .unwrap()
            .timestamp_millis();
        assert_eq!(next, expected);

        // US Eastern fall back: 2026-11-01 01:30 happens twice (05:30Z EDT and 06:30Z EST).
        // Must pick earliest occurrence (05:30Z), and after 05:30Z must advance to next day.
        let before_repeat = chrono::DateTime::parse_from_rfc3339("2026-11-01T04:00:00Z")
            .unwrap()
            .timestamp_millis();
        let spec_fb = ScheduleSpec::Daily {
            at: "01:30".to_owned(),
            time_zone: "America/New_York".to_owned(),
        };
        let first = next_due_after(&spec_fb, before_repeat).unwrap();
        assert_eq!(
            first,
            chrono::DateTime::parse_from_rfc3339("2026-11-01T05:30:00Z")
                .unwrap()
                .timestamp_millis()
        );
        let after_first = next_due_after(&spec_fb, first).unwrap();
        assert_eq!(
            after_first,
            chrono::DateTime::parse_from_rfc3339("2026-11-02T06:30:00Z")
                .unwrap()
                .timestamp_millis()
        );
    }

    #[tokio::test]
    async fn enforces_checked_typed_intent_scope_and_user_instruction() {
        let h = Harness::new(
            "intent",
            1_700_000_000_000,
            vec![
                worker("dev-1", "developer", "b-dev", &[]),
                worker("cap-1", "First Officer", "b-cap", &["first-officer"]),
                worker("qa-1", "qa", "b-qa", &[]),
            ],
        );

        // Missing user instruction rejected
        let (s, _, _) = send(
            h.router(),
            "POST",
            "/intent",
            Some(owner_access(false, true)),
            Some(json!({
                "requestId": "i-1",
                "actorId": "dev-1",
                "userInstruction": "   ",
                "order": "Check logs",
                "minutes": 15
            })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

        // Developer scheduling for self -> allowed
        let (s, _, body) = send(
            h.router(),
            "POST",
            "/intent",
            Some(owner_access(false, true)),
            Some(json!({
                "requestId": "i-2",
                "actorId": "dev-1",
                "userInstruction": "Check logs every 15 minutes",
                "order": "Check logs",
                "minutes": 15
            })),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED);
        assert_eq!(body["agentId"], "dev-1");
        assert_eq!(body["createdByActor"], "dev-1");

        // Developer trying to schedule for QA -> 403 Forbidden
        let (s, _, _) = send(
            h.router(),
            "POST",
            "/intent",
            Some(owner_access(false, true)),
            Some(json!({
                "requestId": "i-3",
                "actorId": "dev-1",
                "targetAgentId": "qa-1",
                "userInstruction": "Ask QA to run smoke every hour",
                "order": "Run smoke",
                "minutes": 60
            })),
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN);

        // Authorized First Officer targeting explicitly selected QA -> allowed
        let (s, _, body) = send(
            h.router(),
            "POST",
            "/intent",
            Some(owner_access(false, true)),
            Some(json!({
                "requestId": "i-4",
                "actorId": "cap-1",
                "targetAgentId": "qa-1",
                "userInstruction": "Schedule QA smoke hourly",
                "order": "Run smoke",
                "minutes": 60
            })),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED);
        assert_eq!(body["agentId"], "qa-1");
        assert_eq!(body["createdByActor"], "cap-1");
    }

    #[tokio::test]
    async fn auto_supplies_ops_watch_uses_inspect_and_stops_when_skill_removed_or_overridden() {
        let t0 = 1_700_000_000_000i64;
        let h = Harness::new(
            "ops-watch",
            t0,
            vec![worker("ops-1", "ops", "b-ops", &["ops-task-watch"])],
        );
        h.dispatch
            .push_inspect(Ok(json!({ "status": "ok", "issues": [] })));

        // First tick provisions 10m ops watch; not yet due at t0
        let r0 = h.runtime.tick_once().await;
        assert_eq!(r0.started, 0);
        assert_eq!(h.read_persisted().plans.len(), 1);
        assert_eq!(h.read_persisted().plans[0].kind, PlanKind::OpsWatch);

        // At t0 + 9m -> not due
        h.clock.set(t0 + 9 * 60_000);
        assert_eq!(h.runtime.tick_once().await.started, 0);

        // At t0 + 10m -> fires inspect (NOT ask!)
        h.clock.set(t0 + 10 * 60_000);
        assert_eq!(h.runtime.tick_once().await.started, 1);
        assert_eq!(h.dispatch.inspect_calls().len(), 1);
        assert_eq!(h.dispatch.ask_calls().len(), 0);

        // Remove ops-task-watch skill -> stops automatically
        h.dispatch
            .set_staff(vec![worker("ops-1", "ops", "b-ops", &[])]);
        h.clock.set(t0 + 20 * 60_000);
        assert_eq!(h.runtime.tick_once().await.started, 0);
        let plan = &h.read_persisted().plans[0];
        assert!(!plan.enabled);
        assert_eq!(plan.hold_reason, Some(HoldReason::SkillRemoved));

        // Deleting an ops-watch plan records an override so it is not re-created
        h.dispatch
            .set_staff(vec![worker("ops-1", "ops", "b-ops", &["ops-task-watch"])]);
        let (del_status, _, _) = send(
            h.router(),
            "DELETE",
            "/ops-watch:ops-1",
            Some(owner_access(false, true)),
            None,
        )
        .await;
        assert_eq!(del_status, StatusCode::NO_CONTENT);
        h.clock.set(t0 + 30 * 60_000);
        h.runtime.tick_once().await;
        assert!(h.read_persisted().plans.is_empty());
    }

    #[tokio::test]
    async fn a_restart_during_the_pause_neither_runs_nor_catches_up_missed_runs_after_the_resume() {
        let t0 = 1_700_000_000_000i64;
        let h = Harness::new(
            "pause-restart",
            t0,
            vec![worker("dev-1", "developer", "b-1", &[])],
        );
        let (s, _, _) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({ "agentId": "dev-1", "order": "Ping", "minutes": 5 })),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED);

        h.pause.set(true);
        assert!(h.runtime.tick_once().await.skipped_paused);

        // Hours pass; the server restarts and comes back still paused (pause is restored from disk).
        let later = t0 + 3 * 60 * 60_000;
        let restarted = h.reopen(later, vec![worker("dev-1", "developer", "b-1", &[])]);
        restarted.pause.set(true);
        let paused_tick = restarted.runtime.tick_once().await;
        assert!(paused_tick.skipped_paused);
        assert_eq!(paused_tick.started, 0);
        assert_eq!(restarted.dispatch.ask_calls().len(), 0);

        // Resume: the many missed runs are not replayed.
        restarted.pause.set(false);
        let resumed = restarted.runtime.tick_once().await;
        assert_eq!(resumed.started, 0);
        assert_eq!(restarted.dispatch.ask_calls().len(), 0);

        // The next regular due time works again, exactly once.
        let next_due = restarted.read_persisted().plans[0].next_due_at_ms;
        assert!(next_due > later, "the schedule moved past the pause");
        restarted.clock.set(next_due);
        assert_eq!(restarted.runtime.tick_once().await.started, 1);
        assert_eq!(restarted.dispatch.ask_calls().len(), 1);
    }

    async fn create_ping(h: &Harness, agent: &str) {
        let (s, _, _) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({ "agentId": agent, "order": "Ping", "minutes": 5 })),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED);
    }

    #[tokio::test]
    async fn the_plans_of_an_excluded_member_are_stopped_with_their_own_reason_not_as_a_sign_in_problem()
     {
        let t0 = 1_700_000_000_000i64;
        let w = || {
            vec![
                worker("dev-1", "developer", "b-1", &[]),
                worker("ops-1", "ops", "b-ops", &["ops-task-watch"]),
            ]
        };
        let h = Harness::new("excluded", t0, w());
        create_ping(&h, "dev-1").await;
        h.runtime.tick_once().await; // ops-watch plan appears
        h.excluded
            .lock()
            .unwrap()
            .extend(["dev-1".to_owned(), "ops-1".to_owned()]);
        h.clock.set(t0 + 10 * 60_000);
        h.runtime.tick_once().await;
        h.runtime.tick_once().await;
        assert!(h.dispatch.ask_calls().is_empty());
        assert!(h.dispatch.inspect_calls().is_empty());
        let stored = h.read_persisted();
        assert_eq!(stored.plans.len(), 2, "the plans and their history stay");
        for plan in &stored.plans {
            assert!(!plan.enabled);
            assert_eq!(plan.hold_reason, Some(HoldReason::AgentExcluded));
            assert_eq!(plan.last_outcome, Some(RunOutcome::AgentExcluded));
        }
        assert!(
            h.activities
                .lock()
                .unwrap()
                .iter()
                .all(|(_, _, st)| *st != ActivityState::SignIn),
            "no sign-in signal for a member who left"
        );
    }

    #[tokio::test]
    async fn a_plan_runs_on_the_server_alone_once_and_a_second_tick_or_a_restart_does_not_repeat_it()
     {
        let t0 = 1_700_000_000_000i64;
        let w = || vec![worker("dev-1", "developer", "b-1", &[])];
        let h = Harness::new("closed-tab", t0, w());
        create_ping(&h, "dev-1").await;
        h.dispatch.push_ask(Ok("Done".into()));
        // No client request after the plan was created: only the server loop acts.
        h.clock.set(t0 + 5 * 60_000);
        assert_eq!(h.runtime.tick_once().await.started, 1);
        assert_eq!(h.dispatch.ask_calls().len(), 1);
        assert_eq!(
            h.read_persisted().plans[0].last_outcome,
            Some(RunOutcome::Succeeded)
        );
        assert_eq!(
            h.runtime.tick_once().await.started,
            0,
            "the same slot is not run twice"
        );
        let restarted = h.reopen(t0 + 5 * 60_000 + 1_000, w());
        assert_eq!(
            restarted.runtime.tick_once().await.started,
            0,
            "a restart does not repeat it"
        );
        assert!(restarted.dispatch.ask_calls().is_empty());
        let next = restarted.read_persisted().plans[0].next_due_at_ms;
        assert_eq!(next, t0 + 10 * 60_000, "the next slot is the regular one");
    }

    #[tokio::test]
    async fn pause_prevents_execution_has_no_catchup_and_cancels_in_flight() {
        let t0 = 1_700_000_000_000i64;
        let h = Harness::new("pause", t0, vec![worker("dev-1", "developer", "b-1", &[])]);

        let (s, _, _) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({ "agentId": "dev-1", "order": "Ping", "minutes": 5 })),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED);

        // Pause before due time, advance past due, then resume -> NO catchup!
        h.pause.set(true);
        h.clock.set(t0 + 5 * 60_000);
        let paused_tick = h.runtime.tick_once().await;
        assert!(paused_tick.skipped_paused);
        assert_eq!(h.dispatch.ask_calls().len(), 0);

        h.pause.set(false);
        let resume_tick = h.runtime.tick_once().await;
        assert_eq!(resume_tick.started, 0);
        assert_eq!(h.dispatch.ask_calls().len(), 0);

        // Fast pause-and-resume WHILE running discards result and reports Cancelled
        let next_due = h.read_persisted().plans[0].next_due_at_ms;
        h.clock.set(next_due);
        h.dispatch.block_ask.store(true, Ordering::Release);
        let rt = Arc::clone(&h.runtime);
        let task = tokio::spawn(async move { rt.tick_once().await });
        h.dispatch.gate_entered.notified().await;
        h.pause.set(true);
        h.pause.set(false);
        h.dispatch.gate_release.notify_one();
        let res = task.await.unwrap();
        assert_eq!(res.started, 1);

        let persisted = h.read_persisted();
        assert_eq!(persisted.plans[0].last_outcome, Some(RunOutcome::Paused));
        assert!(
            h.activities
                .lock()
                .unwrap()
                .iter()
                .any(|(src, subj, st)| *src == Source::Agent
                    && subj == "dev-1"
                    && *st == ActivityState::Cancelled)
        );
    }

    #[tokio::test]
    async fn profile_binding_change_blocks_dispatch_and_discards_in_flight() {
        let t0 = 1_700_000_000_000i64;
        let h = Harness::new(
            "binding",
            t0,
            vec![worker("dev-1", "developer", "bind-A", &[])],
        );

        let (_, _, created) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({ "agentId": "dev-1", "order": "Audit", "minutes": 5 })),
        )
        .await;
        let plan_id = created["id"].as_str().unwrap().to_owned();

        // Change profile binding while run is in flight -> discard & hold
        h.clock.set(t0 + 5 * 60_000);
        h.dispatch.block_ask.store(true, Ordering::Release);
        let rt = Arc::clone(&h.runtime);
        let task = tokio::spawn(async move { rt.tick_once().await });
        h.dispatch.gate_entered.notified().await;
        h.dispatch
            .set_staff(vec![worker("dev-1", "developer", "bind-B", &[])]);
        h.dispatch.gate_release.notify_one();
        task.await.unwrap();

        let p = &h.read_persisted().plans[0];
        assert_eq!(p.last_outcome, Some(RunOutcome::ProfileChanged));
        assert_eq!(p.hold_reason, Some(HoldReason::ProfileChanged));

        // Subsequent due tick MUST NOT execute on new profile without explicit rebind
        h.dispatch.block_ask.store(false, Ordering::Release);
        h.clock.set(p.next_due_at_ms);
        assert_eq!(h.runtime.tick_once().await.started, 0);
        assert_eq!(h.dispatch.ask_calls().len(), 1);

        // Explicit owner rebind unlocks on bind-B
        let (patch_status, _, patched) = send(
            h.router(),
            "PATCH",
            &format!("/{plan_id}"),
            Some(owner_access(false, true)),
            Some(json!({ "rebind": true })),
        )
        .await;
        assert_eq!(patch_status, StatusCode::OK);
        assert_eq!(patched["profileChanged"], false);

        let next_due = patched["nextDueAtMs"].as_i64().unwrap();
        h.clock.set(next_due);
        assert_eq!(h.runtime.tick_once().await.started, 1);
        assert_eq!(h.dispatch.ask_calls()[1].1, "bind-B");
    }

    #[tokio::test]
    async fn prevents_overlapping_runs_per_agent_and_recovers_restart_without_auto_charge() {
        let t0 = 1_700_000_000_000i64;
        let h = Harness::new(
            "overlap-restart",
            t0,
            vec![worker("dev-1", "developer", "bind-1", &[])],
        );

        // Two custom timers due at the same instant on the SAME agent
        for req_id in ["r1", "r2"] {
            let (s, _, _) = send(
                h.router(),
                "POST",
                "/",
                Some(owner_access(false, true)),
                Some(json!({
                    "agentId": "dev-1",
                    "order": format!("Order {req_id}"),
                    "requestId": req_id,
                    "minutes": 5
                })),
            )
            .await;
            assert_eq!(s, StatusCode::CREATED);
        }

        h.clock.set(t0 + 5 * 60_000);
        h.dispatch.block_ask.store(true, Ordering::Release);
        let rt = Arc::clone(&h.runtime);
        let first_tick = tokio::spawn(async move { rt.tick_once().await });
        h.dispatch.gate_entered.notified().await;

        // While first run is in-flight, another tick starts 0 overlapping runs on dev-1
        assert_eq!(h.runtime.tick_once().await.started, 0);
        assert_eq!(h.dispatch.ask_calls().len(), 1);

        h.dispatch.gate_release.notify_one();
        assert_eq!(first_tick.await.unwrap().started, 1);

        // Simulate crash/restart with an in_progress run persisted on disk
        h.runtime
            .with_store(|data| {
                data.plans[0].in_progress = Some(ActiveRun {
                    run_id: "run-crash".to_owned(),
                    started_at_ms: t0 + 5 * 60_000,
                    slot_due_at_ms: t0 + 5 * 60_000,
                    pause_epoch: 0,
                });
                Ok::<_, ()>(((), true))
            })
            .unwrap();

        h.clock.advance_ms(60_000);
        assert_eq!(h.runtime.recover_on_start(), 1);
        let persisted = h.read_persisted();
        assert!(persisted.plans[0].in_progress.is_none());
        assert_eq!(
            persisted.plans[0].last_outcome,
            Some(RunOutcome::InterruptedRestart)
        );
        assert_eq!(
            persisted.plans[0].hold_reason,
            Some(HoldReason::AmbiguousFailure)
        );
        // Must NOT auto-charge on next due tick until owner clears hold
        h.dispatch.block_ask.store(false, Ordering::Release);
        h.clock.set(persisted.plans[0].next_due_at_ms);
        assert_eq!(h.runtime.tick_once().await.started, 0);
    }

    #[tokio::test]
    async fn distinguishes_transient_offline_from_ambiguous_timeout_and_skips_late_ticks() {
        let t0 = 1_700_000_000_000i64;
        let h = Harness::new(
            "failures",
            t0,
            vec![
                worker("a1", "developer", "b1", &[]),
                worker("a2", "developer", "b2", &[]),
            ],
        );

        send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({ "agentId": "a1", "order": "Task 1", "minutes": 5 })),
        )
        .await;
        send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({ "agentId": "a2", "order": "Task 2", "minutes": 5 })),
        )
        .await;

        // a1 -> 503 transient offline; a2 -> 504 ambiguous timeout
        h.dispatch.push_ask(Err(StatusCode::SERVICE_UNAVAILABLE));
        h.dispatch.push_ask(Err(StatusCode::GATEWAY_TIMEOUT));
        h.clock.set(t0 + 5 * 60_000);
        assert_eq!(h.runtime.tick_once().await.started, 2);

        let persisted = h.read_persisted();
        assert_eq!(persisted.plans[0].last_outcome, Some(RunOutcome::Offline));
        assert_eq!(persisted.plans[0].hold_reason, None);
        assert_eq!(
            persisted.plans[1].last_outcome,
            Some(RunOutcome::UnknownCompletion)
        );
        assert_eq!(
            persisted.plans[1].hold_reason,
            Some(HoldReason::AmbiguousFailure)
        );

        // Next scheduled slot: a1 runs normally once back online; a2 stays held (no auto-charge!)
        h.dispatch.push_ask(Ok("Clean summary".to_owned()));
        h.clock.set(persisted.plans[0].next_due_at_ms);
        assert_eq!(h.runtime.tick_once().await.started, 1);

        // Jump 1 hour late -> a1 is skipped as Late with zero catchup execution
        h.clock.advance_ms(60 * 60_000);
        let late_summary = h.runtime.tick_once().await;
        assert_eq!(late_summary.started, 0);
        assert_eq!(late_summary.skipped_late, 1);
    }

    #[test]
    fn journal_is_bounded_and_scrubs_secrets() {
        let mut store = model::SchedulesStore::default();
        for i in 0..(MAX_JOURNAL_ENTRIES + 25) {
            store.push_journal(JournalEntry {
                id: format!("run-{i}"),
                plan_id: "sched-1".to_owned(),
                agent_id: "dev-1".to_owned(),
                kind: PlanKind::Task,
                started_at_ms: i as i64,
                finished_at_ms: i as i64,
                outcome: RunOutcome::Succeeded,
                ambiguous: false,
                paid_retry_blocked: false,
                summary: sanitize_summary("ok"),
            });
        }
        assert_eq!(store.journal.len(), MAX_JOURNAL_ENTRIES);
        assert_eq!(store.journal[0].id, "run-25");

        let scrubbed =
            sanitize_summary("Done with Bearer abc123 and sk-live-secret token=xyz\nline2")
                .unwrap();
        assert!(!scrubbed.contains("abc123"));
        assert!(!scrubbed.contains("sk-live-secret"));
        assert!(!scrubbed.contains("token=xyz"));
        assert!(scrubbed.contains("[redacted]"));
    }

    #[tokio::test]
    async fn f74_quota_after_issue_delays_only_the_write_and_never_recharges() {
        let t0 = 1_700_000_000_000i64;
        let h = Harness::new(
            "f74-quota",
            t0,
            vec![worker("dev-1", "developer", "b-1", &[])],
        );
        let due = f74_plan(&h).await;
        h.clock.set(due);
        h.dispatch.push_ask(Ok("done".to_owned()));
        h.dispatch.block_ask.store(true, Ordering::Release);
        let rt = Arc::clone(&h.runtime);
        let task = tokio::spawn(async move { rt.tick_once().await });
        h.dispatch.gate_entered.notified().await;
        // Assumption: Store quota counts all bytes under its root (10 MiB), so this
        // filler makes the post-dispatch write fail with StoreError::Quota.
        let filler = h.store_path.join("filler.bin");
        std::fs::write(&filler, vec![0u8; 11 * 1024 * 1024]).unwrap();
        h.dispatch.gate_release.notify_one();
        assert_eq!(task.await.unwrap().started, 1);
        h.dispatch.block_ask.store(false, Ordering::Release);

        // Only the write is delayed: in_progress stays, no journal, one paid call.
        let held = h.read_persisted();
        let run_id = held.plans[0].in_progress.as_ref().unwrap().run_id.clone();
        assert!(held.journal.is_empty());
        assert_eq!(h.dispatch.ask_calls().len(), 1);

        // Quota still exhausted: the tick takes no new work and does not re-dispatch.
        h.clock.advance_ms(1_000);
        assert_eq!(h.runtime.tick_once().await.started, 0);
        assert!(h.read_persisted().plans[0].in_progress.is_some());

        // Filler removed: next tick flushes the buffered result without a second call.
        std::fs::remove_file(&filler).unwrap();
        assert_eq!(h.runtime.tick_once().await.started, 0);
        let p = h.read_persisted();
        assert!(p.plans[0].in_progress.is_none());
        assert_eq!(p.plans[0].last_outcome, Some(RunOutcome::Succeeded));
        assert_eq!(p.journal.len(), 1);
        assert_eq!(p.journal[0].id, run_id);
        assert_eq!(p.journal[0].outcome, RunOutcome::Succeeded);
        assert_eq!(p.journal[0].summary.as_deref(), Some("done"));
        assert_eq!(h.dispatch.ask_calls().len(), 1);
    }

    async fn f74_plan(h: &Harness) -> i64 {
        let body = json!({ "agentId": "dev-1", "order": "Ping", "minutes": 5 });
        let (s, _, _) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(body),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED);
        h.read_persisted().plans[0].next_due_at_ms
    }

    #[tokio::test]
    async fn f74_due_inside_fast_pause_is_skipped_then_restart_runs_next_due_once() {
        let t0 = 1_700_000_000_000i64;
        let w = || vec![worker("dev-1", "developer", "b-1", &[])];
        let h = Harness::new("f74-skip", t0, w());
        let due = f74_plan(&h).await;
        h.clock.set(due - 1_000);
        h.pause.set(true);
        h.clock.set(due);
        h.pause.set(false);
        h.pause.set_last_resumed(due + 500);
        h.clock.set(due + 500);
        assert_eq!(h.runtime.tick_once().await.started, 0);
        assert_eq!(h.dispatch.ask_calls().len(), 0);

        // Restart: fresh local pause epoch = 0, same store.
        let h2 = h.reopen(due + 1_000, w());
        assert_eq!(h2.pause.epoch(), 0);
        h2.runtime.recover_on_start();
        assert_eq!(h2.runtime.tick_once().await.started, 0);
        let next = h2.read_persisted().plans[0].next_due_at_ms;
        assert!(next > due);
        h2.clock.set(next);
        assert_eq!(h2.runtime.tick_once().await.started, 1);
        assert_eq!(h2.runtime.tick_once().await.started, 0);
        assert_eq!(h2.dispatch.ask_calls().len(), 1);
    }

    #[tokio::test]
    async fn f74_due_right_after_resume_within_tolerance_is_not_lost_in_same_tick() {
        let t0 = 1_700_000_000_000i64;
        let h = Harness::new(
            "f74-after",
            t0,
            vec![worker("dev-1", "developer", "b-1", &[])],
        );
        let due = f74_plan(&h).await;
        h.clock.set(t0 + 60_000);
        h.pause.set(true);
        h.clock.set(due - 1_000);
        h.pause.set(false);
        h.pause.set_last_resumed(due - 1_000);
        h.clock.set(due);
        assert_eq!(h.runtime.tick_once().await.started, 1);
        assert_eq!(h.dispatch.ask_calls().len(), 1);
    }

    #[tokio::test]
    async fn f74_gateway_timeout_with_simultaneous_resume_blocks_without_second_charge() {
        let t0 = 1_700_000_000_000i64;
        let h = Harness::new(
            "f74-504",
            t0,
            vec![worker("dev-1", "developer", "b-1", &[])],
        );
        let due = f74_plan(&h).await;
        h.clock.set(due);
        h.dispatch.push_ask(Err(StatusCode::GATEWAY_TIMEOUT));
        h.dispatch.block_ask.store(true, Ordering::Release);
        let rt = Arc::clone(&h.runtime);
        let task = tokio::spawn(async move { rt.tick_once().await });
        h.dispatch.gate_entered.notified().await;
        h.pause.set(true);
        h.pause.set(false);
        h.pause.set_last_resumed(due + 100);
        h.dispatch.gate_release.notify_one();
        assert_eq!(task.await.unwrap().started, 1);

        // Outcome is indeterminate: the plan must be held, never silently retried.
        let p = h.read_persisted().plans[0].clone();
        assert!(p.enabled);
        assert_eq!(p.hold_reason, Some(model::HoldReason::AmbiguousFailure));
        assert_eq!(p.last_outcome, Some(RunOutcome::UnknownCompletion));
        assert!(p.in_progress.is_none());
        h.dispatch.block_ask.store(false, Ordering::Release);
        h.clock.set(due + 10 * 60_000);
        assert_eq!(h.runtime.tick_once().await.started, 0);
        assert_eq!(h.dispatch.ask_calls().len(), 1);
    }

    fn ts(rfc3339: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .unwrap()
            .timestamp_millis()
    }

    #[tokio::test]
    async fn daily_iana_jobs_survive_restart_dst_jumps_and_downtime_without_duplicate_or_false_skip()
     {
        // Start on 2026-03-07 13:00Z (08:00 EST in America/New_York), day before spring-forward.
        let workers = || vec![worker("dev-1", "developer", "bind-1", &[])];
        let h1 = Harness::new("daily-dst-restart", ts("2026-03-07T13:00:00Z"), workers());

        // Trigger a pause/resume cycle in process 1 so last_pause_epoch=2 is persisted on disk.
        h1.pause.set(true);
        assert!(h1.runtime.tick_once().await.skipped_paused);
        h1.pause.set(false);
        assert_eq!(h1.runtime.tick_once().await.started, 0);
        assert_eq!(h1.read_persisted().last_pause_epoch, Some(2));

        // Create two daily IANA jobs: 09:00 normal wall time and 02:30 inside the DST gap.
        let (s1, _, _) = send(
            h1.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({
                "agentId": "dev-1",
                "order": "Morning standup",
                "requestId": "daily-9am",
                "at": "09:00",
                "timeZone": "America/New_York"
            })),
        )
        .await;
        assert_eq!(s1, StatusCode::CREATED);

        let (s2, _, _) = send(
            h1.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({
                "agentId": "dev-1",
                "order": "Nightly backup",
                "requestId": "daily-230am",
                "at": "02:30",
                "timeZone": "America/New_York"
            })),
        )
        .await;
        assert_eq!(s2, StatusCode::CREATED);

        // Process 1 restarts before 09:00 EST (fresh pause epoch = 0 on process 2).
        // Must NOT falsely treat stale persisted pause_epoch=2 as a new pause and skip 09:00!
        let h2 = h1.reopen(ts("2026-03-07T14:00:00Z"), workers());
        assert_eq!(h2.runtime.recover_on_start(), 0);
        assert_eq!(h2.runtime.tick_once().await.started, 1);
        assert_eq!(h2.dispatch.ask_calls().len(), 1);
        assert_eq!(h2.dispatch.ask_calls()[0].2, "Morning standup");

        // Next due for 09:00 across spring-forward must preserve 09:00 EDT (2026-03-08T13:00:00Z, 23h later).
        let persisted = h2.read_persisted();
        assert_eq!(
            persisted.plans[0].next_due_at_ms,
            ts("2026-03-08T13:00:00Z")
        );
        // 02:30 on 2026-03-08 is in the skipped hour -> resolves to first valid instant 03:00 EDT (07:00Z).
        assert_eq!(
            persisted.plans[1].next_due_at_ms,
            ts("2026-03-08T07:00:00Z")
        );

        // Restart again just before the spring-forward gap; 02:30 runs once at 07:00Z and never repeats.
        let h3 = h2.reopen(ts("2026-03-08T06:59:00Z"), workers());
        assert_eq!(h3.runtime.tick_once().await.started, 0);
        h3.clock.set(ts("2026-03-08T07:00:00Z"));
        assert_eq!(h3.runtime.tick_once().await.started, 1);
        assert_eq!(h3.dispatch.ask_calls()[0].2, "Nightly backup");
        assert_eq!(
            h3.read_persisted().plans[1].next_due_at_ms,
            ts("2026-03-09T06:30:00Z")
        );
        // Immediate follow-up tick at 07:30Z must not re-fire.
        h3.clock.set(ts("2026-03-08T07:30:00Z"));
        assert_eq!(h3.runtime.tick_once().await.started, 0);

        // 09:00 EDT fires once at 13:00Z.
        h3.clock.set(ts("2026-03-08T13:00:00Z"));
        assert_eq!(h3.runtime.tick_once().await.started, 1);
        assert_eq!(h3.dispatch.ask_calls()[1].2, "Morning standup");

        // Simulate multi-day downtime until fall-back day (2026-11-01T04:00:00Z).
        // First tick skips both missed plans once without catchup; repeated ticks stay idle.
        let h4 = h1.reopen(ts("2026-11-01T04:00:00Z"), workers());
        let after_down = h4.runtime.tick_once().await;
        assert_eq!(after_down.started, 0);
        assert_eq!(after_down.skipped_late, 2);
        let follow_up = h4.runtime.tick_once().await;
        assert_eq!(follow_up.started, 0);
        assert_eq!(follow_up.skipped_late, 0);
        assert!(h4.dispatch.ask_calls().is_empty());

        // Add fall-back ambiguous-hour daily job (01:30 America/New_York on 2026-11-01).
        let (s3, _, _) = send(
            h4.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({
                "agentId": "dev-1",
                "order": "Fall-back check",
                "requestId": "daily-130am",
                "at": "01:30",
                "timeZone": "America/New_York"
            })),
        )
        .await;
        assert_eq!(s3, StatusCode::CREATED);

        // Fires once at earliest occurrence (05:30Z EDT).
        h4.clock.set(ts("2026-11-01T05:30:00Z"));
        assert_eq!(h4.runtime.tick_once().await.started, 1);
        assert_eq!(h4.dispatch.ask_calls().len(), 1);

        // Restart during the repeated hour and tick at the second 01:30 (06:30Z EST) -> ZERO duplicate run!
        let h5 = h1.reopen(ts("2026-11-01T06:30:00Z"), workers());
        assert_eq!(h5.runtime.recover_on_start(), 0);
        assert_eq!(h5.runtime.tick_once().await.started, 0);
        assert!(h5.dispatch.ask_calls().is_empty());
        assert_eq!(
            h5.read_persisted().plans[2].next_due_at_ms,
            ts("2026-11-02T06:30:00Z")
        );
    }

    #[tokio::test]
    async fn task_spanning_next_slot_and_busy_or_disabled_ticks_never_overlap_or_catchup() {
        let t0 = 1_700_000_000_000i64;
        let h = Harness::new(
            "span-busy",
            t0,
            vec![worker("dev-1", "developer", "bind-1", &[])],
        );

        let (s, _, created) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({
                "agentId": "dev-1",
                "order": "Slow 1m job",
                "requestId": "slow-1m",
                "minutes": 1
            })),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED);
        let plan_id = created["id"].as_str().unwrap().to_owned();

        // Slot 1 starts at t0 + 1m and spans past slot 2 (t0 + 2m) until t0 + 2m30s.
        h.clock.set(t0 + 60_000);
        h.dispatch.block_ask.store(true, Ordering::Release);
        let rt = Arc::clone(&h.runtime);
        let first_run = tokio::spawn(async move { rt.tick_once().await });
        h.dispatch.gate_entered.notified().await;

        // Tick at t0 + 2m (the next slot!) while first run is still active -> no overlap.
        h.clock.set(t0 + 120_000);
        assert_eq!(h.runtime.tick_once().await.started, 0);
        assert_eq!(h.dispatch.ask_calls().len(), 1);

        // Finish first run at t0 + 2m30s -> next_due must move to t0 + 3m30s (no catchup of t0 + 2m).
        h.clock.set(t0 + 150_000);
        h.dispatch.gate_release.notify_one();
        assert_eq!(first_run.await.unwrap().started, 1);

        let after_span = h.read_persisted();
        assert_eq!(after_span.plans[0].next_due_at_ms, t0 + 210_000);
        h.clock.set(t0 + 165_000);
        assert_eq!(h.runtime.tick_once().await.started, 0);

        // Busy responses (423 LOCKED and 409 CONFLICT without binding change) wait for next slot, no blind retry.
        h.dispatch.block_ask.store(false, Ordering::Release);
        h.dispatch.push_ask(Err(StatusCode::LOCKED));
        h.dispatch.push_ask(Err(StatusCode::CONFLICT));
        h.dispatch.push_ask(Ok("Recovered".to_owned()));

        h.clock.set(t0 + 210_000);
        assert_eq!(h.runtime.tick_once().await.started, 1);
        assert_eq!(
            h.read_persisted().plans[0].last_outcome,
            Some(RunOutcome::Busy)
        );
        assert_eq!(h.read_persisted().plans[0].hold_reason, None);
        // Immediate tick 10s later must not blindly retry Busy.
        h.clock.set(t0 + 220_000);
        assert_eq!(h.runtime.tick_once().await.started, 0);

        // Next slot returns 409 (busy, same binding) -> still Busy, no hold.
        h.clock.set(t0 + 270_000);
        assert_eq!(h.runtime.tick_once().await.started, 1);
        assert_eq!(
            h.read_persisted().plans[0].last_outcome,
            Some(RunOutcome::Busy)
        );
        assert_eq!(h.read_persisted().plans[0].hold_reason, None);

        // Disabling via PATCH stops execution across missed slots; re-enabling schedules strictly future.
        let (p_off, _, body_off) = send(
            h.router(),
            "PATCH",
            &format!("/{plan_id}"),
            Some(owner_access(false, true)),
            Some(json!({ "enabled": false })),
        )
        .await;
        assert_eq!(p_off, StatusCode::OK);
        assert_eq!(body_off["enabled"], false);

        h.clock.set(t0 + 330_000);
        assert_eq!(h.runtime.tick_once().await.started, 0);

        // Re-enable 15s after the missed slot -> nextDueAtMs is strictly future (t0 + 405s), no catchup!
        h.clock.set(t0 + 345_000);
        let (p_on, _, body_on) = send(
            h.router(),
            "PATCH",
            &format!("/{plan_id}"),
            Some(owner_access(false, true)),
            Some(json!({ "enabled": true })),
        )
        .await;
        assert_eq!(p_on, StatusCode::OK);
        assert_eq!(body_on["nextDueAtMs"], t0 + 405_000);
        assert_eq!(h.runtime.tick_once().await.started, 0);

        // Runs cleanly at the next future slot.
        h.clock.set(t0 + 405_000);
        assert_eq!(h.runtime.tick_once().await.started, 1);
        assert_eq!(
            h.read_persisted().plans[0].last_outcome,
            Some(RunOutcome::Succeeded)
        );
    }

    #[tokio::test]
    async fn deferred_batch_rechecks_profile_reassignment_and_disable_before_dispatch() {
        let t0 = 1_700_000_000_000i64;
        // 5 agents -> Batch 1 runs a1..a3 (MAX_CONCURRENT_RUNS=3), Batch 2 queues a4 & a5.
        let workers = vec![
            worker("a1", "developer", "b1", &[]),
            worker("a2", "developer", "b2", &[]),
            worker("a3", "developer", "b3", &[]),
            worker("a4", "developer", "b4-old", &[]),
            worker("a5", "developer", "b5", &[]),
        ];
        let h = Harness::new("deferred-batch", t0, workers);

        let mut a5_plan_id = String::new();
        for id in ["a1", "a2", "a3", "a4", "a5"] {
            let (s, _, body) = send(
                h.router(),
                "POST",
                "/",
                Some(owner_access(false, true)),
                Some(json!({
                    "agentId": id,
                    "order": format!("Task for {id}"),
                    "requestId": format!("req-{id}"),
                    "minutes": 5
                })),
            )
            .await;
            assert_eq!(s, StatusCode::CREATED);
            if id == "a5" {
                a5_plan_id = body["id"].as_str().unwrap().to_owned();
            }
        }

        // Block Batch 1 inside ask().
        h.clock.set(t0 + 5 * 60_000);
        h.dispatch.block_ask.store(true, Ordering::Release);
        let rt = Arc::clone(&h.runtime);
        let tick = tokio::spawn(async move { rt.tick_once().await });
        h.dispatch.gate_entered.notified().await;

        // While Batch 1 is running:
        // 1) Reassign a4 to a new profile binding b4-new.
        // 2) Disable a5's schedule via PATCH.
        h.dispatch.set_staff(vec![
            worker("a1", "developer", "b1", &[]),
            worker("a2", "developer", "b2", &[]),
            worker("a3", "developer", "b3", &[]),
            worker("a4", "developer", "b4-new", &[]),
            worker("a5", "developer", "b5", &[]),
        ]);
        let (patch_status, _, _) = send(
            h.router(),
            "PATCH",
            &format!("/{a5_plan_id}"),
            Some(owner_access(false, true)),
            Some(json!({ "enabled": false })),
        )
        .await;
        assert_eq!(patch_status, StatusCode::OK);

        // Release all blocked asks in Batch 1.
        h.dispatch.block_ask.store(false, Ordering::Release);
        h.dispatch.gate_release.notify_waiters();
        tick.await.unwrap();

        // Neither a4 (profile reassigned) nor a5 (disabled) may ever be dispatched!
        let calls = h.dispatch.ask_calls();
        assert!(!calls.iter().any(|(agent, _, _)| agent == "a4"));
        assert!(!calls.iter().any(|(agent, _, _)| agent == "a5"));
        assert_eq!(calls.len(), 3);

        let persisted = h.read_persisted();
        let p4 = persisted.plans.iter().find(|p| p.agent_id == "a4").unwrap();
        assert_eq!(p4.hold_reason, Some(HoldReason::ProfileChanged));
        assert_eq!(p4.last_outcome, Some(RunOutcome::ProfileChanged));
        assert!(p4.in_progress.is_none());

        let p5 = persisted.plans.iter().find(|p| p.agent_id == "a5").unwrap();
        assert!(!p5.enabled);
        assert!(p5.in_progress.is_none());
    }

    #[tokio::test]
    async fn ambiguous_responses_and_profile_reassignment_block_blind_retry_until_explicit_owner_action()
     {
        let t0 = 1_700_000_000_000i64;
        let workers = || {
            vec![
                worker("a1", "developer", "b1", &[]),
                worker("a2", "developer", "b2-old", &[]),
            ]
        };
        let h = Harness::new("ambiguous-rebind", t0, workers());

        let (_, _, p1) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({ "agentId": "a1", "order": "Paid task", "minutes": 5 })),
        )
        .await;
        let p1_id = p1["id"].as_str().unwrap().to_owned();

        let (_, _, p2) = send(
            h.router(),
            "POST",
            "/",
            Some(owner_access(false, true)),
            Some(json!({ "agentId": "a2", "order": "Bound task", "minutes": 5 })),
        )
        .await;
        let p2_id = p2["id"].as_str().unwrap().to_owned();

        // Reassign a2 before due time -> GET immediately flags profileChanged=true.
        h.dispatch.set_staff(vec![
            worker("a1", "developer", "b1", &[]),
            worker("a2", "developer", "b2-new", &[]),
        ]);
        let (_, _, snap) = send(
            h.router(),
            "GET",
            "/?memberId=a2",
            Some(owner_access(false, true)),
            None,
        )
        .await;
        assert_eq!(snap["plans"][0]["profileChanged"], true);

        // At due time: a1 returns 502 (ambiguous); a2 is blocked pre-dispatch (profile changed).
        h.dispatch.push_ask(Err(StatusCode::BAD_GATEWAY));
        h.clock.set(t0 + 5 * 60_000);
        assert_eq!(h.runtime.tick_once().await.started, 1);
        assert_eq!(h.dispatch.ask_calls().len(), 1);
        assert_eq!(h.dispatch.ask_calls()[0].0, "a1");

        let persisted = h.read_persisted();
        assert_eq!(
            persisted.plans[0].hold_reason,
            Some(HoldReason::AmbiguousFailure)
        );
        assert_eq!(
            persisted.plans[1].hold_reason,
            Some(HoldReason::ProfileChanged)
        );
        assert!(
            persisted
                .journal
                .iter()
                .any(|j| j.plan_id == p1_id && j.ambiguous && j.paid_retry_blocked)
        );

        // clearHold on profile_changed without rebind MUST fail with 409 Conflict.
        let (s_bad_clear, _, _) = send(
            h.router(),
            "PATCH",
            &format!("/{p2_id}"),
            Some(owner_access(false, true)),
            Some(json!({ "clearHold": true })),
        )
        .await;
        assert_eq!(s_bad_clear, StatusCode::CONFLICT);

        // Disabling + re-enabling a1 or calling rebind on a1 MUST NOT bypass AmbiguousFailure hold.
        send(
            h.router(),
            "PATCH",
            &format!("/{p1_id}"),
            Some(owner_access(false, true)),
            Some(json!({ "enabled": false })),
        )
        .await;
        send(
            h.router(),
            "PATCH",
            &format!("/{p1_id}"),
            Some(owner_access(false, true)),
            Some(json!({ "enabled": true, "rebind": true })),
        )
        .await;

        // Restart and tick at next due time -> still ZERO blind retries for either a1 or a2!
        let next_due = h.read_persisted().plans[0].next_due_at_ms;
        let h2 = h.reopen(
            next_due,
            vec![
                worker("a1", "developer", "b1", &[]),
                worker("a2", "developer", "b2-new", &[]),
            ],
        );
        assert_eq!(h2.runtime.tick_once().await.started, 0);
        assert!(h2.dispatch.ask_calls().is_empty());

        // Explicit owner clearHold unlocks a1 strictly for the NEXT future slot (no immediate replay).
        let (s_clear, _, cleared) = send(
            h2.router(),
            "PATCH",
            &format!("/{p1_id}"),
            Some(owner_access(false, true)),
            Some(json!({ "clearHold": true })),
        )
        .await;
        assert_eq!(s_clear, StatusCode::OK);
        assert!(cleared["holdReason"].is_null());
        assert_eq!(h2.runtime.tick_once().await.started, 0);

        h2.clock.set(cleared["nextDueAtMs"].as_i64().unwrap());
        assert_eq!(h2.runtime.tick_once().await.started, 1);
        assert_eq!(h2.dispatch.ask_calls().len(), 1);
    }
}
