pub mod model;

use super::Dir;
use app_core::access::Access;
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use model::{
    HULL_STATE_PATH, HullRecord, IntegrityStatus, binding_from_manifest, catalog_payload,
    evaluate_integrity, load_catalog, push_event, state_payload,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const SLICE_ID: &str = "directions/ship/hulls";

/// Where the catalog is read from, opened afresh for each read: the slice's grants `local` (the data folder's
/// `hulls`) and `extra` (`HORNHOOF_HULLS_DIR`) in the app, a test's own folder in tests.
type Folders = Arc<dyn Fn() -> (Option<Dir>, Option<Dir>) + Send + Sync>;

#[derive(Clone)]
struct ApiState {
    store: SliceStore,
    lock: Arc<Mutex<()>>,
    folders: Folders,
}

impl ApiState {
    fn configured() -> Self {
        Self {
            store: Store::configured()
                .for_slice(SLICE_ID)
                .unwrap_or_else(|e| panic!("{e}")),
            lock: Arc::new(Mutex::new(())),
            folders: Arc::new(|| {
                let granted = super::resources();
                (granted.dir("local").ok(), granted.dir("extra").ok())
            }),
        }
    }

    /// The catalog of a test: the `hulls` folder of the test's data folder, nothing else.
    #[cfg(test)]
    fn for_test(store: SliceStore, data: Arc<super::TempDir>) -> Self {
        Self {
            store,
            lock: Arc::new(Mutex::new(())),
            folders: Arc::new(move || (data.sub("hulls").ok(), None)),
        }
    }

    fn catalog(&self) -> model::LoadedCatalog {
        let (local, extra) = (self.folders)();
        load_catalog(local.as_ref(), extra.as_ref())
    }
}

pub(super) fn router() -> Router {
    routes(ApiState::configured())
}

fn routes(state: ApiState) -> Router {
    Router::new()
        .route("/catalog", get(get_catalog))
        .route("/", get(get_state))
        .route("/select", post(select_hull))
        .route("/recover", post(recover_hull))
        .with_state(state)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn fail(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(json!({
            "error": message,
            "code": code,
        })),
    )
        .into_response()
}

fn storage_failure(err: StoreError) -> Response {
    match err {
        StoreError::Quota => fail(
            StatusCode::INSUFFICIENT_STORAGE,
            "storage_quota",
            "Not enough storage space to save ship hull binding.",
        ),
        _ => fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_error",
            "Failed to save ship hull state.",
        ),
    }
}

fn read_record(store: &SliceStore) -> Result<HullRecord, Response> {
    store
        .read_json::<HullRecord>(HULL_STATE_PATH)
        .map(Option::unwrap_or_default)
        .map_err(|_| {
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "storage_error",
                "Failed to read saved ship hull state.",
            )
        })
}

fn require_owner_and_live(access: &Access) -> Result<String, Response> {
    if app_core::pause::is_paused() {
        return Err(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "paused",
            "Changes are disabled while the ship is paused.",
        ));
    }
    let Some(user) = &access.user else {
        return Err(fail(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Sign in to modify the ship hull.",
        ));
    };
    if !user.owner {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "owner_required",
            "Only the ship owner can pin or recover the hull.",
        ));
    }
    Ok(user.name.clone())
}

async fn get_catalog(State(state): State<ApiState>) -> Response {
    let catalog = state.catalog();
    Json(catalog_payload(&catalog)).into_response()
}

async fn get_state(State(state): State<ApiState>) -> Response {
    let _guard = match state.lock.lock() {
        Ok(g) => g,
        Err(_) => {
            return fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "lock_error",
                "Hull registry lock unavailable.",
            );
        }
    };
    let catalog = state.catalog();
    let record = match read_record(&state.store) {
        Ok(r) => r,
        Err(res) => return res,
    };
    Json(state_payload(&catalog, &record)).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SelectHullRequest {
    hull_id: String,
    hull_version: String,
    #[serde(default)]
    expected_revision: Option<u64>,
}

