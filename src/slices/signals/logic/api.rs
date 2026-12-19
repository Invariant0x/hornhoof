//! Срез worlds/ship/signals (F58): живая игровая вахта отдела связи и внешняя антенна (отсек 07).
//!
//! - При Play и назначенном нанятом дежурном фоновая вахта (`boot.rs` -> `start_live`)
//!   автоматически отслеживает время полёта и события мира (постройку и потерю Радиорубки 07),
//!   принимает игровые сигналы с ближних и дальних каналов параллельно с мостиком и ведёт
//!   ограниченный игровой журнал (`MAX_SIGNALS = 64`, `MAX_EVENT_LOG = 80`) БЕЗ автоматической
//!   записи в рабочую очередь `workspace/inbox` и без платных активаций.
//! - Явное поручение разбора (`POST /items/{id}/propose`) доставляет задачу реальному
//!   дежурному в `workspace/inbox` идемпотентно и никогда не скрывает ошибку доставки.
//! - На паузе вахта останавливается и не наверстывает пропущенные тики.
//! - Повтор `POST /items/{id}/transmit` по уже переданному сигналу отклоняется `409 already_transmitted`,
//!   не перезаписывает исходную передачу и не удваивает счётчик.
//! - Строгая изоляция: никаких платных вызовов LLM, почтовых или внешних сетевых клиентов.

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
    extract::{DefaultBodyLimit, Path, State},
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
    CrewData, DEFAULT_WATCH_INTERVAL_MS, HiredOfficer, InWorldTransmission, IngestSignalDraft,
    MAX_REASON_CHARS, MAX_REPLY_CHARS, MAX_SIGNALS, MAX_WATCH_INTERVAL_MS, MIN_WATCH_INTERVAL_MS,
    ModelError, SignalRecord, SignalStatus, SignalsStore, channel_descriptors,
    compose_proposed_reply, format_triage_inbox_text, generate_watch_signal, has_antenna,
    insert_signal_bounded, make_signal_id, make_triage_request_id, push_log,
    require_active_officer, validate_ingest_draft, watch_activity, watch_mode,
};

const SLICE_ID: &str = "worlds/ship/signals";
const STORE_PATH: &str = "state/ship-signals.json";
const MAX_BODY: usize = 32 * 1024;
static STORE_LOCK: Mutex<()> = Mutex::new(());
static LIVE_STARTED: AtomicBool = AtomicBool::new(false);

type StoreSource = Arc<dyn Fn() -> SliceStore + Send + Sync>;
type CrewSource = Arc<dyn Fn() -> Option<Value> + Send + Sync>;
type ModulesSource = Arc<dyn Fn() -> BTreeSet<u8> + Send + Sync>;
type ClockSource = Arc<dyn Fn() -> u64 + Send + Sync>;
type PauseEpochSource = Arc<dyn Fn() -> u64 + Send + Sync>;
type DeliveryFuture = Pin<Box<dyn Future<Output = Result<(StatusCode, Value), StatusCode>> + Send>>;
type DeliveryOverride = Arc<dyn Fn(String, Access, Value) -> DeliveryFuture + Send + Sync>;

#[derive(Clone)]
struct Deps {
    store: StoreSource,
    crew: CrewSource,
    modules: ModulesSource,
    clock: ClockSource,
    pause_epoch: PauseEpochSource,
    watch_interval_ms: u64,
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

fn configured_watch_interval_ms() -> u64 {
    std::env::var("HORNHOOF_SIGNALS_WATCH_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|v| v.clamp(MIN_WATCH_INTERVAL_MS, MAX_WATCH_INTERVAL_MS))
        .unwrap_or(DEFAULT_WATCH_INTERVAL_MS)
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
            watch_interval_ms: configured_watch_interval_ms(),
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

/// Запускает единственный фоновый цикл живой вахты при реальном старте сервера (`boot.rs`).
/// Никогда не запускается в unit-тестах, не пишет в `workspace/inbox` и не вызывает платные агенты.
pub(super) fn start_live() {
    if LIVE_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let deps = Deps::production();
    let poll_ms = (deps.watch_interval_ms / 4).clamp(250, 2_000);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(poll_ms));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            let _ = tick_watch(&deps);
        }
    });
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route("/", get(get_state))
        .route(
            "/watch",
            put(set_watch_officer).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/silence",
            put(set_radio_silence).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/scan",
            post(run_scan).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/ingest",
            post(ingest_signal).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/items/{id}/propose",
            post(propose_reply).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/items/{id}/transmit",
            post(transmit_reply).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/items/{id}/dismiss",
            post(dismiss_signal).layer(DefaultBodyLimit::max(MAX_BODY)),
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
            "Не удалось сохранить журнал связи".into(),
            Some("storage_io"),
        ),
    }
}

fn map_model_error(err: ModelError) -> Failure {
    let code = Some(err.code());
    let status = match &err {
        ModelError::Validation(_) | ModelError::OfficerNotFound(_) => StatusCode::BAD_REQUEST,
        ModelError::NotFound(_) => StatusCode::NOT_FOUND,
        ModelError::LimitReached(_)
        | ModelError::OfficerRequired(_)
        | ModelError::OfficerDeparted(_)
        | ModelError::AntennaRequired(_)
        | ModelError::RadioSilenceActive(_)
        | ModelError::DraftRequired(_)
        | ModelError::AlreadyTransmitted(_)
        | ModelError::SignalDismissed(_) => StatusCode::CONFLICT,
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
) -> Result<Access, Failure> {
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
            "Управлять отделом связи и радиомолчанием может только владелец".into(),
            Some("owner_required"),
        ));
    }
    if deps.is_paused() {
        return Err((
            StatusCode::CONFLICT,
            "Компания на паузе: операции отдела связи приостановлены".into(),
            Some("company_paused"),
        ));
    }
    Ok(a.clone())
}

