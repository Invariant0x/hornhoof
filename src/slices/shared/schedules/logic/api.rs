//! Axum HTTP interface for shared/schedules (universal per-employee timers).
//!
//! Persists plans and deduplication records in
//! `Store::configured()` (`state/schedules.json`). The background scheduling
//! loop is started once by sibling `boot.rs` during real server startup and
//! never spawned in unit tests.

#[path = "model.rs"]
mod model;
#[path = "own.rs"]
mod own;
#[path = "runner.rs"]
mod runner;
#[path = "slots.rs"]
mod slots;

use std::sync::{Arc, OnceLock};

use app_core::access::{Access, Principal};
use app_platform::access::OwnerOnly;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, patch},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub(super) use model::WorkerInfo;
use model::{
    CreatePlanInput, ModelError, Plan, PlanView, UpdatePlanInput, create_task_plan, delete_plan,
    update_plan, validate_id,
};
pub(super) use runner::{Mailbox, WorkerDispatch};
use runner::{Runtime, StoreAccessError};

type Failure = (StatusCode, &'static str);

fn shared_runtime() -> &'static Arc<Runtime> {
    static RUNTIME: OnceLock<Arc<Runtime>> = OnceLock::new();
    RUNTIME.get_or_init(|| Arc::new(Runtime::production()))
}

pub(super) fn start_live(dispatcher: Arc<dyn WorkerDispatch>, mailbox: Arc<dyn Mailbox>) {
    shared_runtime().start(dispatcher, mailbox);
}

/// The tool of an agent: a timer for itself or for the member it names.
pub(super) fn set_reminder(input: &Value) -> Value {
    let crew = app_platform::documents::read_records(&["shared/crew"])
        .and_then(|mut records| records.values.remove("shared/crew"))
        .unwrap_or_default();
    set_reminder_in(shared_runtime(), &crew, input)
}

fn set_reminder_in(runtime: &Runtime, crew: &Value, input: &Value) -> Value {
    let agent = input["agent"].as_str().unwrap_or_default();
    let mut plan = json!({
        "agentId": agent,
        "order": input["order"].as_str().unwrap_or_default(),
        "minutes": input["minutes"],
        "at": input["at"],
        "once": input["once"] == true,
    });
    if plan["at"].is_string() {
        plan["timeZone"] = json!(crew["timeZone"].as_str().unwrap_or("UTC"));
    }
    let whom = input["for"].as_str().unwrap_or_default().trim();
    if !whom.is_empty() {
        let Some(found) = app_platform::documents::member_named(crew, whom) else {
            return json!({ "refused": "there is nobody of that name in the crew" });
        };
        plan["agentId"] = found["id"].clone();
    }
    let done = serde_json::from_value::<CreatePlanInput>(plan)
        .map_err(|_| {
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Invalid schedule parameters",
            )
        })
        .and_then(|mut plan| {
            plan.created_by_actor = Some(agent.to_owned());
            let (staff, now_ms) = (load_staff(runtime)?, runtime.now_ms());
            let done = runtime.with_store(|data| {
                let (_, again) = create_task_plan(data, &staff, plan, now_ms)?;
                Ok::<_, ModelError>(((), !again))
            });
            done.map_err(map_store_error)
        });
    match done {
        Ok(()) => json!({ "done": "The reminder is set." }),
        Err((_, why)) => json!({ "refused": why }),
    }
}

/// The tools of an agent over timers it has: `list_reminders`, `drop_reminder`, and `set_reminder` with an id, which
/// pauses and resumes. What it has set, for itself or for a colleague, it changes; any other with the captain's
/// rights (`may` of the crew).
pub(super) fn reminders(who: &Principal, op: &str, input: &Value) -> Value {
    let word = || {
        app_platform::tools::allowed(app_platform::operations::call(
            "shared/crew",
            who,
            "may",
            serde_json::json!({}),
            super::resources(),
        ))
    };
    reminders_in(shared_runtime(), op, input, word)
}

