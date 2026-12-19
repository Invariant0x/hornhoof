//! Срез worlds/ship/pathfinding (F59): разведка маршрута перед развилкой, реальное прохождение
//! выбранной ветки по времени активного полёта (F27: 103 км/с) и пост разведки (отсек 08).
//!
//! - Перед развилкой разведчик сравнивает время пути, угрозы и возможные находки.
//! - Постройка отсека 08 («Разведка») открывает дополнительную ветку заранее.
//! - Утверждение курса капитаном (`POST /decide`) запускает реальный перелёт по выбранной ветке
//!   (`phase: "in-transit"`): мгновенный перескок на следующую развилку заблокирован (`409 leg_in_transit`),
//!   разные ветки занимают разное время активного полёта (103 км/с без изменения общей скорости)
//!   и приводят к разным следующим секторам.
//! - На паузе полёт замирает, после перезапуска прогресс сохраняется, а при потере отсека 08
//!   дополнительная ветка блокируется при сохранении проходимости базового маршрута.

#[path = "model.rs"]
pub(super) mod model;

use std::{
    collections::BTreeSet,
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use app_core::access::Access;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};

use app_platform::{
    ports::{Caller, Port},
    storage::{SliceStore, Store, StoreError},
};
use model::{
    ActiveTransitLeg, CrewData, ForkDecision, HiredScout, IntelConfidence, MAX_NOTE_CHARS,
    MAX_TIME_SCALE, ModelError, PathPhase, PathfindingStore, SCOUT_POST_MODULE_ID,
    SHIP_SPEED_KM_PER_SEC, ScoutReport, advance_active_leg, build_fork, fork_id,
    format_eta_summary, format_scout_inbox_text, has_scout_post, make_scout_request_id,
    push_history, push_log, push_log_with_meta, require_active_scout, watch_mode,
};

const SLICE_ID: &str = "worlds/ship/pathfinding";
const STORE_PATH: &str = "state/ship-pathfinding.json";
const MAX_BODY: usize = 32 * 1024;
static STORE_LOCK: Mutex<()> = Mutex::new(());
static LIVE_STARTED: AtomicBool = AtomicBool::new(false);

type StoreSource = Arc<dyn Fn() -> SliceStore + Send + Sync>;
type CrewSource = Arc<dyn Fn() -> Option<Value> + Send + Sync>;
type ModulesSource = Arc<dyn Fn() -> BTreeSet<u8> + Send + Sync>;
type ClockSource = Arc<dyn Fn() -> u64 + Send + Sync>;
type PauseEpochSource = Arc<dyn Fn() -> u64 + Send + Sync>;
type ResumedAtSource = Arc<dyn Fn() -> Option<u64> + Send + Sync>;
type DeliveryFuture = Pin<Box<dyn Future<Output = Result<(StatusCode, Value), StatusCode>> + Send>>;
type DeliveryOverride = Arc<dyn Fn(String, Access, Value) -> DeliveryFuture + Send + Sync>;

#[derive(Clone)]
struct Deps {
    store: StoreSource,
    crew: CrewSource,
    modules: ModulesSource,
    clock: ClockSource,
    pause_epoch: PauseEpochSource,
    last_resumed_at: ResumedAtSource,
    time_scale: u64,
    delivery_override: Option<DeliveryOverride>,
}

fn production_crew() -> Option<Value> {
    let snap = app_platform::documents::crew_snapshot(&Store::configured()).ok()??;
    Some(json!({
        "members": snap.members,
        "subscriptions": snap.subscriptions,
    }))
}

fn production_modules() -> BTreeSet<u8> {
    app_platform::documents::ship_modules(&Store::configured())
}

/// Множитель часов для изолированных ускоренных проверок (`1` по умолчанию = реальное время 1:1).
fn configured_time_scale() -> u64 {
    std::env::var("HORNHOOF_PATHFINDING_TIME_SCALE")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|v| v.clamp(1, MAX_TIME_SCALE))
        .unwrap_or(1)
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| {
                Store::configured()
                    .for_slice(SLICE_ID)
                    .unwrap_or_else(|e| panic!("{e}"))
            }),
            crew: Arc::new(production_crew),
            modules: Arc::new(production_modules),
            clock: Arc::new(now_ms),
            pause_epoch: Arc::new(app_core::pause::epoch),
            last_resumed_at: Arc::new(app_core::pause::last_resumed_at_ms),
            time_scale: configured_time_scale(),
            delivery_override: None,
        }
    }

    fn is_paused(&self) -> bool {
        ((self.pause_epoch)() & 1) != 0
    }

    fn paused_since(&self, generation: u64) -> bool {
        let current = (self.pause_epoch)();
        (current & 1) != 0 || current != generation
    }

    fn current_crew(&self) -> CrewData {
        CrewData::from_value((self.crew)())
    }

    fn current_modules(&self) -> BTreeSet<u8> {
        (self.modules)()
    }
}