async fn select_hull(
    State(state): State<ApiState>,
    Extension(access): Extension<Access>,
    Json(body): Json<SelectHullRequest>,
) -> Response {
    let actor = match require_owner_and_live(&access) {
        Ok(name) => name,
        Err(res) => return res,
    };
    let hull_id = body.hull_id.trim().to_string();
    let hull_version = body.hull_version.trim().to_string();
    if hull_id.is_empty() || hull_version.is_empty() {
        return fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
            "Both hullId and hullVersion are required.",
        );
    }

    let _guard = match state.lock.lock() {
        Ok(g) => g,
        Err(_) => {
            return fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "lock_error",
                "Hull registry lock unavailable.",
            );
        }
    };

    let catalog = state.catalog();
    let mut record = match read_record(&state.store) {
        Ok(r) => r,
        Err(res) => return res,
    };

    if let Some(expected) = body.expected_revision
        && expected != record.revision
    {
        return fail(
            StatusCode::CONFLICT,
            "revision_conflict",
            "Hull state was updated concurrently. Refresh and try again.",
        );
    }

    let Some(manifest) = catalog.hulls.iter().find(|h| h.id == hull_id) else {
        return fail(
            StatusCode::NOT_FOUND,
            "hull_not_found",
            "Requested ship hull is not present in the installed catalog.",
        );
    };
    if manifest.version != hull_version {
        return fail(
            StatusCode::CONFLICT,
            "hull_version_mismatch",
            "Requested hull version does not match the installed manifest version.",
        );
    }

    if let Some(existing) = &record.binding {
        if existing.hull_id == hull_id && existing.hull_version == hull_version {
            return (StatusCode::OK, Json(state_payload(&catalog, &record))).into_response();
        }
        return fail(
            StatusCode::CONFLICT,
            "hull_already_pinned",
            "This project already has a pinned ship hull and cannot be silently replaced.",
        );
    }

    let ts = now_ms();
    record.binding = Some(binding_from_manifest(manifest, ts, actor.clone()));
    record.revision += 1;
    push_event(
        &mut record,
        "pinned",
        ts,
        format!("Pinned {} v{}", manifest.name, manifest.version),
        json!({
            "hullId": manifest.id,
            "hullName": manifest.name,
            "hullVersion": manifest.version,
            "actor": actor,
        }),
    );

    if let Err(err) = state.store.write_json(HULL_STATE_PATH, &record) {
        return storage_failure(err);
    }
    (StatusCode::CREATED, Json(state_payload(&catalog, &record))).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecoverHullRequest {
    confirm_hull_id: String,
    target_hull_id: String,
    target_hull_version: String,
    expected_revision: u64,
}

