//! What shared/schedules offers beside its page (see `contract/operations.json`): the reminders of an agent.

use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "set_reminder" if input["id"].is_null() => Ok(super::api::set_reminder(&input)),
        "set_reminder" | "list_reminders" | "drop_reminder" => {
            Ok(super::api::reminders(who, op, &input))
        }
        _ => Err(OperationError::UnknownOperation),
    }
}