type Failure = (StatusCode, String, Option<&'static str>);

pub(super) fn router() -> Router {
    routes(Deps::production())
}

/// Запускает единственный фоновый тикер прогресса перелёта при реальном старте сервера (`boot.rs`).
/// Никогда не запускается в unit-тестах и не пишет в `workspace/inbox`.
pub(super) fn start_live() {
    if LIVE_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let deps = Deps::production();
    let poll_ms = if deps.time_scale > 1 { 250 } else { 1_000 };
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(poll_ms));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            let _ = sync_flight(&deps);
        }
    });
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route("/", get(get_state))
        .route(
            "/scout",
            put(set_scout).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/scout-run",
            post(run_scout).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/decide",
            post(decide_fork).layer(DefaultBodyLimit::max(MAX_BODY)),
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

fn fail((status, message, code): Failure) -> Response {
    match code {
        Some(c) => (status, Json(json!({ "error": message, "code": c }))).into_response(),
        None => (status, Json(json!({ "error": message }))).into_response(),
    }
}

fn map_store_error(err: StoreError) -> Failure {
    match err {
        StoreError::Quota => (
            StatusCode::INSUFFICIENT_STORAGE,
            "Недостаточно места в хранилище проекта".into(),
            Some("storage_quota"),
        ),
        StoreError::OwnershipDenied(_) | StoreError::Io(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось сохранить данные разведки маршрута".into(),
            Some("storage_io"),
        ),
    }
}

fn map_model_error(err: ModelError) -> Failure {
    let code = Some(err.code());
    let status = match &err {
        ModelError::Validation(_) | ModelError::ScoutNotFound(_) => StatusCode::BAD_REQUEST,
        ModelError::BranchNotFound(_) => StatusCode::NOT_FOUND,
        ModelError::ScoutRequired(_)
        | ModelError::ScoutDeparted(_)
        | ModelError::ScoutPostRequired(_)
        | ModelError::ForkMismatch(_)
        | ModelError::LegInTransit(_) => StatusCode::CONFLICT,
    };
    (status, err.message(), code)
}

fn require_member(access: &Option<Extension<Access>>) -> Result<(), Failure> {
    match access {
        Some(Extension(a)) if a.user.is_some() => Ok(()),
        _ => Err((
            StatusCode::UNAUTHORIZED,
            "Требуется вход в рабочее пространство".into(),
            Some("unauthorized"),
        )),
    }
}

fn require_owner_and_active(
    deps: &Deps,
    access: &Option<Extension<Access>>,
) -> Result<(Access, String), Failure> {
    let Some(Extension(a)) = access else {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Требуется вход владельца".into(),
            Some("unauthorized"),
        ));
    };
    let Some(user) = a.user.as_ref() else {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Требуется вход владельца".into(),
            Some("unauthorized"),
        ));
    };
    if !user.owner {
        return Err((
            StatusCode::FORBIDDEN,
            "Назначать разведку и выбирать маршрут может только капитан (владелец)".into(),
            Some("owner_required"),
        ));
    }
    if deps.is_paused() {
        return Err((
            StatusCode::CONFLICT,
            "Компания на паузе: операции разведки маршрута приостановлены".into(),
            Some("company_paused"),
        ));
    }
    let owner_name = if user.name.trim().is_empty() {
        "Captain".to_string()
    } else {
        user.name.clone()
    };
    Ok((a.clone(), owner_name))
}

fn load_store(store: &SliceStore) -> Result<PathfindingStore, Failure> {
    match store.read_json::<PathfindingStore>(STORE_PATH) {
        Ok(Some(doc)) => Ok(doc),
        Ok(None) => Ok(PathfindingStore::default()),
        Err(_) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось прочитать состояние разведки маршрута".into(),
            Some("storage_read"),
        )),
    }
}

fn save_store(store: &SliceStore, doc: &mut PathfindingStore) -> Result<(), Failure> {
    doc.revision = doc.revision.saturating_add(1);
    store.write_json(STORE_PATH, doc).map_err(map_store_error)
}

/// Атомарно сохраняет прогресс активного перелёта без сброса капитанской ревизии `revision`.
fn save_flight_store(store: &SliceStore, doc: &mut PathfindingStore) -> Result<(), Failure> {
    doc.flight_revision = doc.flight_revision.saturating_add(1);
    store.write_json(STORE_PATH, doc).map_err(map_store_error)
}

fn check_revision(doc: &PathfindingStore, expected: Option<u64>) -> Result<(), Failure> {
    if let Some(exp) = expected
        && exp != doc.revision
    {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "Состояние разведки уже обновилось (ожидалась ревизия {exp}, текущая {}). Обновите экран.",
                doc.revision
            ),
            Some("revision_conflict"),
        ));
    }
    Ok(())
}

fn record_post_transition(doc: &mut PathfindingStore, scout_post_built: bool, now: u64) -> bool {
    match doc.last_scout_post_built {
        None => {
            doc.last_scout_post_built = Some(scout_post_built);
            true
        }
        Some(prev) if prev != scout_post_built => {
            doc.last_scout_post_built = Some(scout_post_built);
            if scout_post_built {
                doc.post_lost_pending_notice = false;
                push_log(
                    doc,
                    now,
                    "post-online",
                    "Dedicated Scout Post (module 08) online: extra bypass branch visible ahead of forks"
                        .into(),
                );
            } else {
                doc.post_lost_pending_notice = true;
                push_log(
                    doc,
                    now,
                    "post-lost",
                    "Dedicated Scout Post (module 08) lost: extra bypass locked, base corridor remains passable"
                        .into(),
                );
            }
            true
        }
        _ => false,
    }
}

/// Синхронизирует прогресс активного перелёта с текущим активным полётным временем под `STORE_LOCK`.
fn sync_flight_locked(
    deps: &Deps,
    store: &SliceStore,
    doc: &mut PathfindingStore,
    scout_post_built: bool,
) -> Result<bool, Failure> {
    let now = (deps.clock)();
    let paused = deps.is_paused();
    let resumed_at = (deps.last_resumed_at)();
    let mut changed = advance_active_leg(
        doc,
        now,
        paused,
        resumed_at,
        scout_post_built,
        deps.time_scale,
    );
    if doc.last_scout_post_built.is_some() && doc.last_scout_post_built != Some(scout_post_built) {
        changed |= record_post_transition(doc, scout_post_built, now);
    }
    if changed {
        save_flight_store(store, doc)?;
    }
    Ok(changed)
}

fn sync_flight(deps: &Deps) -> bool {
    let modules = deps.current_modules();
    let scout_post_built = has_scout_post(&modules);
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let Ok(mut doc) = load_store(&store) else {
        return false;
    };
    if doc.active_leg.is_none()
        && !(doc.last_scout_post_built.is_some()
            && doc.last_scout_post_built != Some(scout_post_built))
    {
        return false;
    }
    sync_flight_locked(deps, &store, &mut doc, scout_post_built).unwrap_or(false)
}