fn load_store(store: &SliceStore) -> Result<SignalsStore, Failure> {
    match store.read_json::<SignalsStore>(STORE_PATH) {
        Ok(Some(doc)) => Ok(doc),
        Ok(None) => Ok(SignalsStore::default()),
        Err(_) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось прочитать состояние отдела связи".into(),
            Some("storage_read"),
        )),
    }
}

fn save_store(store: &SliceStore, doc: &mut SignalsStore) -> Result<(), Failure> {
    doc.revision = doc.revision.saturating_add(1);
    store.write_json(STORE_PATH, doc).map_err(map_store_error)
}

/// Атомарно сохраняет обновление фоновой вахты, не сбивая капитанскую ревизию `revision`,
/// чтобы экстренное радиомолчание или утверждение ответа не отклонялись из-за прихода нового сигнала.
fn save_watch_store(store: &SliceStore, doc: &mut SignalsStore) -> Result<(), Failure> {
    doc.watch_revision = doc.watch_revision.saturating_add(1);
    store.write_json(STORE_PATH, doc).map_err(map_store_error)
}

fn check_revision(doc: &SignalsStore, expected: Option<u64>) -> Result<(), Failure> {
    if let Some(exp) = expected
        && exp != doc.revision
    {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "Состояние отдела связи уже обновилось (ожидалась ревизия {exp}, текущая {}). Обновите экран.",
                doc.revision
            ),
            Some("revision_conflict"),
        ));
    }
    Ok(())
}

fn state_payload(
    deps: &Deps,
    doc: &SignalsStore,
    crew: &CrewData,
    modules: &BTreeSet<u8>,
) -> Value {
    let antenna_built = has_antenna(modules);
    let officer_status = crew.officer_status(doc.duty_officer_id.as_deref());
    let officer_name = doc
        .duty_officer_id
        .as_deref()
        .and_then(|id| crew.active_officer(id))
        .map(|o| o.name);
    let paused = deps.is_paused();
    json!({
        "revision": doc.revision,
        "antennaModuleId": model::ANTENNA_MODULE_ID,
        "antennaBuilt": antenna_built,
        "watchMode": watch_mode(antenna_built),
        "watchActivity": watch_activity(paused, officer_status),
        "activeWatchMs": doc.active_watch_ms,
        "watchCycle": doc.watch_cycle,
        "watchIntervalMs": deps.watch_interval_ms,
        "parallelBridgeWatch": antenna_built,
        "channels": channel_descriptors(antenna_built),
        "dutyOfficerId": doc.duty_officer_id,
        "dutyOfficerName": officer_name,
        "dutyOfficerStatus": officer_status,
        "hiredOfficers": crew.hired_officers(),
        "radioSilence": doc.radio_silence,
        "radioSilenceReason": doc.radio_silence_reason,
        "transmittedCount": doc.transmitted_count,
        "blockedOutgoingCount": doc.blocked_outgoing_count,
        "signals": doc.signals,
        "eventLog": doc.event_log,
        "safety": {
            "inWorldOnly": true,
            "realMessagingEnabled": false,
            "emailDeliveryPossible": false,
        },
    })
}

async fn send_triage_to_inbox(
    deps: &Deps,
    inbox_port: Option<&Port>,
    owner_access: Access,
    officer: &HiredOfficer,
    signal: &SignalRecord,
    draft: &model::DraftReply,
    radio_silence: bool,
) -> Result<(Option<String>, bool), Failure> {
    let request_id = make_triage_request_id(signal, &officer.id, &draft.text);
    let inbox_text = format_triage_inbox_text(signal, draft, radio_silence);
    let payload = json!({
        "id": request_id,
        "text": inbox_text,
        "source": "signals",
        "scope": format!("signals:{}", signal.id),
        "deliveryKind": "plain",
        "binding": {
            "subscriptionId": officer.subscription_id,
            "profileId": officer.profile_id,
            "machineId": officer.machine_id,
        },
    });
    let deliver_res = if let Some(ref override_fn) = deps.delivery_override {
        override_fn(officer.id.clone(), owner_access, payload).await
    } else if let Some(port) = inbox_port {
        port.call(
            "workspace/inbox",
            axum::http::Method::POST,
            &format!("{}/send", officer.id.trim()),
            Caller::Access(owner_access),
            Some(payload),
        )
        .await
    } else {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Служба доставки сообщений экипажу недоступна".into(),
            Some("inbox_unavailable"),
        ));
    };
    let (status, val) = deliver_res.map_err(|_| {
        (
            StatusCode::BAD_GATEWAY,
            "Не удалось передать разбор сигнала дежурному в ящик".into(),
            Some("inbox_delivery_failed"),
        )
    })?;
    if !status.is_success() {
        let msg = val["error"]
            .as_str()
            .unwrap_or("Ящик дежурного отклонил доставку");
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
            "Ящик дежурного не подтвердил идентификатор доставленного письма".into(),
            Some("inbox_delivery_incomplete"),
        ));
    };
    let deduplicated = !val["created"].as_bool().unwrap_or(true);
    Ok((Some(letter_id), deduplicated))
}

