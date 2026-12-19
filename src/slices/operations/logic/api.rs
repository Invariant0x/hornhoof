//! Срез workspace/operations: серверная редукция сигналов наблюдения за командой.
//! Срез не запускает собственный периодический планировщик: обход инициируется
//! локальным владельцем или внутренним расписанием через POST /check.

#[path = "model.rs"]
mod model;

use std::{
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use app_core::{access::Access, activity::Signal};
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use app_platform::storage::{SliceStore, Store, StoreError};
use model::{
    DEFAULT_INTERVAL_MS, DEFAULT_TIMEOUT_MS, InspectError, OperationsStore, WorkingSet,
    after_resume, clamp_duration, inspect, read_report, shift_issues_after_resume,
};

const SLICE_ID: &str = "workspace/operations";
const STORE_PATH: &str = "state/operations.json";
const MAX_BODY: usize = 16 * 1024;
static STORE_LOCK: Mutex<()> = Mutex::new(());

type WorkingSetSource = Arc<dyn Fn() -> Option<Value> + Send + Sync>;
type SignalsSource = Arc<dyn Fn() -> Vec<Signal> + Send + Sync>;
type ClockSource = Arc<dyn Fn() -> u64 + Send + Sync>;
type PausedSource = Arc<dyn Fn() -> bool + Send + Sync>;
type ResumedSource = Arc<dyn Fn() -> Option<u64> + Send + Sync>;
type StoreSource = Arc<dyn Fn() -> SliceStore + Send + Sync>;

#[derive(Clone)]
struct Deps {
    store: StoreSource,
    working_set: WorkingSetSource,
    signals: SignalsSource,
    clock: ClockSource,
    paused: PausedSource,
    resumed: ResumedSource,
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| {
                Store::configured()
                    .for_slice(SLICE_ID)
                    .unwrap_or_else(|e| panic!("{e}"))
            }),
            working_set: Arc::new(app_platform::documents::working_set),
            signals: Arc::new(app_core::activity::snapshot),
            clock: Arc::new(now_ms),
            paused: Arc::new(app_core::pause::is_paused),
            resumed: Arc::new(app_core::pause::last_resumed_at_ms),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WatchQuery {
    member_id: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CheckRequest {
    member_id: Option<String>,
    timeout_ms: Option<u64>,
    interval_ms: Option<u64>,
}

type Failure = (StatusCode, &'static str);

pub(super) fn router() -> Router {
    routes(Deps::production())
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route("/", get(get_watch))
        .route(
            "/check",
            post(run_check).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .layer(middleware::map_response(no_store))
        .with_state(deps)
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
        return Err((
            StatusCode::UNAUTHORIZED,
            "Требуется локальный вход владельца",
        ));
    };
    if access.external {
        return Err((
            StatusCode::FORBIDDEN,
            "Операционный контроль доступен только локально",
        ));
    }
    let Some(user) = access.user else {
        return Err((StatusCode::UNAUTHORIZED, "Войдите в проект"));
    };
    if !user.owner {
        return Err((StatusCode::FORBIDDEN, "Только для владельца"));
    }
    Ok(())
}

fn validate_member_id(value: Option<String>) -> Result<Option<String>, Failure> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Некорректный идентификатор сотрудника",
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn load_store(store: &SliceStore) -> Result<OperationsStore, Failure> {
    store
        .read_json(STORE_PATH)
        .map(Option::unwrap_or_default)
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Не удалось прочитать журнал дежурного",
            )
        })
}

fn save_store(store: &SliceStore, data: &OperationsStore) -> Result<(), Failure> {
    store.write_json(STORE_PATH, data).map_err(|err| match err {
        StoreError::Quota => (
            StatusCode::INSUFFICIENT_STORAGE,
            "Недостаточно места для сохранения журнала дежурного",
        ),
        StoreError::OwnershipDenied(_) | StoreError::Io(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось сохранить журнал дежурного",
        ),
    })
}

