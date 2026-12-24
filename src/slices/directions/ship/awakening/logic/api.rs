pub mod model;

use app_core::access::{Access, Principal};
use app_core::ship_crew;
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
    AWAKENING_STATE_PATH, ArkSnapshot, AwakeningStore, HandbookEntry, MAX_HANDBOOK_BODY_CHARS,
    MAX_HANDBOOK_ENTRIES, MAX_HANDBOOK_TITLE_CHARS, clear_legacy_suspension, handbook_summary,
    has_legacy_suspension, parse_ark_snapshot, response_payload,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const SLICE_ID: &str = "directions/ship/awakening";
type Failure = app_platform::access::ActionError;
type PortFuture = Pin<Box<dyn Future<Output = Result<(StatusCode, Value), StatusCode>> + Send>>;
type ArkGetFn = Arc<dyn Fn(Access) -> PortFuture + Send + Sync>;
type ArkPostFn = Arc<dyn Fn(String, Access, Value) -> PortFuture + Send + Sync>;
/// Asks the assignments slice to restore tasks captured by legacy suspension snapshots.
type AssignmentsFn =
    Arc<dyn Fn(&Principal, &str, Value) -> Result<Value, (StatusCode, String)> + Send + Sync>;

#[derive(Clone)]
struct Deps {
    store: Arc<dyn Fn() -> SliceStore + Send + Sync>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    is_paused: Arc<dyn Fn() -> bool + Send + Sync>,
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

fn live_assignments(
    who: &Principal,
    op: &str,
    input: Value,
) -> Result<Value, (StatusCode, String)> {
    app_platform::operations::call("shared/assignments", who, op, input, super::resources())
        .map_err(|_| {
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
                "directions/ship/ark",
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
                "directions/ship/ark",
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
        .with_state(deps)
}

fn publish_handbook_if_live(deps: &Deps, doc: &AwakeningStore) {
    if deps.publish_global {
        ship_crew::publish_handbook(doc.handbook_edition, handbook_summary(doc));
    }
}

fn with_store<T>(
    deps: &Deps,
    f: impl FnOnce(&SliceStore, &mut AwakeningStore) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let mut doc = load_store(&store)?;
    f(&store, &mut doc)
}

/// Releases any legacy game-suspended task records from older `state/ship-awakening.json`
/// files without touching manual owner pause (`app_core::pause`).
/// Corrupt/empty records in `suspended_tasks` are dropped without blocking cleanup.
fn release_legacy_suspension(
    deps: &Deps,
    store: &SliceStore,
    doc: &mut AwakeningStore,
) -> Result<bool, StoreError> {
    if !has_legacy_suspension(doc) {
        return Ok(false);
    }
    if !doc.suspended_tasks.is_empty() {
        let valid: Vec<Value> = doc
            .suspended_tasks
            .iter()
            .filter(|rec| !rec.task_id.trim().is_empty() && !rec.previous_status.trim().is_empty())
            .map(|rec| {
                let mut obj = serde_json::Map::new();
                obj.insert("id".to_string(), json!(rec.task_id.trim()));
                obj.insert("status".to_string(), json!(rec.previous_status.trim()));
                if let Some(reason) = rec
                    .previous_reason
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    obj.insert("reason".to_string(), json!(reason));
                }
                Value::Object(obj)
            })
            .collect();
        if !valid.is_empty() {
            let owner = system_owner_principal();
            let answer = (deps.assignments)(
                &owner,
                "restore_tasks",
                json!({
                    "tasks": valid,
                    "expectedReason": model::SUSPENDED_TASK_REASON,
                }),
            );
            if !accepted(&answer) {
                return Ok(false);
            }
        }
        doc.suspended_tasks.clear();
    }
    clear_legacy_suspension(doc);
    store.write_json(AWAKENING_STATE_PATH, doc)?;
    Ok(true)
}

/// One-shot boot hook started via `boot.rs` (no background poller).
/// Publishes the shared crew handbook and releases any legacy suspension snapshot.
pub(super) fn start_live() {
    let deps = Deps::production();
    boot_publish(&deps);
}

fn boot_publish(deps: &Deps) {
    let _ = with_store(deps, |store, doc| {
        publish_handbook_if_live(deps, doc);
        let _ = release_legacy_suspension(deps, store, doc);
        Ok(())
    });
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

const ACTION: app_platform::access::OwnerAction = app_platform::access::OwnerAction {
    paused: "Awakening commands are blocked while the ship is paused.",
    sign_in: "Sign in to manage cryo awakening.",
    denied: "Only the ship owner can confirm cryo awakening or edit the handbook.",
};

fn check_revision(doc: &AwakeningStore, expected: Option<u64>) -> Result<(), Failure> {
    app_platform::documents::check_revision(doc.revision, expected, |wanted, actual| {
        format!(
            "Awakening state changed concurrently (expected revision {wanted}, current {actual})."
        )
    })
}

fn require_owner_and_live(deps: &Deps, access: &Access) -> Result<String, Failure> {
    ACTION
        .authorize(access, (deps.is_paused)())
        .map(|user| user.name.clone())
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

    let doc = match with_store(&deps, |store, doc| {
        publish_handbook_if_live(&deps, doc);
        release_legacy_suspension(&deps, store, doc).map_err(storage_failure)?;
        Ok(doc.clone())
    }) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };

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

    // Verify revision, release any legacy suspension snapshot, and publish handbook before Ark awakens.
    if let Err(e) = with_store(&deps, |store, doc| {
        check_revision(doc, body.expected_revision)?;
        release_legacy_suspension(&deps, store, doc).map_err(storage_failure)?;
        publish_handbook_if_live(&deps, doc);
        Ok(())
    }) {
        return fail(e);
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

    let doc = match with_store(&deps, |_store, doc| Ok(doc.clone())) {
        Ok(d) => d,
        Err(e) => return fail(e),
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

    let doc = match with_store(&deps, |store, doc| {
        check_revision(doc, body.expected_revision)?;
        if doc.handbook.len() >= MAX_HANDBOOK_ENTRIES {
            return Err((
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
        store
            .write_json(AWAKENING_STATE_PATH, doc)
            .map_err(storage_failure)?;
        publish_handbook_if_live(&deps, doc);
        Ok(doc.clone())
    }) {
        Ok(d) => d,
        Err(e) => return fail(e),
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

    let doc = match with_store(&deps, |store, doc| {
        let Some(pos) = doc.handbook.iter().position(|e| e.id == entry_id) else {
            return Err((
                StatusCode::NOT_FOUND,
                "Handbook entry not found.".to_string(),
                "handbook_not_found",
            ));
        };
        if doc.handbook[pos].builtin {
            return Err((
                StatusCode::CONFLICT,
                "Core ship orientation handbook sections cannot be removed.".to_string(),
                "handbook_builtin_locked",
            ));
        }
        doc.handbook.remove(pos);
        doc.handbook_edition += 1;
        doc.revision += 1;
        store
            .write_json(AWAKENING_STATE_PATH, doc)
            .map_err(storage_failure)?;
        publish_handbook_if_live(&deps, doc);
        Ok(doc.clone())
    }) {
        Ok(d) => d,
        Err(e) => return fail(e),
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
        phase: String,
        active_crew: Vec<Value>,
        colonists: Vec<Value>,
        berth_capacity: usize,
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
                phase: "in-transit".to_string(),
                active_crew,
                colonists,
                berth_capacity: capacity,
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
                "phase": self.phase,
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
        mock_ark: Arc<Mutex<MockArk>>,
        assignments: Arc<Mutex<Option<Value>>>,
        ops_log: Arc<Mutex<Vec<String>>>,
        refuse_restore: Arc<AtomicBool>,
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
            let mock_ark = Arc::new(Mutex::new(MockArk::new(active, sleepers, capacity)));
            let ops_log = Arc::new(Mutex::new(Vec::new()));
            let refuse_restore = Arc::new(AtomicBool::new(false));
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
            let commit_asgn_c = Arc::clone(&assignments);
            let ops_c = Arc::clone(&ops_log);
            let refuse_c = Arc::clone(&refuse_restore);
            let ark_get_c = Arc::clone(&mock_ark);
            let ark_post_c = Arc::clone(&mock_ark);

            let deps = Deps {
                store: Arc::new(move || {
                    Store::new(dir_c.clone(), 10 * 1024 * 1024)
                        .for_slice(SLICE_ID)
                        .unwrap()
                }),
                clock: Arc::new(|| 20_000),
                is_paused: Arc::new(move || paused_c.load(Ordering::SeqCst)),
                assignments: Arc::new(move |_owner, op, input| {
                    ops_c.lock().unwrap().push(op.to_string());
                    if op == "restore_tasks" && refuse_c.load(Ordering::SeqCst) {
                        return Ok(json!({"outcome": "refused"}));
                    }
                    let mut slot = commit_asgn_c.lock().unwrap();
                    let Some(board) = slot.as_mut() else {
                        return Ok(json!({"outcome": "unchanged"}));
                    };
                    let mut changed = false;
                    for item in board["items"].as_array_mut().into_iter().flatten() {
                        if op == "restore_tasks" {
                            let before = input["tasks"]
                                .as_array()
                                .and_then(|l| l.iter().find(|t| t["id"] == item["id"]));
                            if let Some(before) = before
                                && item["status"] == "blocked"
                                && item["reason"] == input["expectedReason"]
                            {
                                item["status"] = before["status"].clone();
                                match before.get("reason").and_then(Value::as_str) {
                                    Some(r) => item["reason"] = json!(r),
                                    None => {
                                        item.as_object_mut().unwrap().remove("reason");
                                    }
                                }
                                changed = true;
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
                            let edition = guard.handbook_edition;
                            let name = guard.colonists[idx]["name"].as_str().unwrap().to_string();
                            guard.colonists[idx]["status"] = json!("awake");
                            guard.colonists[idx]["level"] = json!(1);
                            guard.colonists[idx]["freshMemory"] = json!(true);
                            guard.colonists[idx]["sharedHandbookReceived"] = json!(true);
                            guard.colonists[idx]["relationsState"] = json!("neutral");
                            guard.colonists[idx]["handbookEdition"] = json!(edition);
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
                mock_ark,
                assignments,
                ops_log,
                refuse_restore,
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

    impl Stand {
        async fn call(
            &self,
            method: &str,
            uri: &str,
            body: Option<Value>,
            who: Access,
        ) -> (StatusCode, Value) {
            let mut b = Request::builder().method(method).uri(uri);
            if body.is_some() {
                b = b.header("content-type", "application/json");
            }
            let payload = body
                .map(|v| Body::from(v.to_string()))
                .unwrap_or_else(Body::empty);
            let mut req = b.body(payload).unwrap();
            req.extensions_mut().insert(who);
            let res = self.app.clone().oneshot(req).await.unwrap();
            let status = res.status();
            let raw = to_bytes(res.into_body(), 1_000_000).await.unwrap();
            (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
        }
    }

    fn anon_access() -> Access {
        Access {
            user: None,
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    #[tokio::test]
    async fn handbook_add_builtin_lock_and_remove() {
        let stand = Stand::new(1, 3, 2);
        let (s, state) = stand.call("GET", "/", None, access(true)).await;
        assert_eq!(s, StatusCode::OK);
        assert!(state.get("emergency").is_none());
        assert_eq!(state["handbook"]["edition"], 1);

        let (s, hb) = stand
            .call(
                "POST",
                "/handbook",
                Some(json!({ "title": "Shift Handover", "body": "Log pressure.", "expectedRevision": 0 })),
                access(true),
            )
            .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(hb["handbook"]["edition"], 2);
        let custom_id = hb["handbook"]["entries"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let (s, locked) = stand
            .call("DELETE", "/handbook/hb-watch-basics", None, access(true))
            .await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert_eq!(locked["code"], "handbook_builtin_locked");

        let (s, removed) = stand
            .call(
                "DELETE",
                &format!("/handbook/{custom_id}"),
                None,
                access(true),
            )
            .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(removed["handbook"]["edition"], 3);
    }

    #[tokio::test]
    async fn dossier_confirmed_awakening_legacy_landed_and_berth_limit() {
        let stand = Stand::new(1, 3, 2);
        stand.mock_ark.lock().unwrap().handbook_edition = 2;
        let (s, bad) = stand
            .call(
                "POST",
                "/confirm",
                Some(json!({ "colonistId": "cryo-01", "confirmPodCode": "POD-01", "confirmed": false })),
                access(true),
            )
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(bad["code"], "confirmation_required");

        stand.mock_ark.lock().unwrap().phase = "landed".to_string();
        let (s, awake) = stand
            .call(
                "POST",
                "/confirm",
                Some(json!({
                    "colonistId": "cryo-01",
                    "confirmPodCode": "POD-01",
                    "confirmed": true,
                    "expectedRevision": 0,
                    "expectedArkRevision": 0,
                })),
                access(true),
            )
            .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(awake["counts"]["awake"], 2);
        assert_eq!(awake["onboardings"][0]["level"], 1);
        assert_eq!(awake["onboardings"][0]["memoryState"], "fresh");
        assert_eq!(awake["onboardings"][0]["relationsState"], "neutral");
        assert_eq!(awake["onboardings"][0]["handbookEdition"], 2);

        let (s, full) = stand
            .call(
                "POST",
                "/confirm",
                Some(json!({ "colonistId": "cryo-02", "confirmPodCode": "POD-02", "confirmed": true })),
                access(true),
            )
            .await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert_eq!(full["code"], "no_free_berth");
    }

    #[tokio::test]
    async fn zero_active_crew_never_suspends_tasks_and_resume_route_is_removed() {
        for sleepers in [2usize, 0usize] {
            let stand = Stand::new(0, sleepers, 2);
            let (s, state) = stand.call("GET", "/", None, access(true)).await;
            assert_eq!(s, StatusCode::OK);
            assert!(state.get("emergency").is_none());
            assert!(stand.ops_log.lock().unwrap().is_empty());

            let board = stand.assignments.lock().unwrap().clone().unwrap();
            assert_eq!(board["items"][0]["status"], "active");
            assert_eq!(board["items"][1]["status"], "pending");

            let (s, _) = stand
                .call("POST", "/resume-tasks", None, access(true))
                .await;
            assert_eq!(s, StatusCode::NOT_FOUND);
        }
    }

    #[tokio::test]
    async fn legacy_suspended_save_releases_for_non_owner_and_drops_corrupt_entries() {
        let stand = Stand::new(0, 2, 2);
        {
            let mut board = stand.assignments.lock().unwrap();
            board.as_mut().unwrap()["items"][0]["status"] = json!("blocked");
            board.as_mut().unwrap()["items"][0]["reason"] = json!(SUSPENDED_TASK_REASON);
            board.as_mut().unwrap()["items"][1]["status"] = json!("cancelled");
        }
        let legacy = json!({
            "revision": 2,
            "handbookEdition": 1,
            "handbook": AwakeningStore::default().handbook,
            "emergencyStatus": "tasks-suspended-propose-awakening",
            "tasksSuspended": true,
            "proposedCandidateId": "cryo-01",
            "emergencyEventLogged": true,
            "suspendedTasks": [
                { "taskId": "   ", "title": "Corrupt empty id", "previousStatus": "active" },
                { "taskId": "task-scrubber", "title": "Maintain scrubber", "previousStatus": "active", "previousReason": "" },
                { "taskId": "task-chart", "title": "Plot beacon", "previousStatus": "pending" }
            ]
        });
        (stand.deps.store)()
            .write_json(AWAKENING_STATE_PATH, &legacy)
            .unwrap();

        // Transient refusal must NOT drop suspendedTasks!
        stand.refuse_restore.store(true, Ordering::SeqCst);
        let (s, _) = stand.call("GET", "/", None, access(false)).await;
        assert_eq!(s, StatusCode::OK);
        let still_saved = load_store(&(stand.deps.store)()).unwrap();
        assert!(still_saved.tasks_suspended);
        assert_eq!(still_saved.suspended_tasks.len(), 3);

        // Unauthenticated read (zero active crew, no owner) restores valid task, drops corrupt entry, keeps manual cancel.
        stand.refuse_restore.store(false, Ordering::SeqCst);
        let (s, _) = stand.call("GET", "/", None, anon_access()).await;
        assert_eq!(s, StatusCode::OK);
        let board = stand.assignments.lock().unwrap().clone().unwrap();
        assert_eq!(board["items"][0]["status"], "active");
        assert!(board["items"][0].get("reason").is_none());
        assert_eq!(board["items"][1]["status"], "cancelled");

        let cleaned = load_store(&(stand.deps.store)()).unwrap();
        assert!(!cleaned.tasks_suspended);
        assert_eq!(cleaned.emergency_status, None);
        assert!(cleaned.suspended_tasks.is_empty());
    }

    #[tokio::test]
    async fn boot_publish_releases_legacy_suspension_and_exhausted_save_clears_on_read() {
        let stand = Stand::new(0, 0, 2);
        {
            let mut board = stand.assignments.lock().unwrap();
            board.as_mut().unwrap()["items"][0]["status"] = json!("blocked");
            board.as_mut().unwrap()["items"][0]["reason"] = json!(SUSPENDED_TASK_REASON);
        }
        let legacy = json!({
            "revision": 5,
            "handbookEdition": 1,
            "handbook": AwakeningStore::default().handbook,
            "emergencyStatus": "tasks-suspended-propose-awakening",
            "tasksSuspended": true,
            "suspendedTasks": [
                { "taskId": "task-scrubber", "title": "Maintain scrubber", "previousStatus": "active" }
            ]
        });
        (stand.deps.store)()
            .write_json(AWAKENING_STATE_PATH, &legacy)
            .unwrap();

        boot_publish(&stand.deps);
        let board = stand.assignments.lock().unwrap().clone().unwrap();
        assert_eq!(board["items"][0]["status"], "active");
        let after_boot = load_store(&(stand.deps.store)()).unwrap();
        assert!(!after_boot.tasks_suspended);
        assert!(after_boot.suspended_tasks.is_empty());

        // Legacy crew-exhausted save with no suspended tasks also clears cleanly on GET /.
        let exhausted = json!({
            "revision": 7,
            "handbookEdition": 1,
            "handbook": AwakeningStore::default().handbook,
            "emergencyStatus": "crew-exhausted",
            "tasksSuspended": true,
            "exhaustionOutcome": { "recordedAtMs": 100, "atKm": 5000, "reasonKey": "no-active-and-no-sleepers" },
            "exhaustionEventLogged": true,
            "suspendedTasks": []
        });
        (stand.deps.store)()
            .write_json(AWAKENING_STATE_PATH, &exhausted)
            .unwrap();
        let (s, state) = stand.call("GET", "/", None, access(true)).await;
        assert_eq!(s, StatusCode::OK);
        assert!(state.get("emergency").is_none());
        let cleaned = load_store(&(stand.deps.store)()).unwrap();
        assert_eq!(cleaned.emergency_status, None);
        assert!(!cleaned.tasks_suspended);
    }

    #[tokio::test]
    async fn pause_and_non_owner_guards_block_mutations() {
        let stand = Stand::new(1, 2, 2);
        let (s, err) = stand
            .call(
                "POST",
                "/handbook",
                Some(json!({ "title": "T", "body": "B" })),
                access(false),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        assert_eq!(err["code"], "owner_required");

        stand.paused.store(true, Ordering::SeqCst);
        let (s, err) = stand
            .call(
                "POST",
                "/confirm",
                Some(json!({ "colonistId": "cryo-01", "confirmPodCode": "POD-01", "confirmed": true })),
                access(true),
            )
            .await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(err["code"], "paused");
    }
}
