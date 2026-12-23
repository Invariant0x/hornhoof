//! F91: the executor's turn on a task asks shared/task-copies for the task's copy (a stand-in here)
//! as the crew member who takes the turn. No profile, CLI or model is involved: a refused turn stops
//! before any of them, and a turn that runs as before reaches the same answer as one without a task.
use super::super::{Bridge, Shared, chat_reply};
use super::*;
use axum::{body::Body, extract::State, http::StatusCode, response::Response};
use std::sync::Arc;

/// task-copies as the board of these tests has it: `mira` takes the tasks, `lev` takes none.
fn copies(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    assert_eq!(op, "path_of");
    // The turn is asked for as the member, never as the owner.
    assert!(!who.owner);
    let member = app_platform::documents::crew_actor(who);
    let task = input["taskId"].as_str().unwrap_or_default();
    let refused = |reason: &str| Ok(json!({ "outcome": "refused", "reason": reason }));
    match (member, task) {
        (Some("mira"), "t-plain") => Ok(json!({ "outcome": "none" })),
        (Some("mira"), "t-unprepared") => refused("no_copy"),
        (Some("mira"), "t-removed") => refused("removed"),
        (Some("mira"), "t-link") => refused("unsafe_path"),
        (Some("mira"), "t-busy") => refused("busy"),
        (Some("mira"), "t-repo") => Ok(json!({ "outcome": "ready", "branch": "task-t-repo" })),
        (Some("mira"), gated) if gated.starts_with("t-gate-") => {
            refused(gated.trim_start_matches("t-gate-"))
        }
        _ => refused("forbidden"),
    }
}

/// task-copies for a server whose turns never name a task: asking it is the failure.
fn never(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
    panic!("a turn without a task asked for a copy")
}

/// The copy task-copies lends in these tests: one folder of this process, `copy` in a scene of its own.
fn scene() -> &'static super::super::super::TempDir {
    static SCENE: std::sync::OnceLock<super::super::super::TempDir> = std::sync::OnceLock::new();
    SCENE.get_or_init(|| {
        let scene = super::super::super::resources().temp("lent").unwrap();
        scene.sub_create("copy", 0o700).unwrap();
        scene
    })
}

/// task-copies' `open_copy` as the board of these tests has it: `mira`'s ready copy is lent; a copy that
/// went between path_of and open is `removed`; an odd refusal is no reason a turn knows.
fn lend(who: &Principal, op: &str, input: Value) -> Result<Lent, OperationError> {
    assert_eq!(op, "open_copy");
    assert!(!who.owner);
    // H2: every opening names its turn's token.
    let token = input["turnToken"].as_str().unwrap_or_default();
    assert!(token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()));
    // The owner takes only a named turn, and the executor's is `work`.
    if input["taskTurn"] != "work" {
        return Err(OperationError::Invalid("invalid_input"));
    }
    let member = app_platform::documents::crew_actor(who);
    match (member, input["taskId"].as_str().unwrap_or_default()) {
        (Some("mira"), "t-repo") => Ok(scene().lend("copy").unwrap()),
        (Some("mira"), "t-gone") => Err(OperationError::Invalid("removed")),
        (Some("mira"), "t-odd") => Err(OperationError::Invalid("something else")),
        (Some("mira"), "t-down") => Err(OperationError::Internal),
        (Some("mira"), "t-held") => Err(OperationError::Invalid("manager_excluded")),
        _ => Err(OperationError::Forbidden),
    }
}

fn never_lent(_: &Principal, _: &str, _: Value) -> Result<Lent, OperationError> {
    panic!("a turn without a task asked for a copy's folder")
}

fn app_with(call: Call) -> Shared {
    Arc::new(Bridge {
        copies: Copies {
            path_of: call,
            open: lend,
            call,
        },
        ..Bridge::default()
    })
}

fn app() -> Shared {
    app_with(copies)
}

