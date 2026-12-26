//! What `contract/operations.json` lets other slices ask.
use super::api;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(_who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    api::operation(op, input)
}