fn active_leg_payload(leg: &ActiveTransitLeg) -> Value {
    json!({
        "decisionId": leg.decision_id,
        "forkId": leg.fork_id,
        "forkIndex": leg.fork_index,
        "originNode": leg.origin_node,
        "originSectorKey": leg.origin_sector_key,
        "originSector": leg.origin_sector,
        "destinationNode": leg.destination_node,
        "destinationSectorKey": leg.destination_sector_key,
        "destinationSector": leg.destination_sector,
        "branchId": leg.branch_id,
        "branchKind": leg.branch_kind,
        "branchTitle": leg.branch_title,
        "startedAtMs": leg.started_at_ms,
        "plannedDurationMs": leg.planned_duration_ms,
        "plannedDistanceKm": leg.planned_distance_km,
        "elapsedFlightMs": leg.elapsed_flight_ms,
        "remainingFlightMs": leg.remaining_flight_ms(),
        "traveledDistanceKm": leg.traveled_distance_km(),
        "remainingDistanceKm": leg.remaining_distance_km(),
        "progressPct": leg.progress_pct(),
        "postLostInTransit": leg.post_lost_in_transit,
    })
}

fn state_payload(doc: &PathfindingStore, crew: &CrewData, modules: &BTreeSet<u8>) -> Value {
    let scout_post_built = has_scout_post(modules);
    let scout_status = crew.scout_status(doc.scout_id.as_deref());
    let scout_name = doc
        .scout_id
        .as_deref()
        .and_then(|id| crew.active_scout(id))
        .map(|s| s.name);
    let phase = if doc.active_leg.is_some() {
        PathPhase::InTransit
    } else {
        PathPhase::AtFork
    };
    let in_flight_ms = doc
        .active_leg
        .as_ref()
        .map(|l| l.elapsed_flight_ms)
        .unwrap_or(0);
    let in_flight_km = doc
        .active_leg
        .as_ref()
        .map(ActiveTransitLeg::traveled_distance_km)
        .unwrap_or(0);
    let current_fork = build_fork(
        doc.current_fork_index,
        &doc.current_node,
        doc.total_distance_km,
        scout_post_built,
        doc.current_report.as_ref(),
    );
    let post_lost_since_scout = !scout_post_built
        && (doc.post_lost_pending_notice
            || doc
                .current_report
                .as_ref()
                .is_some_and(|r| r.with_scout_post)
            || doc
                .active_leg
                .as_ref()
                .is_some_and(|l| l.post_lost_in_transit)
            || doc.last_scout_post_built == Some(true));

    json!({
        "revision": doc.revision,
        "phase": phase,
        "shipSpeedKmPerSec": SHIP_SPEED_KM_PER_SEC,
        "totalFlightMs": doc.total_flight_ms.saturating_add(in_flight_ms),
        "totalDistanceKm": doc.total_distance_km.saturating_add(in_flight_km),
        "scoutPostModuleId": SCOUT_POST_MODULE_ID,
        "scoutPostBuilt": scout_post_built,
        "postLostSinceScout": post_lost_since_scout,
        "watchMode": watch_mode(scout_post_built),
        "scoutId": doc.scout_id,
        "scoutName": scout_name,
        "scoutStatus": scout_status,
        "hiredScouts": crew.hired_scouts(),
        "activeLeg": doc.active_leg.as_ref().map(active_leg_payload),
        "currentFork": current_fork,
        "history": doc.history,
        "eventLog": doc.event_log,
    })
}

async fn deliver_scout_brief(
    deps: &Deps,
    inbox_port: Option<&Port>,
    owner_access: Access,
    scout: &HiredScout,
    fork: &model::CourseForkView,
    scout_post_built: bool,
) -> Result<(String, bool), Failure> {
    let request_id = make_scout_request_id(&fork.id, &scout.id, scout_post_built);
    let text = format_scout_inbox_text(fork, scout, scout_post_built);
    let payload = json!({
        "id": request_id,
        "text": text,
        "source": "pathfinding",
        "scope": format!("pathfinding:{}", fork.id),
        "deliveryKind": "plain",
        "binding": {
            "subscriptionId": scout.subscription_id,
            "profileId": scout.profile_id,
            "machineId": scout.machine_id,
        },
    });
    let deliver_res = if let Some(ref override_fn) = deps.delivery_override {
        override_fn(scout.id.clone(), owner_access, payload).await
    } else if let Some(port) = inbox_port {
        port.call(
            "workspace/inbox",
            axum::http::Method::POST,
            &format!("{}/send", scout.id.trim()),
            Caller::Access(owner_access),
            Some(payload),
        )
        .await
    } else {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Служба доставки поручений экипажу недоступна".into(),
            Some("inbox_unavailable"),
        ));
    };
    let (status, val) = deliver_res.map_err(|_| {
        (
            StatusCode::BAD_GATEWAY,
            "Не удалось доставить задание разведки в ящик сотрудника".into(),
            Some("inbox_delivery_failed"),
        )
    })?;
    if !status.is_success() {
        let msg = val["error"]
            .as_str()
            .unwrap_or("Ящик разведчика отклонил поручение");
        return Err((status, msg.to_string(), Some("inbox_delivery_rejected")));
    }
    let Some(letter_id) = val["letter"]["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
    else {
        return Err((
            StatusCode::BAD_GATEWAY,
            "Ящик разведчика не подтвердил идентификатор доставленного поручения".into(),
            Some("inbox_delivery_incomplete"),
        ));
    };
    let deduplicated = !val["created"].as_bool().unwrap_or(true);
    Ok((letter_id, deduplicated))
}