fn reminders_in(runtime: &Runtime, op: &str, input: &Value, word: impl Fn() -> bool) -> Value {
    let agent = input["agent"].as_str().unwrap_or_default();
    let id = input["id"].as_str().unwrap_or_default();
    let set_by_me = |plan: &Plan| plan.set_by.as_deref() == Some(agent);
    if op == "list_reminders" {
        let staff = match load_staff(runtime) {
            Ok(staff) => staff,
            Err((_, why)) => return json!({ "refused": why }),
        };
        let plans = runtime.with_store(|data| {
            let plans = data.plans.iter();
            let plans = plans.filter(|plan| plan.agent_id == agent || set_by_me(plan));
            let plans: Vec<PlanView> = plans
                .map(|plan| model::plan_to_view(plan, &staff, None))
                .collect();
            Ok::<_, ModelError>((json!({ "done": json!(plans).to_string() }), false))
        });
        return plans.unwrap_or_else(|why| json!({ "refused": map_store_error(why).1 }));
    }
    let found = runtime.with_store(|data| {
        let plan = data.plans.iter().find(|plan| plan.id == id);
        Ok::<_, ModelError>((plan.map(set_by_me), false))
    });
    match found {
        Ok(None) => return json!({ "refused": "there is no reminder of that id" }),
        // Asked beside the store: the crew and the mailbox answer it.
        Ok(Some(false)) if !word() => {
            return json!({ "refused": "you did not set it, and a member asked: it is the captain's" });
        }
        Ok(Some(_)) => {}
        Err(why) => return json!({ "refused": map_store_error(why).1 }),
    }
    if op == "set_reminder" {
        return switched(runtime, id, input["on"].as_bool());
    }
    let done = runtime.with_store(|data| {
        delete_plan(data, id)?;
        Ok::<_, ModelError>((json!({ "done": "The reminder is dropped." }), true))
    });
    done.unwrap_or_else(|why| json!({ "refused": map_store_error(why).1 }))
}

/// The page's pause and resume.
fn switched(runtime: &Runtime, id: &str, on: Option<bool>) -> Value {
    let Some(on) = on else {
        return json!({ "refused": "on says whether it runs" });
    };
    let patch = UpdatePlanInput {
        enabled: Some(on),
        rebind: false,
    };
    let now_ms = runtime.now_ms();
    let done = runtime.with_store(|data| {
        update_plan(data, &[], id, patch, now_ms)?;
        let words = if on { "on" } else { "paused" };
        let done = json!({ "done": format!("The reminder is {words}.") });
        Ok::<_, ModelError>((done, true))
    });
    done.unwrap_or_else(|why| json!({ "refused": map_store_error(why).1 }))
}

pub(super) fn router() -> Router {
    routes(Arc::clone(shared_runtime()))
}

fn routes(runtime: Arc<Runtime>) -> Router {
    Router::new()
        .route("/", get(list_schedules).post(create_schedule))
        .route("/{id}", patch(patch_schedule).delete(remove_schedule))
        .route("/own/{agent}/{id}", delete(drop_own))
        .layer(DefaultBodyLimit::max(app_platform::BODY_BYTES))
        .with_state(runtime)
}

fn fail((status, message): Failure) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// Schedules are the owner's only; what anyone else is told.
const OWNER_ONLY: OwnerOnly<'static> = OwnerOnly {
    sign_in: "A local sign-in is required",
    no_user: "Sign in to the project",
    owner_only: "Only the captain (owner) can manage schedules",
};

/// The owner's request body; anyone else is refused first, a body that does not parse is
/// told `invalid` (422).
fn owner_request<T: DeserializeOwned>(
    access: Option<Extension<Access>>,
    body: &[u8],
    invalid: &'static str,
) -> Result<T, Failure> {
    OWNER_ONLY.check(access)?;
    serde_json::from_slice(body).map_err(|_| (StatusCode::UNPROCESSABLE_ENTITY, invalid))
}

fn map_model_error(err: ModelError) -> Failure {
    match err {
        ModelError::Invalid(msg) => (StatusCode::UNPROCESSABLE_ENTITY, msg),
        ModelError::NotFound(msg) => (StatusCode::NOT_FOUND, msg),
        ModelError::Conflict(msg) => (StatusCode::CONFLICT, msg),
    }
}

fn map_store_error(err: StoreAccessError<ModelError>) -> Failure {
    match err {
        StoreAccessError::Domain(e) => map_model_error(e),
        StoreAccessError::Quota => (
            StatusCode::INSUFFICIENT_STORAGE,
            "Not enough space to save the schedules",
        ),
        StoreAccessError::Io => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not update the schedule storage",
        ),
    }
}

