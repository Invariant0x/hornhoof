pub mod model;

use app_core::access::{Access, Principal};
use app_core::ship_crew::{self, CrewSummary};
use app_platform::documents;
use app_platform::ports::{Caller, Port};
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use model::{
    AWAKENING_STATE_PATH, ArkSnapshot, AwakeningStore, EmergencyTransition, HandbookEntry,
    MAX_HANDBOOK_BODY_CHARS, MAX_HANDBOOK_ENTRIES, MAX_HANDBOOK_TITLE_CHARS,
    collect_tasks_to_suspend, handbook_summary, parse_ark_snapshot, reconcile_emergency,
    reconcile_emergency_from_counts, response_payload,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SLICE_ID: &str = "worlds/ship/awakening";
type Failure = (StatusCode, String, &'static str);
type PortFuture = Pin<Box<dyn Future<Output = Result<(StatusCode, Value), StatusCode>> + Send>>;
type ArkGetFn = Arc<dyn Fn(Access) -> PortFuture + Send + Sync>;
type ArkPostFn = Arc<dyn Fn(String, Access, Value) -> PortFuture + Send + Sync>;
type ReadAssignmentsFn = Arc<dyn Fn() -> Option<Value> + Send + Sync>;
/// Asks the assignments slice (the owner of the task record) to do an operation on behalf of a principal.
type AssignmentsFn =
    Arc<dyn Fn(&Principal, &str, Value) -> Result<Value, (StatusCode, String)> + Send + Sync>;

#[derive(Clone)]
struct Deps {
    store: Arc<dyn Fn() -> SliceStore + Send + Sync>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    is_paused: Arc<dyn Fn() -> bool + Send + Sync>,
    crew_summary: Arc<dyn Fn() -> CrewSummary + Send + Sync>,
    read_assignments: ReadAssignmentsFn,
    assignments: AssignmentsFn,
    publish_global: bool,
    lock: Arc<Mutex<()>>,
    custom_get: Option<ArkGetFn>,
    custom_post: Option<ArkPostFn>,
}

static LIVE_LOCK: Mutex<()> = Mutex::new(());

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn system_owner_principal() -> Principal {
    if let Some(person) = app_core::aboard::people()
        .into_iter()
        .flatten()
        .find(|p| p.owner)
    {
        return Principal {
            id: person.id,
            name: person.name,
            email: String::new(),
            owner: true,
        };
    }
    Principal {
        id: "captain".into(),
        name: "Ship Automation".into(),
        email: String::new(),
        owner: true,
    }
}

fn read_live_assignments() -> Option<Value> {
    documents::read_records(&["workspace/assignments"])?
        .values
        .remove("workspace/assignments")
}

fn live_assignments(
    who: &Principal,
    op: &str,
    input: Value,
) -> Result<Value, (StatusCode, String)> {
    app_platform::operations::call("workspace/assignments", who, op, input).map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "The assignments record is unavailable.".to_owned(),
        )
    })
}

/// Whether the owner took the change (written or nothing to change) rather than refused it.
fn accepted(answer: &Result<Value, (StatusCode, String)>) -> bool {
    answer.as_ref().is_ok_and(|a| a["outcome"] != "refused")
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| {
                Store::configured()
                    .for_slice(SLICE_ID)
                    .unwrap_or_else(|e| panic!("{e}"))
            }),
            clock: Arc::new(now_ms),
            is_paused: Arc::new(app_core::pause::is_paused),
            crew_summary: Arc::new(|| ship_crew::summary().unwrap_or_default()),
            read_assignments: Arc::new(read_live_assignments),
            assignments: Arc::new(live_assignments),
            publish_global: true,
            lock: Arc::new(Mutex::new(())),
            custom_get: None,
            custom_post: None,
        }
    }

    async fn ark_get(
        &self,
        port: Option<&Port>,
        access: Access,
    ) -> Result<(StatusCode, Value), Failure> {
        let res = if let Some(ref custom) = self.custom_get {
            custom(access).await
        } else if let Some(p) = port {
            p.call(
                "worlds/ship/ark",
                axum::http::Method::GET,
                "",
                Caller::Access(access),
                None,
            )
            .await
        } else {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Ark cryo-archive service is unavailable.".to_string(),
                "ark_unavailable",
            ));
        };
        res.map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "Failed to query ark cryo-archive state.".to_string(),
                "ark_unavailable",
            )
        })
    }

    async fn ark_post(
        &self,
        port: Option<&Port>,
        subroute: &str,
        access: Access,
        body: Value,
    ) -> Result<(StatusCode, Value), Failure> {
        let res = if let Some(ref custom) = self.custom_post {
            custom(subroute.to_string(), access, body).await
        } else if let Some(p) = port {
            p.call(
                "worlds/ship/ark",
                axum::http::Method::POST,
                subroute,
                Caller::Access(access),
                Some(body),
            )
            .await
        } else {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Ark cryo-archive service is unavailable.".to_string(),
                "ark_unavailable",
            ));
        };
        res.map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "Failed to reach ark cryo-archive endpoint.".to_string(),
                "ark_unavailable",
            )
        })
    }
}

pub(super) fn router() -> Router {
    routes(Deps::production())
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route("/", get(get_state))
        .route("/confirm", post(confirm_awakening))
        .route("/handbook", post(add_handbook_entry))
        .route("/handbook/{id}", delete(remove_handbook_entry))
        .route("/resume-tasks", post(resume_tasks))
        .with_state(deps)
}

