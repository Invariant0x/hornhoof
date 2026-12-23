//! Authoritative company clock and pause control scoped to the installed project.
//!
//! State is persisted atomically through [`app_platform::storage::Store`] at `state/control.json`
//! and mirrored into [`app_core::pause`] so all other slices can gate work without
//! importing `shared/control` or each other:
//!
//! - Before starting new work (timers, background tasks, agent runs): check
//!   `app_core::pause::is_paused()` and snapshot `let gen = app_core::pause::epoch();`.
//! - Before committing results or launching follow-up steps after an `await`: check
//!   `app_core::pause::paused_since(gen)` to catch both an active pause and a fast
//!   pause-and-resume cycle.
//! - On resume, never replay external operations with unknown outcomes and never
//!   catch up missed ticks. This slice never touches external accounts.

use std::sync::{Arc, Mutex};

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

use app_platform::{
    origin::{self, BadOrigin},
    storage::{SliceStore, Store, StoreError},
};

const SLICE_ID: &str = "shared/control";
const STATE_PATH: &str = "state/control.json";
const MAX_BODY: usize = 4 * 1024;
/// Upper bound on one-time legacy clock import (100 years in seconds).
const MAX_IMPORT_SECONDS: u64 = 100 * 365 * 24 * 3600;

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;
type Shared = Arc<Mutex<Service>>;
/// What the project's public records say of the launch: `None` when they could not be read; then `None` while no
/// plan is approved; inside, when the first work was handed out or came back, `None` while there is no such trace.
type Launch = Arc<dyn Fn() -> Option<Option<Option<u64>>> + Send + Sync>;
type Failure = (StatusCode, Value);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Persisted {
    paused: bool,
    elapsed_ms: u64,
    started_at_ms: Option<u64>,
    generation: u64,
    #[serde(default)]
    imported: bool,
    /// The project already had work when this clock was born (an upgraded project). Only then may the one-time
    /// legacy counter of a browser be imported; a new project starts at zero. Decided once, at birth, by the
    /// server; a file written before this rule has no mark and refuses the import (fail-closed).
    #[serde(default)]
    legacy: bool,
    /// When the first approved plan was launched: the count runs from here. Unset until then, and in a file of an
    /// older version, whose clock ran since the ship's birth.
    #[serde(default)]
    launched_at_ms: Option<u64>,
}

enum Storage {
    Disk(SliceStore),
    #[cfg(test)]
    Memory,
    /// A disk store whose writes fail while the flag is set: as a full disk (`true` in the last field) or with
    /// a plain I/O error.
    #[cfg(test)]
    Flaky(SliceStore, Arc<std::sync::atomic::AtomicBool>, bool),
}

impl Storage {
    fn read(&self) -> std::io::Result<Option<Persisted>> {
        match self {
            Storage::Disk(store) => store.read_json(STATE_PATH),
            #[cfg(test)]
            Storage::Memory => Ok(None),
            #[cfg(test)]
            Storage::Flaky(store, _, _) => store.read_json(STATE_PATH),
        }
    }