async fn answer(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn chat(app: &Shared, agent: &str, task: Option<&str>) -> (StatusCode, Value) {
    let mut body = json!({
        "expectedProfile": "f91-no-such-profile",
        "agentId": agent,
        "message": "Run the task",
    });
    if let Some(task) = task {
        body["taskId"] = json!(task);
    }
    answer(chat_reply(State(app.clone()), Body::from(body.to_string())).await).await
}

#[tokio::test]
async fn a_turn_on_a_task_without_its_copy_does_not_start() {
    let app = app();
    for (task, reason) in [
        ("t-unprepared", "no_copy"),
        ("t-removed", "removed"),
        ("t-link", "unsafe_path"),
    ] {
        let (status, body) = chat(&app, "mira", Some(task)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{task}: {body}");
        assert_eq!(body["reason"], reason, "{task}: {body}");
    }
    // What passes by itself says no reason: the mailbox waits for it as for a busy line.
    let (status, body) = chat(&app, "mira", Some("t-busy")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.get("reason").is_none(), "{body}");
}

/// F91: a turn the gates of task-copies hold (path_of, and open_copy again at the opening) does not start,
/// and says which gate.
#[tokio::test]
async fn a_turn_held_by_a_gate_of_its_task_does_not_start_and_says_why() {
    let app = app();
    for gate in [
        "no_criteria",
        "no_manager",
        "manager_unknown",
        "manager_excluded",
    ] {
        let (status, body) = chat(&app, "mira", Some(&format!("t-gate-{gate}"))).await;
        assert_eq!(status, StatusCode::CONFLICT, "{gate}: {body}");
        assert_eq!(body["reason"], gate, "{gate}: {body}");
    }
}

#[tokio::test]
async fn an_agent_the_task_is_not_assigned_to_gets_no_copy() {
    let (status, body) = chat(&app(), "lev", Some("t-repo")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["reason"], "forbidden");
}

#[tokio::test]
async fn a_task_without_a_repository_runs_as_before() {
    let app = app();
    let before = chat(&app, "mira", None).await;
    let plain = chat(&app, "mira", Some("t-plain")).await;
    assert_eq!(plain, before);
    assert!(plain.1.get("reason").is_none(), "{}", plain.1);
}

#[tokio::test]
async fn a_chat_or_a_meeting_never_asks_for_a_copy() {
    // The chat and the meetings send no `taskId` (assignments' `ask`): task-copies is never asked.
    let app = Arc::new(Bridge {
        copies: Copies {
            path_of: never,
            open: never_lent,
            call: never,
        },
        ..Bridge::default()
    });
    for agent in ["mira", "lev"] {
        let (_, body) = chat(&app, agent, None).await;
        assert!(body.get("reason").is_none(), "{body}");
    }
    // A task is named only with the agent who takes the turn.
    let request = json!({ "expectedProfile": "p", "message": "m", "taskId": "t-repo" });
    let (status, _) = answer(chat_reply(State(app), Body::from(request.to_string())).await).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[test]
fn the_answer_of_task_copies_is_read_strictly() {
    let refused = json!({ "outcome": "refused", "reason": "copy_key" });
    assert_eq!(answer_of("mira", "t1", &refused), Err("copy_key"));
    let ready = json!({ "outcome": "ready", "branch": "task-t1" });
    assert_eq!(
        answer_of("mira", "t1", &ready),
        Ok(Some(Ready {
            task: "t1".into(),
            agent: "mira".into(),
        }))
    );
    assert_eq!(
        answer_of("mira", "t1", &json!({ "outcome": "none" })),
        Ok(None)
    );
    let other_branch = json!({ "outcome": "ready", "branch": "main" });
    assert_eq!(answer_of("mira", "t1", &other_branch), Err("unsafe_path"));
    let odd = json!({ "outcome": "refused", "reason": "something else" });
    assert_eq!(answer_of("mira", "t1", &odd), Err("copies_unavailable"));
    assert_eq!(
        answer_of("mira", "t1", &json!({})),
        Err("copies_unavailable")
    );
}

/// A ready copy reaches the lane as the folder task-copies lends, asked as the member who takes the turn;
/// a refusal of `open_copy` stops the turn with its reason, and anything else as `copies_unavailable`.
#[test]
fn a_turn_on_a_task_gets_the_folder_of_its_copy() {
    let ready = |task: &str, agent: &str| Ready {
        task: task.into(),
        agent: agent.into(),
    };
    let lent =
        folder(lend, &ready("t-repo", "mira"), &new_token()).expect("the copy's folder is lent");
    assert_eq!(lent.path(), scene().path().join("copy"));
    assert!(lent.is_writable());
    assert_eq!(
        folder(lend, &ready("t-gone", "mira"), &new_token()).err(),
        Some("removed")
    );
    assert_eq!(
        folder(lend, &ready("t-repo", "lev"), &new_token()).err(),
        Some("forbidden")
    );
    assert_eq!(
        folder(lend, &ready("t-held", "mira"), &new_token()).err(),
        Some("manager_excluded")
    );
    for odd in ["t-odd", "t-down"] {
        assert_eq!(
            folder(lend, &ready(odd, "mira"), &new_token()).err(),
            Some("copies_unavailable")
        );
    }
}

/// A lane that did not start because its copy is no longer the lent folder is the turn's 409 `unsafe_path`;
/// any other failure of a turn, and an answer, stay what they were.
#[tokio::test]
async fn a_copy_moved_before_its_lane_starts_refuses_the_turn() {
    let moved =
        super::super::copy_moved(&Err(super::super::lane::COPY_MOVED.to_owned())).expect("refused");
    let (status, body) = answer(moved).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "unsafe_path");
    // The hook-up: an OpenCode lane of a task without its gateway (no sign-in) is a refusal of its own.
    let closed = super::super::copy_moved(&Err(super::super::lane::OPENCODE_NO_GATEWAY.to_owned()))
        .expect("refused");
    let (status, body) = answer(closed).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "opencode_task_unavailable");
    // F65 H3: a letter with files to a lane that takes none is refused before the turn, never sent on
    // without them.
    let files =
        super::super::copy_moved(&Err(super::super::chat::ATTACHMENTS_UNSUPPORTED.to_owned()))
            .expect("refused");
    let (status, body) = answer(files).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "attachments_unsupported");
    // Seam 1: a task's Codex line without Hornhoof's gateway and boundary is not there.
    let codex = super::super::copy_moved(&Err(super::super::codex::TASK_UNAVAILABLE.to_owned()))
        .expect("refused");
    let (status, body) = answer(codex).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "codex_task_unavailable");
    assert!(super::super::copy_moved(&Err("Claude не вернул ответ".to_owned())).is_none());
    assert!(super::super::copy_moved(&Ok("answer".to_owned())).is_none());
}