fn publish_handbook_if_live(deps: &Deps, doc: &AwakeningStore) {
    if deps.publish_global {
        ship_crew::publish_handbook(doc.handbook_edition, handbook_summary(doc));
    }
}

fn publish_suspended_if_live(deps: &Deps, suspended: bool) {
    if deps.publish_global {
        ship_crew::set_tasks_suspended(suspended);
    }
}

/// Suspends or restores real game tasks in `workspace/assignments` according to
/// active crew presence. Does NOT pause global Play, subscriptions, or accounts.
/// CRITICAL SAFETY: Never mutates `workspace/assignments` to `blocked` unless
/// `doc.suspended_tasks` has been durably persisted to `state/ship-awakening.json`
/// first — preventing permanent loss of original task status/reason on a full disk.
fn sync_task_lifecycle(
    deps: &Deps,
    store: &SliceStore,
    doc: &mut AwakeningStore,
    active_count: usize,
    force_persist: bool,
) -> Result<bool, StoreError> {
    let mut changed = false;
    let owner = system_owner_principal();
    if active_count == 0 {
        publish_suspended_if_live(deps, true);
        let assignments = (deps.read_assignments)();
        let fresh = assignments
            .as_ref()
            .map(|board| collect_tasks_to_suspend(board, &doc.suspended_tasks))
            .unwrap_or_default();
        if !fresh.is_empty() {
            doc.suspended_tasks.extend(fresh);
            doc.revision += 1;
            changed = true;
        }
        // Persist original status/reason snapshots FIRST and fail closed on any storage error
        // (e.g. StoreError::Quota). Never block assignments if persistence did not succeed!
        if changed || force_persist {
            store.write_json(AWAKENING_STATE_PATH, doc)?;
        }
        if assignments.is_some() && !doc.suspended_tasks.is_empty() {
            let snapshot = doc.suspended_tasks.clone();
            let ids: Vec<&str> = snapshot.iter().map(|rec| rec.task_id.as_str()).collect();
            let _ = (deps.assignments)(
                &owner,
                "suspend_tasks",
                json!({ "ids": ids, "reason": model::SUSPENDED_TASK_REASON }),
            );
        }
    } else {
        if !doc.suspended_tasks.is_empty() {
            let snapshot = doc.suspended_tasks.clone();
            let tasks: Vec<Value> = snapshot
                .iter()
                .map(|rec| json!({ "id": rec.task_id, "status": rec.previous_status, "reason": rec.previous_reason }))
                .collect();
            let answer = (deps.assignments)(
                &owner,
                "restore_tasks",
                json!({ "tasks": tasks, "expectedReason": model::SUSPENDED_TASK_REASON }),
            );
            if accepted(&answer) {
                doc.suspended_tasks.clear();
                doc.revision += 1;
                changed = true;
            }
        }
        publish_suspended_if_live(deps, false);
        if changed || force_persist {
            store.write_json(AWAKENING_STATE_PATH, doc)?;
        }
    }
    Ok(changed)
}

/// Background watcher started via `boot.rs` (never runs in unit tests).
/// Publishes persisted handbook & task-suspension state immediately on startup,
/// then polls `app_core::ship_crew::summary()` every 500ms so zero-active-crew
/// automation suspends and restores real tasks even when all panels are closed.
pub(super) fn start_live() {
    let deps = Deps::production();
    boot_publish(&deps);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(500));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let deps_c = deps.clone();
            let _ = tokio::task::spawn_blocking(move || background_tick(&deps_c)).await;
        }
    });
}

fn boot_publish(deps: &Deps) {
    let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    if let Ok(doc) = load_store(&store) {
        publish_handbook_if_live(deps, &doc);
        publish_suspended_if_live(deps, doc.tasks_suspended);
    }
}

fn background_tick(deps: &Deps) {
    let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let Ok(mut doc) = load_store(&store) else {
        return;
    };
    publish_handbook_if_live(deps, &doc);

    let summary = (deps.crew_summary)();
    if !summary.initialized {
        publish_suspended_if_live(deps, doc.tasks_suspended);
        return;
    }
    let now = (deps.clock)();
    let (reconciled, _) = reconcile_emergency_from_counts(
        &mut doc,
        summary.active_count,
        summary.sleeping_count,
        summary.first_sleeper_id.as_deref(),
        summary.distance_covered_km,
        now,
    );
    // If persisting `state/ship-awakening.json` fails (e.g. disk full), `sync_task_lifecycle`
    // returns `Err` WITHOUT blocking `workspace/assignments`, so the next tick retries cleanly.
    let _ = sync_task_lifecycle(deps, &store, &mut doc, summary.active_count, reconciled);
}

fn fail((status, message, code): Failure) -> Response {
    (
        status,
        Json(json!({
            "error": message,
            "code": code,
        })),
    )
        .into_response()
}

fn storage_failure(err: StoreError) -> Failure {
    match err {
        StoreError::Quota => (
            StatusCode::INSUFFICIENT_STORAGE,
            "Not enough storage space to save awakening state.".to_string(),
            "storage_quota",
        ),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to persist awakening state.".to_string(),
            "storage_error",
        ),
    }
}

fn load_store(store: &SliceStore) -> Result<AwakeningStore, Failure> {
    store
        .read_json::<AwakeningStore>(AWAKENING_STATE_PATH)
        .map(Option::unwrap_or_default)
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to read awakening state.".to_string(),
                "storage_error",
            )
        })
}

