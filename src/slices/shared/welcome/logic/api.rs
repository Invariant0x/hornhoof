use std::{
    io::{self, ErrorKind},
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use app_platform::storage::{SliceStore, Store, StoreError};

const SLICE_ID: &str = "shared/welcome";
const SHIP_PATH: &str = "state/welcome.json";
const INCOMPATIBLE: &str = "incompatible";
#[cfg(test)]
const DEFAULT_QUOTA: u64 = 20 * 1024 * 1024 * 1024;

/// Legacy saves {name, capital, officer_line} deserialize fine: unknown fields are ignored.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Ship {
    pub name: String,
}

type Shared = Arc<Mutex<SliceStore>>;
type Failure = (StatusCode, String);

pub(super) fn router() -> Router {
    let store = Store::configured()
        .for_slice(SLICE_ID)
        .unwrap_or_else(|e| panic!("{e}"));
    routes(store)
}

fn routes(store: SliceStore) -> Router {
    Router::new()
        .route("/", get(status))
        .route("/ship", post(create_ship))
        .with_state(Arc::new(Mutex::new(store)))
}

fn internal() -> Failure {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Бортовое хранилище недоступно".to_string(),
    )
}

/// The one decision about a failed read: a file that is not a ship record (damaged or of another format)
/// is refused as incompatible, for GET and for POST alike; any other failure is the store's.
fn unreadable(error: &io::Error) -> Failure {
    if error.kind() == ErrorKind::InvalidData {
        (StatusCode::CONFLICT, INCOMPATIBLE.to_string())
    } else {
        internal()
    }
}

fn fail((code, message): Failure) -> Response {
    let body = if message == INCOMPATIBLE {
        json!({ "status": INCOMPATIBLE })
    } else {
        json!({ "error": message })
    };
    (code, Json(body)).into_response()
}

fn status_body(store: &Mutex<SliceStore>) -> Result<Value, Failure> {
    let saved = store
        .lock()
        .map_err(|_| internal())?
        .read_json::<Ship>(SHIP_PATH);
    match saved.map_err(|e| unreadable(&e))? {
        Some(ship) => Ok(json!({ "status": "ready", "ship": { "name": ship.name } })),
        None => Ok(json!({ "status": "new" })),
    }
}

async fn status(State(store): State<Shared>) -> Response {
    match status_body(&store) {
        Ok(body) => Json(body).into_response(),
        Err(e) => fail(e),
    }
}

async fn create_ship(
    State(store): State<Shared>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = body else {
        return fail((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Ожидается JSON вида {name}".to_string(),
        ));
    };
    match save_ship(&store, &body) {
        Ok(ship) => (StatusCode::CREATED, Json(ship)).into_response(),
        Err(e) => fail(e),
    }
}

fn validate(body: &Value) -> Result<String, Failure> {
    let bad = |m: &str| (StatusCode::UNPROCESSABLE_ENTITY, m.to_string());
    let obj = body
        .as_object()
        .ok_or_else(|| bad("Ожидается JSON вида {name}"))?;
    if obj.keys().any(|k| k != "name") {
        return Err(bad("Допустимо только поле name — название корабля"));
    }
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .ok_or_else(|| bad("Укажите название корабля"))?;
    if !(2..=32).contains(&name.chars().count()) {
        return Err(bad("Название корабля: от 2 до 32 символов"));
    }
    let allowed = name
        .chars()
        .all(|c| c.is_alphanumeric() || c == ' ' || c == '-');
    if !allowed || !name.chars().any(char::is_alphanumeric) {
        return Err(bad(
            "Название: буквы, цифры, пробел и дефис, хотя бы одна буква или цифра",
        ));
    }
    Ok(name.to_string())
}

