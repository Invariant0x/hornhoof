//! What `contract/operations.json` lets other slices ask.
use super::api;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Value, json};

pub(super) fn handle(_who: &Principal, op: &str, _input: Value) -> Result<Value, OperationError> {
    match op {
        "line" => Ok(json!({ "env": api::line_env() })),
        "source" => Ok(api::source()),
        _ => Err(OperationError::Invalid("operation")),
    }
}