fn check_revision(doc: &AwakeningStore, expected: Option<u64>) -> Result<(), Failure> {
    if let Some(exp) = expected
        && exp != doc.revision
    {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "Awakening state changed concurrently (expected revision {exp}, current {}).",
                doc.revision
            ),
            "revision_conflict",
        ));
    }
    Ok(())
}

fn require_owner_and_live(deps: &Deps, access: &Access) -> Result<String, Failure> {
    if (deps.is_paused)() {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Awakening commands are blocked while the ship is paused.".to_string(),
            "paused",
        ));
    }
    let Some(user) = &access.user else {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Sign in to manage cryo awakening.".to_string(),
            "unauthorized",
        ));
    };
    if !user.owner {
        return Err((
            StatusCode::FORBIDDEN,
            "Only the ship owner can confirm cryo awakening or edit the handbook.".to_string(),
            "owner_required",
        ));
    }
    Ok(user.name.clone())
}

async fn fetch_ark(
    deps: &Deps,
    port: Option<&Port>,
    access: Access,
) -> Result<ArkSnapshot, Failure> {
    let (status, value) = deps.ark_get(port, access).await?;
    if !status.is_success() {
        return Err((
            status,
            value["error"]
                .as_str()
                .unwrap_or("Failed to fetch ark telemetry.")
                .to_string(),
            "ark_unavailable",
        ));
    }
    parse_ark_snapshot(&value).ok_or_else(|| {
        (
            StatusCode::BAD_GATEWAY,
            "Invalid ark telemetry payload.".to_string(),
            "ark_unavailable",
        )
    })
}

async fn emit_emergency_event(
    deps: &Deps,
    port: Option<&Port>,
    access: &Access,
    transition: EmergencyTransition,
    sleeping: usize,
) -> bool {
    if (deps.is_paused)() || !access.user.as_ref().is_some_and(|u| u.owner) {
        return false;
    }
    let payload = match transition {
        EmergencyTransition::None => return false,
        EmergencyTransition::EnteredAwakenProposal => json!({
            "slice": "awakening",
            "kind": "emergency-tasks-suspended",
            "summary": format!("Zero active crew: automation suspended tasks and proposed awakening ({sleeping} sleeping)"),
            "meta": { "sleeping": sleeping },
        }),
        EmergencyTransition::EnteredCrewExhausted => json!({
            "slice": "awakening",
            "kind": "crew-exhausted",
            "summary": "Crew exhaustion recorded: zero active crew and zero sleeping pods remaining",
            "meta": { "sleeping": 0 },
        }),
    };
    deps.ark_post(port, "events", access.clone(), payload)
        .await
        .is_ok_and(|(s, _)| s.is_success())
}

async fn get_state(
    State(deps): State<Deps>,
    Extension(access): Extension<Access>,
    port: Option<Extension<Port>>,
) -> Response {
    let port_ref = port.as_ref().map(|Extension(p)| p);
    let ark = match fetch_ark(&deps, port_ref, access.clone()).await {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let paused = (deps.is_paused)();
    let now = (deps.clock)();

    let (doc, transition) = {
        let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
        let store = (deps.store)();
        let mut doc = match load_store(&store) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        publish_handbook_if_live(&deps, &doc);
        let (reconciled, tr) = reconcile_emergency(&mut doc, &ark, now);
        if let Err(err) = sync_task_lifecycle(&deps, &store, &mut doc, ark.active_count, reconciled)
        {
            return fail(storage_failure(err));
        }
        (doc, tr)
    };

    if emit_emergency_event(&deps, port_ref, &access, transition, ark.sleeping_count).await {
        let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
        let store = (deps.store)();
        if let Ok(mut saved) = load_store(&store) {
            match transition {
                EmergencyTransition::EnteredAwakenProposal => saved.emergency_event_logged = true,
                EmergencyTransition::EnteredCrewExhausted => saved.exhaustion_event_logged = true,
                EmergencyTransition::None => {}
            }
            let _ = store.write_json(AWAKENING_STATE_PATH, &saved);
        }
    }

    Json(response_payload(&doc, &ark, paused)).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfirmAwakeningRequest {
    colonist_id: String,
    confirm_pod_code: String,
    confirmed: bool,
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default)]
    expected_ark_revision: Option<u64>,
    #[serde(default)]
    request_id: Option<String>,
}

