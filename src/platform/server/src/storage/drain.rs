//! Counterpart of the Go test TestCloseFinishesActiveWriteAndRejectsLateOperations. Rust has no mmap or Close;
//! axum graceful_shutdown plays their part: it waits for the request being written and refuses new connections.
//! Production code is untouched, only Store::write_json_with_writer is used.

use super::Store;
use axum::{Router, extract::State, http::StatusCode, routing::get, routing::post};
use serde_json::{Value, json};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::oneshot;

type Gates = (oneshot::Sender<()>, mpsc::Receiver<()>);

#[derive(Clone)]
struct St {
    store: Store,
    gates: Arc<Mutex<Option<Gates>>>,
}

async fn write(State(s): State<St>) -> StatusCode {
    let taken = s.gates.lock().unwrap().take();
    let Some((entered, release)) = taken else {
        return StatusCode::CONFLICT;
    };
    let store = s.store.clone();
    let done = tokio::task::spawn_blocking(move || {
        let mut entered = Some(entered);
        store.write_json_with_writer(
            "turn.json",
            &json!({ "turn": "first last" }),
            move |tmp, target, data| {
                // The write has started, the result is not published yet (rename ahead).
                if let Some(e) = entered.take() {
                    let _ = e.send(());
                }
                release
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|_| io::Error::other("release timeout"))?;
                super::write_atomic(tmp, target, data)
            },
        )
    })
    .await;
    if matches!(done, Ok(Ok(()))) {
        StatusCode::OK
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .pool_max_idle_per_host(0)
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
}

#[tokio::test]
async fn shutdown_waits_for_active_write_rejects_new_and_data_survives_reopen() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir: PathBuf =
        std::env::temp_dir().join(format!("hornhoof-drain-{}-{nanos}", std::process::id()));
    let quota = 1 << 20;
    let store = Store::new(dir.clone(), quota);

    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let state = St {
        store: store.clone(),
        gates: Arc::new(Mutex::new(Some((entered_tx, release_rx)))),
    };
    let app = Router::new()
        .route("/write", post(write))
        .route("/ping", get(|| async { "pong" }))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let mut server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stop_rx.await;
            })
            .await
    });

    // Wait until the writer has really started.
    let active = {
        let url = format!("{base}/write");
        tokio::spawn(async move { client().post(url).send().await })
    };
    tokio::time::timeout(Duration::from_secs(5), entered_rx)
        .await
        .expect("writer did not start")
        .unwrap();

    // Shut down in the middle of the write.
    stop_tx.send(()).unwrap();

    let deadline = Instant::now() + Duration::from_secs(3);
    while client().get(format!("{base}/ping")).send().await.is_ok() {
        assert!(Instant::now() < deadline, "new connections still accepted");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Shutdown waits for the active request; the result is still unpublished.
    assert!(
        tokio::time::timeout(Duration::from_millis(200), &mut server)
            .await
            .is_err(),
        "server stopped before the active write finished"
    );
    assert!(store.read_json::<Value>("turn.json").unwrap().is_none());

    // Release the write: the request succeeds, then the server stops.
    release_tx.send(()).unwrap();
    let resp = tokio::time::timeout(Duration::from_secs(5), active)
        .await
        .expect("active request hung")
        .unwrap()
        .expect("active request failed");
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("shutdown hung")
        .unwrap()
        .unwrap();

    // A new Store reads what the finished request wrote.
    let reopened = Store::new(dir.clone(), quota);
    assert_eq!(
        reopened.read_json::<Value>("turn.json").unwrap(),
        Some(json!({ "turn": "first last" }))
    );
    let _ = std::fs::remove_dir_all(&dir);
}
