//! The module against a stand-in for the program: a socket that answers as protocol 1 does.
use super::*;
use axum::{
    Router,
    body::Bytes,
    http::{Method as Asked, StatusCode as Told, Uri},
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{
        Arc, Mutex as Held,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
};
use tokio::net::UnixListener;

type Log = Arc<Held<Vec<(String, String)>>>;

/// A folder with a path short enough for a socket, gone with the test.
struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let at = std::env::temp_dir().join(format!("ac-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&at);
        fs::create_dir_all(&at).unwrap();
        Self(at)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stand_in(folder: &Path) -> Log {
    let log = Log::default();
    let kept = log.clone();
    let asked_ready = Arc::new(AtomicUsize::new(0));
    let answer = move |method: Asked, uri: Uri, sent: Bytes| {
        let asked_ready = asked_ready.clone();
        let sent = String::from_utf8_lossy(&sent).into_owned();
        kept.lock().unwrap().push((format!("{method} {uri}"), sent));
        async move {
            let turn = r#"{"id":"a.1","state":"cut","n":7,"why":"limit","tries":2,"later":1}"#;
            match uri.path() {
                // As the program that is coming up: not ready at first, and long in saying what it has.
                "/ready" if asked_ready.fetch_add(1, SeqCst) == 0 => {
                    (Told::SERVICE_UNAVAILABLE, String::new())
                }
                "/v1/hello" => std::future::pending().await,
                "/v1/turns/a.1" => (Told::OK, turn.to_owned()),
                "/v1/turns/none" => (Told::NOT_FOUND, String::new()),
                "/v1/turns/taken" => (
                    Told::CONFLICT,
                    r#"{"refused":"another_request","why":"other words"}"#.to_owned(),
                ),
                "/v1/events" => (
                    Told::OK,
                    r#"{"n":9,"turns":[{"n":9,"turn":"a.1","state":"answered"}]}"#.to_owned(),
                ),
                _ => (Told::OK, "{}".to_owned()),
            }
        }
    };
    let socket = UnixListener::bind(folder.join("socket")).unwrap();
    let app = Router::new().fallback(answer);
    tokio::spawn(async move { axum::serve(socket, app).await });
    log
}

fn module(folder: &Folder, program: &str) -> Aicore {
    Aicore::new(program.into(), folder.0.clone()).unwrap()
}

#[tokio::test]
async fn requests_go_to_the_socket_as_the_protocol_says() {
    let folder = Folder::new("requests");
    let log = stand_in(&folder.0);
    let core = module(&folder, "/nonexistent");
    let declared = json!({ "console": "claude_code" });
    core.put_agent("anna:work", &declared).await.unwrap();
    core.floors("anna", &json!({ "life": 1 })).await.unwrap();
    let turn = core.put_turn("a.1", &json!({ "message": "hi" })).await;
    let turn = turn.unwrap();
    assert_eq!((turn.state, turn.n, turn.tries), (State::Cut, 7, 2));
    assert_eq!(turn.why.as_deref(), Some("limit"));
    assert!(core.turn("a.1").await.unwrap().is_some());
    assert!(core.turn("none").await.unwrap().is_none());
    core.again("a.1", None).await.unwrap();
    core.again("a.1", Some("cut off")).await.unwrap();
    core.stop("a.1").await.unwrap();
    let asked: Vec<_> = log.lock().unwrap().clone();
    let asked: Vec<_> = asked
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_eq!(
        asked,
        [
            ("PUT /v1/agents/anna:work", r#"{"console":"claude_code"}"#),
            ("PUT /v1/agents/anna/floors", r#"{"life":1}"#),
            ("PUT /v1/turns/a.1", r#"{"message":"hi"}"#),
            ("GET /v1/turns/a.1", ""),
            ("GET /v1/turns/none", ""),
            ("POST /v1/turns/a.1/again", "{}"),
            ("POST /v1/turns/a.1/again", r#"{"note":"cut off"}"#),
            ("POST /v1/turns/a.1/stop", ""),
        ]
    );
}

#[tokio::test]
async fn a_refusal_is_told_as_one() {
    let folder = Folder::new("refusal");
    stand_in(&folder.0);
    let told = module(&folder, "/nonexistent")
        .put_turn("taken", &json!({}))
        .await;
    assert!(
        matches!(&told, Err(Error::Refused { refused, why })
            if refused == "another_request" && why == "other words"),
        "{told:?}"
    );
}

#[tokio::test]
async fn what_changed_is_asked_by_a_plain_request() {
    let folder = Folder::new("events");
    let log = stand_in(&folder.0);
    let news = module(&folder, "/nonexistent").events(7).await.unwrap();
    assert_eq!((news.n, news.turns.len()), (9, 1));
    assert_eq!(news.turns[0].turn, "a.1");
    assert_eq!(log.lock().unwrap()[0].0, "GET /v1/events?after=7&wait=0");
}

#[tokio::test]
async fn another_computer_is_asked_in_the_same_words() {
    let there = Aicore::elsewhere(std::sync::Arc::new(|asked| {
        (asked["path"] == "turns/a.1")
            .then(|| json!({ "status": 200, "body": { "state": "asked", "n": 3 } }))
    }))
    .unwrap();
    assert_eq!(there.turn("a.1").await.unwrap().unwrap().n, 3);
    // A computer that does not answer has not said it knows no such turn.
    let told = there.turn("gone").await;
    assert!(matches!(told, Err(Error::Unreached(_))), "{told:?}");
}

/// A program that notes each start and what it was handed, then does `then`.
fn program(folder: &Folder, then: &str) -> String {
    let at = folder.0.join("program");
    let script = format!("#!/bin/sh\nenv >> \"$AICORE_FOLDER/starts\"\n{then}\n");
    fs::write(&at, script).unwrap();
    fs::set_permissions(&at, fs::Permissions::from_mode(0o700)).unwrap();
    at.to_string_lossy().into_owned()
}

fn starts(folder: &Folder) -> usize {
    let noted = fs::read_to_string(folder.0.join("starts")).unwrap_or_default();
    noted.matches("AICORE_FOLDER=").count()
}

#[tokio::test]
async fn the_program_is_started_once_when_first_asked_and_ended_by_the_ship() {
    let folder = Folder::new("start");
    let core = Arc::new(module(&folder, &program(&folder, "exec sleep 60")));
    assert_eq!(starts(&folder), 0);
    let asking = |core: Arc<Aicore>| async move { core.stop("a.1").await };
    let both = [core.clone(), core.clone()].map(|core| tokio::spawn(asking(core)));
    while starts(&folder) == 0 {
        tokio::time::sleep(COMING_UP).await;
    }
    let log = stand_in(&folder.0);
    for asked in both {
        asked.await.unwrap().unwrap();
    }
    assert_eq!(starts(&folder), 1);
    // Not ready is not up: asked again until it is.
    let ready = |(asked, _): &&(String, String)| asked.ends_with("/ready");
    assert!(log.lock().unwrap().iter().filter(ready).count() >= 2);
    core.end().await;
}

#[tokio::test]
async fn a_program_that_ends_as_it_starts_is_started_again_only_when_asked_again() {
    let folder = Folder::new("ends");
    let core = module(&folder, &program(&folder, "exit 1"));
    for asked in 1..=2 {
        let told = core.stop("a.1").await;
        assert!(matches!(told, Err(Error::Unreached(_))), "{told:?}");
        assert_eq!(starts(&folder), asked);
    }
}

#[tokio::test]
async fn a_program_that_does_not_answer_is_ended_after_its_time() {
    let folder = Folder::new("hangs");
    let core = module(&folder, &program(&folder, "exec sleep 60"));
    for asked in 1..=2 {
        let told = core.stop("a.1").await;
        assert!(matches!(told, Err(Error::Unreached(_))), "{told:?}");
        assert_eq!(starts(&folder), asked);
    }
}
