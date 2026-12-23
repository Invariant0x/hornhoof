//! F70 without a ring (F70-NO-RING-CONTRACT.md §1): providers tells `shared/phones` when a turn with an identity
//! (the executor's work turn on a task with a copy) opens and closes, and phones asks providers nothing. phones is a
//! stand-in that writes down what it was told and by whom.
use super::*;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use std::sync::{
    Mutex as StdMutex,
    atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
};

/// What was done, in order: each operation phones was asked (and who asked), and each opening of the copy.
static TOLD: StdMutex<Vec<(String, Value)>> = StdMutex::new(Vec::new());
/// phones holds its answer about the last request while this is set; `HELD` says that it was asked.
static HOLD: AtomicBool = AtomicBool::new(false);
static HELD: AtomicBool = AtomicBool::new(false);
/// What the copy's opening does: 0 lends it, 1 refuses, 2 lends it with the pause set meanwhile.
static OPENING: AtomicUsize = AtomicUsize::new(0);

fn note(what: String, input: Value) {
    TOLD.lock().unwrap().push((what, input));
}

fn told() -> Vec<(String, Value)> {
    std::mem::take(&mut *TOLD.lock().unwrap())
}

/// The names of what was told, and the token of the turn it was told of (the same in its opening and its close).
fn steps() -> (Vec<String>, Vec<Value>) {
    let told = told();
    let tokens = told
        .iter()
        .filter_map(|(_, input)| input.get("turnToken").cloned())
        .collect();
    let names = told
        .iter()
        .map(
            |(what, input)| match input.get("state").and_then(Value::as_str) {
                Some(state) => format!("{what}: {state}"),
                None => what.clone(),
            },
        )
        .collect();
    (names, tokens)
}

fn noting(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    let actor = app_platform::documents::crew_actor(who).unwrap_or("?");
    note(format!("{op} by {actor}"), input);
    if op == "last_result" {
        HELD.store(true, SeqCst);
        while HOLD.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        // A capture that was done: a turn whose model can see no picture must not ask for it.
        return Ok(json!({ "phone": { "phone": "ph1", "do": "capture", "status": "done" } }));
    }
    Ok(json!({}))
}

fn internal(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
    Err(OperationError::Internal)
}

fn not_there(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
    Err(OperationError::UnknownOwner)
}

fn invalid(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
    Err(OperationError::Invalid("turnToken"))
}

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn a_turn_is_told_open_with_its_identity_and_closed_over_once_answered_else_cancelled() {
    let who = phone_turn::Identity {
        agent: "mira".into(),
        task: "t-ring".into(),
        token: TOKEN.into(),
    };
    turns::begin(noting, &who).over();
    drop(turns::begin(noting, &who));
    let opened = (
        "turn_opened by providers".to_owned(),
        json!({ "agent": "mira", "task": "t-ring", "turnToken": TOKEN }),
    );
    let closed = |state: &str| {
        (
            "turn_closed by providers".to_owned(),
            json!({ "turnToken": TOKEN, "state": state }),
        )
    };
    assert_eq!(
        told(),
        [opened.clone(), closed("over"), opened, closed("cancelled")]
    );
    // phones refusing, failing or not there: the turn goes on, and nothing panics, also from the drop.
    for call in [internal as task_copy::Call, not_there, invalid] {
        turns::begin(call, &who).over();
        drop(turns::begin(call, &who));
    }
}