    fn write(&self, value: &Persisted) -> Result<(), StoreError> {
        match self {
            Storage::Disk(store) => store.write_json(STATE_PATH, value),
            #[cfg(test)]
            Storage::Memory => Ok(()),
            #[cfg(test)]
            Storage::Flaky(store, failing, full_disk) => {
                if !failing.load(std::sync::atomic::Ordering::SeqCst) {
                    store.write_json(STATE_PATH, value)
                } else if *full_disk {
                    Err(StoreError::Quota)
                } else {
                    Err(StoreError::Io(std::io::Error::other("disk is failing")))
                }
            }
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
    launch: Launch,
}

impl Service {
    /// `existed`: the project had work before this clock was born. Asked only when no state is saved yet.
    fn restore(
        storage: Storage,
        clock: Clock,
        publish_global: bool,
        existed: bool,
        launch: Launch,
    ) -> Self {
        let slot = Self::read_slot(&storage, clock(), publish_global, existed);
        let mut service = Self {
            storage,
            slot,
            clock,
            publish_global,
            launch,
        };
        // At once after an update: what reads the record sees the cut clock before anyone looks at it.
        if service.refresh()
            && let Slot::Ready { state, persisted } = &mut service.slot
        {
            *persisted = service.storage.write(state).is_ok();
        }
        service
    }

    /// The record as a request is to see it: read, and counted from the launch. Whether the count changed it.
    fn refresh(&mut self) -> bool {
        self.reread();
        let now_ms = (self.clock)();
        let Slot::Ready { state, persisted } = &mut self.slot else {
            return false;
        };
        let changed = count_from_launch(state, &self.launch, now_ms);
        *persisted &= !changed;
        changed
    }

    /// A record that could not be read is read again: a busy disk at the start must not stop the company until a restart.
    fn reread(&mut self) {
        if matches!(self.slot, Slot::Corrupted) {
            let now_ms = (self.clock)();
            self.slot = Self::read_slot(&self.storage, now_ms, self.publish_global, false);
        }
    }

    fn read_slot(storage: &Storage, now_ms: u64, publish_global: bool, existed: bool) -> Slot {
        match storage.read() {
            Ok(Some(mut saved)) => {
                let resume_at = resume_mark(&saved);
                let mut persisted = true;
                if saved.paused {
                    saved.started_at_ms = None;
                } else if saved.started_at_ms.is_none() && saved.elapsed_ms > 0 {
                    // A running clock saved without its start (an older file): it keeps running from here.
                    saved.started_at_ms = Some(now_ms);
                    persisted = false;
                }
                // F27: a clock that never ran (no start, nothing counted) stays at zero through restarts and
                // starts on the first look, never by itself.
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
                // Born now: the decision about the legacy import is written at once, before any wizard or
                // owner, so a restart after the project gets work cannot turn a new project into an old one.
                let state = Persisted {
                    paused: false,
                    elapsed_ms: 0,
                    started_at_ms: None,
                    generation: 0,
                    imported: false,
                    legacy: existed,
                    launched_at_ms: None,
                };
                // Until this record is on disk the decision lives only in memory: a restart would decide it
                // again from whatever the project holds by then. So the import stays closed until a later
                // write (the first look, a pause, the import itself) saves it.
                let persisted = match storage.write(&state) {
                    Ok(()) => true,
                    Err(error) => {
                        eprintln!(
                            "Часы компании: запись рождения не сохранена ({:?}); перенос времени закрыт до успешной записи",
                            error.code()
                        );
                        false
                    }
                };
                Slot::Ready { state, persisted }
            }
            Err(_) => {
                // Fail-closed: never silently resume work if pause persistence is unreadable.
                if publish_global {
                    app_core::pause::publish_resume_at_ms(None);
                    app_core::pause::set(true);
                }
                Slot::Corrupted
            }
        }
    }

    fn snapshot(&mut self, can_control: bool) -> Result<Snapshot, Failure> {
        self.refresh();
        let now_ms = (self.clock)();
        let Slot::Ready { state, persisted } = &mut self.slot else {
            return Err(storage_corrupted());
        };
        if state.launched_at_ms.is_some() && !state.paused && state.started_at_ms.is_none() {
            // The clock starts on the first look after the launch; the birth record was saved without a start, so save it again.
            state.started_at_ms = Some(now_ms);
            *persisted = false;
        }
        if !*persisted && self.storage.write(state).is_ok() {
            *persisted = true;
        }
        Ok(make_snapshot(state, now_ms, can_control, *persisted))
    }

    fn transition(
        &mut self,
        target_paused: bool,
        expected_generation: u64,
    ) -> Result<Snapshot, Failure> {
        self.refresh();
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
                legacy: state.legacy,
                launched_at_ms: state.launched_at_ms,
            }
        } else {
            Persisted {
                paused: false,
                elapsed_ms: state.elapsed_ms,
                started_at_ms: Some(now_ms),
                generation: state.generation.saturating_add(1),
                imported: state.imported,
                legacy: state.legacy,
                launched_at_ms: state.launched_at_ms,
            }
        };
        if target_paused {
            // A pause holds before it is saved: the storage may be full because of who is running. `snapshot` repeats the save.
            if self.publish_global {
                app_core::pause::set(true);
            }
            *persisted = self.storage.write(&next).is_ok();
            *state = next;
        } else {
            save_to_storage(&self.storage, &next)?;
            *state = next;
            *persisted = true;
            if self.publish_global {
                app_core::pause::publish_resume_at_ms(Some(now_ms));
                app_core::pause::set(false);
            }
        }
        Ok(make_snapshot(state, now_ms, true, *persisted))
    }