async fn recover_hull(
    State(state): State<ApiState>,
    Extension(access): Extension<Access>,
    Json(body): Json<RecoverHullRequest>,
) -> Response {
    let actor = match require_owner_and_live(&access) {
        Ok(name) => name,
        Err(res) => return res,
    };

    let _guard = match state.lock.lock() {
        Ok(g) => g,
        Err(_) => {
            return fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "lock_error",
                "Hull registry lock unavailable.",
            );
        }
    };

    let catalog = state.catalog();
    let mut record = match read_record(&state.store) {
        Ok(r) => r,
        Err(res) => return res,
    };

    if body.expected_revision != record.revision {
        return fail(
            StatusCode::CONFLICT,
            "revision_conflict",
            "Hull state was updated concurrently. Refresh and try again.",
        );
    }

    let Some(existing) = record.binding.clone() else {
        return fail(
            StatusCode::CONFLICT,
            "hull_unpinned",
            "No hull is pinned yet; use initial selection instead.",
        );
    };

    let integrity = evaluate_integrity(&catalog, Some(&existing));
    if !matches!(
        integrity.status,
        IntegrityStatus::Missing | IntegrityStatus::VersionMismatch
    ) {
        return fail(
            StatusCode::CONFLICT,
            "hull_healthy",
            "The pinned hull manifest is present and matches the saved version.",
        );
    }

    if body.confirm_hull_id.trim() != existing.hull_id {
        return fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "confirmation_mismatch",
            "Confirmation must match the missing or mismatched pinned hull ID.",
        );
    }

    let target_id = body.target_hull_id.trim().to_string();
    let target_version = body.target_hull_version.trim().to_string();
    let Some(target) = catalog.hulls.iter().find(|h| h.id == target_id) else {
        return fail(
            StatusCode::NOT_FOUND,
            "hull_not_found",
            "Selected recovery hull is not present in the installed catalog.",
        );
    };
    if target.version != target_version {
        return fail(
            StatusCode::CONFLICT,
            "hull_version_mismatch",
            "Selected recovery hull version does not match the installed manifest.",
        );
    }

    let ts = now_ms();
    record.binding = Some(binding_from_manifest(target, ts, actor.clone()));
    record.revision += 1;
    push_event(
        &mut record,
        "rebound-explicit",
        ts,
        format!(
            "Explicitly recovered hull from {} v{} to {} v{}",
            existing.hull_id, existing.hull_version, target.id, target.version
        ),
        json!({
            "previousHullId": existing.hull_id,
            "previousHullName": existing.hull_name,
            "previousHullVersion": existing.hull_version,
            "hullId": target.id,
            "hullName": target.name,
            "hullVersion": target.version,
            "reason": integrity.status,
            "actor": actor,
        }),
    );

    if let Err(err) = state.store.write_json(HULL_STATE_PATH, &record) {
        return storage_failure(err);
    }
    (StatusCode::OK, Json(state_payload(&catalog, &record))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::access::Principal;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use serde_json::Value;
    use tower::ServiceExt;

    struct TestStand {
        /// The test's data folder: the store's records and the `hulls` folder; removed with the stand.
        data: Arc<super::super::TempDir>,
        app: Router,
    }

    impl TestStand {
        fn new() -> Self {
            let data = Arc::new(super::super::resources().temp("hulls-api").unwrap());
            super::super::ensure_catalog();
            let store = Store::new(data.path().to_path_buf(), 10 * 1024 * 1024)
                .for_slice(SLICE_ID)
                .unwrap();
            let app = routes(ApiState::for_test(store, data.clone()));
            Self { data, app }
        }

        fn write_test_hull(&self, filename: &str, id: &str, version: &str) {
            self.data.create_dir_all("hulls", 0o700).unwrap();
            let payload = json!({
                "id": id,
                "version": version,
                "world": "ship",
                "name": "Meridian",
                "localizedNames": { "en": "Meridian", "ru": "Меридиан", "pt-BR": "Meridiano" },
                "summary": "Test survey hull with extra aft docking port.",
                "starterModule": {
                    "id": 1,
                    "code": "01-M",
                    "name": "Survey Bridge",
                    "dimensionsMeters": { "width": 12.4, "depth": 5.1 }
                },
                "ports": [
                    { "id": "port-left", "side": "port", "label": "Port airlock" },
                    { "id": "port-starboard", "side": "starboard", "label": "Starboard airlock" },
                    { "id": "port-aft-1", "side": "aft", "label": "Aft port airlock" },
                    { "id": "port-aft-2", "side": "aft", "label": "Aft starboard airlock" }
                ],
                "places": [
                    { "id": "helm", "kind": "workstation", "count": 2, "label": "Dual helm consoles" },
                    { "id": "berths", "kind": "rest", "count": 2, "label": "Survey berths" }
                ],
                "maxModules": 28
            });
            self.data
                .write(
                    format!("hulls/{filename}"),
                    payload.to_string().as_bytes(),
                    0o600,
                )
                .unwrap();
        }
    }

    fn access(owner: bool) -> Access {
        Access {
            user: Some(Principal {
                id: if owner { "owner-1" } else { "member-1" }.into(),
                name: if owner { "Captain Aria" } else { "Deck Crew" }.into(),
                email: "captain@example.com".into(),
                owner,
            }),
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    async fn call_json(
        app: &Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
        who: Option<Access>,
    ) -> (StatusCode, Value) {
        let mut req_builder = Request::builder().method(method).uri(uri);
        if body.is_some() {
            req_builder = req_builder.header("content-type", "application/json");
        }
        let body = body
            .map(|v| Body::from(v.to_string()))
            .unwrap_or_else(Body::empty);
        let mut req = req_builder.body(body).unwrap();
        if let Some(a) = who {
            req.extensions_mut().insert(a);
        }
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1_000_000).await.unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, json)
    }

    #[tokio::test]
    async fn full_lifecycle_pin_missing_detection_no_fallback_and_explicit_recovery() {
        let stand = TestStand::new();

        // 1. Default shipment: only keel, requiresChoice = false.
        let (st, cat) = call_json(&stand.app, "GET", "/catalog", None, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(cat["requiresChoice"], false);
        assert_eq!(cat["hulls"].as_array().unwrap().len(), 1);
        assert_eq!(cat["hulls"][0]["id"], "keel");

        // 2. Add a test hull manifest: catalog dynamically exposes 2 hulls, requiresChoice = true.
        stand.write_test_hull("meridian.json", "meridian", "1.0.0");
        let (st, cat2) = call_json(&stand.app, "GET", "/catalog", None, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(cat2["requiresChoice"], true);
        assert_eq!(cat2["hulls"].as_array().unwrap().len(), 2);

        // 3. Non-owner cannot pin a hull.
        let (st, err) = call_json(
            &stand.app,
            "POST",
            "/select",
            Some(json!({"hullId": "meridian", "hullVersion": "1.0.0", "expectedRevision": 0})),
            Some(access(false)),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        assert_eq!(err["code"], "owner_required");

        // 4. Owner pins meridian v1.0.0.
        let (st, pinned) = call_json(
            &stand.app,
            "POST",
            "/select",
            Some(json!({"hullId": "meridian", "hullVersion": "1.0.0", "expectedRevision": 0})),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert_eq!(pinned["status"], "matched");
        assert_eq!(pinned["revision"], 1);
        assert_eq!(pinned["binding"]["hullId"], "meridian");
        assert_eq!(pinned["binding"]["hullVersion"], "1.0.0");
        assert_eq!(pinned["activeHull"]["id"], "meridian");

        // 5. Idempotent repeat of same hull+version succeeds; trying to silently replace with keel fails 409.
        let (st, same) = call_json(
            &stand.app,
            "POST",
            "/select",
            Some(json!({"hullId": "meridian", "hullVersion": "1.0.0"})),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(same["revision"], 1);

        let (st, conflict) = call_json(
            &stand.app,
            "POST",
            "/select",
            Some(json!({"hullId": "keel", "hullVersion": "1.0.0"})),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(conflict["code"], "hull_already_pinned");

        // 6. Remove meridian.json -> status is "missing", activeHull is null, binding stays meridian v1.0.0 (NO silent fallback to keel!).
        stand.data.remove_file("hulls/meridian.json").unwrap();
        let (st, missing) = call_json(&stand.app, "GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(missing["status"], "missing");
        assert!(missing["activeHull"].is_null());
        assert_eq!(missing["binding"]["hullId"], "meridian");
        assert_eq!(missing["binding"]["hullVersion"], "1.0.0");

        // 7. Wrong confirmation hullId is rejected (422); stale revision is rejected (409).
        let (st, bad_confirm) = call_json(
            &stand.app,
            "POST",
            "/recover",
            Some(json!({
                "confirmHullId": "keel",
                "targetHullId": "keel",
                "targetHullVersion": "1.0.0",
                "expectedRevision": 1
            })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(bad_confirm["code"], "confirmation_mismatch");

        // 8. Restoring meridian.json immediately recovers matched state without changing binding!
        stand.write_test_hull("meridian.json", "meridian", "1.0.0");
        let (st, restored) = call_json(&stand.app, "GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(restored["status"], "matched");
        assert_eq!(restored["activeHull"]["id"], "meridian");
        assert_eq!(restored["revision"], 1);

        // 9. Remove meridian.json again and explicitly recover to keel v1.0.0.
        stand.data.remove_file("hulls/meridian.json").unwrap();
        let (st, recovered) = call_json(
            &stand.app,
            "POST",
            "/recover",
            Some(json!({
                "confirmHullId": "meridian",
                "targetHullId": "keel",
                "targetHullVersion": "1.0.0",
                "expectedRevision": 1
            })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(recovered["status"], "matched");
        assert_eq!(recovered["revision"], 2);
        assert_eq!(recovered["binding"]["hullId"], "keel");
        assert_eq!(recovered["binding"]["hullVersion"], "1.0.0");
        assert_eq!(recovered["activeHull"]["id"], "keel");
        assert_eq!(recovered["history"].as_array().unwrap().len(), 2);
        assert_eq!(recovered["history"][1]["kind"], "rebound-explicit");
    }
}
