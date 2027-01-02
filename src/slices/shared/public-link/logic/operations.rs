//! What `contract/operations.json` lets be asked: the tool `public_link` of the agents.
use super::api;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "public_link" => Ok(api::tool(who, &input)),
        _ => Err(OperationError::UnknownOperation),
    }
}