    fn import_once(&mut self, expected_generation: u64, seconds: u64) -> Result<Snapshot, Failure> {
        if seconds > MAX_IMPORT_SECONDS {
            return Err(error_json(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Некорректное значение накопленного времени",
            ));
        }
        self.refresh();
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
        if !state.legacy {
            return Err(conflict(
                "Новый проект начинает время с нуля: перенос из браузера не применяется",
                state,
            ));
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
            legacy: state.legacy,
            launched_at_ms: state.launched_at_ms,
        };
        save_to_storage(&self.storage, &next)?;
        *state = next;
        *persisted = true;
        Ok(make_snapshot(state, now_ms, true, true))
    }
}

/// The time of the flight begins with the launch of the first approved plan: until then the clock stands at zero.
/// The moment is written once. Where no record of it exists yet, it is the first trace of work, and now without one:
/// no work, no flight. A clock of an older version is cut to the time since then. Whether the state changed.
fn count_from_launch(state: &mut Persisted, launch: &Launch, now_ms: u64) -> bool {
    if state.launched_at_ms.is_some() {
        return false;
    }
    // Not read is not «no plan»: the counted time stays as it is until the records answer.
    let Some(said) = launch() else {
        return false;
    };
    let Some(first) = said else {
        let ran = state.elapsed_ms > 0 || state.started_at_ms.is_some();
        state.elapsed_ms = 0;
        state.started_at_ms = None;
        return ran;
    };
    let at = first.map_or(now_ms, |at| at.min(now_ms));
    if elapsed_ms(state, now_ms) > now_ms - at {
        state.elapsed_ms = now_ms - at;
        state.started_at_ms = (!state.paused).then_some(now_ms);
    }
    state.launched_at_ms = Some(at);
    true
}

/// [`Launch`] from the goal record (the plan is approved) and the assignments record (the traces of its work).
fn launch_of(goal: &Value, work: &Value) -> Option<Option<u64>> {
    if goal["confirmed"] != true {
        return None;
    }
    let tasks = work["items"].as_array().into_iter().flatten();
    Some(
        tasks
            .flat_map(|task| {
                [
                    &task["turnAt"],
                    &task["output"]["at"],
                    &task["acceptance"]["outputAt"],
                ]
            })
            .filter_map(Value::as_u64)
            .filter(|&at| at > 0)
            .min(),
    )
}