fn save_ship(store: &Mutex<SliceStore>, body: &Value) -> Result<Ship, Failure> {
    let name = validate(body)?;
    #[allow(unused_mut)]
    let mut store = store.lock().map_err(|_| internal())?;
    if store
        .read_json::<Ship>(SHIP_PATH)
        .map_err(|e| unreadable(&e))?
        .is_some()
    {
        return Err((
            StatusCode::CONFLICT,
            "Корабль уже зарегистрирован".to_string(),
        ));
    }
    let ship = Ship { name };
    match store.write_json(SHIP_PATH, &ship) {
        Ok(()) => Ok(ship),
        Err(StoreError::Quota) => Err((
            StatusCode::INSUFFICIENT_STORAGE,
            "Трюм данных переполнен: квота исчерпана".to_string(),
        )),
        Err(_) => Err(internal()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use std::{env, path::PathBuf};
    use std::{
        sync::atomic::{AtomicU32, Ordering},
        thread,
    };
    use tower::ServiceExt;

    fn temp_store(quota: u64) -> (SliceStore, PathBuf) {
        super::super::ensure_catalog();
        static N: AtomicU32 = AtomicU32::new(0);
        let id = N.fetch_add(1, Ordering::SeqCst);
        let dir = env::temp_dir().join(format!("welcome-test-{}-{}", std::process::id(), id));
        let _ = std::fs::remove_dir_all(&dir);
        (
            Store::new(dir.clone(), quota).for_slice(SLICE_ID).unwrap(),
            dir,
        )
    }

    #[test]
    fn validation_rules() {
        assert_eq!(
            validate(&json!({"name": "  Звезда-7 "})).unwrap(),
            "Звезда-7"
        );
        assert_eq!(validate(&json!({"name": "Киль"})).unwrap(), "Киль");
        for bad in [
            json!({"name": "К"}),
            json!({"name": "Кит!"}),
            json!({"name": "--"}),
            json!({"name": "   "}),
            json!({"name": "a".repeat(33)}),
            json!({"name": 5}),
            json!({"name": "Кит", "capital": 5}),
            json!({}),
            json!("Кит"),
        ] {
            assert_eq!(
                validate(&bad).unwrap_err().0,
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
    }

    #[test]
    fn saves_once_then_conflicts() {
        let (store, dir) = temp_store(DEFAULT_QUOTA);
        let store = Mutex::new(store);
        assert_eq!(status_body(&store).unwrap(), json!({"status": "new"}));
        let ship = save_ship(&store, &json!({"name": " Киль "})).unwrap();
        assert_eq!(
            ship,
            Ship {
                name: "Киль".to_string()
            }
        );
        assert_eq!(
            store.lock().unwrap().read_json::<Value>(SHIP_PATH).unwrap(),
            Some(json!({"name": "Киль"}))
        );
        assert_eq!(
            status_body(&store).unwrap(),
            json!({"status": "ready", "ship": {"name": "Киль"}})
        );
        assert_eq!(
            save_ship(&store, &json!({"name": "Другой"})).unwrap_err().0,
            StatusCode::CONFLICT
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn legacy_save_is_read_by_name_and_untouched() {
        let (store, dir) = temp_store(DEFAULT_QUOTA);
        let legacy = json!({"name": "Старый", "capital": 10000, "officer_line": "Мира: «…»"});
        #[allow(unused_mut)]
        let mut raw = store;
        raw.write_json(SHIP_PATH, &legacy).unwrap();
        let store = Mutex::new(raw);
        assert_eq!(
            status_body(&store).unwrap(),
            json!({"status": "ready", "ship": {"name": "Старый"}})
        );
        assert_eq!(
            save_ship(&store, &json!({"name": "Новый"})).unwrap_err().0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            store.lock().unwrap().read_json::<Value>(SHIP_PATH).unwrap(),
            Some(legacy)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn concurrent_repeated_requests_save_one() {
        let (store, dir) = temp_store(DEFAULT_QUOTA);
        let store: Shared = Arc::new(Mutex::new(store));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let s = Arc::clone(&store);
                thread::spawn(move || save_ship(&s, &json!({"name": "Киль"})))
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert!(
            results
                .iter()
                .filter_map(|r| r.as_ref().err())
                .all(|e| e.0 == StatusCode::CONFLICT)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn quota_exhaustion_is_507() {
        let (store, dir) = temp_store(1);
        let err = save_ship(&Mutex::new(store), &json!({"name": "Киль"})).unwrap_err();
        assert_eq!(err.0, StatusCode::INSUFFICIENT_STORAGE);
        let _ = std::fs::remove_dir_all(dir);
    }

    async fn call(
        router: &Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let request = Request::builder().method(method).uri(uri);
        let (request, payload) = match body {
            Some(value) => (
                request.header("content-type", "application/json"),
                Body::from(value.to_string()),
            ),
            None => (request, Body::empty()),
        };
        let response = router
            .clone()
            .oneshot(request.body(payload).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn a_restart_over_the_same_directory_answers_ready_and_conflicts() {
        let (store, dir) = temp_store(DEFAULT_QUOTA);
        let router = routes(store);
        let (created, _) = call(&router, "POST", "/ship", Some(json!({"name": "Киль"}))).await;
        assert_eq!(created, StatusCode::CREATED);
        drop(router);
        let restarted = routes(
            Store::new(dir.clone(), DEFAULT_QUOTA)
                .for_slice(SLICE_ID)
                .unwrap(),
        );
        let (status, body) = call(&restarted, "GET", "/", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({"status": "ready", "ship": {"name": "Киль"}}));
        let (again, _) = call(&restarted, "POST", "/ship", Some(json!({"name": "Другой"}))).await;
        assert_eq!(again, StatusCode::CONFLICT);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_damaged_save_is_answered_as_incompatible_and_is_never_overwritten() {
        let damaged: [&[u8]; 3] = [br#"{"name":5}"#, b"this is not json", b"{\"name\":"];
        for bytes in damaged {
            let (store, dir) = temp_store(DEFAULT_QUOTA);
            let file = dir.join(SHIP_PATH);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, bytes).unwrap();
            let router = routes(store);
            let (status, body) = call(&router, "GET", "/", None).await;
            let shown = String::from_utf8_lossy(bytes);
            assert!(status.as_u16() < 500, "{shown}: GET answered {status}");
            assert_eq!(body["status"], "incompatible", "{shown}: {body}");
            let (posted, answer) =
                call(&router, "POST", "/ship", Some(json!({"name": "Новый"}))).await;
            assert_eq!(posted, StatusCode::CONFLICT, "{shown}");
            assert_eq!(answer, body, "{shown}: POST and GET answer the same");
            assert_eq!(
                std::fs::read(&file).unwrap(),
                bytes,
                "{shown}: the file changed"
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
