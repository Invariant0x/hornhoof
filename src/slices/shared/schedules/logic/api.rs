//! Axum HTTP interface for shared/schedules (universal per-employee timers).
//!
//! Persists plans and deduplication records in
//! `Store::configured()` (`state/schedules.json`). The background scheduling
//! loop is started once by sibling `boot.rs` during real server startup and
//! never spawned in unit tests.

#[path = "model.rs"]
mod model;
#[path = "runner.rs"]
mod runner;
#[path = "slots.rs"]
mod slots;

use std::sync::{Arc, OnceLock};

use app_core::access::Access;
use app_platform::access::OwnerOnly;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;

pub(super) use model::WorkerInfo;
use model::{
    ModelError, Plan, PlanView, SchedulesStore, StaffSummary, UpdatePlanInput,
    apply_schedule_intent, create_task_plan, delete_plan, update_plan, validate_id,
};
pub(super) use runner::{Mailbox, WorkerDispatch};
use runner::{Runtime, StoreAccessError};

#[cfg(test)]
const SLICE_ID: &str = "shared/schedules";
const MAX_BODY: usize = 16 * 1024;
type Failure = (StatusCode, &'static str);

fn shared_runtime() -> &'static Arc<Runtime> {
    static RUNTIME: OnceLock<Arc<Runtime>> = OnceLock::new();
    RUNTIME.get_or_init(|| Arc::new(Runtime::production()))
}

pub(super) fn start_live(dispatcher: Arc<dyn WorkerDispatch>, mailbox: Arc<dyn Mailbox>) {
    shared_runtime().start_once(dispatcher, mailbox);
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

/// Schedules are the local owner's only; what anyone else is told.
const OWNER_ONLY: OwnerOnly<'static> = OwnerOnly {
    sign_in: "Требуется локальный вход",
    local_only: "Расписания доступны только в локальном интерфейсе",
    no_user: "Войдите в проект",
    owner_only: "Управлять расписаниями может только капитан (владелец)",
};

/// The local owner's request body; anyone else is refused first, a body that does not parse is
/// told `invalid` (422).
fn owner_request<T: DeserializeOwned>(
    access: Option<Extension<Access>>,
    body: &[u8],
    invalid: &'static str,
) -> Result<T, Failure> {
    OWNER_ONLY.check(access)?;
    serde_json::from_slice(body).map_err(|_| (StatusCode::UNPROCESSABLE_ENTITY, invalid))
}

/// A model call that puts a plan input in the store, given the staff and the time.
type Place<I> = fn(&mut SchedulesStore, &[WorkerInfo], I, i64) -> Result<(Plan, bool), ModelError>;

/// The owner's request placed as a plan by `place`: 201 when it is new, 200 when the request
/// repeats one.
fn placed_plan<I>(runtime: &Runtime, request: Result<I, Failure>, place: Place<I>) -> Response {
    let input = match request {
        Ok(input) => input,
        Err(err) => return fail(err),
    };
    let staff = match load_staff(runtime) {
        Ok(list) => list,
        Err(err) => return fail(err),
    };
    let now_ms = runtime.now_ms();

    let result = runtime.with_store(|data| {
        let (plan, deduplicated) = place(data, &staff, input, now_ms)?;
        Ok::<_, ModelError>(((plan, deduplicated), !deduplicated))
    });

    match result {
        Ok((plan, deduplicated)) => {
            let plan = runtime.view(&plan, &staff);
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
    if let Err(err) = OWNER_ONLY.check(access) {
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

    let result = runtime.with_store(|data| {
        let plans: Vec<Plan> = data
            .plans
            .iter()
            .filter(|p| member_id.as_deref().is_none_or(|id| p.agent_id == id))
            .cloned()
            .collect();
        Ok::<_, ModelError>((plans, false))
    });

    let plans = match result {
        Ok(plans) => plans,
        Err(err) => return fail(map_store_error(err)),
    };
    // The mailbox is asked after the store is let go.
    let plans = plans.iter().map(|p| runtime.view(p, &staff)).collect();

    let staff_summary = staff
        .iter()
        .map(|w| StaffSummary {
            id: w.id.clone(),
            name: w.name.clone(),
            role: w.role.clone(),
        })
        .collect();

    Json(SnapshotResponse {
        paused: runtime.is_paused(),
        worker_connected,
        can_manage,
        server_now_ms: now_ms,
        staff: staff_summary,
        plans,
    })
    .into_response()
}

async fn create_schedule(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    body: axum::body::Bytes,
) -> Response {
    let request = owner_request(access, &body, "Некорректные параметры расписания");
    placed_plan(&runtime, request, create_task_plan)
}

async fn propose_intent(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    body: axum::body::Bytes,
) -> Response {
    let request = owner_request(access, &body, "Некорректная структура намерения расписания");
    placed_plan(&runtime, request, apply_schedule_intent)
}

async fn patch_schedule(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    let req: UpdateRequest = match owner_request(
        access,
        &body,
        "Некорректные параметры обновления расписания",
    ) {
        Ok(parsed) => parsed,
        Err(err) => return fail(err),
    };
    let staff = load_staff(&runtime).unwrap_or_default();
    let now_ms = runtime.now_ms();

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
            },
            now_ms,
        )?;
        Ok::<_, ModelError>((updated, true))
    });

    match result {
        Ok(plan) => Json(runtime.view(&plan, &staff)).into_response(),
        Err(err) => fail(map_store_error(err)),
    }
}