fn load_staff(runtime: &Runtime) -> Result<Vec<WorkerInfo>, Failure> {
    let dispatcher = runtime.dispatcher().ok_or((
        StatusCode::SERVICE_UNAVAILABLE,
        "The staff runner is not connected yet",
    ))?;
    dispatcher.staff().map_err(|status| match status {
        StatusCode::SERVICE_UNAVAILABLE => (
            StatusCode::SERVICE_UNAVAILABLE,
            "The staff service is temporarily unavailable",
        ),
        _ => (
            StatusCode::BAD_GATEWAY,
            "Could not get the list of active members",
        ),
    })
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    member_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotResponse {
    worker_connected: bool,
    plans: Vec<PlanView>,
    /// The timers the agents set by their core's own tools, and whose could not be read now.
    own: Vec<Value>,
    unread: Vec<String>,
}

async fn list_schedules(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    Query(query): Query<ListQuery>,
) -> Response {
    if let Err(err) = OWNER_ONLY.check(access) {
        return fail(err);
    }
    let member_id = match query.member_id.as_deref() {
        Some(raw) => match validate_id(raw, "Invalid member id") {
            Ok(id) => Some(id.to_owned()),
            Err(err) => return fail(map_model_error(err)),
        },
        None => None,
    };

    let (staff, worker_connected) = match load_staff(&runtime) {
        Ok(list) => (list, true),
        Err(_) => (Vec::new(), false),
    };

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
    // The mailbox and the cores are asked after the store is let go.
    let plans = plans.iter().map(|p| runtime.view(p, &staff)).collect();
    // The cores only for the answer about everybody: the repeated read of one member's list does not ask them.
    let (own, unread) = match runtime.dispatcher() {
        Some(core) if member_id.is_none() => {
            own::read(core, staff.into_iter().map(|worker| worker.id).collect()).await
        }
        _ => Default::default(),
    };

    Json(SnapshotResponse {
        worker_connected,
        plans,
        own,
        unread,
    })
    .into_response()
}

async fn drop_own(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    Path((agent, id)): Path<(String, String)>,
) -> Response {
    if let Err(err) = OWNER_ONLY.check(access) {
        return fail(err);
    }
    let Some(core) = runtime.dispatcher() else {
        return fail((
            StatusCode::SERVICE_UNAVAILABLE,
            "The staff runner is not connected yet",
        ));
    };
    match own::cancel(core.as_ref(), &agent, &id).await {
        true => StatusCode::NO_CONTENT.into_response(),
        false => fail((
            StatusCode::BAD_GATEWAY,
            "Could not remove the agent's timer",
        )),
    }
}

async fn create_schedule(
    State(runtime): State<Arc<Runtime>>,
    access: Option<Extension<Access>>,
    body: axum::body::Bytes,
) -> Response {
    let input = match owner_request(access, &body, "Invalid schedule parameters") {
        Ok(input) => input,
        Err(err) => return fail(err),
    };
    let staff = match load_staff(&runtime) {
        Ok(list) => list,
        Err(err) => return fail(err),
    };
    let now_ms = runtime.now_ms();

    let result = runtime.with_store(|data| {
        let (plan, deduplicated) = create_task_plan(data, &staff, input, now_ms)?;
        Ok::<_, ModelError>(((plan, deduplicated), !deduplicated))
    });

    match result {
        Ok((plan, deduplicated)) => {
            let status = if deduplicated {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            (status, Json(runtime.view(&plan, &staff))).into_response()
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
    let input: UpdatePlanInput =
        match owner_request(access, &body, "Invalid schedule update parameters") {
            Ok(parsed) => parsed,
            Err(err) => return fail(err),
        };
    let staff = match load_staff(&runtime) {
        Ok(list) => list,
        // Without the staff there is nothing to bind to; the rest of a change needs none.
        Err(err) if input.rebind => return fail(err),
        Err(_) => Vec::new(),
    };
    let now_ms = runtime.now_ms();

    let result = runtime.with_store(|data| {
        let updated = update_plan(data, &staff, &id, input, now_ms)?;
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
    use app_platform::aicore::{Refused, Said};
    use std::{
        collections::HashMap,
        path::PathBuf,
        sync::{
            Mutex,
            atomic::{AtomicI64, AtomicU64, Ordering},
        },
    };

    use app_core::access::Principal;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, header},
    };
    use serde_json::Value;
    use tower::ServiceExt;

    use app_platform::storage::Store;
    use model::{HoldReason, ScheduleSpec, next_due_after};
    use runner::{PauseGate, SLICE_ID, STORE_PATH};

    // Spliced in: an inline module has no directory of its own for `#[path]`.
    mod loop_tests {
        use super::*;
        include!("../tests/loop_tests.rs");
    }
    mod own_tests {
        use super::{loop_tests::dev, *};
        include!("../tests/own_tests.rs");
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

    #[derive(Default)]
    struct MockDispatch {
        workers: Mutex<Vec<WorkerInfo>>,
        /// What the core of each agent answers, and what it was asked.
        core: Mutex<HashMap<String, Result<Value, &'static str>>>,
        asked: Mutex<Vec<(&'static str, Value)>>,
    }

    impl MockDispatch {
        fn set_staff(&self, workers: Vec<WorkerInfo>) {
            *self.workers.lock().unwrap() = workers;
        }

        fn answers(&self, agent: &str, said: Result<Value, &'static str>) {
            self.core.lock().unwrap().insert(agent.to_owned(), said);
        }

        fn asked(&self) -> Vec<(&'static str, Value)> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl WorkerDispatch for MockDispatch {
        fn staff(&self) -> Result<Vec<WorkerInfo>, StatusCode> {
            Ok(self.workers.lock().unwrap().clone())
        }

        fn core(&self, op: &'static str, body: Value) -> Said {
            let agent = body["agent_id"].as_str().unwrap_or_default();
            let said = self.core.lock().unwrap().get(agent).cloned();
            if op != "intent.list" {
                self.asked.lock().unwrap().push((op, body));
            }
            let said = said.unwrap_or(Ok(json!({ "items": [] })));
            Box::pin(async move {
                if said == Err("silent") {
                    std::future::pending::<()>().await;
                }
                said.map_err(|code| Refused {
                    code: code.to_owned(),
                    why: code.to_owned(),
                    retryable: true,
                })
            })
        }
    }

    /// The mailbox of shared/inbox: what was put into it and where every letter stands.
    #[derive(Default)]
    struct MockMail {
        /// The agent's box, as a turn being settled holds it, and whether it was asked about.
        locked: Mutex<()>,
        asked: std::sync::atomic::AtomicBool,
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

        fn unread(&self, _agent: &str, _id: &str) -> Option<bool> {
            self.asked.store(true, Ordering::Release);
            let _box = self.locked.lock().unwrap();
            Some(*self.state.lock().unwrap() != Some("completed") && !self.sent().is_empty())
        }
    }

    fn worker(id: &str, role: &str, binding: &str) -> WorkerInfo {
        WorkerInfo {
            id: id.to_owned(),
            name: id.to_owned(),
            role: role.to_owned(),
            binding: binding.to_owned(),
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
            let dispatch = Arc::new(MockDispatch::default());
            dispatch.set_staff(workers);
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
            vec![worker("dev-1", "developer", "sha256-secret-bind-1")],
        );

        let (status, _, _) = send(h.router(), "GET", "/", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (status, _, _) = send(
            h.router(),
            "GET",
            "/",
            Some(owner_access(true, false)),
            None,
        )
        .await;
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
        assert!(!created.to_string().contains("sha256-secret-bind-1"));
    }

    #[tokio::test]
    async fn supports_multiple_timers_dedupe_and_daily_iana_timezone() {
        // 2026-06-15T05:00:00Z = 08:00 Europe/Moscow (UTC+3)
        let now_ms = 1_781_500_800_000i64 - 3 * 3600 * 1000;
        let h = Harness::new(
            "multi",
            now_ms,
            vec![worker("dev-1", "developer", "bind-1")],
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

    #[test]
    fn a_due_timer_and_an_answer_that_sets_one_both_end() {
        let start = 1_700_000_000_000;
        let h = Harness::new(
            "no-deadlock",
            start,
            vec![worker("dev-1", "developer", "b-dev")],
        );
        let asked = json!({ "agent": "dev-1", "order": "Look", "minutes": 1 });
        let set_done = json!({ "done": "The reminder is set." });
        let tick = |runtime: Arc<Runtime>| {
            std::thread::spawn(move || {
                let steps = tokio::runtime::Builder::new_current_thread()
                    .build()
                    .unwrap();
                steps.block_on(runtime.tick());
            })
        };
        assert_eq!(set_reminder_in(&h.runtime, &Value::Null, &asked), set_done);
        h.clock.set(start + 60_000);
        tick(h.runtime.clone()).join().unwrap();
        // The next slot falls while the answer to the last one is being settled, and asks for a timer.
        h.clock.set(start + 120_000);
        h.mail.asked.store(false, Ordering::Release);
        let held = h.mail.locked.lock().unwrap();
        let due = tick(h.runtime.clone());
        while !h.mail.asked.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        let (done, set) = std::sync::mpsc::channel();
        let runtime = h.runtime.clone();
        std::thread::spawn(move || done.send(set_reminder_in(&runtime, &Value::Null, &asked)));
        let set = set.recv_timeout(std::time::Duration::from_secs(10));
        drop(held);
        assert_eq!(set, Ok(set_done));
        due.join().unwrap();
    }
}
