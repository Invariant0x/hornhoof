//! What `contract/operations.json` lets be asked: the tool `telegram` of the agents.
use super::api;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "telegram" => Ok(api::tool(who, &input)),
        _ => Err(OperationError::UnknownOperation),
    }
}
