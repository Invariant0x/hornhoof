//! What the providers slice offers to other slices (see `contract/operations.json`): to `shared/crew`, how much
//! of each asked profile's subscription is used (`usage`) and which models a profile names (`models`); to
//! `shared/machines`, also the limits of one profile (`limits`); to
//! `shared/machines`, what another computer's figures come to (`threshold`), the task's copy of an agent that works
//! there (`task_copy`) and its work when the computer is put out (`leave_task`); to `shared/assignments`, the
//! hand-in of a task's work at "done" (`hand_in`); to `shared/terminals`, how the client of a subscription is
//! started (`place`).

use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(_: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "forget_ship" => super::api::forget_ship()
            .map(|()| serde_json::json!({ "outcome": "forgotten" }))
            .map_err(|_| OperationError::Internal),
        // F45: the usage of profiles, for the crew's move to a reserve subscription.
        "usage" => {
            let ids = input["profiles"]
                .as_array()
                .filter(|ids| ids.len() <= 150)
                .and_then(|ids| ids.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                .ok_or(OperationError::Invalid("profiles"))?;
            super::api::usage_report(&ids).ok_or(OperationError::Internal)
        }
        // The models a profile names, for the crew to configure a hire without an open page.
        "models" => {
            let profile = input["profileId"]
                .as_str()
                .ok_or(OperationError::Invalid("profileId"))?;
            super::api::models_of(profile).ok_or(OperationError::Internal)
        }
        "limits" => {
            let profile = input["profileId"]
                .as_str()
                .ok_or(OperationError::Invalid("profileId"))?;
            super::api::limits_of(profile).ok_or(OperationError::Internal)
        }
        // F45: what the figures of another computer come to against its threshold.
        "threshold" => {
            let provider = input["provider"]
                .as_str()
                .ok_or(OperationError::Invalid("provider"))?;
            Ok(super::api::threshold_of(&input["figures"], provider))
        }
        "hand_in" => {
            let task = named(&input, "taskId")?;
            let done = super::api::hand_in(&named(&input, "agent")?, &task);
            Ok(serde_json::json!({ "handIn": done }))
        }
        "task_copy" => {
            let task = named(&input, "taskId")?;
            let give = input["give"] == true;
            let runtime = tokio::runtime::Handle::current();
            runtime
                .block_on(super::api::task_copy(&task, give))
                .map(|folder| serde_json::json!({ "folder": folder }))
                .map_err(OperationError::Invalid)
        }
        "place" => super::api::place(&input).ok_or(OperationError::Internal),
        "leave_task" => {
            let task = named(&input, "taskId")?;
            let runtime = tokio::runtime::Handle::current();
            runtime
                .block_on(super::api::leave_task(&task))
                .map(|()| serde_json::json!({ "outcome": "left" }))
                .map_err(OperationError::Invalid)
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// A string of 1 to 100 characters with no control character.
fn named(input: &Value, field: &'static str) -> Result<String, OperationError> {
    input[field]
        .as_str()
        .filter(|s| !s.is_empty() && s.chars().count() <= 100 && !s.chars().any(char::is_control))
        .map(str::to_owned)
        .ok_or(OperationError::Invalid(field))
}