async fn remove_schedule(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
) -> Response {
    if let Err(err) = OWNER_ONLY.check(access) {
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
        path::PathBuf,
        sync::{
            Mutex,
            atomic::{AtomicI64, AtomicU64, Ordering},
        },
    };

    use app_core::access::Principal;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::Value;
    use tower::ServiceExt;

    use app_platform::storage::Store;
    use model::{HoldReason, ScheduleSpec, next_due_after};
    use runner::{PauseGate, STORE_PATH};

    // Spliced in: an inline module has no directory of its own for `#[path]`.
    mod loop_tests {
        use super::*;
        include!("../tests/loop_tests.rs");
    }
    mod model_tests {
        use super::{model::*, slots::*};
        include!("../tests/model_tests.rs");
    }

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

    /// Paused or not, and the moment of the last resume (none: `i64::MIN`).
    struct FakePause(AtomicU64, AtomicI64);

    impl FakePause {
        fn pause(&self) {
            self.0.store(1, Ordering::Release);
        }

        fn resume(&self, at_ms: i64) {
            self.1.store(at_ms, Ordering::Release);
            self.0.store(0, Ordering::Release);
        }
    }

    impl PauseGate for FakePause {
        fn is_paused(&self) -> bool {
            self.0.load(Ordering::Acquire) == 1
        }

        fn last_resumed_at_ms(&self) -> Option<i64> {
            Some(self.1.load(Ordering::Acquire)).filter(|&ms| ms != i64::MIN)
        }
    }

    struct FakeClock(AtomicI64);

    impl FakeClock {
        fn set(&self, ms: i64) {
            self.0.store(ms, Ordering::Release);
        }
    }

    struct MockDispatch {
        workers: Mutex<Vec<WorkerInfo>>,
    }

    impl MockDispatch {
        fn set_staff(&self, workers: Vec<WorkerInfo>) {
            *self.workers.lock().unwrap() = workers;
        }
    }

    impl WorkerDispatch for MockDispatch {
        fn staff(&self) -> Result<Vec<WorkerInfo>, StatusCode> {
            Ok(self.workers.lock().unwrap().clone())
        }
    }

    /// The mailbox of shared/inbox: what was put into it and where every letter stands.
    #[derive(Default)]
    struct MockMail {
        sent: Mutex<Vec<(String, String, String)>>,
        state: Mutex<Option<&'static str>>,
        tries: AtomicU64,
        refuse: std::sync::atomic::AtomicBool,
        /// The company pauses as the next letter is put.
        pauses: Mutex<Option<Arc<FakePause>>>,
    }

    impl MockMail {
        fn sent(&self) -> Vec<(String, String, String)> {
            self.sent.lock().unwrap().clone()
        }

        fn set_state(&self, state: &'static str) {
            *self.state.lock().unwrap() = Some(state);
        }

        fn refuse(&self) {
            self.refuse.store(true, Ordering::Relaxed);
        }

        fn tries(&self) -> u64 {
            self.tries.load(Ordering::Relaxed)
        }
    }

    impl Mailbox for MockMail {
        fn send(&self, agent: &str, id: &str, text: &str) -> bool {
            self.tries.fetch_add(1, Ordering::Relaxed);
            if let Some(pause) = self.pauses.lock().unwrap().take() {
                pause.pause();
            }
            if self.refuse.load(Ordering::Relaxed) {
                return false;
            }
            self.sent
                .lock()
                .unwrap()
                .push((agent.to_owned(), id.to_owned(), text.to_owned()));
            true
        }

        fn state(&self, _agent: &str, _id: &str) -> Option<String> {
            Some(self.state.lock().unwrap().unwrap_or("pending").to_owned())
        }
    }

    fn worker(id: &str, role: &str, binding: &str, skills: &[&str]) -> WorkerInfo {
        WorkerInfo {
            id: id.to_owned(),
            name: id.to_owned(),
            role: role.to_owned(),
            binding: binding.to_owned(),
            skills: skills.iter().map(|s| (*s).to_owned()).collect(),
            officer: false,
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

    fn owner() -> Option<Access> {
        Some(owner_access(false, true))
    }

    fn ts(rfc3339: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .unwrap()
            .timestamp_millis()
    }

    struct Harness {
        _dir: Option<TempDir>,
        store_path: PathBuf,
        clock: Arc<FakeClock>,
        pause: Arc<FakePause>,
        dispatch: Arc<MockDispatch>,
        mail: Arc<MockMail>,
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
            let clock = Arc::new(FakeClock(AtomicI64::new(now_ms)));
            let pause = Arc::new(FakePause(AtomicU64::new(0), AtomicI64::new(i64::MIN)));
            let dispatch = Arc::new(MockDispatch {
                workers: Mutex::new(workers),
            });
            let mail = Arc::new(MockMail::default());
            let excluded: Arc<Mutex<Vec<String>>> = Arc::default();

            let path = store_path.clone();
            let time = Arc::clone(&clock);
            let gone = Arc::clone(&excluded);
            let runtime = Arc::new(Runtime::new(
                Arc::new(move || {
                    Store::new(path.clone(), 10 * 1024 * 1024)
                        .for_slice(SLICE_ID)
                        .unwrap()
                }),
                Arc::new(move || time.0.load(Ordering::Acquire)),
                Arc::clone(&pause) as Arc<dyn PauseGate>,
                Arc::new(move |id| gone.lock().unwrap().iter().any(|e| e == id)),
            ));
            runtime.attach(
                Arc::clone(&dispatch) as Arc<dyn WorkerDispatch>,
                Arc::clone(&mail) as Arc<dyn Mailbox>,
            );
            Self {
                _dir: dir,
                store_path,
                clock,
                pause,
                dispatch,
                mail,
                runtime,
                excluded,
            }
        }

        fn new(label: &str, now_ms: i64, workers: Vec<WorkerInfo>) -> Self {
            let dir = TempDir::new(label);
            Self::new_at(dir.0.clone(), Some(dir), now_ms, workers)
        }

        fn reopen(&self, now_ms: i64, workers: Vec<WorkerInfo>) -> Self {
            Self::new_at(self.store_path.clone(), None, now_ms, workers)
        }

        fn router(&self) -> Router {
            routes(Arc::clone(&self.runtime))
        }

        fn files(&self) -> app_platform::storage::SliceStore {
            Store::new(self.store_path.clone(), 10 * 1024 * 1024)
                .for_slice(SLICE_ID)
                .unwrap()
        }

        fn write_raw(&self, value: &Value) {
            self.files().write_json(STORE_PATH, value).unwrap();
        }

        fn stored(&self) -> model::SchedulesStore {
            self.files()
                .read_json(STORE_PATH)
                .unwrap()
                .unwrap_or_default()
        }

        fn plan(&self, n: usize) -> Plan {
            self.stored().plans[n].clone()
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
            owner(),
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
            owner(),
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
            owner(),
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
            owner(),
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
            owner(),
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
            owner(),
            Some(json!({ "agentId": "dev-1", "order": "x", "minutes": 0 })),
        )
        .await;
        assert_eq!(s_zero, StatusCode::UNPROCESSABLE_ENTITY);

        let (s_tz, _, _) = send(
            h.router(),
            "POST",
            "/",
            owner(),
            Some(json!({ "agentId": "dev-1", "order": "x", "at": "09:00", "timeZone": "Mars/Phobos" })),
        )
        .await;
        assert_eq!(s_tz, StatusCode::UNPROCESSABLE_ENTITY);

        let (_, _, snap) = send(h.router(), "GET", "/?memberId=dev-1", owner(), None).await;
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
            owner(),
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
            owner(),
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
            owner(),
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
            owner(),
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
}