async fn confirm_awakening(
    State(deps): State<Deps>,
    Extension(access): Extension<Access>,
    port: Option<Extension<Port>>,
    Json(body): Json<ConfirmAwakeningRequest>,
) -> Response {
    if let Err(e) = require_owner_and_live(&deps, &access) {
        return fail(e);
    }
    let colonist_id = body.colonist_id.trim().to_string();
    let confirm_pod = body.confirm_pod_code.trim().to_string();
    if colonist_id.is_empty() || confirm_pod.is_empty() || !body.confirmed {
        return fail((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Explicit captain confirmation with the matching pod code is required.".to_string(),
            "confirmation_required",
        ));
    }

    let port_ref = port.as_ref().map(|Extension(p)| p);
    let ark_before = match fetch_ark(&deps, port_ref, access.clone()).await {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    if ark_before.sleeping_count == 0 {
        return fail((
            StatusCode::CONFLICT,
            "No sleeping colonists remain in cryo stasis.".to_string(),
            "no_sleepers_remaining",
        ));
    }
    if !ark_before.sleepers.iter().any(|c| c.id == colonist_id) {
        return fail((
            StatusCode::NOT_FOUND,
            format!("Sleeping candidate «{colonist_id}» was not found."),
            "pod_not_found",
        ));
    }

    // Verify revision and ensure the latest shared handbook edition is published before Ark awakens.
    {
        let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
        let store = (deps.store)();
        let doc = match load_store(&store) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        if let Err(e) = check_revision(&doc, body.expected_revision) {
            return fail(e);
        }
        publish_handbook_if_live(&deps, &doc);
    }

    // Single canonical awakening commit happens inside Ark (enrolls level-1 crew + writes ship-ark.json).
    let ark_payload = json!({
        "colonistId": colonist_id,
        "expectedRevision": body.expected_ark_revision.unwrap_or(ark_before.revision),
        "confirmed": true,
        "confirmPodCode": confirm_pod,
        "requestId": body.request_id,
    });
    let (ark_status, ark_value) = match deps
        .ark_post(port_ref, "awaken", access.clone(), ark_payload)
        .await
    {
        Ok(r) => r,
        Err(e) => return fail(e),
    };
    if !ark_status.is_success() {
        let msg = ark_value["error"]
            .as_str()
            .unwrap_or("Ark refused awakening.")
            .to_string();
        let code = match ark_value["code"].as_str() {
            Some("no_free_berth") => "no_free_berth",
            Some("confirmation_required") => "confirmation_required",
            Some("duplicate_request") => "duplicate_request",
            Some("already_awake") => "already_awake",
            Some("already_landed") => "already_landed",
            Some("revision_conflict") => "revision_conflict",
            Some("paused") => "paused",
            _ => "ark_rejected",
        };
        return fail((ark_status, msg, code));
    }

    let Some(ark_after) = parse_ark_snapshot(&ark_value) else {
        return fail((
            StatusCode::BAD_GATEWAY,
            "Ark returned an unexpected awakening snapshot.".to_string(),
            "ark_unavailable",
        ));
    };

    let now = (deps.clock)();
    let doc = {
        let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
        let store = (deps.store)();
        let mut doc = match load_store(&store) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        let _ = reconcile_emergency(&mut doc, &ark_after, now);
        doc.revision += 1;
        if let Err(err) = sync_task_lifecycle(&deps, &store, &mut doc, ark_after.active_count, true)
        {
            return fail(storage_failure(err));
        }
        doc
    };

    Json(response_payload(&doc, &ark_after, false)).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddHandbookRequest {
    title: String,
    body: String,
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn add_handbook_entry(
    State(deps): State<Deps>,
    Extension(access): Extension<Access>,
    port: Option<Extension<Port>>,
    Json(body): Json<AddHandbookRequest>,
) -> Response {
    let actor = match require_owner_and_live(&deps, &access) {
        Ok(name) => name,
        Err(e) => return fail(e),
    };
    let title = body.title.trim().to_string();
    let content = body.body.trim().to_string();
    if title.is_empty()
        || content.is_empty()
        || title.chars().count() > MAX_HANDBOOK_TITLE_CHARS
        || content.chars().count() > MAX_HANDBOOK_BODY_CHARS
    {
        return fail((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Handbook entry requires a concise title and body.".to_string(),
            "invalid_handbook_entry",
        ));
    }

    let port_ref = port.as_ref().map(|Extension(p)| p);
    let ark = match fetch_ark(&deps, port_ref, access.clone()).await {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let now = (deps.clock)();

    let doc = {
        let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
        let store = (deps.store)();
        let mut doc = match load_store(&store) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        if let Err(e) = check_revision(&doc, body.expected_revision) {
            return fail(e);
        }
        if doc.handbook.len() >= MAX_HANDBOOK_ENTRIES {
            return fail((
                StatusCode::CONFLICT,
                "Shared crew handbook has reached its maximum number of sections.".to_string(),
                "handbook_full",
            ));
        }
        doc.handbook_edition += 1;
        doc.revision += 1;
        doc.handbook.push(HandbookEntry {
            id: format!("hb-custom-{}-{}", now, doc.handbook_edition),
            builtin: false,
            topic_key: None,
            title: Some(title),
            body: Some(content),
            added_by: actor,
            added_at_ms: now,
        });
        if let Err(err) = store.write_json(AWAKENING_STATE_PATH, &doc) {
            return fail(storage_failure(err));
        }
        publish_handbook_if_live(&deps, &doc);
        doc
    };

    Json(response_payload(&doc, &ark, false)).into_response()
}

async fn remove_handbook_entry(
    State(deps): State<Deps>,
    Extension(access): Extension<Access>,
    port: Option<Extension<Port>>,
    Path(entry_id): Path<String>,
) -> Response {
    if let Err(e) = require_owner_and_live(&deps, &access) {
        return fail(e);
    }
    let port_ref = port.as_ref().map(|Extension(p)| p);
    let ark = match fetch_ark(&deps, port_ref, access.clone()).await {
        Ok(s) => s,
        Err(e) => return fail(e),
    };

    let doc = {
        let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
        let store = (deps.store)();
        let mut doc = match load_store(&store) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        let Some(pos) = doc.handbook.iter().position(|e| e.id == entry_id) else {
            return fail((
                StatusCode::NOT_FOUND,
                "Handbook entry not found.".to_string(),
                "handbook_not_found",
            ));
        };
        if doc.handbook[pos].builtin {
            return fail((
                StatusCode::CONFLICT,
                "Core ship orientation handbook sections cannot be removed.".to_string(),
                "handbook_builtin_locked",
            ));
        }
        doc.handbook.remove(pos);
        doc.handbook_edition += 1;
        doc.revision += 1;
        if let Err(err) = store.write_json(AWAKENING_STATE_PATH, &doc) {
            return fail(storage_failure(err));
        }
        publish_handbook_if_live(&deps, &doc);
        doc
    };

    Json(response_payload(&doc, &ark, false)).into_response()
}

async fn resume_tasks(
    State(deps): State<Deps>,
    Extension(access): Extension<Access>,
    port: Option<Extension<Port>>,
) -> Response {
    if let Err(e) = require_owner_and_live(&deps, &access) {
        return fail(e);
    }
    let port_ref = port.as_ref().map(|Extension(p)| p);
    let ark = match fetch_ark(&deps, port_ref, access.clone()).await {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    if ark.active_count == 0 {
        return fail((
            StatusCode::CONFLICT,
            "Tasks remain suspended while zero active crew members are on board. Awaken a colonist first."
                .to_string(),
            "no_active_crew",
        ));
    }
    let now = (deps.clock)();
    let doc = {
        let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
        let store = (deps.store)();
        let mut doc = match load_store(&store) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        let _ = reconcile_emergency(&mut doc, &ark, now);
        if let Err(err) = sync_task_lifecycle(&deps, &store, &mut doc, ark.active_count, true) {
            return fail(storage_failure(err));
        }
        doc
    };

    Json(response_payload(&doc, &ark, false)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::access::Principal;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use model::SUSPENDED_TASK_REASON;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use tower::ServiceExt;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct MockArk {
        revision: u64,
        active_crew: Vec<Value>,
        colonists: Vec<Value>,
        berth_capacity: usize,
        events: Vec<Value>,
        handbook_edition: u64,
    }

    impl MockArk {
        fn new(active: usize, sleepers: usize, capacity: usize) -> Self {
            let active_crew = (1..=active)
                .map(|i| {
                    json!({
                        "id": format!("act-{i}"),
                        "name": format!("Active {i}"),
                        "kind": "captain",
                    })
                })
                .collect();
            let colonists = (1..=sleepers)
                .map(|i| {
                    json!({
                        "id": format!("cryo-{i:02}"),
                        "podCode": format!("POD-{i:02}"),
                        "name": format!("Sleeper {i}"),
                        "roleKey": "botanist",
                        "status": "sleeping",
                    })
                })
                .collect();
            Self {
                revision: 0,
                active_crew,
                colonists,
                berth_capacity: capacity,
                events: Vec::new(),
                handbook_edition: 1,
            }
        }

        fn snapshot(&self) -> Value {
            let sleeping = self
                .colonists
                .iter()
                .filter(|c| c["status"] == "sleeping")
                .count();
            let awake = self.active_crew.len();
            json!({
                "revision": self.revision,
                "archiveSeed": 77,
                "phase": "in-transit",
                "counts": { "sleeping": sleeping, "awake": awake, "totalLiving": sleeping + awake },
                "berths": {
                    "capacity": self.berth_capacity,
                    "occupied": awake,
                    "available": self.berth_capacity.saturating_sub(awake),
                },
                "voyage": { "distanceCoveredKm": 5000 },
                "activeCrew": self.active_crew,
                "colonists": self.colonists,
            })
        }
    }

    struct Stand {
        dir: PathBuf,
        paused: Arc<AtomicBool>,
        quota: Arc<AtomicU64>,
        mock_ark: Arc<Mutex<MockArk>>,
        summary: Arc<Mutex<CrewSummary>>,
        assignments: Arc<Mutex<Option<Value>>>,
        deps: Deps,
        app: Router,
    }

    impl Stand {
        fn new(active: usize, sleepers: usize, capacity: usize) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("hornhoof-awakening-api-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let paused = Arc::new(AtomicBool::new(false));
            let quota = Arc::new(AtomicU64::new(10 * 1024 * 1024));
            let mock_ark = Arc::new(Mutex::new(MockArk::new(active, sleepers, capacity)));
            let summary = Arc::new(Mutex::new(CrewSummary {
                initialized: true,
                active_count: active,
                sleeping_count: sleepers,
                first_sleeper_id: if sleepers > 0 {
                    Some("cryo-01".to_string())
                } else {
                    None
                },
                distance_covered_km: 5000,
                lost_ids: Default::default(),
            }));
            let assignments = Arc::new(Mutex::new(Some(json!({
                "scope": "voyage",
                "items": [
                    {
                        "id": "task-scrubber",
                        "title": "Maintain scrubber",
                        "detail": "Check filters",
                        "ownerIds": ["act-1"],
                        "status": "active"
                    },
                    {
                        "id": "task-chart",
                        "title": "Plot beacon",
                        "detail": "",
                        "ownerIds": [],
                        "status": "pending"
                    }
                ]
            }))));

            let dir_c = dir.clone();
            let paused_c = Arc::clone(&paused);
            let quota_c = Arc::clone(&quota);
            let summary_c = Arc::clone(&summary);
            let read_asgn_c = Arc::clone(&assignments);
            let commit_asgn_c = Arc::clone(&assignments);
            let ark_get_c = Arc::clone(&mock_ark);
            let ark_post_c = Arc::clone(&mock_ark);

            let deps = Deps {
                store: Arc::new(move || {
                    Store::new(dir_c.clone(), quota_c.load(Ordering::SeqCst))
                        .for_slice(SLICE_ID)
                        .unwrap()
                }),
                clock: Arc::new(|| 20_000),
                is_paused: Arc::new(move || paused_c.load(Ordering::SeqCst)),
                crew_summary: Arc::new(move || summary_c.lock().unwrap().clone()),
                read_assignments: Arc::new(move || read_asgn_c.lock().unwrap().clone()),
                // The assignments owner stood in for by the in-memory board (its own tests cover the edit rules).
                assignments: Arc::new(move |_owner, op, input| {
                    let mut slot = commit_asgn_c.lock().unwrap();
                    let Some(board) = slot.as_mut() else {
                        return Ok(json!({"outcome": "unchanged"}));
                    };
                    let mut changed = false;
                    for item in board["items"].as_array_mut().into_iter().flatten() {
                        match op {
                            "suspend_tasks" => {
                                let listed = input["ids"]
                                    .as_array()
                                    .is_some_and(|ids| ids.contains(&item["id"]));
                                if listed
                                    && matches!(item["status"].as_str(), Some("active" | "pending"))
                                {
                                    item["status"] = json!("blocked");
                                    item["reason"] = input["reason"].clone();
                                    changed = true;
                                }
                            }
                            _ => {
                                let before = input["tasks"]
                                    .as_array()
                                    .and_then(|l| l.iter().find(|t| t["id"] == item["id"]));
                                if let Some(before) = before
                                    && item["status"] == "blocked"
                                    && item["reason"] == input["expectedReason"]
                                {
                                    item["status"] = before["status"].clone();
                                    match before["reason"].as_str() {
                                        Some(r) => item["reason"] = json!(r),
                                        None => {
                                            item.as_object_mut().unwrap().remove("reason");
                                        }
                                    }
                                    changed = true;
                                }
                            }
                        }
                    }
                    Ok(json!({"outcome": if changed { "written" } else { "unchanged" }}))
                }),
                publish_global: false,
                lock: Arc::new(Mutex::new(())),
                custom_get: Some(Arc::new(move |_access| {
                    let ark = Arc::clone(&ark_get_c);
                    Box::pin(async move { Ok((StatusCode::OK, ark.lock().unwrap().snapshot())) })
                })),
                custom_post: Some(Arc::new(move |subroute, _access, body| {
                    let ark = Arc::clone(&ark_post_c);
                    Box::pin(async move {
                        let mut guard = ark.lock().unwrap();
                        if subroute == "events" {
                            guard.events.push(body);
                            return Ok((StatusCode::OK, guard.snapshot()));
                        }
                        if subroute == "awaken" {
                            let id = body["colonistId"].as_str().unwrap_or("");
                            let pod = body["confirmPodCode"].as_str().unwrap_or("");
                            if guard.active_crew.len() >= guard.berth_capacity {
                                return Ok((
                                    StatusCode::CONFLICT,
                                    json!({ "error": "No free berth", "code": "no_free_berth" }),
                                ));
                            }
                            let Some(idx) = guard.colonists.iter().position(|c| c["id"] == id)
                            else {
                                return Ok((
                                    StatusCode::NOT_FOUND,
                                    json!({ "error": "Not found", "code": "pod_not_found" }),
                                ));
                            };
                            if guard.colonists[idx]["podCode"].as_str() != Some(pod) {
                                return Ok((
                                    StatusCode::UNPROCESSABLE_ENTITY,
                                    json!({ "error": "Bad pod", "code": "confirmation_required" }),
                                ));
                            }
                            let was_emergency = guard.active_crew.is_empty();
                            let edition = guard.handbook_edition;
                            let name = guard.colonists[idx]["name"].as_str().unwrap().to_string();
                            guard.colonists[idx]["status"] = json!("awake");
                            guard.colonists[idx]["level"] = json!(1);
                            guard.colonists[idx]["freshMemory"] = json!(true);
                            guard.colonists[idx]["sharedHandbookReceived"] = json!(true);
                            guard.colonists[idx]["relationsState"] = json!("neutral");
                            guard.colonists[idx]["handbookEdition"] = json!(edition);
                            guard.colonists[idx]["resolvedEmergency"] = json!(was_emergency);
                            guard.colonists[idx]["wokeAtKm"] = json!(5000);
                            guard.colonists[idx]["wokeAtMs"] = json!(20_000);
                            guard.colonists[idx]["wokeBy"] = json!("Captain Aria");
                            guard.active_crew.push(json!({
                                "id": id,
                                "name": name,
                                "kind": "awakened",
                                "podCode": pod,
                            }));
                            guard.revision += 1;
                            return Ok((StatusCode::OK, guard.snapshot()));
                        }
                        Ok((StatusCode::NOT_FOUND, json!({ "error": "unknown" })))
                    })
                })),
            };
            let app = routes(deps.clone());
            Self {
                dir,
                paused,
                quota,
                mock_ark,
                summary,
                assignments,
                deps,
                app,
            }
        }
    }

    impl Drop for Stand {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn access(owner: bool) -> Access {
        Access {
            user: Some(Principal {
                id: if owner { "owner-1" } else { "member-1" }.into(),
                name: if owner { "Captain Aria" } else { "Guest" }.into(),
                email: "aria@example.com".into(),
                owner,
            }),
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
        who: Access,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        if body.is_some() {
            builder = builder.header("content-type", "application/json");
        }
        let req_body = body
            .map(|v| Body::from(v.to_string()))
            .unwrap_or_else(Body::empty);
        let mut req = builder.body(req_body).unwrap();
        req.extensions_mut().insert(who);
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1_000_000).await.unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, json)
    }

    #[tokio::test]
    async fn dossier_handbook_confirmed_awakening_and_berth_limit() {
        let stand = Stand::new(1, 3, 2);

        let (s, state) = call(&stand.app, "GET", "/", None, access(true)).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(state["counts"]["sleeping"], 3);
        assert_eq!(state["berths"]["available"], 1);
        assert_eq!(state["candidates"].as_array().unwrap().len(), 3);
        assert_eq!(state["candidates"][0]["startingLevel"], 1);
        assert_eq!(state["handbook"]["edition"], 1);

        // Add custom handbook entry -> edition 2
        let (s, hb) = call(
            &stand.app,
            "POST",
            "/handbook",
            Some(json!({
                "title": "Shift Handover",
                "body": "Log pressure before leaving watch.",
                "expectedRevision": 0,
            })),
            access(true),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(hb["handbook"]["edition"], 2);
        stand.mock_ark.lock().unwrap().handbook_edition = 2;

        // Missing confirmation rejected
        let (s, bad) = call(
            &stand.app,
            "POST",
            "/confirm",
            Some(json!({
                "colonistId": "cryo-01",
                "confirmPodCode": "POD-01",
                "confirmed": false,
            })),
            access(true),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(bad["code"], "confirmation_required");

        // Confirmed awakening -> canonical onboarding derived from Ark
        let (s, awake) = call(
            &stand.app,
            "POST",
            "/confirm",
            Some(json!({
                "colonistId": "cryo-01",
                "confirmPodCode": "POD-01",
                "confirmed": true,
                "expectedRevision": 1,
                "expectedArkRevision": 0,
            })),
            access(true),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(awake["counts"]["awake"], 2);
        assert_eq!(awake["counts"]["sleeping"], 2);
        assert_eq!(awake["berths"]["available"], 0);
        assert_eq!(awake["onboardings"].as_array().unwrap().len(), 1);
        assert_eq!(awake["onboardings"][0]["level"], 1);
        assert_eq!(awake["onboardings"][0]["memoryState"], "fresh");
        assert_eq!(awake["onboardings"][0]["relationsState"], "neutral");
        assert_eq!(awake["onboardings"][0]["handbookEdition"], 2);

        // Second awakening blocked because berth capacity 2/2 is full
        let (s, full) = call(
            &stand.app,
            "POST",
            "/confirm",
            Some(json!({
                "colonistId": "cryo-02",
                "confirmPodCode": "POD-02",
                "confirmed": true,
            })),
            access(true),
        )
        .await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert_eq!(full["code"], "no_free_berth");
    }

    #[tokio::test]
    async fn closed_panel_background_tick_suspends_persists_and_restores_real_tasks() {
        let stand = Stand::new(1, 2, 2);

        // Lose the last active crew member WITHOUT opening GET / or any panel.
        {
            let mut summary = stand.summary.lock().unwrap();
            summary.active_count = 0;
        }
        background_tick(&stand.deps);

        // Real tasks in workspace/assignments are immediately suspended to "blocked".
        {
            let asgn = stand.assignments.lock().unwrap();
            let board = asgn.as_ref().unwrap();
            assert_eq!(board["items"][0]["status"], "blocked");
            assert_eq!(board["items"][0]["reason"], SUSPENDED_TASK_REASON);
            assert_eq!(board["items"][1]["status"], "blocked");
            assert_eq!(board["items"][1]["reason"], SUSPENDED_TASK_REASON);
        }

        // State persisted on disk survives server restart with suspendedTasks intact.
        let reloaded = load_store(&(stand.deps.store)()).unwrap();
        assert!(reloaded.tasks_suspended);
        assert_eq!(
            reloaded.emergency_status,
            model::EmergencyStatus::TasksSuspendedProposeAwakening
        );
        assert_eq!(reloaded.suspended_tasks.len(), 2);

        // Simulate manual edit while suspended: owner cancels task-chart; must stay cancelled.
        {
            let mut asgn = stand.assignments.lock().unwrap();
            asgn.as_mut().unwrap()["items"][1]["status"] = json!("cancelled");
        }

        // Direct awakening (e.g. via F26) brings active_count back to 1 -> background_tick restores tasks!
        {
            let mut summary = stand.summary.lock().unwrap();
            summary.active_count = 1;
            summary.sleeping_count = 1;
        }
        background_tick(&stand.deps);

        {
            let asgn = stand.assignments.lock().unwrap();
            let board = asgn.as_ref().unwrap();
            assert_eq!(board["items"][0]["status"], "active");
            assert!(board["items"][0].get("reason").is_none());
            assert_eq!(board["items"][1]["status"], "cancelled");
        }
        let after = load_store(&(stand.deps.store)()).unwrap();
        assert!(!after.tasks_suspended);
        assert!(after.suspended_tasks.is_empty());
        assert_eq!(after.emergency_status, model::EmergencyStatus::Normal);
    }

    #[tokio::test]
    async fn zero_active_emergency_proposal_then_confirm_restores_tasks() {
        let stand = Stand::new(0, 2, 2);

        let (s, state) = call(&stand.app, "GET", "/", None, access(true)).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(
            state["emergency"]["status"],
            "tasks-suspended-propose-awakening"
        );
        assert_eq!(state["emergency"]["tasksSuspended"], true);
        assert_eq!(state["emergency"]["suspendedTaskCount"], 2);
        assert_eq!(state["emergency"]["proposedCandidateId"], "cryo-01");
        assert_eq!(stand.mock_ark.lock().unwrap().events.len(), 1);

        // Resume tasks while still zero active must fail 409
        let (s, err) = call(&stand.app, "POST", "/resume-tasks", None, access(true)).await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert_eq!(err["code"], "no_active_crew");

        // Confirm awakening of proposed candidate -> clears emergency & restores real tasks synchronously
        let (s, awake) = call(
            &stand.app,
            "POST",
            "/confirm",
            Some(json!({
                "colonistId": "cryo-01",
                "confirmPodCode": "POD-01",
                "confirmed": true,
            })),
            access(true),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(awake["emergency"]["status"], "normal");
        assert_eq!(awake["emergency"]["tasksSuspended"], false);
        assert_eq!(awake["emergency"]["suspendedTaskCount"], 0);
        assert_eq!(awake["onboardings"][0]["resolvedEmergency"], true);

        let board = stand.assignments.lock().unwrap().clone().unwrap();
        assert_eq!(board["items"][0]["status"], "active");
        assert_eq!(board["items"][1]["status"], "pending");
    }

    #[tokio::test]
    async fn zero_active_and_zero_sleepers_produces_distinct_crew_exhaustion_outcome() {
        let stand = Stand::new(0, 0, 2);

        let (s, state) = call(&stand.app, "GET", "/", None, access(true)).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(state["emergency"]["status"], "crew-exhausted");
        assert_eq!(state["emergency"]["tasksSuspended"], true);
        assert_eq!(
            state["emergency"]["exhaustionOutcome"]["reasonKey"],
            "no-active-and-no-sleepers"
        );

        let (s, err) = call(
            &stand.app,
            "POST",
            "/confirm",
            Some(json!({
                "colonistId": "cryo-01",
                "confirmPodCode": "POD-01",
                "confirmed": true,
            })),
            access(true),
        )
        .await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert_eq!(err["code"], "no_sleepers_remaining");
    }

    #[tokio::test]
    async fn pause_and_non_owner_guards_block_mutations() {
        let stand = Stand::new(1, 2, 2);
        let (s, err) = call(
            &stand.app,
            "POST",
            "/handbook",
            Some(json!({ "title": "T", "body": "B" })),
            access(false),
        )
        .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        assert_eq!(err["code"], "owner_required");

        stand.paused.store(true, Ordering::SeqCst);
        let (s, err) = call(
            &stand.app,
            "POST",
            "/confirm",
            Some(json!({
                "colonistId": "cryo-01",
                "confirmPodCode": "POD-01",
                "confirmed": true,
            })),
            access(true),
        )
        .await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(err["code"], "paused");
    }

    #[tokio::test]
    async fn full_disk_write_error_never_blocks_or_corrupts_assignments_and_recovers_on_retry() {
        let stand = Stand::new(1, 2, 2);
        let original_board = stand.assignments.lock().unwrap().clone().unwrap();

        // Simulate full disk BEFORE zero active crew triggers task suspension.
        stand.quota.store(1, Ordering::SeqCst);
        stand.summary.lock().unwrap().active_count = 0;

        // background_tick MUST fail closed on write_json(AWAKENING_STATE_PATH) and leave assignments untouched!
        background_tick(&stand.deps);
        assert_eq!(
            stand.assignments.lock().unwrap().as_ref().unwrap(),
            &original_board,
            "Assignments must NEVER be mutated to blocked if suspended_tasks could not be persisted"
        );

        // HTTP GET / must also report 507 storage_quota instead of corrupting assignments.
        stand.mock_ark.lock().unwrap().active_crew.clear();
        let (s, err) = call(&stand.app, "GET", "/", None, access(true)).await;
        assert_eq!(s, StatusCode::INSUFFICIENT_STORAGE);
        assert_eq!(err["code"], "storage_quota");
        assert_eq!(
            stand.assignments.lock().unwrap().as_ref().unwrap(),
            &original_board
        );

        // Free disk -> retry persists state/ship-awakening.json first, then blocks assignments cleanly
        // without altering title/detail/ownerIds.
        stand.quota.store(10 * 1024 * 1024, Ordering::SeqCst);
        background_tick(&stand.deps);
        {
            let board = stand.assignments.lock().unwrap().clone().unwrap();
            assert_eq!(board["items"][0]["status"], "blocked");
            assert_eq!(board["items"][0]["title"], "Maintain scrubber");
            assert_eq!(board["items"][0]["detail"], "Check filters");
            assert_eq!(board["items"][0]["ownerIds"], json!(["act-1"]));
            assert_eq!(board["items"][1]["status"], "blocked");
        }

        // Restoring active crew brings the exact original board back intact.
        stand.summary.lock().unwrap().active_count = 1;
        background_tick(&stand.deps);
        assert_eq!(
            stand.assignments.lock().unwrap().as_ref().unwrap(),
            &original_board
        );
    }
}
