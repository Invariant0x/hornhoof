//! What the departments slice offers to other slices (see `contract/operations.json`), read only:
//! who is in each department's group (`roster`, for membership and inbox groups), and only which group
//! conversations there are (`conversations`, for the slices of outside services); and the departments of an
//! approved plan (`plan`).

use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        // Any signed-in principal sees every group (inbox filters by personIds itself); no id, no roster.
        "roster" if who.id.trim().is_empty() => Err(OperationError::Forbidden),
        "roster" => super::api::roster().ok_or(OperationError::Internal),
        "conversations" if who.id.trim().is_empty() => Err(OperationError::Forbidden),
        "conversations" => super::api::conversations().ok_or(OperationError::Internal),
        "plan" => super::api::planned(&input).ok_or(OperationError::Internal),
        _ => Err(OperationError::UnknownOperation),
    }
}
