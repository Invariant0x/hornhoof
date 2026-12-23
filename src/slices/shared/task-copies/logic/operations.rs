//! What the task-copies slice offers to other slices (see `contract/operations.json`): the folder of a
//! task's prepared copy, for the one turn of an agent that works on that task (providers, terminals),
//! and the head commit of its branch (`head`, the version an F91 review names).
//! A conversation, a meeting or a private chat never asks for it.
//!
//! `open_copy` (F91, decision A) lends the copy's folder itself to the executor's turn, through the
//! platform's `operations::open`: never a path, and marks the turn as running in it. Decision B: the
//! lane leaves its bundle in the outbox `open_outbox` lends to the same turn, and hands it in with
//! `accept_work`; `end_turn` takes the mark away when the lane stops.
//!
//! F66 D, the owner's alone (F69: `open_kept_slot`, `export_bundle`, `keep_session` and `accept_kept` also for the
//! machines slice, through its service account, so that a machine of the fleet hands a session's work over): a
//! session's work kept (`open_kept_slot`, `keep_session`), taken into the
//! task's branch (`accept_kept`), and the task's branch
//! exported for a session (`export_bundle`), in folders of task-copies' own never lent to an agent.
//! `open_kept_slot` and `export_bundle` are called from the process `app-server work` as the owner, and by the
//! server for the machines slice. The mark of what they lend (the
//! export, the slot) lives in the process that made it (HELD) until its next export of the task, its keep of the
//! session, or its end. The server holds at most one export per task: the next export of the task takes the
//! previous one away, and there is no separate release; machines allows one live session of a machine per task.

use super::Lent;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "path_of" => {
            let task = input["taskId"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 100)
                .ok_or(OperationError::Invalid("taskId"))?;
            Ok(super::api::path_of(who, task))
        }
        "head" => {
            let task = input["taskId"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 100)
                .ok_or(OperationError::Invalid("taskId"))?;
            Ok(super::api::head_of(who, task))
        }
        "accept_work" => super::api::accept_work(who, &input),
        "drop_received" => super::api::drop_received(who, &input),
        "review_packet" => super::api::review_packet(who, &input),
        // F66 D: the owner's alone (the process `work` calls as the owner, never as the agent).
        "keep_session" => super::api::keep_session(who, &input),
        "accept_kept" => super::api::accept_kept(who, &input),
        "end_turn" => {
            let task = input["taskId"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 100)
                .ok_or(OperationError::Invalid("invalid_input"))?;
            // H2: the turn's own token; only the owner may name none (and so end every mark).
            let token = match input.get("turnToken") {
                None => None,
                Some(t) => Some(
                    super::api::turn_token(t).ok_or(OperationError::Invalid("invalid_input"))?,
                ),
            };
            super::api::end_turn(who, task, token)
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// The operations that lend a folder (`"returns": "dir"`), registered by the build as this slice's open
/// handler: `open_copy` and `open_outbox`, and `export_bundle` and `open_kept_slot` (F66 D, F69: the owner's and the machines slice's).
pub(super) fn open(who: &Principal, op: &str, input: Value) -> Result<Lent, OperationError> {
    match op {
        "export_bundle" => return super::api::export_bundle(who, &input),
        "open_received" => return super::api::open_received(who, &input),
        "open_kept_slot" => return super::api::open_kept_slot(who, &input),
        _ => {}
    }
    if op != "open_copy" && op != "open_outbox" {
        return Err(OperationError::UnknownOperation);
    }
    let task = input["taskId"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 100)
        .ok_or(OperationError::Invalid("invalid_input"))?;
    // The executor's turn only: the reviewer's never enters the author's copy, nor hands work in.
    // The caller always names the turn (F65): no other caller gets the copy by saying nothing.
    match input.get("taskTurn") {
        Some(turn) if turn == "work" => {}
        Some(turn) if turn == "review" => return Err(OperationError::Forbidden),
        _ => return Err(OperationError::Invalid("invalid_input")),
    }
    if op == "open_copy" {
        // H2: the turn names its token; only that turn's end takes its mark away.
        let token = super::api::turn_token(&input["turnToken"])
            .ok_or(OperationError::Invalid("invalid_input"))?;
        super::api::open_copy(who, task, token)
    } else {
        super::api::open_outbox(who, task)
    }
}
