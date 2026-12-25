//! What the mailbox offers to other slices (see `contract/operations.json`).

use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    super::api::operation(who, op, &input)
}
