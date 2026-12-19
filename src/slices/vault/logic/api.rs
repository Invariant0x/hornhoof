use app_core::access::Access;
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Mutex;

const SLICE_ID: &str = "workspace/vault";
const FORMAT: u8 = 2;
const MAX_ENCODED: usize = 1_048_576;
static WRITE: Mutex<()> = Mutex::new(());

pub(super) fn router() -> Router {
    let store = Store::configured()
        .for_slice(SLICE_ID)
        .unwrap_or_else(|e| panic!("{e}"));
    routes(store)
}

fn routes(store: SliceStore) -> Router {
    Router::new()
        .route(
            "/",
            get(|| async {
                Json(json!({"storage":"ciphertext","scope":"account","version":FORMAT}))
            }),
        )
        .route("/blob", get(read).put(update))
        .layer(DefaultBodyLimit::max(MAX_ENCODED + 1024))
        .with_state(store)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    revision: u32,
    blob: String,
}

#[derive(Serialize)]
struct Snapshot {
    revision: u32,
    blob: Option<String>,
}

type Failure = (StatusCode, Json<Value>);
fn fail(status: StatusCode, reason: &str) -> Failure {
    (status, Json(json!({"error":reason})))
}

fn account(access: Option<Extension<Access>>, headers: &HeaderMap) -> Result<String, Failure> {
    let user = access
        .and_then(|Extension(a)| a.user)
        .filter(|u| !u.id.trim().is_empty())
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "sign_in"))?;
    // Prevent writing to a different account if another tab switched sessions.
    // The expected account is a precondition, never a file selector.
    if headers.get("x-vault-account").and_then(|h| h.to_str().ok()) != Some(user.id.as_str()) {
        return Err(fail(StatusCode::FORBIDDEN, "session_changed"));
    }
    Ok(format!(
        "vault/{:x}.json",
        Sha256::digest(user.id.as_bytes())
    ))
}

// Only the fixed envelope is understood by the server. The authentication
// tag, owner binding and actual records are verified exclusively by Web Crypto.
fn revision(blob: &str) -> Option<u32> {
    if blob.len() > MAX_ENCODED {
        return None;
    }
    let bytes = STANDARD.decode(blob).ok()?;
    // one version byte, four revision bytes, salt, IV, at least [], tag
    if bytes.len() < 1 + 4 + 16 + 12 + 2 + 16 || bytes[0] != FORMAT {
        return None;
    }
    let rev = u32::from_be_bytes(bytes[1..5].try_into().ok()?);
    (rev > 0).then_some(rev)
}
fn unavailable() -> Failure {
    fail(StatusCode::INTERNAL_SERVER_ERROR, "storage_unavailable")
}
fn snapshot(store: &SliceStore, path: &str) -> Result<Snapshot, Failure> {
    let blob = store.read_json::<String>(path).map_err(|_| unavailable())?;
    let current = match &blob {
        Some(cipher) => revision(cipher).ok_or_else(unavailable)?,
        None => 0,
    };
    Ok(Snapshot {
        revision: current,
        blob,
    })
}

async fn read(
    State(store): State<SliceStore>,
    auth: Option<Extension<Access>>,
    headers: HeaderMap,
) -> Result<Json<Snapshot>, Failure> {
    let path = account(auth, &headers)?;
    tokio::task::spawn_blocking(move || snapshot(&store, &path).map(Json))
        .await
        .map_err(|_| unavailable())?
}

async fn update(
    State(store): State<SliceStore>,
    auth: Option<Extension<Access>>,
    headers: HeaderMap,
    body: Result<Json<Update>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let path = account(auth, &headers)?;
    let Json(request) = body.map_err(|error| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            fail(StatusCode::PAYLOAD_TOO_LARGE, "too_large")
        } else {
            fail(StatusCode::UNPROCESSABLE_ENTITY, "invalid_update")
        }
    })?;
    let next = request
        .revision
        .checked_add(1)
        .filter(|expected| revision(&request.blob) == Some(*expected))
        .ok_or_else(|| fail(StatusCode::UNPROCESSABLE_ENTITY, "invalid_envelope"))?;
    tokio::task::spawn_blocking(move || {
        let _guard = WRITE.lock().map_err(|_| unavailable())?;
        let current = snapshot(&store, &path)?;
        if current.revision != request.revision {
            return Err(fail(StatusCode::CONFLICT, "revision_changed"));
        }
        store
            .write_json(&path, &request.blob)
            .map_err(|e| match e {
                StoreError::Quota => fail(StatusCode::INSUFFICIENT_STORAGE, "storage_full"),
                StoreError::OwnershipDenied(_) | StoreError::Io(_) => unavailable(),
            })?;
        Ok(Json(json!({"revision":next})))
    })
    .await
    .map_err(|_| unavailable())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::access::Principal;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use std::sync::Arc;
    use tower::ServiceExt;

    fn request(actor: &str, expected: &str, body: Option<Value>) -> Request<Body> {
        let mut req = Request::builder()
            .uri("/blob")
            .header("x-vault-account", expected);
        if !actor.is_empty() {
            req = req.extension(Access {
                user: Some(Principal {
                    id: actor.into(),
                    name: String::new(),
                    email: String::new(),
                    owner: false,
                }),
                external: true,
                begin: Arc::new(|_| None),
                end: Arc::new(String::new),
            });
        }
        match body {
            None => req.body(Body::empty()).unwrap(),
            Some(value) => req
                .method("PUT")
                .header("content-type", "application/json")
                .body(Body::from(value.to_string()))
                .unwrap(),
        }
    }
    fn envelope(rev: u32, fill: u8) -> String {
        let mut bytes = vec![fill; 60];
        bytes[0] = FORMAT;
        bytes[1..5].copy_from_slice(&rev.to_be_bytes());
        STANDARD.encode(bytes)
    }
    #[tokio::test]
    async fn accounts_are_isolated_and_only_one_concurrent_writer_wins() {
        let dir = std::env::temp_dir().join(format!(
            "hornhoof-vault-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let router = routes(Store::new(dir.clone(), 2_000_000).for_slice(SLICE_ID).unwrap());
        for (name, expected, status) in [("", "a", 401), ("a", "b", 403)] {
            let res = router
                .clone()
                .oneshot(request(name, expected, None))
                .await
                .unwrap();
            assert_eq!(res.status(), status);
        }
        let bad = json!({"revision":0,"blob":"plain text"});
        assert_eq!(
            router
                .clone()
                .oneshot(request("a", "a", Some(bad)))
                .await
                .unwrap()
                .status(),
            422
        );
        let write = |fill| {
            router.clone().oneshot(request(
                "a",
                "a",
                Some(json!({"revision":0,"blob":envelope(1,fill)})),
            ))
        };
        let (a, b) = tokio::join!(write(7), write(8));
        let mut results = [a.unwrap().status().as_u16(), b.unwrap().status().as_u16()];
        results.sort();
        assert_eq!(results, [200, 409]);
        for (name, rev) in [("a", 1), ("b", 0)] {
            let res = router
                .clone()
                .oneshot(request(name, name, None))
                .await
                .unwrap();
            let bytes = to_bytes(res.into_body(), 4096).await.unwrap();
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(value["revision"], rev);
            assert_eq!(value["blob"].is_null(), rev == 0);
        }
        let other = json!({"revision":1,"blob":envelope(2,9),"login":"unexpected"});
        assert_eq!(
            router
                .clone()
                .oneshot(request("a", "a", Some(other)))
                .await
                .unwrap()
                .status(),
            422
        );
        assert!(!dir.join("state/project.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
