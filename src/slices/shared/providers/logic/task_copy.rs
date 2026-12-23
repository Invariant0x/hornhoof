//! F91: the executor's turn on a task with a repository works in the task's own copy. Only that turn
//! names `taskId` (assignments' execution); a chat, a meeting or any other conversation never does, and
//! then nothing here is asked. The copy is not this slice's: shared/task-copies says, through its
//! operation `path_of`, whether the turn has one, asked as the crew member who takes the turn.

use super::super::Lent;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Value, json};

pub(super) const COPIES: &str = "shared/task-copies";

/// How `path_of` is reached: [`copies_op`] in the server, a stand-in in tests.
pub(super) type Call = fn(&Principal, &str, Value) -> Result<Value, OperationError>;

/// An operation of shared/task-copies, called for real.
pub(super) fn copies_op(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    app_platform::operations::call(COPIES, who, op, input, super::super::resources())
}

/// How the copy's folder is lent (`open_copy`): [`copies_open`] in the server, a stand-in in tests.
pub(super) type Open = fn(&Principal, &str, Value) -> Result<Lent, OperationError>;

/// The operation of shared/task-copies that lends a folder, through the platform (F65 P2).
pub(super) fn copies_open(who: &Principal, op: &str, input: Value) -> Result<Lent, OperationError> {
    app_platform::operations::open(COPIES, who, op, input, super::super::resources())
}

/// The way this server asks for a task's copy: whether the turn has one (`path_of`), the folders it lends
/// (`open`: the copy, the outbox) and the steps of a turn's end (`call`: `accept_work`, `end_turn`).
#[derive(Clone, Copy)]
pub(super) struct Copies {
    pub(super) path_of: Call,
    pub(super) open: Open,
    pub(super) call: Call,
}

impl Default for Copies {
    fn default() -> Self {
        Self {
            path_of: copies_op,
            open: copies_open,
            call: copies_op,
        }
    }
}

/// A task whose copy task-copies answered `ready` for the agent. No path comes with it (captain, F91 A):
/// the folder itself is handed over held, by [`folder`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ready {
    pub(super) task: String,
    pub(super) agent: String,
}

/// Whether a turn on `task` by `agent` has a copy: `Ok(None)` when the task names no repository (the turn
/// runs as before), `Ok(Some(_))` for a ready copy, `Err(reason)` when the turn must not run.
pub(super) fn ask(call: Call, agent: &str, task: &str) -> Result<Option<Ready>, &'static str> {
    // The member takes the turn, never the owner: a task that is not assigned to it is refused there.
    let who = app_platform::documents::crew_principal(agent, agent);
    let answer = call(&who, "path_of", json!({ "taskId": task })).map_err(|error| match error {
        OperationError::Forbidden => "forbidden",
        _ => "copies_unavailable",
    })?;
    answer_of(agent, task, &answer)
}

/// Reads the answer of `path_of`. Anything but `none` or a well-formed `ready` stops the turn.
pub(super) fn answer_of(
    agent: &str,
    task: &str,
    answer: &Value,
) -> Result<Option<Ready>, &'static str> {
    match answer["outcome"].as_str() {
        Some("none") => Ok(None),
        Some("ready") => {
            // The copy is on the task's own branch, or it is not the task's copy.
            if answer["branch"].as_str() != Some(format!("task-{task}").as_str()) {
                return Err("unsafe_path");
            }
            Ok(Some(Ready {
                task: task.to_owned(),
                agent: agent.to_owned(),
            }))
        }
        Some("refused") => Err(reason_of(&answer["reason"])),
        _ => Err("copies_unavailable"),
    }
}

fn reason_of(reason: &Value) -> &'static str {
    // The refusals of path_of and open_copy, the gates of a development task's turn (F91) among them.
    const KNOWN: [&str; 16] = [
        "forbidden",
        "no_task",
        "no_copy",
        "removed",
        "unsafe_path",
        "storage",
        "copies_unavailable",
        "no_criteria",
        "no_manager",
        "manager_unknown",
        "manager_excluded",
        "copy_key",
        "copy_not_found",
        "copy_branch",
        "copy_silent",
        "busy",
    ];
    KNOWN
        .into_iter()
        .find(|known| reason.as_str() == Some(*known))
        .unwrap_or("copies_unavailable")
}

/// The copy's folder, lent by task-copies (`open_copy`, F91 decision A) to the member who takes the turn:
/// the working folder of the task's lane, which its CLI enters only as that very folder (`Lent::enter`).
/// Providers never opens a path it was told. A refusal stops the turn with its reason; no other folder.
pub(super) fn folder(open: Open, ready: &Ready, token: &str) -> Result<Lent, &'static str> {
    let who = app_platform::documents::crew_principal(&ready.agent, &ready.agent);
    open(
        &who,
        "open_copy",
        json!({ "taskId": ready.task, "taskTurn": "work", "turnToken": token }),
    )
    .map_err(|error| match error {
        OperationError::Forbidden => "forbidden",
        OperationError::Invalid(reason) => reason_of(&json!(reason)),
        _ => "copies_unavailable",
    })
}

/// Decision B: the task's outbox, lent by task-copies (`open_outbox`) to the member's work turn, where the
/// lane leaves the bundle of its clone.
pub(super) fn outbox(open: Open, agent: &str, task: &str) -> Result<Lent, &'static str> {
    let who = app_platform::documents::crew_principal(agent, agent);
    open(
        &who,
        "open_outbox",
        json!({ "taskId": task, "taskTurn": "work" }),
    )
    .map_err(refusal)
}

/// The head of the task's branch as the repository's mirror has it (task-copies `head`); none when it
/// cannot say, and the whole branch is handed in.
pub(super) fn mirrored(call: Call, agent: &str, task: &str) -> Option<String> {
    let who = app_platform::documents::crew_principal(agent, agent);
    let answer = call(&who, "head", json!({ "taskId": task })).ok()?;
    let commit = answer["commit"].as_str()?;
    (commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit())).then(|| commit.to_owned())
}

/// Decision B: the member's work turn hands in the bundle it left in the outbox, at exactly `commit`
/// (task-copies `accept_work`); the answer (`taken`, `unchanged`) or why not.
pub(super) fn accept_work(
    call: Call,
    agent: &str,
    task: &str,
    commit: &str,
) -> Result<Value, &'static str> {
    let who = app_platform::documents::crew_principal(agent, agent);
    call(
        &who,
        "accept_work",
        json!({ "taskId": task, "taskTurn": "work", "commit": commit }),
    )
    .map_err(refusal)
}

/// Liza B: the member's turn on the task ended; task-copies takes that turn's mark away (`end_turn`, H2:
/// only the mark of `token`). Nothing depends on the answer: a mark of an earlier start of the server is
/// stale by itself.
pub(super) fn end_turn(call: Call, agent: &str, task: &str, token: &str) {
    let who = app_platform::documents::crew_principal(agent, agent);
    let _ = call(
        &who,
        "end_turn",
        json!({ "taskId": task, "turnToken": token }),
    );
}

/// H2: a new turn's token, 32 lowercase hex digits from the system's randomness.
pub(super) fn new_token() -> String {
    use rand_core::{OsRng, RngCore};
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn refusal(error: OperationError) -> &'static str {
    match error {
        OperationError::Forbidden => "forbidden",
        OperationError::Invalid(reason) => reason,
        _ => "copies_unavailable",
    }
}

#[cfg(test)]
#[path = "../tests/task_copy_tests.rs"]
mod tests;
