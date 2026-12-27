//! F69 P3: a chat of an agent's line on a fleet machine. The model is the machine's own relay (`runtime`), the
//! line is OpenCode in an empty private folder of its own, and nothing of this installation's profiles, crew,
//! charges or turn state is read or held for it.
use super::*;
use std::sync::{
    Mutex as StdMutex,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

const TOKEN: &str = "fleet-token-0123456789";

/// A request the relay got: its address, the header with the key and its body.
type Noted = (String, Option<(String, String)>, Value);

fn asked(endpoint: &str) -> Value {
    json!({
        "runtime": {
            "endpoint": endpoint, "token": TOKEN, "kind": "api",
            "protocol": "openai", "model": "fleet-model",
        },
        "agentId": "mira",
        "message": "hello fleet",
    })
}

#[tokio::test]
async fn a_chat_goes_to_the_relay_named_in_the_request_and_reads_nothing_of_this_installation() {
    if own_process("HORNHOOF_FLEET_CHAT").is_none() {
        return;
    }
    let seen: Arc<StdMutex<Vec<Noted>>> = Arc::default();
    let noted = seen.clone();
    let mock: runtime::gateway::MockHandler = Arc::new(move |req| {
        let noted = noted.clone();
        Box::pin(async move {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            noted.lock().unwrap().push((req.url, req.auth_header, body));
            Some(runtime::gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": "answered by the fleet relay"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let crew_reads = Arc::new(AtomicUsize::new(0));
    let counted = crew_reads.clone();
    let app: Shared = Arc::new(Bridge {
        fleet: runtime::fleet_chat::Sessions::with_test_mock(mock),
        crew: mirror::Crew(Arc::new(move || {
            counted.fetch_add(1, SeqCst);
            None
        })),
        ..Bridge::default()
    });
    // What a turn here waits for is held for good: a chat that waited for it would be refused as busy.
    let _held = app.removal.write().await;

    // Not a loopback point, or not a delegated caller: refused, nothing started, no folder made.
    for endpoint in [
        "http://localhost:4711",
        "http://10.0.0.5:4711",
        "https://127.0.0.1:4711",
        "http://user:secret@127.0.0.1:4711",
        "http://127.0.0.1:4711/v1",
    ] {
        let res = fleet_chat(&app, true, asked(endpoint)).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{endpoint}");
    }
    let res = fleet_chat(&app, false, asked("http://127.0.0.1:4711")).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(app.fleet.folders_for_test(), 0);
    assert!(seen.lock().unwrap().is_empty());

    // The relay of this machine: the line's request goes to its address, with its token, for its model.
    let answer = decoded(fleet_chat(&app, true, asked("http://127.0.0.1:4711")).await).await;
    assert_eq!(answer["reply"], "answered by the fleet relay", "{answer}");
    {
        let seen = seen.lock().unwrap();
        assert!(!seen.is_empty());
        for (url, auth, body) in seen.iter() {
            assert_eq!(url, "http://127.0.0.1:4711/chat/completions");
            assert_eq!(
                auth.as_ref().map(|(_, v)| v.as_str()),
                Some(format!("Bearer {TOKEN}").as_str())
            );
            assert_eq!(body["model"], "fleet-model", "{body}");
        }
        assert!(
            seen.iter()
                .any(|(_, _, body)| body.to_string().contains("hello fleet")),
            "{seen:?}"
        );
    }
    assert!(!answer.to_string().contains(TOKEN));
    assert_eq!(app.fleet.folders_for_test(), 0);

    // The crew was never read, and the profile state (held above) never waited for.
    assert_eq!(crew_reads.load(SeqCst), 0);
}

/// F69: a fleet machine's line gets no files. A letter that ends with a file line is refused before the line and
/// the model (409 `attachments_unsupported`, the words of a task's line). A file in the history, or a file line
/// that does not end the letter, is text like any other and the turn goes on.
#[tokio::test]
async fn a_letter_with_a_file_is_refused_before_the_fleet_line_and_only_the_letter_is_looked_at() {
    if own_process("HORNHOOF_FLEET_FILES").is_none() {
        return;
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let mock: runtime::gateway::MockHandler = Arc::new(move |_| {
        let counted = counted.clone();
        Box::pin(async move {
            counted.fetch_add(1, SeqCst);
            Some(runtime::gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": "done"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let app: Shared = Arc::new(Bridge {
        fleet: runtime::fleet_chat::Sessions::with_test_mock(mock),
        ..Bridge::default()
    });
    let _held = app.removal.write().await;
    let file = format!("[[hh-file:{}:12:text/plain:notes.txt]]", "a".repeat(32));

    let mut letter = asked("http://127.0.0.1:4711");
    letter["message"] = json!(format!("Посмотри файл\n{file}"));
    let (status, body) = status_and_body(fleet_chat(&app, true, letter).await).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body,
        json!({"error": chat::ATTACHMENTS_UNSUPPORTED, "reason": "attachments_unsupported"})
    );
    assert_eq!(calls.load(SeqCst), 0);
    assert_eq!(app.fleet.folders_for_test(), 0);

    let mut older = asked("http://127.0.0.1:4711");
    older["history"] = json!([{"role": "user", "text": format!("Раньше был файл\n{file}")}]);
    let mut quoted = asked("http://127.0.0.1:4711");
    quoted["message"] = json!(format!("{file}\nчто это за строка?"));
    for request in [older, quoted] {
        let answer = decoded(fleet_chat(&app, true, request).await).await;
        assert_eq!(answer["reply"], "done", "{answer}");
    }
    assert!(calls.load(SeqCst) >= 2);
}

fn unasked(
    _: &app_core::access::Principal,
    op: &str,
    _: Value,
) -> Result<Value, app_platform::operations::OperationError> {
    panic!("a fleet chat asked task-copies for {op}")
}

fn unlent(
    _: &app_core::access::Principal,
    op: &str,
    _: Value,
) -> Result<super::super::super::Lent, app_platform::operations::OperationError> {
    panic!("a fleet chat asked task-copies to lend for {op}")
}

/// An installation whose fleet line is answered by a model that counts its calls, and whose task-copies must not
/// be asked for anything.
fn counted() -> (Shared, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let mock: runtime::gateway::MockHandler = Arc::new(move |_| {
        let count = count.clone();
        Box::pin(async move {
            count.fetch_add(1, SeqCst);
            Some(runtime::gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": "done"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let app = Arc::new(Bridge {
        fleet: runtime::fleet_chat::Sessions::with_test_mock(mock),
        copies: task_copy::Copies {
            path_of: unasked,
            open: unlent,
            call: unasked,
        },
        ..Bridge::default()
    });
    (app, calls)
}

async fn status_and_body(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), MAX_BODY)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A turn of the session `s-1` on task `t7`.
fn in_session(session: &str) -> Value {
    let mut request = asked("http://127.0.0.1:4711");
    request["runtime"]["session"] = json!(session);
    request["taskId"] = json!("t7");
    request
}

/// F69 135: nothing opens a task's session on a fleet machine yet, so a point that names one has no copy for its
/// line to work in: 409 `no_copy`, with a task or without, before the line and the model, and task-copies is not
/// asked. A session that is no name stays 400. The same conversation with no session goes on.
#[tokio::test]
async fn a_chat_with_a_session_is_refused_before_the_line_and_the_model() {
    if own_process("HORNHOOF_FLEET_SESSION").is_none() {
        return;
    }
    let (app, calls) = counted();
    let _held = app.removal.write().await;
    for name in ["", "a b", "a/b"] {
        let res = fleet_chat(&app, true, in_session(name)).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{name:?}");
    }
    let mut taskless = in_session("s-1");
    taskless.as_object_mut().unwrap().remove("taskId");
    for request in [in_session("s-1"), taskless] {
        let (status, body) = status_and_body(fleet_chat(&app, true, request).await).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["reason"], "no_copy", "{body}");
        assert!(body["error"].is_string(), "{body}");
        assert!(body.get("reply").is_none(), "{body}");
    }
    assert_eq!(calls.load(SeqCst), 0);
    assert_eq!(app.fleet.folders_for_test(), 0);

    let answer = decoded(fleet_chat(&app, true, asked("http://127.0.0.1:4711")).await).await;
    assert_eq!(answer["reply"], "done", "{answer}");
    assert_eq!(app.fleet.folders_for_test(), 0);
}

/// A machine's chat through the platform's port, as `shared/machines` calls it.
async fn over_the_port(app: &Shared, request: Value) -> Result<StatusCode, StatusCode> {
    use app_platform::ports::{Caller, Port};
    let port = Port::new(Router::new().nest("/api/shared/providers", routes(app.clone())));
    port.call(
        "shared/providers",
        axum::http::Method::POST,
        "chat",
        Caller::Delegated,
        Some(request),
    )
    .await
    .map(|(status, _)| status)
}

/// F69: the server puts a file's text and the point into a machine's request, so it may be larger than the
/// screen's. It is read (`FLEET_BODY`) by the port and by the route, and the letter reaches the model whole with
/// its history.
#[tokio::test]
async fn a_machines_request_larger_than_a_chats_is_read_and_its_letter_reaches_the_model_whole() {
    if own_process("HORNHOOF_FLEET_BODY").is_none() {
        return;
    }
    super::super::super::ensure_catalog();
    let seen: Arc<StdMutex<Vec<String>>> = Arc::default();
    let noted = seen.clone();
    let mock: runtime::gateway::MockHandler = Arc::new(move |req| {
        let noted = noted.clone();
        Box::pin(async move {
            noted
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&req.body).into_owned());
            Some(runtime::gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": "read"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let app: Shared = Arc::new(Bridge {
        fleet: runtime::fleet_chat::Sessions::with_test_mock(mock),
        ..Bridge::default()
    });
    let message = "я".repeat(20_000);
    let mut request = asked("http://127.0.0.1:4711");
    request["message"] = json!(message);
    request["history"] = json!(
        [
            ("user", "а"),
            ("assistant", "б"),
            ("user", "в"),
            ("assistant", "г")
        ]
        .map(|(role, letter)| json!({"role": role, "text": letter.repeat(5_000)}))
    );
    assert_eq!(over_the_port(&app, request).await, Ok(StatusCode::OK));
    {
        let seen = seen.lock().unwrap();
        let turn = seen
            .iter()
            .find(|body| body.contains(&message))
            .expect("the letter, whole");
        assert!(turn.contains(&"г".repeat(5_000)));
        assert!(turn.contains(&"а".repeat(5_000)));
    }

    let mut huge = asked("http://127.0.0.1:4711");
    huge["pad"] = json!("x".repeat(FLEET_BODY));
    assert_eq!(
        over_the_port(&app, huge.clone()).await,
        Err(StatusCode::PAYLOAD_TOO_LARGE)
    );
    let route = |delegated: bool, request: &Value| {
        chat_route(
            State(app.clone()),
            delegated.then_some(axum::Extension(app_core::access::Delegated)),
            Body::from(request.to_string()),
        )
    };
    assert_eq!(
        route(true, &huge).await.status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    // A chat that is not a machine's keeps the limit it had.
    let ordinary = json!({"message": "hi", "pad": "x".repeat(MAX_BODY)});
    assert_eq!(
        route(false, &ordinary).await.status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
}

// ---- a session and its folder end with the turn --------------------------------------------------

/// An installation whose fleet lines are answered by a relay that says when a request came and, while `gate` is
/// open, holds its answer back.
fn held_back() -> (
    Shared,
    Arc<tokio::sync::Notify>,
    Arc<tokio::sync::Semaphore>,
) {
    let entered = Arc::new(tokio::sync::Notify::new());
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let (came, held) = (entered.clone(), gate.clone());
    let mock: runtime::gateway::MockHandler = Arc::new(move |_| {
        let (came, held) = (came.clone(), held.clone());
        Box::pin(async move {
            came.notify_one();
            // A closed gate holds nothing: the wait ends at once.
            let _ = held.acquire().await;
            Some(runtime::gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": "done"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let app = Arc::new(Bridge {
        fleet: runtime::fleet_chat::Sessions::with_test_mock(mock),
        ..Bridge::default()
    });
    (app, entered, gate)
}

async fn turn(app: &Shared) -> StatusCode {
    fleet_chat(app, true, asked("http://127.0.0.1:4711"))
        .await
        .status()
}

/// Folders an earlier process left.
fn leftovers(count: usize) {
    let private = super::super::super::resources().dir("private").unwrap();
    for one in 0..count {
        private
            .create_dir_all(format!("fleet/p{one:020}/private"), 0o700)
            .unwrap();
    }
}

#[tokio::test]
async fn the_leftovers_of_an_earlier_process_go_without_a_turn() {
    if own_process("HORNHOOF_FLEET_LEFTOVERS").is_none() {
        return;
    }
    let (app, ..) = held_back();
    leftovers(2);
    assert_eq!(app.fleet.folders_for_test(), 2);
    app.fleet.tidy();
    assert_eq!(app.fleet.folders_for_test(), 0);
}

/// The relay and its token are one turn's: no later turn could use the session, so it does not stay. An update
/// waits for the turn as for any other.
#[tokio::test]
async fn a_fleet_session_ends_with_its_turn_and_the_turn_is_counted() {
    if own_process("HORNHOOF_FLEET_RUNNING").is_none() {
        return;
    }
    let (app, entered, gate) = held_back();
    let (status, ()) = tokio::join!(turn(&app), async {
        entered.notified().await;
        app.fleet.tidy();
        assert_eq!(app.fleet.folders_for_test(), 1, "a turn is running");
        assert_eq!(app_platform::activity::running(), 1);
        gate.close();
    });
    assert_eq!(status, StatusCode::OK);
    assert_eq!(app.fleet.folders_for_test(), 0);
    assert_eq!(app_platform::activity::running(), 0);
}

/// The order is broken off: the turn goes, and its session with it.
#[tokio::test]
async fn a_fleet_turn_broken_off_leaves_no_session() {
    if own_process("HORNHOOF_FLEET_BROKEN_OFF").is_none() {
        return;
    }
    let (app, entered, _gate) = held_back();
    tokio::select! {
        _ = turn(&app) => panic!("the relay holds its answer back"),
        _ = entered.notified() => {}
    }
    assert_eq!(app.fleet.folders_for_test(), 0);
}

/// The first sweep and a new session at once: the session's folder is not a leftover.
#[tokio::test]
async fn a_session_opened_during_the_first_sweep_keeps_its_folder() {
    if own_process("HORNHOOF_FLEET_SWEEP_RACE").is_none() {
        return;
    }
    let (app, _, gate) = held_back();
    gate.close();
    leftovers(300);
    let other = app.clone();
    let sweep = std::thread::spawn(move || other.fleet.tidy());
    assert_eq!(turn(&app).await, StatusCode::OK);
    sweep.join().unwrap();
    assert_eq!(app.fleet.folders_for_test(), 0);
}

/// A folder that cannot be removed goes at a later pass. While it stays it is one line of the log, not one a pass;
/// after it went, a new failure is told again.
#[tokio::test]
async fn a_folder_that_cannot_be_removed_goes_later_and_is_told_of_once() {
    if own_process("HORNHOOF_FLEET_JAMMED").is_none() {
        return;
    }
    let (app, _, gate) = held_back();
    gate.close();
    for told in 1..=2 {
        app.fleet.jam_for_test(true);
        assert_eq!(turn(&app).await, StatusCode::OK);
        app.fleet.tidy();
        assert_eq!(app.fleet.folders_for_test(), 1);
        assert_eq!(app.fleet.lines_for_test(), told);
        app.fleet.jam_for_test(false);
        app.fleet.tidy();
        assert_eq!(app.fleet.folders_for_test(), 0);
    }
}
