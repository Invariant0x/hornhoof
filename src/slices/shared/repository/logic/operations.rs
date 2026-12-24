//! What `contract/operations.json` lets other slices ask.
use super::api;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Value, json};

pub(super) fn handle(_who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "line" => Ok(json!({ "env": api::line_env() })),
        "told" => api::told(&input)
            .map(|()| json!({}))
            .ok_or(OperationError::Internal),
        "pushed" => api::pushed(&input)
            .map(|()| json!({}))
            .ok_or(OperationError::Internal),
        "source" => api::source().ok_or(OperationError::Internal),
        _ => Err(OperationError::Invalid("operation")),
    }
}