async fn get_watch(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Query(query): Query<WatchQuery>,
) -> Response {
    if let Err(err) = require_local_owner(access) {
        return fail(err);
    }
    let member_id = match validate_member_id(query.member_id) {
        Ok(id) => id,
        Err(err) => return fail(err),
    };

    let result = tokio::task::spawn_blocking(move || -> Result<Value, Failure> {
        let _guard = STORE_LOCK.lock().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Хранилище операций недоступно",
            )
        })?;
        let store = (deps.store)();
        let saved = load_store(&store)?;
        let ws = (deps.working_set)().and_then(WorkingSet::from_value);
        let report = read_report(
            &saved,
            ws.as_ref(),
            member_id.as_deref(),
            DEFAULT_TIMEOUT_MS,
        );
        serde_json::to_value(report).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Не удалось подготовить отчёт дежурного",
            )
        })
    })
    .await;

    match result {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(err)) => fail(err),
        Err(_) => fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось выполнить чтение журнала дежурного",
        )),
    }
}

async fn run_check(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    body: Bytes,
) -> Response {
    if let Err(err) = require_local_owner(access) {
        return fail(err);
    }

    let req: CheckRequest = if body.is_empty() {
        CheckRequest::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(parsed) => parsed,
            Err(_) => {
                return fail((
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "Некорректные параметры проверки",
                ));
            }
        }
    };

    let member_id = match validate_member_id(req.member_id) {
        Ok(id) => id,
        Err(err) => return fail(err),
    };
    let timeout_ms = clamp_duration(req.timeout_ms, DEFAULT_TIMEOUT_MS);
    let interval_ms = clamp_duration(req.interval_ms, DEFAULT_INTERVAL_MS);

    let result = tokio::task::spawn_blocking(move || -> Result<Value, Failure> {
        let _guard = STORE_LOCK.lock().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Хранилище операций недоступно",
            )
        })?;
        let Some(ws) = (deps.working_set)().and_then(WorkingSet::from_value) else {
            return Err((
                StatusCode::CONFLICT,
                "Дежурный сотрудник с навыком ops-task-watch не нанят",
            ));
        };
        let store = (deps.store)();
        let mut saved = load_store(&store)?;
        // While work is paused nothing new is judged or written; after the resume silence is
        // counted from the resume, never from the last signal before the pause.
        if (deps.paused)() {
            let report = read_report(&saved, Some(&ws), member_id.as_deref(), timeout_ms);
            return serde_json::to_value(report).map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Не удалось подготовить отчёт проверки",
                )
            });
        }
        shift_issues_after_resume(&mut saved, (deps.resumed)());
        let mut signals = (deps.signals)();
        after_resume(&mut signals, (deps.resumed)());
        let now = (deps.clock)();
        let report = inspect(
            &mut saved,
            &ws,
            &signals,
            now,
            member_id.as_deref(),
            timeout_ms,
            interval_ms,
        )
        .map_err(|err| match err {
            InspectError::NotHired => (
                StatusCode::CONFLICT,
                "Дежурный сотрудник с навыком ops-task-watch не нанят",
            ),
        })?;
        save_store(&store, &saved)?;
        serde_json::to_value(report).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Не удалось подготовить отчёт проверки",
            )
        })
    })
    .await;

    match result {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(err)) => fail(err),
        Err(_) => fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось выполнить проверку дежурного",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{
        access::Principal,
        activity::{Source, State},
    };
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };
    use tower::ServiceExt;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("hornhoof-ops-{label}-{}-{seq}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn store(&self) -> SliceStore {
            Store::new(self.0.clone(), 16 * 1024 * 1024)
                .for_slice(SLICE_ID)
                .unwrap()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn access(owner: bool, external: bool, logged_in: bool) -> Access {
        Access {
            user: logged_in.then(|| Principal {
                id: if owner { "captain" } else { "guest" }.into(),
                name: "User".into(),
                email: "user@example.test".into(),
                owner,
            }),
            external,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    fn sample_working_set(hired: bool) -> Value {
        let mut members = vec![json!({
            "id": "dev-1",
            "kind": "agent",
            "managerId": "lead-1",
            "subscriptionId": "sub-1",
            "skills": ["code"]
        })];
        if hired {
            members.push(json!({
                "id": "ops-watcher-7",
                "kind": "agent",
                "skills": ["ops-task-watch"]
            }));
        }
        json!({
            "revision": 3,
            "members": members,
            "subscriptions": [{ "id": "sub-1", "enabled": true, "machineId": "m-1" }],
            "machines": [{ "id": "m-1", "online": true }],
            "tasks": [{ "id": "t-1", "ownerIds": ["dev-1"], "status": "active" }]
        })
    }

    async fn read_json(res: Response) -> (StatusCode, Value) {
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 256 * 1024).await.unwrap();
        let json = serde_json::from_slice(&bytes).unwrap();
        (status, json)
    }

    #[tokio::test]
    async fn enforces_local_owner_access_and_allows_trusted_internal_worker() {
        let dir = TempDir::new("auth");
        let store = dir.store();
        let app = routes(Deps {
            store: Arc::new(move || store.clone()),
            working_set: Arc::new(|| Some(sample_working_set(true))),
            signals: Arc::new(Vec::new),
            clock: Arc::new(|| 1_000_000),
            paused: Arc::new(|| false),
            resumed: Arc::new(|| None),
        });

        // Missing Access extension -> 401
        let req = Request::get("/").body(Body::empty()).unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );

        // Unauthenticated -> 401
        let mut req = Request::get("/").body(Body::empty()).unwrap();
        req.extensions_mut().insert(access(false, false, false));
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );

        // Non-owner -> 403
        let mut req = Request::post("/check").body(Body::empty()).unwrap();
        req.extensions_mut().insert(access(false, false, true));
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );

        // External owner -> 403
        let mut req = Request::post("/check").body(Body::empty()).unwrap();
        req.extensions_mut().insert(access(true, true, true));
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );

        // Local owner / trusted internal worker via Extension<Access> -> 200
        let mut req = Request::post("/check").body(Body::empty()).unwrap();
        req.extensions_mut().insert(access(true, false, true));
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        let (status, body) = read_json(res).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["operatorId"], "ops-watcher-7");
        assert_eq!(body["lastCheck"], 1_000_000);
        assert_eq!(body["nextCheck"], 1_000_000 + DEFAULT_INTERVAL_MS);
    }

    #[tokio::test]
    async fn refuses_check_when_not_hired_and_does_not_persist() {
        let dir = TempDir::new("not-hired");
        let store = dir.store();
        let store_check = dir.store();
        let app = routes(Deps {
            store: Arc::new(move || store.clone()),
            working_set: Arc::new(|| Some(sample_working_set(false))),
            signals: Arc::new(Vec::new),
            clock: Arc::new(|| 1_000_000),
            paused: Arc::new(|| false),
            resumed: Arc::new(|| None),
        });

        // GET returns hired: false without operatorId
        let mut req = Request::get("/").body(Body::empty()).unwrap();
        req.extensions_mut().insert(access(true, false, true));
        let (status, body) = read_json(app.clone().oneshot(req).await.unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["hired"], false);
        assert!(body.get("operatorId").is_none());
        assert_eq!(body["issues"], json!([]));

        // POST /check refuses with 409
        let mut req = Request::post("/check").body(Body::empty()).unwrap();
        req.extensions_mut().insert(access(true, false, true));
        let (status, body) = read_json(app.clone().oneshot(req).await.unwrap()).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(body["error"].as_str().is_some());
        assert!(
            store_check
                .read_json::<OperationsStore>(STORE_PATH)
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn persists_inspection_dedup_and_verified_recovery_per_watcher() {
        let dir = TempDir::new("persist");
        let store = dir.store();
        let signals: Arc<Mutex<Vec<Signal>>> = Arc::new(Mutex::new(vec![Signal {
            source: Source::Agent,
            subject: "dev-1".into(),
            state: State::Working,
            since_ms: 100_000,
            at_ms: 100_000,
        }]));
        let clock = Arc::new(AtomicU64::new(100_000 + DEFAULT_TIMEOUT_MS));

        let signals_ref = signals.clone();
        let clock_ref = clock.clone();
        let app = routes(Deps {
            store: Arc::new(move || store.clone()),
            working_set: Arc::new(|| Some(sample_working_set(true))),
            signals: Arc::new(move || signals_ref.lock().unwrap().clone()),
            clock: Arc::new(move || clock_ref.load(Ordering::Relaxed)),
            paused: Arc::new(|| false),
            resumed: Arc::new(|| None),
        });

        // First check detects agent_silent
        let mut req = Request::post("/check").body(Body::empty()).unwrap();
        req.extensions_mut().insert(access(true, false, true));
        let (status, body) = read_json(app.clone().oneshot(req).await.unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["issues"].as_array().unwrap().len(), 1);
        assert_eq!(body["issues"][0]["id"], "agent-silent:dev-1");
        assert_eq!(body["issues"][0]["escalation"]["level"], "operator");

        // GET reads persisted state without re-running check
        let mut req = Request::get("/").body(Body::empty()).unwrap();
        req.extensions_mut().insert(access(true, false, true));
        let (status, body) = read_json(app.clone().oneshot(req).await.unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["issues"].as_array().unwrap().len(), 1);
        assert_eq!(body["lastCheck"], 100_000 + DEFAULT_TIMEOUT_MS);

        // Second check after explicit Recovered signal verifies recovery
        let recovered_at = 100_000 + DEFAULT_TIMEOUT_MS + 30_000;
        clock.store(recovered_at + 1_000, Ordering::Relaxed);
        *signals.lock().unwrap() = vec![Signal {
            source: Source::Agent,
            subject: "dev-1".into(),
            state: State::Recovered,
            since_ms: recovered_at,
            at_ms: recovered_at,
        }];
        let mut req = Request::post("/check").body(Body::empty()).unwrap();
        req.extensions_mut().insert(access(true, false, true));
        let (status, body) = read_json(app.clone().oneshot(req).await.unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "ok");
        assert!(body["issues"].as_array().unwrap().is_empty());
        assert_eq!(body["history"].as_array().unwrap().len(), 1);
        assert_eq!(body["history"][0]["recovery"]["status"], "verified");
        assert_eq!(body["history"][0]["recovery"]["verifiedAt"], recovered_at);
    }

    #[tokio::test]
    async fn a_pause_is_not_silence_checks_stay_quiet_and_the_timer_restarts_at_the_resume() {
        let dir = TempDir::new("pause");
        let store = dir.store();
        let silent = vec![Signal {
            source: Source::Agent,
            subject: "dev-1".into(),
            state: State::Working,
            since_ms: 100_000,
            at_ms: 100_000,
        }];
        let clock = Arc::new(AtomicU64::new(100_000 + DEFAULT_TIMEOUT_MS * 6));
        let paused = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let resumed: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
        let (clock_ref, paused_ref, resumed_ref) = (clock.clone(), paused.clone(), resumed.clone());
        let app = routes(Deps {
            store: Arc::new(move || store.clone()),
            working_set: Arc::new(|| Some(sample_working_set(true))),
            signals: Arc::new(move || silent.clone()),
            clock: Arc::new(move || clock_ref.load(Ordering::Relaxed)),
            paused: Arc::new(move || paused_ref.load(Ordering::Relaxed)),
            resumed: Arc::new(move || *resumed_ref.lock().unwrap()),
        });
        let check = || async {
            let mut req = Request::post("/check").body(Body::empty()).unwrap();
            req.extensions_mut().insert(access(true, false, true));
            read_json(app.clone().oneshot(req).await.unwrap()).await
        };
        // An hour of pause: nothing is judged and nothing is written.
        let (status, body) = check().await;
        assert_eq!(status, StatusCode::OK);
        assert!(body["issues"].as_array().unwrap().is_empty());
        assert!(!dir.0.join("state/operations.json").exists());
        // Just after the resume the old signal is not silence.
        let resume = 100_000 + DEFAULT_TIMEOUT_MS * 6;
        paused.store(false, Ordering::Relaxed);
        *resumed.lock().unwrap() = Some(resume);
        clock.store(resume + 60_000, Ordering::Relaxed);
        assert!(check().await.1["issues"].as_array().unwrap().is_empty());
        // Ten silent minutes after the resume it is.
        clock.store(resume + DEFAULT_TIMEOUT_MS, Ordering::Relaxed);
        let body = check().await.1;
        assert_eq!(body["issues"][0]["id"], "agent-silent:dev-1");
        assert_eq!(body["issues"][0]["escalation"]["level"], "operator");
    }

    #[tokio::test]
    async fn a_pause_does_not_raise_the_escalation_of_an_issue_open_before_it() {
        let dir = TempDir::new("pause-level");
        let store = dir.store();
        let t0 = 100_000;
        let signals = vec![Signal {
            source: Source::Agent,
            subject: "dev-1".into(),
            state: State::Working,
            since_ms: t0,
            at_ms: t0,
        }];
        let clock = Arc::new(AtomicU64::new(t0 + DEFAULT_TIMEOUT_MS));
        let paused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let resumed: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
        let (clock_ref, paused_ref, resumed_ref) = (clock.clone(), paused.clone(), resumed.clone());
        let app = routes(Deps {
            store: Arc::new(move || store.clone()),
            working_set: Arc::new(|| Some(sample_working_set(true))),
            signals: Arc::new(move || signals.clone()),
            clock: Arc::new(move || clock_ref.load(Ordering::Relaxed)),
            paused: Arc::new(move || paused_ref.load(Ordering::Relaxed)),
            resumed: Arc::new(move || *resumed_ref.lock().unwrap()),
        });
        let check = || async {
            let mut req = Request::post("/check").body(Body::empty()).unwrap();
            req.extensions_mut().insert(access(true, false, true));
            read_json(app.clone().oneshot(req).await.unwrap()).await.1
        };
        assert_eq!(
            check().await["issues"][0]["escalation"]["level"],
            "operator"
        );
        // An hour of pause, then the resume.
        paused.store(true, Ordering::Relaxed);
        clock.store(t0 + DEFAULT_TIMEOUT_MS + 60 * 60_000, Ordering::Relaxed);
        check().await;
        paused.store(false, Ordering::Relaxed);
        *resumed.lock().unwrap() = Some(t0 + DEFAULT_TIMEOUT_MS + 60 * 60_000);
        clock.fetch_add(60_000, Ordering::Relaxed);
        let body = check().await;
        // The second check climbs one step, as it would without any pause; the hour does not.
        assert_eq!(
            body["issues"][0]["escalation"]["level"], "manager",
            "{body}"
        );
        assert_eq!(body["issues"][0]["escalation"]["step"], 2);
        // Real silence after the resume still climbs.
        clock.fetch_add(DEFAULT_TIMEOUT_MS * 5, Ordering::Relaxed);
        assert_eq!(check().await["issues"][0]["escalation"]["level"], "owner");
    }

    #[test]
    fn running_and_progress_signals_count_as_seen_at_the_resume_only() {
        let mut signals = vec![
            Signal {
                source: Source::Agent,
                subject: "a".into(),
                state: State::Working,
                since_ms: 5,
                at_ms: 5,
            },
            Signal {
                source: Source::Agent,
                subject: "b".into(),
                state: State::Failure,
                since_ms: 5,
                at_ms: 5,
            },
            Signal {
                source: Source::Agent,
                subject: "c".into(),
                state: State::Progress,
                since_ms: 5,
                at_ms: 900,
            },
        ];
        after_resume(&mut signals, Some(100));
        assert_eq!(
            signals.iter().map(|s| s.at_ms).collect::<Vec<_>>(),
            [100, 5, 900]
        );
        after_resume(&mut signals, None);
        assert_eq!(signals[0].at_ms, 100);
    }

    #[tokio::test]
    async fn production_router_rejects_unauthenticated_requests() {
        let req = Request::get("/").body(Body::empty()).unwrap();
        let res = router().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
}
