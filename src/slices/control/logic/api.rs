//! Authoritative company clock and pause control scoped to the installed project.
//!
//! State is persisted atomically through [`app_platform::storage::Store`] at `state/control.json`
//! and mirrored into [`app_core::pause`] so all other slices can gate work without
//! importing `workspace/control` or each other:
//!
//! - Before starting new work (timers, background tasks, agent runs): check
//!   `app_core::pause::is_paused()` and snapshot `let gen = app_core::pause::epoch();`.
//! - Before committing results or launching follow-up steps after an `await`: check
//!   `app_core::pause::paused_since(gen)` to catch both an active pause and a fast
//!   pause-and-resume cycle.
//! - On resume, never replay external operations with unknown outcomes and never
//!   catch up missed ticks. This slice never touches external accounts.

use std::{
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use app_core::access::Access;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header, uri::Authority},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use app_platform::storage::{SliceStore, Store, StoreError};

const SLICE_ID: &str = "workspace/control";
const STATE_PATH: &str = "state/control.json";
const MAX_BODY: usize = 4 * 1024;
/// Upper bound on one-time legacy clock import (100 years in seconds).
const MAX_IMPORT_SECONDS: u64 = 100 * 365 * 24 * 3600;

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;
type Shared = Arc<Mutex<Service>>;
type Failure = (StatusCode, Value);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Persisted {
    paused: bool,
    elapsed_ms: u64,
    started_at_ms: Option<u64>,
    generation: u64,
    #[serde(default)]
    imported: bool,
}

enum Storage {
    Disk(SliceStore),
    #[cfg(test)]
    Memory,
}

impl Storage {
    fn read(&self) -> std::io::Result<Option<Persisted>> {
        match self {
            Storage::Disk(store) => store.read_json(STATE_PATH),
            #[cfg(test)]
            Storage::Memory => Ok(None),
        }
    }

    fn write(&self, value: &Persisted) -> Result<(), StoreError> {
        match self {
            Storage::Disk(store) => store.write_json(STATE_PATH, value),
            #[cfg(test)]
            Storage::Memory => Ok(()),
        }
    }
}

enum Slot {
    Ready { state: Persisted, persisted: bool },
    Corrupted,
}

struct Service {
    storage: Storage,
    slot: Slot,
    clock: Clock,
    publish_global: bool,
}

impl Service {
    fn restore(storage: Storage, clock: Clock, publish_global: bool) -> Self {
        let now_ms = clock();
        let slot = match storage.read() {
            Ok(Some(mut saved)) => {
                let resume_at = resume_mark(&saved);
                let mut persisted = true;
                if saved.paused {
                    saved.started_at_ms = None;
                } else if saved.started_at_ms.is_none() {
                    saved.started_at_ms = Some(now_ms);
                    persisted = false;
                }
                if publish_global {
                    app_core::pause::publish_resume_at_ms(resume_at);
                    app_core::pause::set(saved.paused);
                }
                Slot::Ready {
                    state: saved,
                    persisted,
                }
            }
            Ok(None) => {
                if publish_global {
                    app_core::pause::publish_resume_at_ms(None);
                    app_core::pause::set(false);
                }
                Slot::Ready {
                    state: Persisted {
                        paused: false,
                        elapsed_ms: 0,
                        started_at_ms: None,
                        generation: 0,
                        imported: false,
                    },
                    persisted: false,
                }
            }
            Err(_) => {
                // Fail-closed: never silently resume work if pause persistence is unreadable.
                if publish_global {
                    app_core::pause::publish_resume_at_ms(None);
                    app_core::pause::set(true);
                }
                Slot::Corrupted
            }
        };
        Self {
            storage,
            slot,
            clock,
            publish_global,
        }
    }

    fn snapshot(&mut self, can_control: bool) -> Result<Snapshot, Failure> {
        let now_ms = (self.clock)();
        let Slot::Ready { state, persisted } = &mut self.slot else {
            return Err(storage_corrupted());
        };
        if !state.paused && state.started_at_ms.is_none() {
            state.started_at_ms = Some(now_ms);
        }
        if !*persisted && self.storage.write(state).is_ok() {
            *persisted = true;
        }
        Ok(make_snapshot(state, now_ms, can_control))
    }