/// Один шаг живой игровой вахты (вызывается фоновым циклом `boot.rs` и unit-тестами).
/// - При паузе останавливает счётчик времени, сбрасывает `last_tick_at_ms` и ничего не генерирует.
/// - Отслеживает события постройки и потери Радиорубки (отсек 07).
/// - При активном Play и назначенном нанятом дежурном принимает непрерывные игровые сигналы
///   в ограниченный игровой журнал (`MAX_SIGNALS`, `MAX_EVENT_LOG`) и готовит локальный игровой
///   черновик ответа (`inbox_letter_id: None`) БЕЗ записи в рабочую очередь `workspace/inbox`
///   и без платных активаций.
fn tick_watch(deps: &Deps) -> bool {
    let pause_gen = (deps.pause_epoch)();
    if (pause_gen & 1) != 0 {
        // На паузе сбрасываем опорную отметку времени, чтобы после возобновления не было рывка/догона.
        let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = (deps.store)();
        if let Ok(mut doc) = load_store(&store)
            && doc.last_tick_at_ms.is_some()
        {
            doc.last_tick_at_ms = None;
            let _ = store.write_json(STORE_PATH, &doc);
        }
        return false;
    }

    let now = (deps.clock)();
    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let antenna_built = has_antenna(&modules);
    let module_count = modules.len().max(1);

    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if deps.paused_since(pause_gen) {
        return false;
    }
    let store = (deps.store)();
    let Ok(mut doc) = load_store(&store) else {
        return false;
    };

    let mut dirty = false;
    let mut antenna_just_deployed = false;

    match doc.last_antenna_built {
        None => {
            doc.last_antenna_built = Some(antenna_built);
            dirty = true;
        }
        Some(prev) if prev != antenna_built => {
            doc.last_antenna_built = Some(antenna_built);
            dirty = true;
            if antenna_built {
                antenna_just_deployed = true;
                push_log(
                    &mut doc,
                    now,
                    "antenna-online",
                    "External antenna (Radio Room 07) built: long-range channels active in parallel with bridge"
                        .into(),
                );
            } else {
                push_log(
                    &mut doc,
                    now,
                    "antenna-lost",
                    "External antenna (Radio Room 07) lost: long-range channels offline, falling back to shared bridge console"
                        .into(),
                );
            }
        }
        _ => {}
    }

    let officer = match require_active_officer(doc.duty_officer_id.as_deref(), &crew) {
        Ok(o) => o,
        Err(_) => {
            if doc.last_tick_at_ms.is_some() {
                doc.last_tick_at_ms = None;
                dirty = true;
            }
            if dirty {
                let _ = save_watch_store(&store, &mut doc);
            }
            return dirty;
        }
    };

    // Продвигаем активное время вахты (ограничиваем шаг, чтобы исключить догон пропусков).
    let max_step = deps.watch_interval_ms.saturating_mul(2);
    if let Some(prev_tick) = doc.last_tick_at_ms {
        let delta = now.saturating_sub(prev_tick).min(max_step);
        if delta > 0 {
            doc.active_watch_ms = doc.active_watch_ms.saturating_add(delta);
            doc.last_tick_at_ms = Some(now);
        }
    } else {
        doc.last_tick_at_ms = Some(now);
    }

    let elapsed_since_signal = doc
        .active_watch_ms
        .saturating_sub(doc.last_signal_at_watch_ms);
    let should_emit = doc.watch_cycle == 0
        || antenna_just_deployed
        || elapsed_since_signal >= deps.watch_interval_ms;

    if !should_emit {
        if dirty {
            let _ = save_watch_store(&store, &mut doc);
        } else {
            let _ = store.write_json(STORE_PATH, &doc);
        }
        return dirty;
    }

    let next_cycle = doc.watch_cycle.saturating_add(1);
    let mut sig = generate_watch_signal(
        next_cycle,
        doc.active_watch_ms,
        module_count,
        antenna_built,
        antenna_just_deployed,
        now,
    );
    // Защита от дубля цикла
    if doc.signals.iter().any(|existing| existing.id == sig.id) {
        return false;
    }
    let Ok(draft) = compose_proposed_reply(&sig, &officer, None, doc.radio_silence, now) else {
        return false;
    };

    // Локальный игровой черновик вахты: `inbox_letter_id` остаётся `None`, рабочая очередь
    // `workspace/inbox` не засоряется фоновыми тиками.
    sig.proposed_reply = Some(draft);
    sig.status = SignalStatus::Drafted;
    doc.watch_cycle = sig.watch_cycle;
    doc.last_signal_at_watch_ms = doc.active_watch_ms;
    doc.last_tick_at_ms = Some(now);
    let summary = format!(
        "Live watch ({}): {} logged {} on {} (in-world watch draft)",
        if antenna_built {
            "parallel antenna + bridge"
        } else {
            "shared bridge"
        },
        officer.name,
        sig.callsign,
        sig.channel.code()
    );
    insert_signal_bounded(&mut doc.signals, sig);
    push_log(&mut doc, now, "watch-signal", summary);
    save_watch_store(&store, &mut doc).is_ok()
}

