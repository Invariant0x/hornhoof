//! What `contract/operations.json` lets other slices ask.
use super::api;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Value, json};

pub(super) fn handle(_who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "line" => Ok(json!({ "env": api::line_env(&input) })),
        "told" => api::told(&input)
            .map(|()| json!({}))
            .ok_or(OperationError::Internal),
        "pushed" => api::pushed(&input)
            .map(|()| json!({}))
            .ok_or(OperationError::Internal),
        "source" => api::source(&input).ok_or(OperationError::Internal),
        "name" => api::named(&input).ok_or(OperationError::Invalid("department")),
        _ => Err(OperationError::Invalid("operation")),
    }
}