    fn transition(
        &mut self,
        target_paused: bool,
        expected_generation: u64,
    ) -> Result<Snapshot, Failure> {
        let now_ms = (self.clock)();
        let Slot::Ready { state, persisted } = &mut self.slot else {
            return Err(storage_corrupted());
        };
        if state.generation != expected_generation {
            return Err(stale_generation(state));
        }
        if state.paused == target_paused {
            let msg = if target_paused {
                "Работа компании уже приостановлена"
            } else {
                "Работа компании уже идёт"
            };
            return Err(conflict(msg, state));
        }
        let next = if target_paused {
            Persisted {
                paused: true,
                elapsed_ms: elapsed_ms(state, now_ms),
                started_at_ms: None,
                generation: state.generation.saturating_add(1),
                imported: state.imported,
            }
        } else {
            Persisted {
                paused: false,
                elapsed_ms: state.elapsed_ms,
                started_at_ms: Some(now_ms),
                generation: state.generation.saturating_add(1),
                imported: state.imported,
            }
        };
        save_to_storage(&self.storage, &next)?;
        *state = next;
        *persisted = true;
        if self.publish_global {
            if !state.paused {
                app_core::pause::publish_resume_at_ms(Some(now_ms));
            }
            app_core::pause::set(state.paused);
        }
        Ok(make_snapshot(state, now_ms, true))
    }