/// Liza B (captain, 1): the answer of an executor's work turn carries its hand-in (`handIn`), so a hand-in
/// that failed never reads as work that reached the repository; any other turn has no such field.
#[tokio::test]
async fn a_work_turns_answer_carries_its_hand_in_and_no_other_turn_has_one() {
    let hub = super::super::console::Hub::default();
    let handed = json!({ "outcome": "refused", "reason": "boundary_unavailable" });
    let turn = hub.reserve("p-hand-in", "mira").ok().unwrap();
    let with = super::super::chat_answer(
        Ok("done".into()),
        &turn,
        "mira",
        true,
        Some(handed.clone()),
        None,
    );
    assert_eq!(
        answer(with).await,
        (StatusCode::OK, json!({ "reply": "done", "handIn": handed }))
    );
    drop(turn);
    let turn = hub.reserve("p-hand-in", "lev").ok().unwrap();
    let without = super::super::chat_answer(Ok("done".into()), &turn, "lev", true, None, None);
    assert_eq!(
        answer(without).await,
        (StatusCode::OK, json!({ "reply": "done" }))
    );
}

fn access_of(user: Option<Principal>, external: bool) -> axum::Extension<app_core::access::Access> {
    axum::Extension(app_core::access::Access {
        user,
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    })
}

/// Liza B (captain, 2): `hand-in-again` is the hand-in alone, for the task's executor or the owner; anyone
/// else, a caller from outside and a caller unknown are refused before task-copies is asked.
#[tokio::test]
async fn a_hand_in_again_is_the_executors_or_the_owners() {
    let app: Shared = Arc::new(Bridge {
        lanes: super::super::lane::Lanes::over_copies(Copies {
            path_of: never,
            open: lend,
            call: never,
        }),
        ..Bridge::default()
    });
    let owner = Principal {
        id: "owner".into(),
        name: "Owner".into(),
        email: "owner@example.test".into(),
        owner: true,
    };
    let again = |access: Option<axum::Extension<app_core::access::Access>>, agent: &str| {
        let body = json!({ "taskId": "t-gone", "agentId": agent }).to_string();
        super::super::hand_in_again(State(app.clone()), access, Body::from(body))
    };
    for (access, agent) in [
        (Some(access_of(Some(owner.clone()), true)), "mira"),
        (Some(access_of(None, false)), "mira"),
        (None, "mira"),
        (
            Some(access_of(
                Some(app_platform::documents::crew_principal("lev", "Lev")),
                false,
            )),
            "mira",
        ),
    ] {
        let (status, _) = answer(again(access, agent).await).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    // The owner and the executor: the hand-in is tried (here: the copy was removed meanwhile).
    let refused = json!({ "handIn": { "outcome": "refused", "reason": "removed" } });
    let member = app_platform::documents::crew_principal("mira", "Mira");
    for access in [
        access_of(Some(owner.clone()), false),
        access_of(Some(member), false),
    ] {
        assert_eq!(
            answer(again(Some(access), "mira").await).await,
            (StatusCode::OK, refused.clone())
        );
    }
    let (status, _) = answer(
        super::super::hand_in_again(
            State(app.clone()),
            Some(access_of(Some(owner), false)),
            Body::from(json!({ "agentId": "mira" }).to_string()),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "no task named");
}

/// The hook-up: a task's turn takes its copy on a profile whose CLI has a task's lane (`Cli::for_task`:
/// Claude, Kimi, Antigravity, and OpenCode for an OpenCode runtime) and on a `codex_api` profile (its task's
/// own Codex line, `codex::takes_copy`), a subscription's `plan` among them; any other is `copy_unsupported`
/// before anything starts.
#[test]
fn a_task_takes_its_copy_only_where_a_task_lane_exists() {
    for kind in [
        "claude",
        "kimi",
        "antigravity",
        "api",
        "glm",
        "custom_api",
        "local_model",
        "codex_api",
        "plan",
    ] {
        assert!(!super::super::copy_unsupported(kind), "{kind}");
    }
    for kind in ["", "other"] {
        assert!(super::super::copy_unsupported(kind), "{kind}");
    }
    assert!(super::super::codex::takes_copy("codex_api"));
    assert!(super::super::codex::takes_copy("plan"));
    // A `codex_api` task is Codex's, never an OpenCode lane's.
    assert_eq!(super::super::lane::Cli::for_task("codex_api"), None);
}
