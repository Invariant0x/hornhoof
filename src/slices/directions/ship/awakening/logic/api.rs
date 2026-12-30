pub mod model;

use app_core::access::Access;
use app_core::ship_crew;
use app_platform::ports::{Caller, Port};
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use model::{
    AWAKENING_STATE_PATH, ArkSnapshot, AwakeningStore, HandbookEntry, MAX_HANDBOOK_BODY_CHARS,
    MAX_HANDBOOK_SUMMARY_CHARS, MAX_HANDBOOK_TITLE_CHARS, handbook_summary, parse_ark_snapshot,
    response_payload,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const SLICE_ID: &str = "directions/ship/awakening";
type Failure = app_platform::access::ActionError;
#[derive(Clone)]
struct Deps {
    store: Arc<dyn Fn() -> SliceStore + Send + Sync>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    is_paused: Arc<dyn Fn() -> bool + Send + Sync>,
    publish_global: bool,
    lock: Arc<Mutex<()>>,
}

static LIVE_LOCK: Mutex<()> = Mutex::new(());

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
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
            publish_global: true,
            lock: Arc::new(Mutex::new(())),
        }
    }
}

/// One call to the ark, as the caller.
async fn call_ark(
    port: Option<&Port>,
    method: Method,
    sub: &str,
    access: Access,
    body: Option<Value>,
) -> Result<(StatusCode, Value), Failure> {
    let Some(port) = port else {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Ark cryo-archive service is unavailable.".to_string(),
            "ark_unavailable",
        ));
    };
    port.call(
        "directions/ship/ark",
        method,
        sub,
        Caller::Access(access),
        body,
    )
    .await
    .map_err(|_| {
        (
            StatusCode::BAD_GATEWAY,
            "Failed to reach ark cryo-archive endpoint.".to_string(),
            "ark_unavailable",
        )
    })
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

/// One-shot boot hook started via `boot.rs` (no background poller): publishes the shared crew handbook.
pub(super) fn start_live() {
    let deps = Deps::production();
    let _ = with_store(&deps, |_store, doc| {
        publish_handbook_if_live(&deps, doc);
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

async fn fetch_ark(port: Option<&Port>, access: Access) -> Result<ArkSnapshot, Failure> {
    let (status, value) = call_ark(port, Method::GET, "", access, None).await?;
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
    let ark = match fetch_ark(port_ref, access.clone()).await {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let paused = (deps.is_paused)();

    let doc = match with_store(&deps, |_store, doc| {
        publish_handbook_if_live(&deps, doc);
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

    // Check the revision and publish the handbook before the ark wakes anybody.
    if let Err(e) = with_store(&deps, |_store, doc| {
        check_revision(doc, body.expected_revision)?;
        publish_handbook_if_live(&deps, doc);
        Ok(())
    }) {
        return fail(e);
    }

    // Single canonical awakening commit happens inside Ark (enrolls level-1 crew + writes ship-ark.json).
    let ark_payload = json!({
        "colonistId": colonist_id,
        "expectedRevision": body.expected_ark_revision,
        "confirmed": true,
        "confirmPodCode": confirm_pod,
    });
    let port_ref = port.as_ref().map(|Extension(p)| p);
    let (ark_status, ark_value) =
        match call_ark(port_ref, Method::POST, "awaken", access, Some(ark_payload)).await {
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
            Some("pod_not_found") => "pod_not_found",
            Some("storage_quota") => "storage_quota",
            Some("wrecked") => "wrecked",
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
    let ark = match fetch_ark(port_ref, access.clone()).await {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let now = (deps.clock)();

    let doc = match with_store(&deps, |store, doc| {
        check_revision(doc, body.expected_revision)?;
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
        if handbook_summary(doc).chars().count() > MAX_HANDBOOK_SUMMARY_CHARS {
            return Err((
                StatusCode::CONFLICT,
                "Shared crew handbook is full: shorten or remove a section.".to_string(),
                "handbook_full",
            ));
        }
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
    let ark = match fetch_ark(port_ref, access.clone()).await {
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

    impl MockArk {
        fn awaken(&mut self, body: &Value) -> (StatusCode, Value) {
            let refuse =
                |status: StatusCode, code: &str| (status, json!({ "error": code, "code": code }));
            let id = body["colonistId"].as_str().unwrap_or("");
            let pod = body["confirmPodCode"].as_str().unwrap_or("");
            if self.active_crew.len() >= self.berth_capacity {
                return refuse(StatusCode::CONFLICT, "no_free_berth");
            }
            let Some(idx) = self.colonists.iter().position(|c| c["id"] == id) else {
                return refuse(StatusCode::NOT_FOUND, "pod_not_found");
            };
            if self.colonists[idx]["podCode"].as_str() != Some(pod) {
                return refuse(StatusCode::UNPROCESSABLE_ENTITY, "confirmation_required");
            }
            let edition = self.handbook_edition;
            let name = self.colonists[idx]["name"].as_str().unwrap().to_string();
            let colonist = &mut self.colonists[idx];
            colonist["status"] = json!("awake");
            colonist["level"] = json!(1);
            colonist["freshMemory"] = json!(true);
            colonist["sharedHandbookReceived"] = json!(true);
            colonist["relationsState"] = json!("neutral");
            colonist["handbookEdition"] = json!(edition);
            colonist["wokeAtKm"] = json!(5000);
            colonist["wokeAtMs"] = json!(20_000);
            colonist["wokeBy"] = json!("Captain Aria");
            self.active_crew.push(json!({
                "id": id,
                "name": name,
                "kind": "awakened",
                "podCode": pod,
            }));
            self.revision += 1;
            (StatusCode::OK, self.snapshot())
        }
    }

    struct Stand {
        dir: PathBuf,
        paused: Arc<AtomicBool>,
        mock_ark: Arc<Mutex<MockArk>>,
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
            let dir_c = dir.clone();
            let paused_c = Arc::clone(&paused);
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
                publish_global: false,
                lock: Arc::new(Mutex::new(())),
            };
            let ark = Router::new()
                .route(
                    "/api/directions/ship/ark",
                    get(move || {
                        let snapshot = ark_get_c.lock().unwrap().snapshot();
                        async move { Json(snapshot) }
                    }),
                )
                .route(
                    "/api/directions/ship/ark/awaken",
                    post(move |Json(body): Json<Value>| {
                        let (status, answer) = ark_post_c.lock().unwrap().awaken(&body);
                        async move { (status, Json(answer)) }
                    }),
                );
            let app = routes(deps.clone()).layer(Extension(Port::unchecked(ark)));
            Self {
                dir,
                paused,
                mock_ark,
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
    async fn dossier_confirmed_awakening_and_berth_limit() {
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
    async fn a_section_that_would_not_reach_a_woken_member_is_refused() {
        let stand = Stand::new(1, 1, 2);
        let body = "x".repeat(MAX_HANDBOOK_BODY_CHARS);
        let mut revision = 0;
        loop {
            let entry = json!({ "title": "Watch", "body": body, "expectedRevision": revision });
            let (s, answer) = stand
                .call("POST", "/handbook", Some(entry), access(true))
                .await;
            if s != StatusCode::OK {
                assert_eq!(answer["code"], "handbook_full");
                break;
            }
            revision += 1;
        }
        let saved = load_store(&(stand.deps.store)()).unwrap();
        assert_eq!(saved.revision, revision);
        assert!(handbook_summary(&saved).chars().count() <= MAX_HANDBOOK_SUMMARY_CHARS);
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