    fn import_once(&mut self, expected_generation: u64, seconds: u64) -> Result<Snapshot, Failure> {
        if seconds > MAX_IMPORT_SECONDS {
            return Err(error_json(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Некорректное значение накопленного времени",
            ));
        }
        let now_ms = (self.clock)();
        let Slot::Ready { state, persisted } = &mut self.slot else {
            return Err(storage_corrupted());
        };
        if state.generation != expected_generation {
            return Err(stale_generation(state));
        }
        if state.imported {
            return Err(conflict("Накопленное время уже было перенесено", state));
        }
        if state.paused {
            return Err(conflict("Нельзя перенести время во время паузы", state));
        }
        let current = elapsed_ms(state, now_ms);
        let imported_ms = seconds.saturating_mul(1000);
        let next = Persisted {
            paused: false,
            elapsed_ms: current.max(imported_ms),
            started_at_ms: Some(now_ms),
            generation: state.generation.saturating_add(1),
            imported: true,
        };
        save_to_storage(&self.storage, &next)?;
        *state = next;
        *persisted = true;
        Ok(make_snapshot(state, now_ms, true))
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    paused: bool,
    seconds: u64,
    elapsed_ms: u64,
    generation: u64,
    server_now_ms: u64,
    imported: bool,
    can_control: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TransitionRequest {
    generation: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportRequest {
    generation: u64,
    seconds: u64,
}

fn system_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn elapsed_ms(state: &Persisted, now_ms: u64) -> u64 {
    if state.paused {
        state.elapsed_ms
    } else {
        match state.started_at_ms {
            Some(start) => state
                .elapsed_ms
                .saturating_add(now_ms.saturating_sub(start)),
            None => state.elapsed_ms,
        }
    }
}

/// Time of the previous real resume, restored from persisted fields.
/// None for a first start, a bare counter import, a lost mark or a saved pause.
fn resume_mark(saved: &Persisted) -> Option<u64> {
    if saved.paused || saved.generation <= u64::from(saved.imported) {
        return None;
    }
    saved.started_at_ms
}

fn make_snapshot(state: &Persisted, now_ms: u64, can_control: bool) -> Snapshot {
    let elapsed = elapsed_ms(state, now_ms);
    Snapshot {
        paused: state.paused,
        seconds: elapsed / 1000,
        elapsed_ms: elapsed,
        generation: state.generation,
        server_now_ms: now_ms,
        imported: state.imported,
        can_control,
    }
}

pub(super) fn router() -> Router {
    #[cfg(not(test))]
    {
        let service = Service::restore(
            Storage::Disk(
                Store::configured()
                    .for_slice(SLICE_ID)
                    .unwrap_or_else(|e| panic!("{e}")),
            ),
            Arc::new(system_now_ms),
            true,
        );
        build_router(service)
    }
    #[cfg(test)]
    {
        let service = Service::restore(Storage::Memory, Arc::new(system_now_ms), false);
        build_router(service)
    }
}

fn build_router(service: Service) -> Router {
    let state: Shared = Arc::new(Mutex::new(service));
    Router::new()
        .route("/", get(get_status))
        .route("/pause", post(post_pause))
        .route("/resume", post(post_resume))
        .route("/import", post(post_import))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::map_response(no_store))
        .with_state(state)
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

fn error_json(status: StatusCode, message: &str) -> Failure {
    (status, json!({ "error": message }))
}

fn conflict(message: &str, state: &Persisted) -> Failure {
    (
        StatusCode::CONFLICT,
        json!({
            "error": message,
            "generation": state.generation,
            "paused": state.paused,
        }),
    )
}

fn stale_generation(state: &Persisted) -> Failure {
    conflict(
        "Состояние устарело. Обновите данные и повторите действие.",
        state,
    )
}

fn storage_corrupted() -> Failure {
    error_json(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Не удалось прочитать состояние управления компанией",
    )
}

fn save_to_storage(storage: &Storage, value: &Persisted) -> Result<(), Failure> {
    match storage.write(value) {
        Ok(()) => Ok(()),
        Err(StoreError::Quota) => Err(error_json(
            StatusCode::INSUFFICIENT_STORAGE,
            "Недостаточно места для сохранения состояния компании",
        )),
        Err(StoreError::OwnershipDenied(_) | StoreError::Io(_)) => Err(error_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось сохранить состояние управления компанией",
        )),
    }
}

fn fail((code, body): Failure) -> Response {
    (code, Json(body)).into_response()
}

fn local_authority(authority: &str) -> bool {
    if authority.contains('@') {
        return false;
    }
    let Ok(parsed) = authority.parse::<Authority>() else {
        return false;
    };
    matches!(
        parsed.host().to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "[::1]"
    )
}

fn valid_authority(authority: &str) -> bool {
    !authority.contains('@') && authority.parse::<Authority>().is_ok()
}

fn authorize(
    headers: &HeaderMap,
    access: Option<Extension<Access>>,
    mutate: bool,
) -> Result<bool, Failure> {
    let Some(Extension(access)) = access else {
        return Err(error_json(StatusCode::UNAUTHORIZED, "Войдите в проект"));
    };
    let Some(user) = &access.user else {
        return Err(error_json(StatusCode::UNAUTHORIZED, "Войдите в проект"));
    };

    if headers
        .get("sec-fetch-site")
        .is_some_and(|v| v != "same-origin" && v != "none")
    {
        return Err(error_json(StatusCode::FORBIDDEN, "Доступ закрыт"));
    }

    let host_count = headers.get_all(header::HOST).iter().count();
    if host_count > 1 {
        return Err(error_json(
            StatusCode::FORBIDDEN,
            "Запрос отклонён: требуется один заголовок Host",
        ));
    }
    let host = match headers.get(header::HOST) {
        Some(raw) => {
            let text = raw
                .to_str()
                .map_err(|_| error_json(StatusCode::FORBIDDEN, "Некорректный заголовок Host"))?;
            if !valid_authority(text) {
                return Err(error_json(
                    StatusCode::FORBIDDEN,
                    "Некорректный заголовок Host",
                ));
            }
            if !access.external && !local_authority(text) {
                return Err(error_json(
                    StatusCode::FORBIDDEN,
                    "Допустим только локальный адрес",
                ));
            }
            Some(text)
        }
        None => None,
    };

    let origin_count = headers.get_all(header::ORIGIN).iter().count();
    if origin_count > 1 {
        return Err(error_json(
            StatusCode::FORBIDDEN,
            "Несколько заголовков Origin",
        ));
    }
    let origin = match headers.get(header::ORIGIN) {
        Some(raw) => Some(
            raw.to_str()
                .map_err(|_| error_json(StatusCode::FORBIDDEN, "Некорректный заголовок Origin"))?,
        ),
        None => None,
    };

    if mutate {
        if access.external {
            return Err(error_json(
                StatusCode::FORBIDDEN,
                "Управление паузой доступно только локальному владельцу",
            ));
        }
        if !user.owner {
            return Err(error_json(
                StatusCode::FORBIDDEN,
                "Только владелец может управлять работой компании",
            ));
        }
        if headers.get("x-hornhoof").and_then(|v| v.to_str().ok()) != Some("bridge") {
            return Err(error_json(
                StatusCode::FORBIDDEN,
                "Запрос отклонён: нет заголовка X-Hornhoof",
            ));
        }
        let Some(host) = host else {
            return Err(error_json(
                StatusCode::FORBIDDEN,
                "Запрос отклонён: требуется заголовок Host",
            ));
        };
        let Some(origin) = origin else {
            return Err(error_json(
                StatusCode::FORBIDDEN,
                "Запрос отклонён: требуется заголовок Origin",
            ));
        };
        let Some(origin_host) = origin.strip_prefix("http://") else {
            return Err(error_json(
                StatusCode::FORBIDDEN,
                "Некорректный заголовок Origin",
            ));
        };
        if !origin_host.eq_ignore_ascii_case(host) {
            return Err(error_json(
                StatusCode::FORBIDDEN,
                "Origin не совпадает с Host",
            ));
        }
        return Ok(true);
    }

    if let Some(origin) = origin {
        let Some(host) = host else {
            return Err(error_json(
                StatusCode::FORBIDDEN,
                "Origin не совпадает с Host",
            ));
        };
        let expected_scheme = if access.external {
            "https://"
        } else {
            "http://"
        };
        let Some(origin_host) = origin.strip_prefix(expected_scheme) else {
            return Err(error_json(
                StatusCode::FORBIDDEN,
                "Некорректный заголовок Origin",
            ));
        };
        if !origin_host.eq_ignore_ascii_case(host) {
            return Err(error_json(
                StatusCode::FORBIDDEN,
                "Origin не совпадает с Host",
            ));
        }
    }

    Ok(user.owner && !access.external)
}

async fn get_status(
    State(service): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
) -> Response {
    let can_control = match authorize(&headers, access, false) {
        Ok(value) => value,
        Err(err) => return fail(err),
    };
    let Ok(mut guard) = service.lock() else {
        return fail(storage_corrupted());
    };
    match guard.snapshot(can_control) {
        Ok(snap) => Json(snap).into_response(),
        Err(err) => fail(err),
    }
}

async fn post_pause(
    State(service): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    body: Result<Json<TransitionRequest>, JsonRejection>,
) -> Response {
    handle_transition(service, headers, access, body, true)
}

async fn post_resume(
    State(service): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    body: Result<Json<TransitionRequest>, JsonRejection>,
) -> Response {
    handle_transition(service, headers, access, body, false)
}

fn handle_transition(
    service: Shared,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    body: Result<Json<TransitionRequest>, JsonRejection>,
    target_paused: bool,
) -> Response {
    if let Err(err) = authorize(&headers, access, true) {
        return fail(err);
    }
    let Ok(Json(req)) = body else {
        return fail(error_json(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Ожидается JSON вида {generation}",
        ));
    };
    let Ok(mut guard) = service.lock() else {
        return fail(storage_corrupted());
    };
    match guard.transition(target_paused, req.generation) {
        Ok(snap) => Json(snap).into_response(),
        Err(err) => fail(err),
    }
}

async fn post_import(
    State(service): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    body: Result<Json<ImportRequest>, JsonRejection>,
) -> Response {
    if let Err(err) = authorize(&headers, access, true) {
        return fail(err);
    }
    let Ok(Json(req)) = body else {
        return fail(error_json(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Ожидается JSON вида {generation, seconds}",
        ));
    };
    let Ok(mut guard) = service.lock() else {
        return fail(storage_corrupted());
    };
    match guard.import_once(req.generation, req.seconds) {
        Ok(snap) => Json(snap).into_response(),
        Err(err) => fail(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::access::Principal;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use std::{
        env, fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };
    use tower::ServiceExt;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir =
                env::temp_dir().join(format!("hornhoof-control-{tag}-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn store(&self, quota: u64) -> SliceStore {
            Store::new(self.0.clone(), quota)
                .for_slice(SLICE_ID)
                .unwrap()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fake_clock(start_ms: u64) -> (Arc<AtomicU64>, Clock) {
        let now = Arc::new(AtomicU64::new(start_ms));
        let reader = Arc::clone(&now);
        (now, Arc::new(move || reader.load(Ordering::SeqCst)))
    }

    fn access(owner: bool, external: bool) -> Access {
        Access {
            user: Some(Principal {
                id: if owner { "owner-1" } else { "member-1" }.into(),
                name: if owner { "Captain" } else { "Crew" }.into(),
                email: "user@example.test".into(),
                owner,
            }),
            external,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    fn anonymous(external: bool) -> Access {
        Access {
            user: None,
            external,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    fn test_router(store: SliceStore, clock: Clock, publish_global: bool) -> Router {
        build_router(Service::restore(
            Storage::Disk(store),
            clock,
            publish_global,
        ))
    }

    async fn read_json_response(response: Response) -> (StatusCode, HeaderMap, Value) {
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        let body = serde_json::from_slice(&bytes).unwrap();
        (status, headers, body)
    }

    fn post_request(path: &str, payload: Value, auth: Option<Access>) -> Request<Body> {
        let mut req = Request::post(path)
            .header(header::HOST, "127.0.0.1:3000")
            .header(header::ORIGIN, "http://127.0.0.1:3000")
            .header("x-hornhoof", "bridge")
            .header("sec-fetch-site", "same-origin")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap();
        if let Some(a) = auth {
            req.extensions_mut().insert(a);
        }
        req
    }

    fn get_request(auth: Option<Access>, host: &str) -> Request<Body> {
        let mut req = Request::get("/")
            .header(header::HOST, host)
            .header("sec-fetch-site", "same-origin")
            .body(Body::empty())
            .unwrap();
        if let Some(a) = auth {
            req.extensions_mut().insert(a);
        }
        req
    }

    #[tokio::test]
    async fn unauthenticated_and_non_owner_and_external_are_properly_gated() {
        let tmp = TempDir::new("auth");
        let (_now, clock) = fake_clock(10_000);
        let app = test_router(tmp.store(1024 * 1024), clock, false);

        // Unauthenticated GET and POST -> 401
        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(get_request(None, "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(anonymous(false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(post_request("/pause", json!({"generation": 0}), None))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        // Local member may GET (canControl=false), cannot POST pause/resume/import
        let (status, headers, body) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(access(false, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(body["canControl"], false);

        for path in ["/pause", "/resume", "/import"] {
            let payload = if path == "/import" {
                json!({"generation": 0, "seconds": 10})
            } else {
                json!({"generation": 0})
            };
            let (status, _, _) = read_json_response(
                app.clone()
                    .oneshot(post_request(
                        path,
                        payload.clone(),
                        Some(access(false, false)),
                    ))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "member {path}");

            // External owner also cannot POST
            let (status, _, _) = read_json_response(
                app.clone()
                    .oneshot(post_request(path, payload, Some(access(true, true))))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "external owner {path}");
        }

        // External member can GET status with matching HTTPS origin
        let mut req = Request::get("/")
            .header(header::HOST, "ship.example.com")
            .header(header::ORIGIN, "https://ship.example.com")
            .header("sec-fetch-site", "same-origin")
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(access(false, true));
        let (status, _, body) = read_json_response(app.clone().oneshot(req).await.unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["canControl"], false);
    }

    #[tokio::test]
    async fn rejects_csrf_and_cross_origin_and_malformed_requests() {
        let tmp = TempDir::new("csrf");
        let (_now, clock) = fake_clock(10_000);
        let app = test_router(tmp.store(1024 * 1024), clock, false);

        // Missing X-Hornhoof
        let mut req = Request::post("/pause")
            .header(header::HOST, "127.0.0.1:3000")
            .header(header::ORIGIN, "http://127.0.0.1:3000")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"generation":0}"#))
            .unwrap();
        req.extensions_mut().insert(access(true, false));
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );

        // Cross-origin Origin
        let mut req = Request::post("/pause")
            .header(header::HOST, "127.0.0.1:3000")
            .header(header::ORIGIN, "http://evil.example")
            .header("x-hornhoof", "bridge")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"generation":0}"#))
            .unwrap();
        req.extensions_mut().insert(access(true, false));
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );

        // Cross-site Sec-Fetch-Site
        let mut req = Request::post("/pause")
            .header(header::HOST, "127.0.0.1:3000")
            .header(header::ORIGIN, "http://127.0.0.1:3000")
            .header("x-hornhoof", "bridge")
            .header("sec-fetch-site", "cross-site")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"generation":0}"#))
            .unwrap();
        req.extensions_mut().insert(access(true, false));
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );

        // Unknown JSON field rejected with 422
        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/pause",
                    json!({"generation": 0, "extra": true}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn authoritative_clock_freezes_on_pause_persists_across_restart_and_resumes_without_catchup()
     {
        let tmp = TempDir::new("lifecycle");
        let (now, clock) = fake_clock(1_000_000);
        let app = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);

        // First authenticated admission starts the clock at 0
        let (status, _, body) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["seconds"], 0);
        assert_eq!(body["elapsedMs"], 0);

        // Advances while running
        now.store(1_015_400, Ordering::SeqCst);
        let (status, _, body) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["seconds"], 15);
        assert_eq!(body["elapsedMs"], 15_400);
        assert_eq!(body["generation"], 0);
        assert_eq!(body["canControl"], true);

        // Pause freezes elapsed at 15.4s
        let (status, _, body) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/pause",
                    json!({"generation": 0}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], true);
        assert_eq!(body["seconds"], 15);
        assert_eq!(body["elapsedMs"], 15_400);
        assert_eq!(body["generation"], 1);

        // Stale generation is rejected with 409
        let (status, _, stale_body) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/resume",
                    json!({"generation": 0}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(stale_body["generation"], 1);
        assert_eq!(stale_body["paused"], true);

        // Even 10 minutes later and after a full server restart, pause persists and elapsed stays frozen
        now.store(1_615_400, Ordering::SeqCst);
        let restarted = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);
        let (status, _, body) = read_json_response(
            restarted
                .clone()
                .oneshot(get_request(Some(access(false, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], true);
        assert_eq!(body["seconds"], 15);
        assert_eq!(body["elapsedMs"], 15_400);
        assert_eq!(body["generation"], 1);

        // Explicit resume continues from 15.4s without catching up the 10 paused minutes
        let (status, _, body) = read_json_response(
            restarted
                .clone()
                .oneshot(post_request(
                    "/resume",
                    json!({"generation": 1}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["seconds"], 15);
        assert_eq!(body["elapsedMs"], 15_400);
        assert_eq!(body["generation"], 2);

        now.store(1_620_000, Ordering::SeqCst);
        let (status, _, body) = read_json_response(
            restarted
                .clone()
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["seconds"], 20);
        assert_eq!(body["elapsedMs"], 20_000);
    }

    #[tokio::test]
    async fn import_existing_seconds_succeeds_once_and_rejects_repeats() {
        let tmp = TempDir::new("import");
        let (now, clock) = fake_clock(500_000);
        let app = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);

        // Reject out-of-range import
        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/import",
                    json!({"generation": 0, "seconds": MAX_IMPORT_SECONDS + 1}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        // Valid one-time import of 3600s
        let (status, _, body) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/import",
                    json!({"generation": 0, "seconds": 3600}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["seconds"], 3600);
        assert_eq!(body["imported"], true);
        assert_eq!(body["generation"], 1);

        // Second import with updated generation is rejected
        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/import",
                    json!({"generation": 1, "seconds": 9999}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // Clock continues forward from 3600s
        now.store(505_000, Ordering::SeqCst);
        let (_, _, body) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(body["seconds"], 3605);
    }

    #[tokio::test]
    async fn restores_and_publishes_global_pause_gate_and_fails_closed_on_corruption() {
        let _guard = app_platform::work::pause_test_guard().await;
        let tmp = TempDir::new("global");
        let (_now, clock) = fake_clock(100_000);

        app_core::pause::set(false);
        let app = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), true);
        assert!(!app_core::pause::is_paused());
        let before = app_core::pause::epoch();

        // Pause publishes to app_core::pause
        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/pause",
                    json!({"generation": 0}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(app_core::pause::is_paused());
        assert!(app_core::pause::paused_since(before));

        // Simulate restart: reset global flag, then restore from Store -> immediately paused again
        app_core::pause::set(false);
        assert!(!app_core::pause::is_paused());
        let restored = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), true);
        assert!(app_core::pause::is_paused());

        // Resume publishes running state while prior generation stays invalidated
        let (status, _, _) = read_json_response(
            restored
                .oneshot(post_request(
                    "/resume",
                    json!({"generation": 1}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(!app_core::pause::is_paused());
        assert!(app_core::pause::paused_since(before));

        // Corrupted file fails closed (paused=true and 500 on GET)
        fs::create_dir_all(tmp.0.join("state")).unwrap();
        fs::write(tmp.0.join(STATE_PATH), "{broken").unwrap();
        let broken = test_router(tmp.store(1024 * 1024), clock, true);
        assert!(app_core::pause::is_paused());
        let (status, _, _) = read_json_response(
            broken
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);

        app_core::pause::set(false);
    }

    #[tokio::test]
    async fn quota_failure_returns_507_and_does_not_mutate_state() {
        let tmp = TempDir::new("quota");
        let (_now, clock) = fake_clock(10_000);
        let app = test_router(tmp.store(8), clock, false);

        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/pause",
                    json!({"generation": 0}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::INSUFFICIENT_STORAGE);

        let (status, _, body) = read_json_response(
            app.oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["generation"], 0);
    }

    #[test]
    fn resume_mark_requires_real_exit_from_pause() {
        let p = |paused, started_at_ms, generation, imported| Persisted {
            paused,
            elapsed_ms: 0,
            started_at_ms,
            generation,
            imported,
        };
        assert_eq!(resume_mark(&p(false, Some(5), 0, false)), None);
        assert_eq!(resume_mark(&p(false, Some(5), 1, true)), None);
        assert_eq!(resume_mark(&p(true, None, 1, false)), None);
        assert_eq!(resume_mark(&p(false, None, 2, false)), None);
        assert_eq!(resume_mark(&p(false, Some(7), 2, false)), Some(7));
        assert_eq!(resume_mark(&p(false, Some(9), 2, true)), Some(9));
    }

    #[tokio::test]
    async fn default_test_router_uses_memory_and_requires_auth() {
        let req = Request::get("/").body(Body::empty()).unwrap();
        let res = router().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn fresh_start_does_not_backcount_delay_before_first_snapshot_and_keeps_running_across_reboot()
     {
        let tmp = TempDir::new("fresh-snapshot");
        let (now, clock) = fake_clock(1_000_000);
        let app = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);

        // 3m27s pass before first authenticated bridge admission; rejected requests never start clock
        now.store(1_100_000, Ordering::SeqCst);
        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(get_request(None, "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/resume",
                    json!({"generation": 0}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(!tmp.0.join(STATE_PATH).exists());

        now.store(1_207_000, Ordering::SeqCst);
        let (status, _, body) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["seconds"], 0);
        assert_eq!(body["elapsedMs"], 0);
        assert_eq!(body["generation"], 0);
        assert!(tmp.0.join(STATE_PATH).exists());

        // Clock advances normally and persists active running time across server reboot
        now.store(1_222_400, Ordering::SeqCst);
        let restarted = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);
        now.store(1_232_400, Ordering::SeqCst);
        let (status, _, body) = read_json_response(
            restarted
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["seconds"], 25);
        assert_eq!(body["elapsedMs"], 25_400);
    }

    #[tokio::test]
    async fn delay_before_first_transition_or_import_never_backcounts_and_upgrade_active_clock_preserves()
     {
        // Delay before first POST /pause (no prior GET) freezes at 0s, not idle process time
        let tmp_pause = TempDir::new("fresh-pause");
        let (now_p, clock_p) = fake_clock(1_000_000);
        let app_p = test_router(tmp_pause.store(1024 * 1024), Arc::clone(&clock_p), false);
        now_p.store(1_207_000, Ordering::SeqCst);
        let (status, _, body) = read_json_response(
            app_p
                .oneshot(post_request(
                    "/pause",
                    json!({"generation": 0}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], true);
        assert_eq!(body["seconds"], 0);
        assert_eq!(body["elapsedMs"], 0);
        assert_eq!(body["generation"], 1);

        // Delay before first POST /import does not back-count idle time over smaller legacy seconds
        let tmp_imp = TempDir::new("fresh-import");
        let (now_i, clock_i) = fake_clock(1_000_000);
        let app_i = test_router(tmp_imp.store(1024 * 1024), Arc::clone(&clock_i), false);
        now_i.store(1_207_000, Ordering::SeqCst);
        let (status, _, body) = read_json_response(
            app_i
                .clone()
                .oneshot(post_request(
                    "/import",
                    json!({"generation": 0, "seconds": 60}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["seconds"], 60);
        assert_eq!(body["elapsedMs"], 60_000);
        assert_eq!(body["imported"], true);

        // Existing/upgraded active state file with started_at_ms=null resumes active clock on restore
        let tmp_upg = TempDir::new("upgrade-active");
        fs::create_dir_all(tmp_upg.0.join("state")).unwrap();
        fs::write(
            tmp_upg.0.join(STATE_PATH),
            r#"{"paused":false,"elapsed_ms":10000,"started_at_ms":null,"generation":2,"imported":false}"#,
        )
        .unwrap();
        let (now_u, clock_u) = fake_clock(2_000_000);
        let app_u = test_router(tmp_upg.store(1024 * 1024), Arc::clone(&clock_u), false);
        now_u.store(2_015_000, Ordering::SeqCst);
        let (status, _, body) = read_json_response(
            app_u
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["seconds"], 25);
        assert_eq!(body["elapsedMs"], 25_000);
    }
}