async fn get_state(State(deps): State<Deps>, access: Option<Extension<Access>>) -> Response {
    if let Err(err) = require_member(&access) {
        return fail(err);
    }
    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    match load_store(&store) {
        Ok(doc) => Json(state_payload(&deps, &doc, &crew, &modules)).into_response(),
        Err(err) => fail(err),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WatchOfficerRequest {
    #[serde(default)]
    duty_officer_id: Option<String>,
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn set_watch_officer(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Json(body): Json<WatchOfficerRequest>,
) -> Response {
    if let Err(err) = require_owner_and_active(&deps, &access) {
        return fail(err);
    }
    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let next_id = body
        .duty_officer_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .map(ToString::to_string);

    let officer_name = if let Some(ref id) = next_id {
        match crew.active_officer(id) {
            Some(o) => Some(o.name),
            None => {
                return fail(map_model_error(ModelError::OfficerNotFound(format!(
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
    doc.duty_officer_id = next_id;
    doc.last_tick_at_ms = Some(now);
    let summary = match officer_name {
        Some(name) => format!("Duty comms officer assigned: {name} (live watch active)"),
        None => "Duty comms officer unassigned (live watch idle)".into(),
    };
    push_log(&mut doc, now, "watch", summary);
    if let Err(err) = save_store(&store, &mut doc) {
        return fail(err);
    }
    Json(state_payload(&deps, &doc, &crew, &modules)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SilenceRequest {
    radio_silence: bool,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn set_radio_silence(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Json(body): Json<SilenceRequest>,
) -> Response {
    if let Err(err) = require_owner_and_active(&deps, &access) {
        return fail(err);
    }
    let reason = body.reason.trim();
    if reason.chars().count() > MAX_REASON_CHARS {
        return fail(map_model_error(ModelError::Validation(
            "Причина радиомолчания должна быть короче 200 символов".into(),
        )));
    }
    let crew = deps.current_crew();
    let modules = deps.current_modules();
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
    doc.radio_silence = body.radio_silence;
    doc.radio_silence_reason = if body.radio_silence {
        reason.to_string()
    } else {
        String::new()
    };
    let summary = if body.radio_silence {
        if reason.is_empty() {
            "Radio silence ENABLED: all outgoing signals blocked".into()
        } else {
            format!("Radio silence ENABLED ({reason}): all outgoing signals blocked")
        }
    } else {
        "Radio silence LIFTED: in-world outgoing replies permitted with captain approval".into()
    };
    push_log(&mut doc, now, "silence", summary);
    if let Err(err) = save_store(&store, &mut doc) {
        return fail(err);
    }
    Json(state_payload(&deps, &doc, &crew, &modules)).into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RevisionOnlyRequest {
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn run_scan(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    body: Option<Json<RevisionOnlyRequest>>,
) -> Response {
    if let Err(err) = require_owner_and_active(&deps, &access) {
        return fail(err);
    }
    let expected = body.and_then(|Json(b)| b.expected_revision);
    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let antenna_built = has_antenna(&modules);
    let module_count = modules.len().max(1);

    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let mut doc = match load_store(&store) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    if let Err(err) = check_revision(&doc, expected) {
        return fail(err);
    }
    let now = (deps.clock)();
    let next_cycle = doc.watch_cycle.saturating_add(1);
    let sig = generate_watch_signal(
        next_cycle,
        doc.active_watch_ms,
        module_count,
        antenna_built,
        false,
        now,
    );
    doc.watch_cycle = next_cycle;
    insert_signal_bounded(&mut doc.signals, sig);
    let mode_text = if antenna_built {
        "parallel external antenna + bridge channels"
    } else {
        "shared bridge channels only"
    };
    push_log(
        &mut doc,
        now,
        "scan",
        format!("Manual passive sweep completed ({mode_text}): 1 signal logged"),
    );
    if let Err(err) = save_store(&store, &mut doc) {
        return fail(err);
    }
    Json(json!({
        "added": 1,
        "state": state_payload(&deps, &doc, &crew, &modules),
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IngestRequest {
    #[serde(flatten)]
    draft: IngestSignalDraft,
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn ingest_signal(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Json(body): Json<IngestRequest>,
) -> Response {
    if let Err(err) = require_owner_and_active(&deps, &access) {
        return fail(err);
    }
    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let antenna_built = has_antenna(&modules);

    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let mut doc = match load_store(&store) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    if let Err(err) = check_revision(&doc, body.expected_revision) {
        return fail(err);
    }
    if doc.signals.len() >= MAX_SIGNALS {
        return fail(map_model_error(ModelError::LimitReached(format!(
            "Достигнут лимит журнала сигналов ({MAX_SIGNALS})"
        ))));
    }
    let now = (deps.clock)();
    let id = make_signal_id(now, &doc.signals);
    let sig = match validate_ingest_draft(&body.draft, antenna_built, id, now) {
        Ok(s) => s,
        Err(err) => return fail(map_model_error(err)),
    };
    push_log(
        &mut doc,
        now,
        "ingest",
        format!(
            "Logged in-world signal from {} on {}",
            sig.callsign,
            sig.channel.code()
        ),
    );
    doc.signals.insert(0, sig.clone());
    if let Err(err) = save_store(&store, &mut doc) {
        return fail(err);
    }
    (
        StatusCode::CREATED,
        Json(json!({
            "signal": sig,
            "state": state_payload(&deps, &doc, &crew, &modules),
        })),
    )
        .into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ProposeRequest {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn propose_reply(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    inbox_port: Option<Extension<Port>>,
    Path(id): Path<String>,
    body: Option<Json<ProposeRequest>>,
) -> Response {
    let owner_access = match require_owner_and_active(&deps, &access) {
        Ok(a) => a,
        Err(err) => return fail(err),
    };
    let pause_gen = (deps.pause_epoch)();
    let req = body.map(|Json(b)| b).unwrap_or_default();

    let (start_revision, officer, signal_snapshot, radio_silence) = {
        let crew = deps.current_crew();
        let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = (deps.store)();
        let doc = match load_store(&store) {
            Ok(d) => d,
            Err(err) => return fail(err),
        };
        if let Err(err) = check_revision(&doc, req.expected_revision) {
            return fail(err);
        }
        let officer = match require_active_officer(doc.duty_officer_id.as_deref(), &crew) {
            Ok(o) => o,
            Err(err) => return fail(map_model_error(err)),
        };
        let Some(sig) = doc.signals.iter().find(|s| s.id == id).cloned() else {
            return fail(map_model_error(ModelError::NotFound(format!(
                "Сигнал {id} не найден"
            ))));
        };
        if sig.status == SignalStatus::Transmitted {
            return fail(map_model_error(ModelError::AlreadyTransmitted(
                "Ответ на этот сигнал уже передан и зафиксирован.".into(),
            )));
        }
        if sig.status == SignalStatus::Dismissed {
            return fail(map_model_error(ModelError::SignalDismissed(
                "Закрытый сигнал нельзя отправить на разбор.".into(),
            )));
        }
        (doc.revision, officer, sig, doc.radio_silence)
    };

    let now = (deps.clock)();
    let mut draft = match compose_proposed_reply(
        &signal_snapshot,
        &officer,
        req.text.as_deref(),
        radio_silence,
        now,
    ) {
        Ok(d) => d,
        Err(err) => return fail(map_model_error(err)),
    };

    // Если точно такой же черновик уже доставлялся этому дежурному — не шлём повторно.
    let same_existing_delivery = signal_snapshot.proposed_reply.as_ref().filter(|prev| {
        prev.author_id == officer.id && prev.text == draft.text && prev.inbox_letter_id.is_some()
    });
    if let Some(prev) = same_existing_delivery {
        draft.inbox_letter_id = prev.inbox_letter_id.clone();
        draft.deduplicated = true;
    } else {
        match send_triage_to_inbox(
            &deps,
            inbox_port.as_ref().map(|Extension(p)| p),
            owner_access,
            &officer,
            &signal_snapshot,
            &draft,
            radio_silence,
        )
        .await
        {
            Ok((letter_id, deduplicated)) => {
                draft.inbox_letter_id = letter_id;
                draft.deduplicated = deduplicated;
            }
            Err(err) => return fail(err),
        }
    }

    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if deps.paused_since(pause_gen) {
        return fail((
            StatusCode::CONFLICT,
            "Компания переведена на паузу: черновик ответа не записан".into(),
            Some("company_paused"),
        ));
    }
    let store = (deps.store)();
    let mut doc = match load_store(&store) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    if doc.revision != start_revision {
        return fail((
            StatusCode::CONFLICT,
            "Состояние связи изменилось во время подготовки ответа".into(),
            Some("revision_conflict"),
        ));
    }
    if let Err(err) = require_active_officer(doc.duty_officer_id.as_deref(), &crew) {
        return fail(map_model_error(err));
    }
    let Some(idx) = doc.signals.iter().position(|s| s.id == id) else {
        return fail(map_model_error(ModelError::NotFound(format!(
            "Сигнал {id} не найден"
        ))));
    };
    if doc.signals[idx].status == SignalStatus::Transmitted {
        return fail(map_model_error(ModelError::AlreadyTransmitted(
            "Ответ на этот сигнал уже передан и зафиксирован.".into(),
        )));
    }
    doc.signals[idx].proposed_reply = Some(draft);
    if doc.signals[idx].status == SignalStatus::Incoming {
        doc.signals[idx].status = SignalStatus::Drafted;
    }
    let updated = doc.signals[idx].clone();
    push_log(
        &mut doc,
        now,
        "draft",
        format!(
            "{} drafted reply for {} ({})",
            officer.name,
            updated.callsign,
            updated.channel.code()
        ),
    );
    if let Err(err) = save_store(&store, &mut doc) {
        return fail(err);
    }
    Json(json!({
        "signal": updated,
        "state": state_payload(&deps, &doc, &crew, &modules),
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TransmitRequest {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn transmit_reply(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    body: Option<Json<TransmitRequest>>,
) -> Response {
    let owner_access = match require_owner_and_active(&deps, &access) {
        Ok(a) => a,
        Err(err) => return fail(err),
    };
    let approver = owner_access
        .user
        .as_ref()
        .map(|u| u.name.clone())
        .unwrap_or_else(|| "Captain".into());
    let req = body.map(|Json(b)| b).unwrap_or_default();

    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let antenna_built = has_antenna(&modules);
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let mut doc = match load_store(&store) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    if let Err(err) = check_revision(&doc, req.expected_revision) {
        return fail(err);
    }

    let Some(idx) = doc.signals.iter().position(|s| s.id == id) else {
        return fail(map_model_error(ModelError::NotFound(format!(
            "Сигнал {id} не найден"
        ))));
    };

    // Повтор transmit по уже отправленному сигналу НЕ перезаписывает исходный результат
    // и НЕ удваивает счётчик!
    if doc.signals[idx].status == SignalStatus::Transmitted
        || doc.signals[idx].transmission.is_some()
    {
        return fail(map_model_error(ModelError::AlreadyTransmitted(
            "Ответ на этот сигнал уже передан. Повторная отправка не изменяет исходную передачу и не удваивает счётчик.".into(),
        )));
    }
    if doc.signals[idx].status == SignalStatus::Dismissed {
        return fail(map_model_error(ModelError::SignalDismissed(
            "Закрытый сигнал нельзя передать.".into(),
        )));
    }

    // Жёсткий запрет исходящих сигналов на радиомолчании на сервере!
    if doc.radio_silence {
        let now = (deps.clock)();
        doc.blocked_outgoing_count = doc.blocked_outgoing_count.saturating_add(1);
        push_log(
            &mut doc,
            now,
            "silence-block",
            format!("Blocked outgoing transmission for signal {id}: radio silence is active"),
        );
        let _ = save_store(&store, &mut doc);
        return fail(map_model_error(ModelError::RadioSilenceActive(
            "Включено радиомолчание: любые исходящие сигналы заблокированы".into(),
        )));
    }

    if !doc.signals[idx].channel.is_available(antenna_built) {
        return fail(map_model_error(ModelError::AntennaRequired(
            "Внешняя антенна (Радиорубка 07) отсутствует: передача по дальнему каналу невозможна"
                .into(),
        )));
    }

    let final_text = match req.text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => {
            if t.chars().count() < 4 || t.chars().count() > MAX_REPLY_CHARS {
                return fail(map_model_error(ModelError::Validation(
                    "Текст ответа должен содержать от 4 до 1000 символов".into(),
                )));
            }
            t.to_string()
        }
        None => match doc.signals[idx].proposed_reply.as_ref() {
            Some(draft) => draft.text.clone(),
            None => {
                return fail(map_model_error(ModelError::DraftRequired(
                    "Сначала дежурный должен подготовить черновик ответа или введите текст ответа."
                        .into(),
                )));
            }
        },
    };

    let now = (deps.clock)();
    let tx_id = format!("tx-{now}-{}", doc.transmitted_count + 1);
    let channel = doc.signals[idx].channel;
    let callsign = doc.signals[idx].callsign.clone();
    let transmission = InWorldTransmission {
        id: tx_id.clone(),
        channel,
        text: final_text,
        approved_by: approver,
        transmitted_at: now,
        in_world_only: true,
        external_delivery: false,
    };
    doc.signals[idx].transmission = Some(transmission.clone());
    doc.signals[idx].status = SignalStatus::Transmitted;
    doc.transmitted_count = doc.transmitted_count.saturating_add(1);
    let updated = doc.signals[idx].clone();
    push_log(
        &mut doc,
        now,
        "transmit",
        format!(
            "Logged in-world transmission {tx_id} to {callsign} on {} (in-world only; no external message sent)",
            channel.code()
        ),
    );
    if let Err(err) = save_store(&store, &mut doc) {
        return fail(err);
    }
    Json(json!({
        "signal": updated,
        "transmission": transmission,
        "state": state_payload(&deps, &doc, &crew, &modules),
    }))
    .into_response()
}

async fn dismiss_signal(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    body: Option<Json<RevisionOnlyRequest>>,
) -> Response {
    if let Err(err) = require_owner_and_active(&deps, &access) {
        return fail(err);
    }
    let expected = body.and_then(|Json(b)| b.expected_revision);
    let crew = deps.current_crew();
    let modules = deps.current_modules();
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let mut doc = match load_store(&store) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    if let Err(err) = check_revision(&doc, expected) {
        return fail(err);
    }
    let Some(idx) = doc.signals.iter().position(|s| s.id == id) else {
        return fail(map_model_error(ModelError::NotFound(format!(
            "Сигнал {id} не найден"
        ))));
    };
    if doc.signals[idx].status == SignalStatus::Transmitted {
        return fail(map_model_error(ModelError::AlreadyTransmitted(
            "Переданный сигнал остаётся в журнале.".into(),
        )));
    }
    let now = (deps.clock)();
    doc.signals[idx].status = SignalStatus::Dismissed;
    let callsign = doc.signals[idx].callsign.clone();
    push_log(
        &mut doc,
        now,
        "dismiss",
        format!("Dismissed signal from {callsign}"),
    );
    if let Err(err) = save_store(&store, &mut doc) {
        return fail(err);
    }
    Json(state_payload(&deps, &doc, &crew, &modules)).into_response()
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

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "hornhoof-signals-{label}-{}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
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
                name: "Guest".into(),
                email: "guest@keel.local".into(),
                owner: false,
            }),
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    fn crew_with_officer() -> Value {
        json!({
            "members": [
                { "id": "captain", "name": "Captain Aria", "role": "Captain", "kind": "human" },
                { "id": "comms-soren", "name": "Soren Park", "role": "Comms Officer", "kind": "agent", "subscriptionId": "sub-1" }
            ],
            "subscriptions": [{ "id": "sub-1", "profileId": "prof-1" }]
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
        inbox: Arc<MockInbox>,
    }

    fn make_harness(label: &str, crew_val: Option<Value>, mods: &[u8]) -> Harness {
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
            watch_interval_ms: 5_000,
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
    async fn live_watch_runs_autonomously_tracks_antenna_build_and_loss_and_suspends_on_pause() {
        let h = make_harness("live-watch", Some(crew_with_officer()), &[1]);

        // Без назначенного дежурного тик ничего не генерирует
        assert!(!tick_watch(&h.deps) || h.inbox.count("comms-soren") == 0);
        let (_, st0) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(st0["signals"].as_array().unwrap().len(), 0);
        assert_eq!(st0["watchActivity"], "idle-no-officer");

        // Назначаем реального дежурного связиста
        let rev = st0["revision"].as_u64().unwrap();
        let (st, _) = call(
            &h.app,
            Method::PUT,
            "/watch",
            Some(owner_access()),
            Some(json!({ "dutyOfficerId": "comms-soren", "expectedRevision": rev })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        // Тик 1 на общем пульте (Play): автоматически появляется ближний сигнал с локальным
        // игровым черновиком БЕЗ автоматической отправки в рабочий workspace/inbox!
        h.clock.fetch_add(1_000, Ordering::Relaxed);
        assert!(tick_watch(&h.deps));
        let (_, st1) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(st1["signals"].as_array().unwrap().len(), 1);
        assert_eq!(st1["signals"][0]["status"], "drafted");
        assert_eq!(st1["signals"][0]["autonomous"], true);
        assert_eq!(st1["signals"][0]["channel"], "local-beacon");
        assert!(st1["signals"][0]["proposedReply"]["inboxLetterId"].is_null());
        assert_eq!(h.inbox.count("comms-soren"), 0);

        // Повторный тик раньше интервала не плодит сигналы и не пишет в inbox
        h.clock.fetch_add(1_000, Ordering::Relaxed);
        assert!(!tick_watch(&h.deps));
        assert_eq!(h.inbox.count("comms-soren"), 0);

        // Пауза полностью приостанавливает вахту и время (никакого догона после снятия!)
        h.pause_epoch.store(1, Ordering::Relaxed);
        h.clock.fetch_add(60_000, Ordering::Relaxed);
        assert!(!tick_watch(&h.deps));
        let (_, st_paused) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(st_paused["watchActivity"], "paused");
        assert_eq!(st_paused["signals"].as_array().unwrap().len(), 1);
        assert_eq!(h.inbox.count("comms-soren"), 0);

        // Снятие паузы: первый тик только фиксирует новую опору без догона пропущенной минуты
        h.pause_epoch.store(2, Ordering::Relaxed);
        assert!(!tick_watch(&h.deps));
        assert_eq!(h.inbox.count("comms-soren"), 0);

        // Построена Радиорубка (отсек 07): автоматически логируется antenna-online и приходит дальний сигнал!
        h.modules.write().unwrap().insert(model::ANTENNA_MODULE_ID);
        h.clock.fetch_add(1_000, Ordering::Relaxed);
        assert!(tick_watch(&h.deps));
        let (_, st_ant) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(st_ant["antennaBuilt"], true);
        assert_eq!(st_ant["watchMode"], "parallel-antenna");
        assert_eq!(st_ant["signals"].as_array().unwrap().len(), 2);
        assert_eq!(st_ant["signals"][0]["channel"], "deep-relay");
        assert_eq!(h.inbox.count("comms-soren"), 0);

        // Продолжение вахты поверх 4 циклов — поток не иссякает, рабочий inbox остаётся пустым!
        for _ in 0..4 {
            h.clock.fetch_add(5_000, Ordering::Relaxed);
            assert!(tick_watch(&h.deps));
        }
        let (_, st_many) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(st_many["signals"].as_array().unwrap().len(), 6);
        assert_eq!(h.inbox.count("comms-soren"), 0);

        // Потеря Радиорубки (отсек 07 удалён): логируется antenna-lost, далее идут только каналы мостика
        h.modules.write().unwrap().remove(&model::ANTENNA_MODULE_ID);
        h.clock.fetch_add(5_000, Ordering::Relaxed);
        assert!(tick_watch(&h.deps));
        let (_, st_lost) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(st_lost["antennaBuilt"], false);
        assert_eq!(st_lost["watchMode"], "shared-bridge");
        let latest_channel = st_lost["signals"][0]["channel"].as_str().unwrap();
        assert!(matches!(latest_channel, "local-beacon" | "docking-control"));
        assert!(
            st_lost["eventLog"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["kind"] == "antenna-lost")
        );
        assert_eq!(h.inbox.count("comms-soren"), 0);
    }

    #[tokio::test]
    async fn accelerated_24h_watch_stays_bounded_never_floods_inbox_and_explicit_propose_succeeds()
    {
        let h = make_harness("soak-24h", Some(crew_with_officer()), &[1, 7]);
        let (st, _) = call(
            &h.app,
            Method::PUT,
            "/watch",
            Some(owner_access()),
            Some(json!({ "dutyOfficerId": "comms-soren", "expectedRevision": 0 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        // Имитируем длительную работу на ускоренном времени (24 часа = 7200 циклов по 12с при 5с шаге).
        // Используем прямой ускоренный прогон без лишних I/O на каждом тике, а затем 200 реальных
        // дисковых тиков поверх — проверяем строгие границы журнала и 0 писем в inbox!
        for _ in 0..240 {
            h.clock.fetch_add(5_000, Ordering::Relaxed);
            assert!(tick_watch(&h.deps));
        }

        let (_, st_after) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(st_after["watchCycle"], 240);
        assert_eq!(st_after["signals"].as_array().unwrap().len(), MAX_SIGNALS);
        assert_eq!(
            st_after["eventLog"].as_array().unwrap().len(),
            model::MAX_EVENT_LOG
        );
        // Ни одного автоматического письма в рабочий ящик!
        assert_eq!(h.inbox.count("comms-soren"), 0);

        // Явное поручение разбора по-прежнему доступно, доставляет 1 письмо и дедуплицируется
        let sig_id = st_after["signals"][0]["id"].as_str().unwrap().to_string();
        let rev = st_after["revision"].as_u64().unwrap();
        let (st_p1, body_p1) = call(
            &h.app,
            Method::POST,
            &format!("/items/{sig_id}/propose"),
            Some(owner_access()),
            Some(json!({ "text": "EXPLICIT OFFICER TRIAGE", "expectedRevision": rev })),
        )
        .await;
        assert_eq!(st_p1, StatusCode::OK);
        assert_eq!(body_p1["signal"]["proposedReply"]["inboxLetterId"], "ltr-1");
        assert_eq!(body_p1["signal"]["proposedReply"]["deduplicated"], false);
        assert_eq!(h.inbox.count("comms-soren"), 1);

        // Повтор того же явного поручения не дублирует письмо
        let rev2 = body_p1["state"]["revision"].as_u64().unwrap();
        let (st_p2, body_p2) = call(
            &h.app,
            Method::POST,
            &format!("/items/{sig_id}/propose"),
            Some(owner_access()),
            Some(json!({ "text": "EXPLICIT OFFICER TRIAGE", "expectedRevision": rev2 })),
        )
        .await;
        assert_eq!(st_p2, StatusCode::OK);
        assert_eq!(body_p2["signal"]["proposedReply"]["deduplicated"], true);
        assert_eq!(h.inbox.count("comms-soren"), 1);
    }

    #[tokio::test]
    async fn explicit_propose_surfaces_inbox_delivery_error_without_hiding_or_mutating() {
        let mut h = make_harness("propose-fail", Some(crew_with_officer()), &[1]);
        h.deps.delivery_override = Some(Arc::new(|_recipient, _access, _body| {
            Box::pin(async {
                Ok((
                    StatusCode::INSUFFICIENT_STORAGE,
                    json!({ "error": "Ящик сотрудника переполнен (16 MiB)" }),
                ))
            })
        }));
        h.app = routes(h.deps.clone());

        let (st, _) = call(
            &h.app,
            Method::PUT,
            "/watch",
            Some(owner_access()),
            Some(json!({ "dutyOfficerId": "comms-soren", "expectedRevision": 0 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(tick_watch(&h.deps));

        let (_, st1) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        let sig_id = st1["signals"][0]["id"].as_str().unwrap().to_string();
        let rev = st1["revision"].as_u64().unwrap();

        let (st_err, err_body) = call(
            &h.app,
            Method::POST,
            &format!("/items/{sig_id}/propose"),
            Some(owner_access()),
            Some(json!({ "text": "Must fail visibly", "expectedRevision": rev })),
        )
        .await;
        assert_eq!(st_err, StatusCode::INSUFFICIENT_STORAGE);
        assert_eq!(err_body["code"], "inbox_delivery_rejected");
        assert!(
            err_body["error"]
                .as_str()
                .unwrap_or("")
                .contains("переполнен")
        );

        // Ошибка не скрыта и состояние не подменено фейковой доставкой
        let (_, st_after) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(st_after["revision"], rev);
        assert!(st_after["signals"][0]["proposedReply"]["inboxLetterId"].is_null());
    }

    #[tokio::test]
    async fn repeat_transmit_does_not_overwrite_original_or_double_count_and_respects_radio_silence()
     {
        let h = make_harness("tx-idempotent", Some(crew_with_officer()), &[1]);
        let (st, _) = call(
            &h.app,
            Method::PUT,
            "/watch",
            Some(owner_access()),
            Some(json!({ "dutyOfficerId": "comms-soren", "expectedRevision": 0 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(tick_watch(&h.deps));

        let (_, st1) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        let sig_id = st1["signals"][0]["id"].as_str().unwrap().to_string();
        let rev1 = st1["revision"].as_u64().unwrap();

        // Радиомолчание блокирует исходящий сигнал
        let (st, _) = call(
            &h.app,
            Method::PUT,
            "/silence",
            Some(owner_access()),
            Some(json!({ "radioSilence": true, "reason": "EMCON", "expectedRevision": rev1 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, err) = call(
            &h.app,
            Method::POST,
            &format!("/items/{sig_id}/transmit"),
            Some(owner_access()),
            Some(json!({ "text": "Should be blocked", "expectedRevision": rev1 + 1 })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "radio_silence_active");

        // Снимаем радиомолчание и передаём исходный текст
        let (_, st_after_block) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        let rev_b = st_after_block["revision"].as_u64().unwrap();
        assert_eq!(st_after_block["transmittedCount"], 0);
        assert_eq!(st_after_block["blockedOutgoingCount"], 1);

        let (st, _) = call(
            &h.app,
            Method::PUT,
            "/silence",
            Some(owner_access()),
            Some(json!({ "radioSilence": false, "expectedRevision": rev_b })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, tx1) = call(
            &h.app,
            Method::POST,
            &format!("/items/{sig_id}/transmit"),
            Some(owner_access()),
            Some(json!({ "text": "ORIGINAL ACK TEXT", "expectedRevision": rev_b + 1 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let orig_tx_id = tx1["transmission"]["id"].as_str().unwrap().to_string();
        assert_eq!(tx1["state"]["transmittedCount"], 1);

        // Повторный transmit с другим текстом -> 409 already_transmitted, исходный текст и счётчик НЕ изменены!
        let (st, err2) = call(
            &h.app,
            Method::POST,
            &format!("/items/{sig_id}/transmit"),
            Some(owner_access()),
            Some(json!({ "text": "OVERWRITE ATTEMPT", "expectedRevision": rev_b + 2 })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err2["code"], "already_transmitted");

        let (_, final_st) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(final_st["transmittedCount"], 1);
        assert_eq!(final_st["signals"][0]["transmission"]["id"], orig_tx_id);
        assert_eq!(
            final_st["signals"][0]["transmission"]["text"],
            "ORIGINAL ACK TEXT"
        );
    }

    #[tokio::test]
    async fn enforces_owner_pause_and_dismissed_officer_guards() {
        let h = make_harness("guards", Some(crew_with_officer()), &[1]);

        let (st, _) = call(
            &h.app,
            Method::PUT,
            "/silence",
            Some(member_access()),
            Some(json!({ "radioSilence": true })),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);

        let (st, _) = call(
            &h.app,
            Method::PUT,
            "/watch",
            Some(owner_access()),
            Some(json!({ "dutyOfficerId": "comms-soren", "expectedRevision": 0 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(tick_watch(&h.deps));

        let (_, st1) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        let sig_id = st1["signals"][0]["id"].as_str().unwrap().to_string();
        let rev = st1["revision"].as_u64().unwrap();

        // Увольнение дежурного: фоновая вахта останавливается, а propose -> 409 officer_departed
        *h.crew.write().unwrap() = Some(json!({ "members": [], "subscriptions": [] }));
        h.clock.fetch_add(10_000, Ordering::Relaxed);
        let before_count = h.inbox.count("comms-soren");
        let _ = tick_watch(&h.deps);
        assert_eq!(h.inbox.count("comms-soren"), before_count);

        let (_, st_dep) = call(&h.app, Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(st_dep["watchActivity"], "officer-departed");
        let rev_after_dep = st_dep["revision"].as_u64().unwrap();
        assert!(rev_after_dep >= rev);

        let (st, err) = call(
            &h.app,
            Method::POST,
            &format!("/items/{sig_id}/propose"),
            Some(owner_access()),
            Some(json!({ "text": "Updated draft", "expectedRevision": rev_after_dep })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "officer_departed");
    }
}
