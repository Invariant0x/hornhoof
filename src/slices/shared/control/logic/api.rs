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
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use app_platform::storage::{SliceStore, Store, StoreError};

const SLICE_ID: &str = "shared/control";
const STATE_PATH: &str = "state/control.json";
const MAX_BODY: usize = 4 * 1024;

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;
type Shared = Arc<Mutex<Service>>;
/// What the project's public records say of the launch: `None` when they could not be read; then `None` while no
/// plan is approved; inside, when the first work was handed out or came back, `None` while there is no such trace.
type Launch = Arc<dyn Fn() -> Option<Option<Option<u64>>> + Send + Sync>;
type Failure = (StatusCode, Json<Value>);

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Persisted {
    paused: bool,
    elapsed_ms: u64,
    started_at_ms: Option<u64>,
    generation: u64,
    /// Set by the versions that took a browser's old counter over: that write was no resume.
    #[serde(default)]
    imported: bool,
    /// When the first approved plan was launched: the count runs from here. Unset until then, and in a file of an
    /// older version, whose clock ran since the ship's birth.
    #[serde(default)]
    launched_at_ms: Option<u64>,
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
    launch: Launch,
}

impl Service {
    fn restore(storage: Storage, clock: Clock, publish_global: bool, launch: Launch) -> Self {
        let slot = Self::read_slot(&storage, clock(), publish_global);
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
            self.slot = Self::read_slot(&self.storage, now_ms, self.publish_global);
        }
    }

    fn read_slot(storage: &Storage, now_ms: u64, publish_global: bool) -> Slot {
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
                // Born now and written at once: the facts tell a clock at zero from no clock at all.
                let state = Persisted::default();
                let persisted = match storage.write(&state) {
                    Ok(()) => true,
                    Err(error) => {
                        eprintln!(
                            "Company clock: the birth record was not saved ({:?})",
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
        Ok(make_snapshot(state, now_ms, can_control))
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
            return Err(error_json(
                StatusCode::CONFLICT,
                "The state is out of date. Refresh and repeat the action.",
            ));
        }
        if state.paused == target_paused {
            let msg = if target_paused {
                "The company's work is already paused"
            } else {
                "The company's work is already running"
            };
            return Err(error_json(StatusCode::CONFLICT, msg));
        }
        let next = Persisted {
            paused: target_paused,
            elapsed_ms: elapsed_ms(state, now_ms),
            started_at_ms: (!target_paused).then_some(now_ms),
            generation: state.generation.saturating_add(1),
            ..state.clone()
        };
        if target_paused {
            // A pause holds before it is saved: the storage may be full because of who is running. `snapshot` repeats the save.
            if self.publish_global {
                app_core::pause::set(true);
            }
            *persisted = match self.storage.write(&next) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!(
                        "Company clock: the pause was not saved ({:?}); work will continue after a restart",
                        error.code()
                    );
                    false
                }
            };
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
        Ok(make_snapshot(state, now_ms, true))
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
    elapsed_ms: u64,
    generation: u64,
    can_control: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TransitionRequest {
    generation: u64,
}

fn elapsed_ms(state: &Persisted, now_ms: u64) -> u64 {
    let running = state.started_at_ms.filter(|_| !state.paused);
    let since = running.map_or(0, |start| now_ms.saturating_sub(start));
    state.elapsed_ms.saturating_add(since)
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

fn make_snapshot(state: &Persisted, now_ms: u64, can_control: bool) -> Snapshot {
    Snapshot {
        paused: state.paused,
        elapsed_ms: elapsed_ms(state, now_ms),
        generation: state.generation,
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
            Arc::new(app_core::clock::now_ms),
            true,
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
            Arc::new(|| Some(Some(None))),
        );
        build_router(service)
    }
}

fn build_router(service: Service) -> Router {
    let state: Shared = Arc::new(Mutex::new(service));
    Router::new()
        .route("/", get(get_status))
        .route("/pause", post(post_pause))
        .route("/resume", post(post_resume))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(state)
}

fn error_json(status: StatusCode, message: &str) -> Failure {
    (status, Json(json!({ "error": message })))
}

fn storage_corrupted() -> Failure {
    error_json(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not read the company control state",
    )
}

fn save_to_storage(storage: &Storage, value: &Persisted) -> Result<(), Failure> {
    match storage.write(value) {
        Ok(()) => Ok(()),
        Err(StoreError::Quota) => Err(error_json(
            StatusCode::INSUFFICIENT_STORAGE,
            "Not enough space to save the company state",
        )),
        Err(StoreError::OwnershipDenied(_) | StoreError::Io(_)) => Err(error_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not save the company control state",
        )),
    }
}

async fn get_status(
    State(service): State<Shared>,
    Extension(access): Extension<Access>,
) -> Result<Json<Snapshot>, Failure> {
    let can_control = access.user.is_some_and(|user| user.owner);
    let mut service = service.lock().map_err(|_| storage_corrupted())?;
    service.snapshot(can_control).map(Json)
}

type Asked = Result<Json<TransitionRequest>, JsonRejection>;

async fn post_pause(
    State(service): State<Shared>,
    asked: Asked,
) -> Result<Json<Snapshot>, Failure> {
    handle_transition(&service, asked, true)
}

async fn post_resume(
    State(service): State<Shared>,
    asked: Asked,
) -> Result<Json<Snapshot>, Failure> {
    handle_transition(&service, asked, false)
}

fn handle_transition(
    service: &Shared,
    asked: Asked,
    target_paused: bool,
) -> Result<Json<Snapshot>, Failure> {
    let Json(asked) = asked.map_err(|_| {
        error_json(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Expected JSON like {generation}",
        )
    })?;
    let mut service = service.lock().map_err(|_| storage_corrupted())?;
    service
        .transition(target_paused, asked.generation)
        .map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::access::Principal;
    use app_platform::storage::disk_takes;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, header::CONTENT_TYPE},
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

    /// The company's clock and its buttons as a signed-in person has them: who comes in is the platform's to decide.
    async fn send(app: &Router, mut req: Request<Body>, owner: bool) -> (StatusCode, Value) {
        req.extensions_mut().insert(Access {
            user: Some(Principal {
                id: "somebody".into(),
                name: "Somebody".into(),
                email: "user@example.test".into(),
                owner,
            }),
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        });
        let response = app.clone().oneshot(req).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    async fn look(app: &Router) -> (StatusCode, Value) {
        send(app, Request::get("/").body(Body::empty()).unwrap(), true).await
    }

    async fn press(app: &Router, path: &str, asked: Value) -> (StatusCode, Value) {
        let req = Request::post(path)
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(asked.to_string()))
            .unwrap();
        send(app, req, true).await
    }

    /// A file of a version with the one-time import: its marks are read or passed over, and the time stays.
    #[test]
    fn a_file_written_when_the_import_existed_still_reads() {
        let dir = TempDir::new("import-marks");
        let store = dir.store(1 << 20);
        let (_, clock) = fake_clock(500_000);
        store
            .write_json(
                STATE_PATH,
                &json!({"paused": false, "elapsed_ms": 4_000, "started_at_ms": 496_000, "generation": 1, "imported": true, "legacy": true}),
            )
            .unwrap();
        let told = Arc::new(Mutex::new(Some(Some(Some(0)))));
        assert_eq!(seconds(&mut flight(&store, &clock, &told)), 8);
        let saved: Persisted = store.read_json(STATE_PATH).unwrap().unwrap();
        assert!(saved.imported);
        assert_eq!(resume_mark(&saved), None, "an import is no resume");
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
            Arc::new(move || *told.lock().unwrap()),
        )
    }

    fn seconds(service: &mut Service) -> u64 {
        service.snapshot(true).map(|s| s.elapsed_ms / 1000).unwrap()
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

    fn test_router(store: SliceStore, clock: Clock, publish_global: bool) -> Router {
        build_router(Service::restore(
            Storage::Disk(store),
            clock,
            publish_global,
            launched(),
        ))
    }

    #[tokio::test]
    async fn a_member_sees_the_clock_without_its_buttons_and_an_unknown_field_is_refused() {
        let tmp = TempDir::new("member");
        let (_now, clock) = fake_clock(10_000);
        let app = test_router(tmp.store(1024 * 1024), clock, false);
        let req = Request::get("/").body(Body::empty()).unwrap();
        let (status, body) = send(&app, req, false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["canControl"], false);

        let (status, _) = press(&app, "/pause", json!({"generation": 0, "extra": true})).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn authoritative_clock_freezes_on_pause_persists_across_restart_and_resumes_without_catchup()
     {
        let tmp = TempDir::new("lifecycle");
        let (now, clock) = fake_clock(1_000_000);
        let app = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);

        // The first look starts the clock at 0
        let (status, body) = look(&app).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["elapsedMs"], 0);

        // Advances while running
        now.store(1_015_400, Ordering::SeqCst);
        let (status, body) = look(&app).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({"paused": false, "elapsedMs": 15_400, "generation": 0, "canControl": true})
        );

        // Pause freezes elapsed at 15.4s
        let (status, body) = press(&app, "/pause", json!({"generation": 0})).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], true);
        assert_eq!(body["elapsedMs"], 15_400);
        assert_eq!(body["generation"], 1);

        // Stale generation is rejected with 409
        let (status, _) = press(&app, "/resume", json!({"generation": 0})).await;
        assert_eq!(status, StatusCode::CONFLICT);

        // Even 10 minutes later and after a full server restart, pause persists and elapsed stays frozen
        now.store(1_615_400, Ordering::SeqCst);
        let restarted = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);
        let (status, body) = look(&restarted).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], true);
        assert_eq!(body["elapsedMs"], 15_400);
        assert_eq!(body["generation"], 1);

        // Explicit resume continues from 15.4s without catching up the 10 paused minutes
        let (status, body) = press(&restarted, "/resume", json!({"generation": 1})).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["elapsedMs"], 15_400);
        assert_eq!(body["generation"], 2);

        now.store(1_620_000, Ordering::SeqCst);
        let (status, body) = look(&restarted).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["elapsedMs"], 20_000);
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
        let (status, _) = press(&app, "/pause", json!({"generation": 0})).await;
        assert_eq!(status, StatusCode::OK);
        assert!(app_core::pause::is_paused());
        assert!(app_core::pause::paused_since(before));

        // Simulate restart: reset global flag, then restore from Store -> immediately paused again
        app_core::pause::set(false);
        assert!(!app_core::pause::is_paused());
        let restored = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), true);
        assert!(app_core::pause::is_paused());

        // Resume publishes running state while prior generation stays invalidated
        let (status, _) = press(&restored, "/resume", json!({"generation": 1})).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!app_core::pause::is_paused());
        assert!(app_core::pause::paused_since(before));

        // Corrupted file fails closed (paused=true and 500 on GET)
        fs::create_dir_all(tmp.0.join("state")).unwrap();
        fs::write(tmp.0.join(STATE_PATH), "{broken").unwrap();
        let broken = test_router(tmp.store(1024 * 1024), clock, true);
        assert!(app_core::pause::is_paused());
        assert_eq!(look(&broken).await.0, StatusCode::INTERNAL_SERVER_ERROR);

        app_core::pause::set(false);
    }

    #[tokio::test]
    async fn a_pause_holds_and_a_resume_stays_refused_when_nothing_can_be_saved() {
        let tmp = TempDir::new("quota");
        let (_now, clock) = fake_clock(10_000);
        let app = test_router(tmp.store(1 << 20), clock, false);
        disk_takes(&tmp.0, false);

        // A pause holds even when it cannot be saved: the storage may be full because of who is running.
        let (status, _) = press(&app, "/pause", json!({"generation": 0})).await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = look(&app).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], true);
        assert_eq!(body["generation"], 1);
        // A resume that cannot be saved stays refused.
        let (status, _) = press(&app, "/resume", json!({"generation": 1})).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        disk_takes(&tmp.0, true);
    }

    #[test]
    fn a_birth_and_a_pause_the_disk_refused_are_saved_by_a_later_look() {
        let dir = TempDir::new("unsaved-pause");
        let store = dir.store(1 << 20);
        let (_, clock) = fake_clock(10_000);
        disk_takes(&dir.0, false);
        let mut service = Service::restore(Storage::Disk(store.clone()), clock, false, launched());
        service.transition(true, 0).unwrap();
        assert!(store.read_json::<Persisted>(STATE_PATH).unwrap().is_none());
        disk_takes(&dir.0, true);
        service.snapshot(true).unwrap();
        let saved: Persisted = store.read_json(STATE_PATH).unwrap().unwrap();
        assert!(saved.paused);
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
        let (status, body) = press(&app, "/resume", json!({"generation": 3})).await;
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
    async fn fresh_start_does_not_backcount_delay_before_first_snapshot_and_keeps_running_across_reboot()
     {
        let tmp = TempDir::new("fresh-snapshot");
        let (now, clock) = fake_clock(1_000_000);
        let app = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);

        // 3m27s pass before the first look; a refused button never starts the clock
        now.store(1_100_000, Ordering::SeqCst);
        let (status, _) = press(&app, "/resume", json!({"generation": 0})).await;
        assert_eq!(status, StatusCode::CONFLICT);
        // The birth record may be saved, but the clock has not started and counted nothing.
        let saved: Option<Value> = tmp.store(1024 * 1024).read_json(STATE_PATH).unwrap();
        if let Some(saved) = saved {
            assert_eq!(saved["started_at_ms"], Value::Null);
            assert_eq!(saved["elapsed_ms"], 0);
        }

        now.store(1_207_000, Ordering::SeqCst);
        let (status, body) = look(&app).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["elapsedMs"], 0);
        assert_eq!(body["generation"], 0);
        assert!(tmp.0.join(STATE_PATH).exists());

        // Clock advances normally and persists active running time across server reboot
        now.store(1_222_400, Ordering::SeqCst);
        let restarted = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);
        now.store(1_232_400, Ordering::SeqCst);
        let (status, body) = look(&restarted).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["elapsedMs"], 25_400);
    }

    #[tokio::test]
    async fn a_project_nobody_looked_at_keeps_zero_through_several_restarts() {
        // F27: the first project in the dock survives restarts before anybody opens it; its time must not
        // start by itself on a restart. It starts on the first look, and from that moment only.
        let tmp = TempDir::new("restarts-before-first-look");
        let (now, clock) = fake_clock(1_000_000);
        for step in 0..3u64 {
            let _app = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);
            now.store(1_000_000 + (step + 1) * 60_000, Ordering::SeqCst);
            let saved: Value = tmp
                .store(1024 * 1024)
                .read_json(STATE_PATH)
                .unwrap()
                .unwrap();
            assert_eq!(saved["started_at_ms"], Value::Null, "restart {step}");
            assert_eq!(saved["elapsed_ms"], 0, "restart {step}");
        }
        let app = test_router(tmp.store(1024 * 1024), Arc::clone(&clock), false);
        now.store(1_250_000, Ordering::SeqCst);
        let (_, body) = look(&app).await;
        assert_eq!(
            body["elapsedMs"], 0,
            "the first look starts the clock at zero"
        );
        now.store(1_260_000, Ordering::SeqCst);
        let (_, body) = look(&app).await;
        assert_eq!(body["elapsedMs"], 10000);
    }

    #[tokio::test]
    async fn delay_before_first_transition_never_backcounts_and_upgrade_active_clock_preserves() {
        // Delay before first POST /pause (no prior GET) freezes at 0s, not idle process time
        let tmp_pause = TempDir::new("fresh-pause");
        let (now_p, clock_p) = fake_clock(1_000_000);
        let app_p = test_router(tmp_pause.store(1024 * 1024), Arc::clone(&clock_p), false);
        now_p.store(1_207_000, Ordering::SeqCst);
        let (status, body) = press(&app_p, "/pause", json!({"generation": 0})).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], true);
        assert_eq!(body["elapsedMs"], 0);
        assert_eq!(body["generation"], 1);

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
        let (status, body) = look(&app_u).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["paused"], false);
        assert_eq!(body["elapsedMs"], 25_000);
    }
}