#[tokio::test]
async fn a_tasks_work_turn_is_told_open_before_it_starts_and_closed_however_it_ends() {
    let Some(root) = own_process("HORNHOOF_TURN_RING") else {
        return;
    };
    // A line asks the vault for its token.
    super::super::super::ensure_catalog();
    /// task-copies: every task has its ready copy.
    fn ready(_: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
        assert_eq!(op, "path_of");
        let task = input["taskId"].as_str().unwrap_or_default();
        Ok(json!({ "outcome": "ready", "branch": format!("task-{task}") }))
    }
    /// task-copies' other operations: none is there.
    fn nothing(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
        Err(OperationError::UnknownOwner)
    }
    /// task-copies' `open_copy`, as `OPENING` says.
    fn lend(
        _: &Principal,
        op: &str,
        _: Value,
    ) -> Result<super::super::super::Lent, OperationError> {
        note(op.to_owned(), Value::Null);
        match OPENING.load(SeqCst) {
            1 => return Err(OperationError::Internal),
            2 => {
                app_core::pause::set(true);
            }
            _ => {}
        }
        static SCENE: std::sync::OnceLock<super::super::super::TempDir> =
            std::sync::OnceLock::new();
        let scene = SCENE.get_or_init(|| {
            let scene = super::super::super::resources().temp("ring-lent").unwrap();
            scene.sub_create("copy", 0o700).unwrap();
            scene
        });
        scene.lend("copy").map_err(|_| OperationError::Internal)
    }
    let app: Shared = Arc::new(Bridge {
        copies: task_copy::Copies {
            path_of: ready,
            open: lend,
            call: nothing,
        },
        phones: phone_turn::Phones(noting),
        lanes: lane::Lanes::over_gateways(Arc::new(|_: &profiles::Target, _: &str| {
            Box::pin(async { Some(runtime::LaneGateway::for_test(Default::default()).await) })
        })),
        ..Bridge::with_runtime(runtime::Runtime::with_test_mock(Arc::new(|_| {
            Box::pin(async {
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OpenCode answered"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        })))
    });
    let id = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Fixture"}),
    )
    .await;
    let chat = |extra: Value| {
        let mut request =
            json!({"expectedProfile": id, "agentId": "mira", "message": "First question"});
        for (key, value) in extra.as_object().unwrap() {
            request[key] = value.clone();
        }
        chat_reply(State(app.clone()), Body::from(request.to_string()))
    };
    let work = || json!({ "taskId": "t-ring", "taskTurn": "work" });

    // A chat without a task and a reviewer's turn have no identity: phones hears nothing of them.
    assert_eq!(chat(json!({})).await.status(), StatusCode::OK);
    let _ = chat(json!({ "taskId": "t-ring", "taskTurn": "review" })).await;
    assert_eq!(steps().0, Vec::<String>::new());

    // The copy is refused: opened, then cancelled.
    OPENING.store(1, SeqCst);
    assert!(!chat(work()).await.status().is_success());
    let (names, tokens) = steps();
    assert_eq!(
        names,
        [
            "turn_opened by providers",
            "open_copy",
            "turn_closed by providers: cancelled"
        ]
    );
    assert_eq!(tokens[0], tokens[1]);

    // A pause by the time the copy is opened: cancelled.
    OPENING.store(2, SeqCst);
    assert!(!chat(work()).await.status().is_success());
    app_core::pause::set(false);
    assert_eq!(
        steps().0,
        [
            "turn_opened by providers",
            "open_copy",
            "turn_closed by providers: cancelled"
        ]
    );

    // The request is dropped while the turn is being prepared: the turn goes on to its end.
    OPENING.store(0, SeqCst);
    HOLD.store(true, SeqCst);
    HELD.store(false, SeqCst);
    let dropped = tokio::spawn(chat(work()));
    for _ in 0..500 {
        if HELD.load(SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        HELD.load(SeqCst),
        "the turn never reached phones' last result"
    );
    dropped.abort();
    assert!(dropped.await.is_err());
    HOLD.store(false, SeqCst);
    let mut seen = Vec::new();
    for _ in 0..1000 {
        seen.extend(steps().0);
        if seen.iter().any(|step| step.starts_with("turn_closed")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        !seen.iter().any(|step| step.ends_with("cancelled")),
        "{seen:?}"
    );

    // An answered turn (here its line cannot start: the CLI is gone): over, after the answer. The turn is told
    // open before anything is asked of phones for it.
    fs::remove_file(root.join("opencode")).unwrap();
    assert_eq!(chat(work()).await.status(), StatusCode::BAD_GATEWAY);
    let (names, tokens) = steps();
    assert_eq!(
        names,
        [
            "turn_opened by providers",
            "open_copy",
            "last_result by mira",
            "turn_closed by providers: over"
        ]
    );
    assert_eq!(tokens[0], tokens[1]);
    fs::write(root.join("passed"), []).unwrap();
}