#[cfg(not(test))]
fn recorded_launch() -> Option<Option<Option<u64>>> {
    let records = app_platform::documents::read_records(&["shared/goals", "shared/assignments"])?;
    let record = |key: &str| records.values.get(key).unwrap_or(&Value::Null);
    Some(launch_of(
        record("shared/goals"),
        record("shared/assignments"),
    ))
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
    /// The client may send the one-time legacy import (an upgraded project that has not imported yet).
    can_import: bool,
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

/// The clock's elapsed time for the platform's facts, read from this slice's own record only. Under an outside
/// pause the saved total is the answer; otherwise the running total up to `now_ms`. No record → `None`.
pub(super) fn read_elapsed_ms(store: &SliceStore, now_ms: u64, paused: bool) -> Option<u64> {
    let state: Persisted = store.read_json(STATE_PATH).ok()??;
    if paused {
        Some(state.elapsed_ms)
    } else {
        Some(elapsed_ms(&state, now_ms))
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

/// `saved`: the state, and with it the legacy decision, is on disk. An unsaved decision never opens the import.
fn make_snapshot(state: &Persisted, now_ms: u64, can_control: bool, saved: bool) -> Snapshot {
    let elapsed = elapsed_ms(state, now_ms);
    Snapshot {
        paused: state.paused,
        seconds: elapsed / 1000,
        elapsed_ms: elapsed,
        generation: state.generation,
        server_now_ms: now_ms,
        imported: state.imported,
        can_control,
        can_import: saved && state.legacy && !state.imported,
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
            Arc::new(app_core::clock::now_ms),
            true,
            project_existed(),
            Arc::new(recorded_launch),
        );
        build_router(service)
    }
    #[cfg(test)]
    {
        let service = Service::restore(
            Storage::Memory,
            Arc::new(app_core::clock::now_ms),
            false,
            false,
            Arc::new(|| Some(Some(None))),
        );
        build_router(service)
    }
}

/// Whether the project already had work before the server clock: its shared document has committed changes.
/// A new project (empty volume) has none when the clock is born at the first start, before the wizard.
/// Read through the platform's read-only view of public records (no other slice is imported).
#[cfg(not(test))]
fn project_existed() -> bool {
    app_platform::documents::read_records(&[]).is_some_and(|r| r.revision > 0)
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

    if origin::cross_site(headers) {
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

    let origin = origin::single(headers).map_err(|bad| {
        let text = match bad {
            BadOrigin::Several => "Несколько заголовков Origin",
            BadOrigin::Unreadable => "Некорректный заголовок Origin",
        };
        error_json(StatusCode::FORBIDDEN, text)
    })?;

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

    #[test]
    fn the_facts_read_only_the_clocks_own_record_and_an_outside_pause_keeps_the_saved_total() {
        let dir = TempDir::new("facts-elapsed");
        let store = dir.store(1 << 20);
        assert_eq!(read_elapsed_ms(&store, 10_000, false), None);
        let running = Persisted {
            paused: false,
            elapsed_ms: 5_000,
            started_at_ms: Some(1_000),
            generation: 1,
            imported: false,
            legacy: false,
            launched_at_ms: Some(0),
        };
        store.write_json(STATE_PATH, &running).unwrap();
        assert_eq!(read_elapsed_ms(&store, 4_000, false), Some(8_000));
        assert_eq!(read_elapsed_ms(&store, 4_000, true), Some(5_000));
        let held = Persisted {
            paused: true,
            started_at_ms: None,
            ..running
        };
        store.write_json(STATE_PATH, &held).unwrap();
        assert_eq!(read_elapsed_ms(&store, 4_000, false), Some(5_000));
    }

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

    /// A project launched long ago, as every older test assumes: nothing it counted is cut.
    fn launched() -> Launch {
        Arc::new(|| Some(Some(Some(0))))
    }

    /// A service over `store` whose records say what `told` holds.
    fn flight(
        store: &SliceStore,
        clock: &Clock,
        told: &Arc<Mutex<Option<Option<Option<u64>>>>>,
    ) -> Service {
        let told = told.clone();
        Service::restore(
            Storage::Disk(store.clone()),
            clock.clone(),
            false,
            false,
            Arc::new(move || *told.lock().unwrap()),
        )
    }

    fn seconds(service: &mut Service) -> u64 {
        service.snapshot(true).map(|s| s.seconds).unwrap()
    }

    #[test]
    fn the_clock_stands_at_zero_until_the_launch_and_counts_from_it() {
        let dir = TempDir::new("launch");
        let store = dir.store(1 << 20);
        let (now, clock) = fake_clock(1_000_000);
        let told = Arc::new(Mutex::new(Some(None)));
        let mut service = flight(&store, &clock, &told);
        assert_eq!(seconds(&mut service), 0);
        now.fetch_add(3_600_000, Ordering::SeqCst);
        assert_eq!(seconds(&mut service), 0, "an hour of standing was counted");
        *told.lock().unwrap() = Some(Some(None));
        assert_eq!(seconds(&mut service), 0);
        now.fetch_add(5_000, Ordering::SeqCst);
        assert_eq!(seconds(&mut service), 5);
        now.fetch_add(2_000, Ordering::SeqCst);
        assert_eq!(
            seconds(&mut flight(&store, &clock, &told)),
            7,
            "a restart began again"
        );
        let saved: Persisted = store.read_json(STATE_PATH).unwrap().unwrap();
        assert_eq!(
            saved.launched_at_ms,
            Some(4_600_000),
            "the moment of the launch"
        );
    }

    #[test]
    fn an_older_clock_is_cut_once_to_the_time_since_the_first_work() {
        let dir = TempDir::new("older-clock");
        let store = dir.store(1 << 20);
        let (now, clock) = fake_clock(1_000_000);
        // Written by a version that counted from the ship's birth: no moment of the launch.
        store
            .write_json(
                STATE_PATH,
                &json!({"paused": false, "elapsed_ms": 500_000, "started_at_ms": 1_000_000, "generation": 2}),
            )
            .unwrap();
        let told = Arc::new(Mutex::new(Some(Some(Some(940_000)))));
        assert_eq!(seconds(&mut flight(&store, &clock, &told)), 60);
        now.fetch_add(10_000, Ordering::SeqCst);
        *told.lock().unwrap() = Some(Some(Some(1_000_000)));
        assert_eq!(
            seconds(&mut flight(&store, &clock, &told)),
            70,
            "cut a second time"
        );
    }

    #[test]
    fn an_approved_plan_with_no_work_has_not_flown() {
        let dir = TempDir::new("no-work");
        let store = dir.store(1 << 20);
        let (now, clock) = fake_clock(1_000_000);
        store
            .write_json(
                STATE_PATH,
                &json!({"paused": false, "elapsed_ms": 500_000, "started_at_ms": 1_000_000, "generation": 2}),
            )
            .unwrap();
        let told = Arc::new(Mutex::new(Some(Some(None))));
        assert_eq!(seconds(&mut flight(&store, &clock, &told)), 0);
        now.fetch_add(3_000, Ordering::SeqCst);
        assert_eq!(seconds(&mut flight(&store, &clock, &told)), 3);
    }

    #[test]
    fn records_that_could_not_be_read_touch_no_counted_time() {
        let dir = TempDir::new("unread-records");
        let store = dir.store(1 << 20);
        let (_, clock) = fake_clock(1_000_000);
        store
            .write_json(
                STATE_PATH,
                &json!({"paused": true, "elapsed_ms": 500_000, "started_at_ms": null, "generation": 1}),
            )
            .unwrap();
        let told = Arc::new(Mutex::new(None));
        assert_eq!(seconds(&mut flight(&store, &clock, &told)), 500);
        *told.lock().unwrap() = Some(Some(Some(0)));
        assert_eq!(seconds(&mut flight(&store, &clock, &told)), 500);
    }

    #[test]
    fn the_launch_is_an_approved_plan_and_its_first_trace_of_work() {
        let work = json!({"items": [{"turnAt": 900}, {"output": {"at": 700}}, {"acceptance": {"outputAt": 800}}]});
        assert_eq!(launch_of(&json!({"confirmed": false}), &work), None);
        assert_eq!(launch_of(&Value::Null, &work), None);
        assert_eq!(
            launch_of(&json!({"confirmed": true}), &work),
            Some(Some(700))
        );
        assert_eq!(
            launch_of(&json!({"confirmed": true}), &Value::Null),
            Some(None)
        );
    }

    /// An upgraded project (it existed before the clock), as every older test assumes.
    fn test_router(store: SliceStore, clock: Clock, publish_global: bool) -> Router {
        build_router(Service::restore(
            Storage::Disk(store),
            clock,
            publish_global,
            true,
            launched(),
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

    /// A project the server clock is born into: `existed` says whether the project already had work before
    /// (an upgraded project) or is brand new (an empty project created by the wizard).
    fn project_router(store: SliceStore, clock: Clock, existed: bool) -> Router {
        build_router(Service::restore(
            Storage::Disk(store),
            clock,
            false,
            existed,
            launched(),
        ))
    }

    #[tokio::test]
    async fn a_new_project_starts_at_zero_even_with_an_old_browser_counter_and_never_imports() {
        let tmp = TempDir::new("import-new");
        let (now, clock) = fake_clock(500_000);
        let app = project_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);

        let (_, _, body) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(body["seconds"], 0);
        assert_eq!(body["canImport"], false, "the client must not even try");

        // The browser still holds the old game's 1687 s: the import is refused and changes nothing, every time.
        for _ in 0..2 {
            let (status, _, body) = read_json_response(
                app.clone()
                    .oneshot(post_request(
                        "/import",
                        json!({"generation": 0, "seconds": 1687}),
                        Some(access(true, false)),
                    ))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::CONFLICT);
            assert_eq!(body["generation"], 0);
            assert_eq!(body["paused"], false);
        }
        now.store(503_000, Ordering::SeqCst);
        let (_, _, body) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(body["seconds"], 3);
        assert_eq!(body["imported"], false);
        assert_eq!(body["generation"], 0);

        // The decision is the server's and survives a restart: the reborn service still refuses.
        let app = project_router(tmp.store(1024 * 1024), Arc::clone(&clock), true);
        let (status, _, _) = read_json_response(
            app.oneshot(post_request(
                "/import",
                json!({"generation": 0, "seconds": 1687}),
                Some(access(true, false)),
            ))
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn a_birth_lost_to_an_io_error_keeps_the_import_closed_until_saved() {
        failed_birth_keeps_the_import_closed(
            "import-unsaved-birth-io",
            false,
            StatusCode::INTERNAL_SERVER_ERROR,
        )
        .await;
    }

    #[tokio::test]
    async fn a_birth_lost_to_a_full_disk_keeps_the_import_closed_until_saved() {
        failed_birth_keeps_the_import_closed(
            "import-unsaved-birth-quota",
            true,
            StatusCode::INSUFFICIENT_STORAGE,
        )
        .await;
    }

    /// An upgraded project whose birth record could not be written: the decision lives only in memory, and a
    /// restart would decide it again from whatever the project holds by then. No import until it is saved; the
    /// refused import changes nothing.
    async fn failed_birth_keeps_the_import_closed(
        tag: &str,
        full_disk: bool,
        refused_with: StatusCode,
    ) {
        let tmp = TempDir::new(tag);
        let (_now, clock) = fake_clock(500_000);
        let failing = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let app = build_router(Service::restore(
            Storage::Flaky(tmp.store(1024 * 1024), Arc::clone(&failing), full_disk),
            clock,
            false,
            true,
            launched(),
        ));
        let state_file = tmp.0.join(STATE_PATH);
        let get = || {
            let app = app.clone();
            async move {
                read_json_response(
                    app.oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                        .await
                        .unwrap(),
                )
                .await
            }
        };

        let (status, _, body) = get().await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["seconds"], 0);
        assert_eq!(
            body["canImport"], false,
            "the birth record is not on disk yet"
        );
        assert!(!state_file.exists());

        let (status, _, _) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/import",
                    json!({"generation": 0, "seconds": 1687}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, refused_with);
        let (_, _, body) = get().await;
        assert_eq!(body["seconds"], 0);
        assert_eq!(body["imported"], false);
        assert_eq!(body["canImport"], false);

        // The disk recovers: the next look saves the decision made at birth, and only then the import opens.
        failing.store(false, Ordering::SeqCst);
        let (_, _, body) = get().await;
        assert_eq!(body["canImport"], true);
        let saved: Value = serde_json::from_slice(&fs::read(&state_file).unwrap()).unwrap();
        assert_eq!(saved["legacy"], true);
        assert_eq!(saved["imported"], false);

        let (status, _, body) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/import",
                    json!({"generation": 0, "seconds": 1687}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["seconds"], 1687);
        assert_eq!(body["canImport"], false);
    }

    #[tokio::test]
    async fn an_old_saved_clock_without_the_project_mark_refuses_the_import() {
        // A control.json written before this rule (no `legacy`) and not yet imported: its birth cannot be
        // judged any more, so the import is refused (fail-closed) even if the project has work by now.
        let tmp = TempDir::new("import-old-file");
        let store = tmp.store(1024 * 1024);
        store
            .write_json(
                STATE_PATH,
                &json!({"paused": false, "elapsed_ms": 4000, "started_at_ms": 496_000, "generation": 0, "imported": false}),
            )
            .unwrap();
        let (_now, clock) = fake_clock(500_000);
        let app = project_router(tmp.store(1024 * 1024), Arc::clone(&clock), true);
        let (status, _, body) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/import",
                    json!({"generation": 0, "seconds": 1687}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["generation"], 0);
        let (_, _, body) = read_json_response(
            app.oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(body["seconds"], 8);
        assert_eq!(body["imported"], false);
        assert_eq!(body["generation"], 0);
        assert_eq!(body["canImport"], false);
    }

    #[tokio::test]
    async fn an_upgraded_project_keeps_its_time_once() {
        let tmp = TempDir::new("import-upgraded");
        let (_now, clock) = fake_clock(500_000);
        let app = project_router(tmp.store(1024 * 1024), Arc::clone(&clock), true);

        let (_, _, body) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(body["canImport"], true);

        let (status, _, body) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/import",
                    json!({"generation": 0, "seconds": 1687}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["seconds"], 1687);
        assert_eq!(body["imported"], true);
        assert_eq!(body["canImport"], false);

        let (status, _, _) = read_json_response(
            app.oneshot(post_request(
                "/import",
                json!({"generation": 1, "seconds": 9999}),
                Some(access(true, false)),
            ))
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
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
        // A pause holds even when it cannot be saved: the storage may be full because of who is running.
        assert_eq!(status, StatusCode::OK);

        let (status, _, body) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], true);
        assert_eq!(body["generation"], 1);
        // A resume that cannot be saved stays refused.
        let (status, _, _) = read_json_response(
            app.oneshot(post_request(
                "/resume",
                json!({"generation": 1}),
                Some(access(true, false)),
            ))
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::INSUFFICIENT_STORAGE);
    }

    #[tokio::test]
    async fn a_record_that_could_not_be_read_at_start_is_read_again() {
        let tmp = TempDir::new("reread");
        let (_now, clock) = fake_clock(10_000);
        fs::create_dir_all(tmp.0.join("state")).unwrap();
        fs::write(tmp.0.join(STATE_PATH), "{broken").unwrap();
        let app = test_router(tmp.store(1024 * 1024), clock, false);
        fs::write(
            tmp.0.join(STATE_PATH),
            r#"{"paused":true,"elapsed_ms":5000,"started_at_ms":null,"generation":3}"#,
        )
        .unwrap();
        let (status, _, body) = read_json_response(
            app.clone()
                .oneshot(post_request(
                    "/resume",
                    json!({"generation": 3}),
                    Some(access(true, false)),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["paused"], false);
    }

    #[test]
    fn resume_mark_requires_real_exit_from_pause() {
        let p = |paused, started_at_ms, generation, imported| Persisted {
            paused,
            elapsed_ms: 0,
            started_at_ms,
            generation,
            imported,
            legacy: false,
            launched_at_ms: Some(0),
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
        // The birth record may be saved, but the clock has not started and counted nothing.
        let saved: Option<Value> = tmp.store(1024 * 1024).read_json(STATE_PATH).unwrap();
        if let Some(saved) = saved {
            assert_eq!(saved["started_at_ms"], Value::Null);
            assert_eq!(saved["elapsed_ms"], 0);
        }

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
    async fn a_project_nobody_looked_at_keeps_zero_through_several_restarts() {
        // F27: the first project in the dock survives restarts before anybody opens it; its time must not
        // start by itself on a restart. It starts on the first look, and from that moment only.
        let tmp = TempDir::new("restarts-before-first-look");
        let (now, clock) = fake_clock(1_000_000);
        for step in 0..3u64 {
            let _app = project_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);
            now.store(1_000_000 + (step + 1) * 60_000, Ordering::SeqCst);
            let saved: Value = tmp
                .store(1024 * 1024)
                .read_json(STATE_PATH)
                .unwrap()
                .unwrap();
            assert_eq!(saved["started_at_ms"], Value::Null, "restart {step}");
            assert_eq!(saved["elapsed_ms"], 0, "restart {step}");
        }
        let app = project_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);
        now.store(1_250_000, Ordering::SeqCst);
        let (_, _, body) = read_json_response(
            app.clone()
                .oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(
            body["seconds"], 0,
            "the first look starts the clock at zero"
        );
        now.store(1_260_000, Ordering::SeqCst);
        let (_, _, body) = read_json_response(
            app.oneshot(get_request(Some(access(true, false)), "127.0.0.1:3000"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(body["seconds"], 10);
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