async fn get_state(State(deps): State<Deps>, access: Option<Extension<Access>>) -> Response {
    if let Err(err) = require_member(&access) {
        return fail(err);
    }
    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let scout_post_built = has_scout_post(&modules);
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let mut doc = match load_store(&store) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    let needs_sync = doc.active_leg.is_some()
        || (doc.last_scout_post_built.is_some()
            && doc.last_scout_post_built != Some(scout_post_built));
    if needs_sync && let Err(err) = sync_flight_locked(&deps, &store, &mut doc, scout_post_built) {
        return fail(err);
    }
    Json(state_payload(&doc, &crew, &modules)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetScoutRequest {
    #[serde(default)]
    scout_id: Option<String>,
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn set_scout(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Json(body): Json<SetScoutRequest>,
) -> Response {
    if let Err(err) = require_owner_and_active(&deps, &access) {
        return fail(err);
    }
    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let scout_post_built = has_scout_post(&modules);

    let next_id = body
        .scout_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .map(ToString::to_string);

    let scout_name = if let Some(ref id) = next_id {
        match crew.active_scout(id) {
            Some(s) => Some(s.name),
            None => {
                return fail(map_model_error(ModelError::ScoutNotFound(format!(
                    "Сотрудник «{id}» не найден среди нанятых агентов."
                ))));
            }
        }
    } else {
        None
    };

    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let mut doc = match load_store(&store) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    if let Err(err) = check_revision(&doc, body.expected_revision) {
        return fail(err);
    }
    let now = (deps.clock)();
    let _ = advance_active_leg(
        &mut doc,
        now,
        false,
        (deps.last_resumed_at)(),
        scout_post_built,
        deps.time_scale,
    );
    record_post_transition(&mut doc, scout_post_built, now);
    doc.scout_id = next_id;
    let (summary, meta) = match scout_name {
        Some(name) => (
            format!("Route scout assigned: {name}"),
            Some(json!({ "scoutName": name })),
        ),
        None => (
            "Route scout unassigned (manual bridge navigation only)".into(),
            Some(json!({ "scoutName": Value::Null })),
        ),
    };
    push_log_with_meta(&mut doc, now, "scout", summary, meta);
    if let Err(err) = save_store(&store, &mut doc) {
        return fail(err);
    }
    Json(state_payload(&doc, &crew, &modules)).into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RevisionOnlyRequest {
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn run_scout(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    inbox_port: Option<Extension<Port>>,
    body: Option<Json<RevisionOnlyRequest>>,
) -> Response {
    let (owner_access, _) = match require_owner_and_active(&deps, &access) {
        Ok(ok) => ok,
        Err(err) => return fail(err),
    };
    let pause_gen = (deps.pause_epoch)();
    let expected = body.and_then(|Json(b)| b.expected_revision);

    let (start_revision, scout, fork_snapshot, scout_post_built, existing_report) = {
        let crew = deps.current_crew();
        let modules = deps.current_modules();
        let post_built = has_scout_post(&modules);
        let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = (deps.store)();
        let mut doc = match load_store(&store) {
            Ok(d) => d,
            Err(err) => return fail(err),
        };
        if let Err(err) = sync_flight_locked(&deps, &store, &mut doc, post_built) {
            return fail(err);
        }
        if let Err(err) = check_revision(&doc, expected) {
            return fail(err);
        }
        if let Some(ref leg) = doc.active_leg {
            let rem_sec = leg.remaining_flight_ms().div_ceil(1_000);
            return fail(map_model_error(ModelError::LegInTransit(format!(
                "Корабль в пути к «{}» (осталось {} мин {} с активного полёта). Разведка следующей развилки откроется по прибытии.",
                leg.destination_sector,
                rem_sec / 60,
                rem_sec % 60
            ))));
        }
        let scout = match require_active_scout(doc.scout_id.as_deref(), &crew) {
            Ok(s) => s,
            Err(err) => return fail(map_model_error(err)),
        };
        let fork = build_fork(
            doc.current_fork_index,
            &doc.current_node,
            doc.total_distance_km,
            post_built,
            doc.current_report.as_ref(),
        );
        (
            doc.revision,
            scout,
            fork,
            post_built,
            doc.current_report.clone(),
        )
    };

    let same_existing = existing_report.as_ref().filter(|r| {
        r.scout_id == scout.id
            && r.with_scout_post == scout_post_built
            && r.inbox_letter_id.is_some()
    });
    let (letter_id, deduplicated) = if let Some(prev) = same_existing {
        (prev.inbox_letter_id.clone().unwrap_or_default(), true)
    } else {
        match deliver_scout_brief(
            &deps,
            inbox_port.as_ref().map(|Extension(p)| p),
            owner_access,
            &scout,
            &fork_snapshot,
            scout_post_built,
        )
        .await
        {
            Ok(res) => res,
            Err(err) => return fail(err),
        }
    };

    let crew_after = deps.current_crew();
    let modules_after = deps.current_modules();
    let post_after = has_scout_post(&modules_after);
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if deps.paused_since(pause_gen) {
        return fail((
            StatusCode::CONFLICT,
            "Компания переведена на паузу: результат разведки не записан".into(),
            Some("company_paused"),
        ));
    }
    let store = (deps.store)();
    let mut doc = match load_store(&store) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    if doc.revision != start_revision || doc.active_leg.is_some() {
        return fail((
            StatusCode::CONFLICT,
            "Состояние разведки изменилось во время выполнения поручения".into(),
            Some("revision_conflict"),
        ));
    }
    if let Err(err) = require_active_scout(doc.scout_id.as_deref(), &crew_after) {
        return fail(map_model_error(err));
    }

    let now = (deps.clock)();
    record_post_transition(&mut doc, post_after, now);
    let effective_post = scout_post_built && post_after;
    let confidence = if effective_post {
        IntelConfidence::Verified
    } else {
        IntelConfidence::Partial
    };
    let summary = if effective_post {
        format!(
            "{} completed Scout Post (08) deep sweep of {}: all 3 route branches mapped including slipstream bypass; awaiting captain's course decision.",
            scout.name, fork_snapshot.sector_name
        )
    } else {
        format!(
            "{} completed bridge sensor sweep of {}: narrowed ETA/hazard ranges on base and drift lanes (uncertainty remains; Scout Post 08 needed for bypass branch).",
            scout.name, fork_snapshot.sector_name
        )
    };
    let report = ScoutReport {
        scout_id: scout.id,
        scout_name: scout.name.clone(),
        scouted_at: now,
        with_scout_post: effective_post,
        confidence,
        summary,
        inbox_letter_id: Some(letter_id),
        deduplicated,
    };
    doc.current_report = Some(report.clone());
    push_log_with_meta(
        &mut doc,
        now,
        "scout-run",
        format!(
            "{} scouted {} ({})",
            scout.name,
            fork_snapshot.id,
            if effective_post {
                "Scout Post 08 · verified"
            } else {
                "shared bridge · partial"
            }
        ),
        Some(json!({
            "scoutName": scout.name,
            "sectorKey": fork_snapshot.sector_key,
            "legIndex": fork_snapshot.index,
            "withScoutPost": effective_post,
        })),
    );
    if let Err(err) = save_store(&store, &mut doc) {
        return fail(err);
    }
    Json(json!({
        "report": report,
        "state": state_payload(&doc, &crew_after, &modules_after),
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DecideRequest {
    fork_id: String,
    branch_id: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn decide_fork(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Json(body): Json<DecideRequest>,
) -> Response {
    let (_, owner_name) = match require_owner_and_active(&deps, &access) {
        Ok(ok) => ok,
        Err(err) => return fail(err),
    };
    let note = body.note.trim();
    if note.chars().count() > MAX_NOTE_CHARS {
        return fail(map_model_error(ModelError::Validation(format!(
            "Примечание капитана должно быть не длиннее {MAX_NOTE_CHARS} символов"
        ))));
    }

    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let scout_post_built = has_scout_post(&modules);

    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let mut doc = match load_store(&store) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    if let Err(err) = sync_flight_locked(&deps, &store, &mut doc, scout_post_built) {
        return fail(err);
    }
    if let Err(err) = check_revision(&doc, body.expected_revision) {
        return fail(err);
    }

    if let Some(ref leg) = doc.active_leg {
        let rem_sec = leg.remaining_flight_ms().div_ceil(1_000);
        return fail(map_model_error(ModelError::LegInTransit(format!(
            "Корабль уже на курсе «{}» к «{}»: осталось {} мин {} с ({} км). Нельзя перескочить развилку до завершения перелёта.",
            leg.branch_title,
            leg.destination_sector,
            rem_sec / 60,
            rem_sec % 60,
            leg.remaining_distance_km()
        ))));
    }

    let expected_fork_id = fork_id(doc.current_fork_index, &doc.current_node);
    if body.fork_id.trim() != expected_fork_id {
        return fail(map_model_error(ModelError::ForkMismatch(format!(
            "Развилка {} уже закрыта или неактуальна (активная: {expected_fork_id}).",
            body.fork_id.trim()
        ))));
    }

    let current_fork = build_fork(
        doc.current_fork_index,
        &doc.current_node,
        doc.total_distance_km,
        scout_post_built,
        doc.current_report.as_ref(),
    );
    let Some(branch) = current_fork
        .branches
        .iter()
        .find(|b| b.id == body.branch_id.trim())
        .cloned()
    else {
        return fail(map_model_error(ModelError::BranchNotFound(format!(
            "Ветка маршрута «{}» не найдена.",
            body.branch_id.trim()
        ))));
    };

    if branch.requires_scout_post && !scout_post_built {
        return fail(map_model_error(ModelError::ScoutPostRequired(
            "Дополнительная ветка недоступна без поста разведки (отсек 08). Выберите базовый коридор или прямой дрейф."
                .into(),
        )));
    }

    let now = (deps.clock)();
    let was_post_lost_before = !scout_post_built
        && (doc.post_lost_pending_notice
            || doc
                .current_report
                .as_ref()
                .is_some_and(|r| r.with_scout_post)
            || doc.last_scout_post_built == Some(true));
    record_post_transition(&mut doc, scout_post_built, now);

    let was_base_fallback = branch.is_base_route && was_post_lost_before;
    if was_base_fallback {
        doc.post_lost_pending_notice = false;
    }
    let decision_id = format!("dec-{now}-{}", doc.current_fork_index);

    let decision = ForkDecision {
        id: decision_id.clone(),
        fork_id: current_fork.id.clone(),
        fork_index: current_fork.index,
        origin_sector_key: current_fork.sector_key.clone(),
        sector_name: current_fork.sector_name.clone(),
        destination_sector_key: branch.destination_sector_key.clone(),
        destination_sector: branch.destination_sector.clone(),
        branch_id: branch.id.clone(),
        branch_kind: branch.kind,
        branch_title: branch.title.clone(),
        decided_by: owner_name,
        decided_at: now,
        arrived_at: None,
        completed: false,
        planned_duration_ms: branch.actual_duration_ms,
        planned_distance_km: branch.estimated_distance_km,
        scouted_by: doc.current_report.as_ref().map(|r| r.scout_name.clone()),
        intel_confidence: branch.confidence,
        scout_post_built,
        was_base_fallback,
        captain_note: note.to_string(),
        eta_summary: format_eta_summary(&branch.eta),
        hazard_summary: branch.hazard_summary.clone(),
        findings_summary: branch.findings_summary.clone(),
    };

    let leg = ActiveTransitLeg {
        decision_id,
        fork_id: current_fork.id.clone(),
        fork_index: current_fork.index,
        origin_node: doc.current_node.clone(),
        origin_sector_key: current_fork.sector_key.clone(),
        origin_sector: current_fork.sector_name.clone(),
        destination_node: branch.destination_node.clone(),
        destination_sector_key: branch.destination_sector_key.clone(),
        destination_sector: branch.destination_sector.clone(),
        branch_id: branch.id.clone(),
        branch_kind: branch.kind,
        branch_title: branch.title.clone(),
        started_at_ms: now,
        planned_duration_ms: branch.actual_duration_ms,
        planned_distance_km: branch.estimated_distance_km,
        elapsed_flight_ms: 0,
        last_tick_at_ms: Some(now),
        post_lost_in_transit: false,
    };

    push_history(&mut doc, decision.clone());
    push_log_with_meta(
        &mut doc,
        now,
        "decision",
        format!(
            "Course set: {} → {} ({} min active flight · {} km at 103 km/s{})",
            branch.title,
            branch.destination_sector,
            branch.actual_duration_ms / 60_000,
            branch.estimated_distance_km,
            if was_base_fallback {
                " · base fallback after Scout Post 08 loss"
            } else {
                ""
            }
        ),
        Some(json!({
            "branchKind": branch.kind,
            "destinationSectorKey": branch.destination_sector_key,
            "destinationLeg": current_fork.index.saturating_add(1),
            "durationMin": branch.actual_duration_ms / 60_000,
            "distanceKm": branch.estimated_distance_km,
            "wasBaseFallback": was_base_fallback,
        })),
    );
    // Не перескакиваем сразу на следующую развилку — запускаем реальное прохождение выбранной ветки!
    doc.active_leg = Some(leg.clone());

    if let Err(err) = save_store(&store, &mut doc) {
        return fail(err);
    }
    Json(json!({
        "decision": decision,
        "activeLeg": active_leg_payload(&leg),
        "state": state_payload(&doc, &crew, &modules),
    }))
    .into_response()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::access::Principal;
    use axum::{
        body::{Body, to_bytes},
        http::{Method, Request},
    };
    use std::{
        collections::HashMap,
        fs,
        path::PathBuf,
        sync::{
            RwLock,
            atomic::{AtomicU64, Ordering},
        },
    };
    use tower::ServiceExt;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            let mut p = std::env::temp_dir();
            p.push(format!(
                "hornhoof-pathfinding-{label}-{}-{}",
                std::process::id(),
                now_ms()
            ));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn owner_access() -> Access {
        Access {
            user: Some(Principal {
                id: "captain".into(),
                name: "Captain Aria".into(),
                email: "aria@keel.local".into(),
                owner: true,
            }),
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    fn member_access() -> Access {
        Access {
            user: Some(Principal {
                id: "guest".into(),
                name: "Crew Guest".into(),
                email: "guest@keel.local".into(),
                owner: false,
            }),
            external: true,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    fn crew_with_scout() -> Value {
        json!({
            "members": [
                { "id": "captain", "name": "Captain Aria", "role": "Captain", "kind": "human" },
                {
                    "id": "scout-lena",
                    "name": "Lena Voss",
                    "role": "Route Scout",
                    "kind": "agent",
                    "subscriptionId": "sub-scout-1",
                    "machineId": "local"
                }
            ],
            "subscriptions": [
                {
                    "id": "sub-scout-1",
                    "profileId": "prof-scout-1",
                    "machineId": "local"
                }
            ]
        })
    }

    type RecordedLetter = (String, String, String);
    type LetterMap = HashMap<String, Vec<RecordedLetter>>;

    #[derive(Default)]
    struct MockInbox {
        letters: Mutex<LetterMap>,
    }

    impl MockInbox {
        fn delivery_override(self: &Arc<Self>) -> DeliveryOverride {
            let inbox = Arc::clone(self);
            Arc::new(move |recipient, _access, body| {
                let inbox = Arc::clone(&inbox);
                Box::pin(async move {
                    let rid = body["id"].as_str().unwrap_or("").to_string();
                    let text = body["text"].as_str().unwrap_or("").to_string();
                    let mut map = inbox.letters.lock().unwrap();
                    let list = map.entry(recipient).or_default();
                    if let Some((_, lid, _)) = list.iter().find(|(r, _, _)| r == &rid) {
                        return Ok((
                            StatusCode::OK,
                            json!({ "created": false, "letter": { "id": lid } }),
                        ));
                    }
                    let lid = format!("ltr-{}", list.len() + 1);
                    list.push((rid, lid.clone(), text));
                    Ok((
                        StatusCode::CREATED,
                        json!({ "created": true, "letter": { "id": lid } }),
                    ))
                })
            })
        }

        fn count(&self, recipient: &str) -> usize {
            self.letters
                .lock()
                .unwrap()
                .get(recipient)
                .map(Vec::len)
                .unwrap_or(0)
        }
    }

    struct Harness {
        app: Router,
        deps: Deps,
        _dir: TempDir,
        crew: Arc<RwLock<Option<Value>>>,
        modules: Arc<RwLock<BTreeSet<u8>>>,
        clock: Arc<AtomicU64>,
        pause_epoch: Arc<AtomicU64>,
        last_resumed_at: Arc<AtomicU64>,
        inbox: Arc<MockInbox>,
    }

    fn make_harness(label: &str, crew_val: Option<Value>, mods: &[u8], time_scale: u64) -> Harness {
        let dir = TempDir::new(label);
        let path = dir.0.clone();
        let crew = Arc::new(RwLock::new(crew_val));
        let crew_r = Arc::clone(&crew);
        let modules = Arc::new(RwLock::new(mods.iter().copied().collect::<BTreeSet<u8>>()));
        let mods_r = Arc::clone(&modules);
        let clock = Arc::new(AtomicU64::new(1_760_000_000_000));
        let clock_r = Arc::clone(&clock);
        let pause_epoch = Arc::new(AtomicU64::new(0));
        let epoch_r = Arc::clone(&pause_epoch);
        let last_resumed_at = Arc::new(AtomicU64::new(0));
        let resumed_r = Arc::clone(&last_resumed_at);
        let inbox = Arc::new(MockInbox::default());
        let deps = Deps {
            store: Arc::new(move || {
                Store::new(path.clone(), 50 * 1024 * 1024)
                    .for_slice(SLICE_ID)
                    .unwrap()
            }),
            crew: Arc::new(move || crew_r.read().unwrap().clone()),
            modules: Arc::new(move || mods_r.read().unwrap().clone()),
            clock: Arc::new(move || clock_r.load(Ordering::Relaxed)),
            pause_epoch: Arc::new(move || epoch_r.load(Ordering::Relaxed)),
            last_resumed_at: Arc::new(move || {
                let v = resumed_r.load(Ordering::Relaxed);
                if v == 0 { None } else { Some(v) }
            }),
            time_scale,
            delivery_override: Some(inbox.delivery_override()),
        };
        Harness {
            app: routes(deps.clone()),
            deps,
            _dir: dir,
            crew,
            modules,
            clock,
            pause_epoch,
            last_resumed_at,
            inbox,
        }
    }

    async fn call(
        app: &Router,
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
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
        (status, val)
    }

    #[tokio::test]
    async fn two_different_branches_take_different_active_flight_times_and_reach_different_next_forks()
     {
        // Два независимых корабля в одинаковой стартовой развилке (ускорение часов 60x)
        let fast_ship = make_harness("branch-fast", Some(crew_with_scout()), &[1], 60);
        let base_ship = make_harness("branch-base", Some(crew_with_scout()), &[1], 60);

        let (_, s_fast0) = call(&fast_ship.app, Method::GET, "/", Some(owner_access()), None).await;
        let (_, s_base0) = call(&base_ship.app, Method::GET, "/", Some(owner_access()), None).await;
        let f_id = s_fast0["currentFork"]["id"].as_str().unwrap().to_string();
        assert_eq!(f_id, s_base0["currentFork"]["id"].as_str().unwrap());

        // Корабль A выбирает fast-drift, корабль B — standard-corridor
        let (st, dec_a) = call(
            &fast_ship.app,
            Method::POST,
            "/decide",
            Some(owner_access()),
            Some(json!({ "forkId": f_id, "branchId": "fast-drift", "expectedRevision": 0 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(dec_a["state"]["phase"], "in-transit");
        let fast_dur = dec_a["activeLeg"]["plannedDurationMs"].as_u64().unwrap();
        let fast_dist = dec_a["activeLeg"]["plannedDistanceKm"].as_u64().unwrap();

        let (st, dec_b) = call(
            &base_ship.app,
            Method::POST,
            "/decide",
            Some(owner_access()),
            Some(json!({ "forkId": f_id, "branchId": "standard-corridor", "expectedRevision": 0 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(dec_b["state"]["phase"], "in-transit");
        let base_dur = dec_b["activeLeg"]["plannedDurationMs"].as_u64().unwrap();
        let base_dist = dec_b["activeLeg"]["plannedDistanceKm"].as_u64().unwrap();

        assert!(
            fast_dur < base_dur,
            "fast-drift must take less active flight time"
        );
        assert!(fast_dist < base_dist);
        assert_eq!(fast_dist, (fast_dur / 1_000) * SHIP_SPEED_KM_PER_SEC);
        assert_eq!(base_dist, (base_dur / 1_000) * SHIP_SPEED_KM_PER_SEC);

        // Защита от мгновенного перескока развилки: повторный POST /decide в полёте -> 409 leg_in_transit!
        let (st, skip_err) = call(
            &fast_ship.app,
            Method::POST,
            "/decide",
            Some(owner_access()),
            Some(json!({ "forkId": f_id, "branchId": "standard-corridor", "expectedRevision": 1 })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(skip_err["code"], "leg_in_transit");

        // Продвигаем часы ровно на длительность быстрой ветки (wall_ms = fast_dur / 60):
        // Корабль A уже прибыл на свою новую развилку, а корабль B всё ещё в пути!
        let wall_fast_ms = fast_dur / 60;
        fast_ship.clock.fetch_add(wall_fast_ms, Ordering::Relaxed);
        base_ship.clock.fetch_add(wall_fast_ms, Ordering::Relaxed);

        let (_, s_fast1) = call(&fast_ship.app, Method::GET, "/", Some(owner_access()), None).await;
        let (_, s_base1) = call(&base_ship.app, Method::GET, "/", Some(owner_access()), None).await;

        assert_eq!(s_fast1["phase"], "at-fork");
        assert!(s_fast1["activeLeg"].is_null());
        assert_eq!(s_fast1["currentFork"]["index"], 2);
        assert_eq!(s_fast1["totalFlightMs"], fast_dur);
        assert_eq!(s_fast1["totalDistanceKm"], fast_dist);
        assert_eq!(s_fast1["history"][0]["completed"], true);

        // Корабль B всё ещё в полёте!
        assert_eq!(s_base1["phase"], "in-transit");
        assert!(s_base1["activeLeg"]["remainingFlightMs"].as_u64().unwrap() > 0);
        assert_eq!(s_base1["currentFork"]["index"], 1);

        // Долетаем кораблём B до конца базовой ветки:
        let wall_rest_ms = (base_dur - fast_dur) / 60 + 1_000;
        base_ship.clock.fetch_add(wall_rest_ms, Ordering::Relaxed);
        let (_, s_base2) = call(&base_ship.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(s_base2["phase"], "at-fork");
        assert_eq!(s_base2["currentFork"]["index"], 2);
        assert_eq!(s_base2["totalFlightMs"], base_dur);
        assert_eq!(s_base2["totalDistanceKm"], base_dist);

        // Следующие развилки и сектора РАЗНЫЕ для разных веток!
        assert_ne!(s_fast1["currentFork"]["id"], s_base2["currentFork"]["id"]);
        assert_ne!(
            s_fast1["currentFork"]["sectorName"],
            s_base2["currentFork"]["sectorName"]
        );
    }

    #[tokio::test]
    async fn pause_freezes_transit_and_post_loss_mid_transit_keeps_next_base_route_passable() {
        let h = make_harness("pause-post-loss", Some(crew_with_scout()), &[1, 8], 60);
        let (st, _) = call(
            &h.app,
            Method::PUT,
            "/scout",
            Some(owner_access()),
            Some(json!({ "scoutId": "scout-lena", "expectedRevision": 0 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, _) = call(
            &h.app,
            Method::POST,
            "/scout-run",
            Some(owner_access()),
            Some(json!({ "expectedRevision": 1 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(h.inbox.count("scout-lena"), 1);

        let (_, st_fork) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        let f1 = st_fork["currentFork"]["id"].as_str().unwrap().to_string();

        // Утверждаем дополнительную ветку поста разведки (08)
        let (st, dec) = call(
            &h.app,
            Method::POST,
            "/decide",
            Some(owner_access()),
            Some(json!({ "forkId": f1, "branchId": "scout-bypass", "expectedRevision": 2 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let dur = dec["activeLeg"]["plannedDurationMs"].as_u64().unwrap();

        // Летим 10 сек (600 сек активного полёта)
        h.clock.fetch_add(10_000, Ordering::Relaxed);
        let (_, mid) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(mid["activeLeg"]["elapsedFlightMs"], 600_000);

        // Пауза на 2 часа wall-clock: прогресс полностью заморожен!
        h.pause_epoch.store(1, Ordering::Relaxed);
        assert!(sync_flight(&h.deps));
        h.clock.fetch_add(7_200_000, Ordering::Relaxed);
        let (_, paused_st) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(paused_st["activeLeg"]["elapsedFlightMs"], 600_000);

        // Потеря отсека 08 в пути + снятие паузы
        h.modules.write().unwrap().remove(&SCOUT_POST_MODULE_ID);
        let resume_now = h.clock.load(Ordering::Relaxed);
        h.last_resumed_at.store(resume_now, Ordering::Relaxed);
        h.pause_epoch.store(2, Ordering::Relaxed);

        // Первый тик после снятия паузы не догоняет пропущенные 2 часа
        let (_, resumed_st) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(resumed_st["activeLeg"]["elapsedFlightMs"], 600_000);
        assert_eq!(resumed_st["postLostSinceScout"], true);

        // Долетаем остаток пути -> прибываем на развилку 2, где пост 08 потерян
        h.clock.fetch_add(dur / 60 + 2_000, Ordering::Relaxed);
        let (_, arrived_st) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(arrived_st["phase"], "at-fork");
        assert_eq!(arrived_st["currentFork"]["index"], 2);
        assert_eq!(arrived_st["scoutPostBuilt"], false);
        assert_eq!(arrived_st["currentFork"]["branches"][2]["available"], false);
        assert_eq!(arrived_st["currentFork"]["branches"][0]["available"], true);

        // Ветка поста 08 заблокирована (409), а базовый маршрут проходим (200)!
        let f2 = arrived_st["currentFork"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let rev = arrived_st["revision"].as_u64().unwrap();
        let (st, err) = call(
            &h.app,
            Method::POST,
            "/decide",
            Some(owner_access()),
            Some(json!({ "forkId": f2, "branchId": "scout-bypass", "expectedRevision": rev })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "scout_post_required");

        let (st, ok_base) = call(
            &h.app,
            Method::POST,
            "/decide",
            Some(owner_access()),
            Some(json!({ "forkId": f2, "branchId": "standard-corridor", "expectedRevision": rev })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(ok_base["decision"]["wasBaseFallback"], true);
        assert_eq!(ok_base["state"]["phase"], "in-transit");
    }

    #[tokio::test]
    async fn enforces_owner_inbox_errors_and_departed_scout_while_keeping_base_passable() {
        let mut h = make_harness("guards", Some(crew_with_scout()), &[1], 1);
        let (st, _) = call(
            &h.app,
            Method::PUT,
            "/scout",
            Some(owner_access()),
            Some(json!({ "scoutId": "scout-lena", "expectedRevision": 0 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        // Не-владелец не может утвердить курс -> 403
        let (_, s0) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        let f1 = s0["currentFork"]["id"].as_str().unwrap().to_string();
        let (st, _) = call(
            &h.app,
            Method::POST,
            "/decide",
            Some(member_access()),
            Some(json!({ "forkId": f1, "branchId": "standard-corridor", "expectedRevision": 1 })),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);

        // Ошибка доставки в ящик (507) не скрывается и не меняет ревизию
        h.deps.delivery_override = Some(Arc::new(|_recipient, _access, _body| {
            Box::pin(async {
                Ok((
                    StatusCode::INSUFFICIENT_STORAGE,
                    json!({ "error": "Ящик разведчика переполнен" }),
                ))
            })
        }));
        h.app = routes(h.deps.clone());
        let (st, err) = call(
            &h.app,
            Method::POST,
            "/scout-run",
            Some(owner_access()),
            Some(json!({ "expectedRevision": 1 })),
        )
        .await;
        assert_eq!(st, StatusCode::INSUFFICIENT_STORAGE);
        assert_eq!(err["code"], "inbox_delivery_rejected");

        // Увольнение разведчика блокирует scout-run (409), но капитан может пройти базовый маршрут!
        *h.crew.write().unwrap() = Some(json!({ "members": [], "subscriptions": [] }));
        let (st, err) = call(
            &h.app,
            Method::POST,
            "/scout-run",
            Some(owner_access()),
            Some(json!({ "expectedRevision": 1 })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "scout_departed");

        let (st, ok) = call(
            &h.app,
            Method::POST,
            "/decide",
            Some(owner_access()),
            Some(json!({ "forkId": f1, "branchId": "standard-corridor", "expectedRevision": 1 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(ok["state"]["phase"], "in-transit");
    }
}
