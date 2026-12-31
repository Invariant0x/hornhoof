//! F91: a task's work is in the task's own copy. The copy is not this slice's: shared/task-copies lends its
//! folders, asked as the crew member whose work it is.

use super::super::Lent;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use tokio::{
    runtime::{Handle, RuntimeFlavor},
    task::block_in_place,
};

pub(super) const COPIES: &str = "shared/task-copies";

/// What is let go of when a turn's work in a task's copy is over.
pub(super) trait Hold: Send {
    fn release(self: Box<Self>) -> Released;
}

pub(super) type Released = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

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

/// The way this server asks for a task's copy: the folders it lends (`open`: the copy, the outbox) and the
/// steps of a hand-in (`call`: `head`, `accept_work`, `end_turn`).
#[derive(Clone, Copy)]
pub(super) struct Copies {
    pub(super) open: Open,
    pub(super) call: Call,
}

impl Default for Copies {
    fn default() -> Self {
        Self {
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

fn reason_of(reason: &Value) -> &'static str {
    // The refusals of path_of and open_copy.
    const KNOWN: [&str; 12] = [
        "forbidden",
        "no_task",
        "no_copy",
        "removed",
        "unsafe_path",
        "storage",
        "copy_key",
        "copy_not_found",
        "copy_branch",
        "copy_silent",
        "invalid_url",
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

/// The head of the task's branch as the repository's mirror has it (task-copies `head`), none when it
/// cannot say and the whole branch is handed in.
pub(super) fn mirrored(call: Call, agent: &str, task: &str) -> Option<String> {
    let who = app_platform::documents::crew_principal(agent, agent);
    let answer = call(&who, "head", json!({ "taskId": task })).ok()?;
    let commit = answer["commit"]
        .as_str()
        .filter(|c| c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit()));
    commit.map(str::to_owned)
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

/// The mark task-copies keeps on a copy for one turn (`open_copy`; H2: the end of `token` takes no other). What
/// the line that works in the copy holds: released, it ends (`end_turn`). Nothing depends on the answer: a
/// mark of an earlier start of the server is stale by itself.
pub(super) struct Mark(Option<(Call, String, String, String)>);

impl Mark {
    pub(super) fn new(call: Call, agent: &str, task: &str, token: String) -> Self {
        Self(Some((call, agent.to_owned(), task.to_owned(), token)))
    }

    fn ending(&mut self) -> Option<impl FnOnce() + Send + 'static> {
        let (call, agent, task, token) = self.0.take()?;
        Some(move || {
            let who = app_platform::documents::crew_principal(&agent, &agent);
            let input = json!({ "taskId": task, "turnToken": token });
            let _ = call(&who, "end_turn", input);
        })
    }
}

impl Hold for Mark {
    fn release(mut self: Box<Self>) -> Released {
        let end = self.ending();
        Box::pin(async move {
            if let Some(end) = end {
                let _ = tokio::task::spawn_blocking(end).await;
            }
        })
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        if let Some(end) = self.ending() {
            // Over when the drop returns, without stalling the runtime's other work.
            match Handle::try_current() {
                Ok(rt) if rt.runtime_flavor() == RuntimeFlavor::MultiThread => block_in_place(end),
                _ => end(),
            }
        }
    }
}

/// H2: a new turn's token, 32 lowercase hex digits from the system's randomness.
pub(super) fn new_token() -> String {
    use rand_core::{OsRng, RngCore};
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    app_platform::ports::linking::hex(&bytes)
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
