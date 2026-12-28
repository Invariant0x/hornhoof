//! What the providers slice offers to other slices (see `contract/operations.json`): to a fleet machine's
//! installation, through `shared/machines`, the line an agent may run there (`fleet_lane`) and the model request
//! of that line, relayed to the profile's sealed point (`relay_model`), the files of a letter for a machine that runs its own
//! profile (`letter_files`), and how the turn of a letter ended
//! (`fleet_done`), so a repeat of it is not paid for again. The profile is always the crew's of this server,
//! never anything the caller names, and nothing of a profile's address or key is ever in an answer.
//! To `shared/inbox`, how the turn of a blocked letter ended (`turn_outcome`), so it is never paid for twice.
//! And to `shared/crew`, how much of each asked profile's subscription is used (`usage`) and which models a profile names (`models`); to
//! `shared/machines`, what another computer's figures come to (`threshold`).

use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(_: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "forget_ship" => super::api::forget_ship()
            .map(|()| serde_json::json!({ "outcome": "forgotten" }))
            .map_err(|_| OperationError::Internal),
        // What machines asks of a computer the ship put out.
        "end_lines" | "leave_task" => put_out(op, &input),
        // F45: the usage of profiles, for the crew's move to a reserve subscription.
        "usage" => {
            let ids = input["profiles"]
                .as_array()
                .filter(|ids| ids.len() <= 150)
                .and_then(|ids| ids.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                .ok_or(OperationError::Invalid("profiles"))?;
            Ok(super::api::usage_report(&ids))
        }
        // The models a profile names, for the crew to configure a hire without an open page.
        "models" => {
            let profile = input["profileId"]
                .as_str()
                .ok_or(OperationError::Invalid("profileId"))?;
            Ok(super::api::models_of(profile))
        }
        // F45: what the figures of another computer come to against its threshold.
        "threshold" => {
            let provider = input["provider"]
                .as_str()
                .ok_or(OperationError::Invalid("provider"))?;
            Ok(super::api::threshold_of(&input["figures"], provider))
        }
        // A turn of the core's program: what the agent is, and how its turn ended.
        "declare" | "turn_ended" => {
            super::api::program_operation(op, &input).ok_or(OperationError::Internal)
        }
        // The hand-in of a work turn whose lane did not live to make it.
        "hand_in" => {
            let task = input
                .get("taskId")
                .and_then(|task| named(task, 100))
                .ok_or(OperationError::Invalid("taskId"))?;
            let done = super::api::hand_in(&agent_of(&input)?, task);
            Ok(serde_json::json!({ "handIn": done }))
        }
        // A joined computer lends the ship's agent another name than it did: its desk goes with it.
        // F72: the outcome of a letter's turn; never a call to a model.
        "turn_outcome" => {
            let invalid = OperationError::Invalid;
            let (request, task) = request_of(&input)?.ok_or(invalid("request"))?;
            let turn = match input.get("turn") {
                None => None,
                Some(turn) => Some(
                    turn.as_str()
                        .filter(|turn| *turn == "work")
                        .ok_or(invalid("turn"))?,
                ),
            };
            let since = match input.get("since") {
                None => None,
                Some(since) => Some(since.as_u64().ok_or(invalid("since"))?),
            };
            let agent = agent_of(&input)?;
            let profile = input
                .get("profile")
                .and_then(|profile| named(profile, 100))
                .ok_or(invalid("profile"))?;
            Ok(super::api::turn_outcome(
                (&agent, profile),
                (request, task, turn),
                since,
            ))
        }
        // The files of a letter for a computer that runs its own profile.
        "letter_files" => {
            let message = input["message"]
                .as_str()
                .ok_or(OperationError::Invalid("message"))?;
            let shown = input["displayMessage"].as_str();
            Ok(super::api::letter_files(&agent_of(&input)?, message, shown))
        }
        "fleet_lane" => {
            // The letter of the turn asked for is optional; given, it is a string.
            let message = match input.get("message") {
                None => None,
                Some(message) => Some(message.as_str().ok_or(OperationError::Invalid("message"))?),
            };
            let request = request_of(&input)?.map(|(id, _)| id);
            Ok(super::api::fleet_lane(&agent_of(&input)?, message, request))
        }
        "fleet_done" => {
            let (request, _) = request_of(&input)?.ok_or(OperationError::Invalid("request"))?;
            let reply = match input.get("reply") {
                None => None,
                Some(reply) => Some(reply.as_str().ok_or(OperationError::Invalid("reply"))?),
            };
            let agent = agent_of(&input)?;
            Ok(super::api::fleet_done(&agent, request, reply))
        }
        "relay_model" => {
            let request = input
                .get("request")
                .filter(|request| request.is_object())
                .cloned()
                .ok_or(OperationError::Invalid("request"))?;
            Ok(super::api::relay_model(&agent_of(&input)?, request))
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// The request id of the letter of a turn, when the caller says it: `request: {id, task?}`, each by the rule a
/// chat has for `requestId` and `taskId`.
fn request_of(input: &Value) -> Result<Option<(&str, Option<&str>)>, OperationError> {
    let Some(request) = input.get("request") else {
        return Ok(None);
    };
    let invalid = || OperationError::Invalid("request");
    let id = request
        .get("id")
        .and_then(|id| named(id, 80))
        .ok_or_else(invalid)?;
    let task = match request.get("task") {
        None => None,
        Some(task) => Some(named(task, 100).ok_or_else(invalid)?),
    };
    Ok(Some((id, task)))
}

/// A string of 1 to `most` characters with no control character.
fn named(value: &Value, most: usize) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.chars().count() <= most && !s.chars().any(char::is_control))
}

/// The agent an operation is about: a crew member's id.
fn agent_of(input: &Value) -> Result<String, OperationError> {
    input["agent"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 100)
        .map(str::to_owned)
        .ok_or(OperationError::Invalid("agent"))
}

/// F101: `end_lines` of this computer, or `leave_task` of one of its tasks.
fn put_out(op: &str, input: &Value) -> Result<Value, OperationError> {
    let runtime = tokio::runtime::Handle::current();
    if op == "end_lines" {
        runtime.block_on(super::api::end_lines(input["captain"] == true));
        return Ok(serde_json::json!({ "outcome": "ended" }));
    }
    let task = input["taskId"]
        .as_str()
        .ok_or(OperationError::Invalid("taskId"))?;
    runtime
        .block_on(super::api::leave_task(task))
        .map(|()| serde_json::json!({ "outcome": "left" }))
        .map_err(OperationError::Invalid)
}
