//! What other slices may ask of the phones (see `contract/operations.json`): the request of an agent's turn and its
//! last result. The line to the phones, with its wait and its limit, is the slice's own (`line.rs`); this hands on.
use super::api;
use app_core::access::Principal;
use app_platform::{documents::crew_actor, operations::OperationError};
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    // The key of the project is taken from the service account of the machines only: a second guard at the key, after
    // the platform's. The input of anyone else is not read.
    let machines = !who.owner && crew_actor(who) == Some("machines");
    if op == "project_key" && !machines {
        return Err(OperationError::Forbidden);
    }
    match op {
        "phone" => api::tool(input),
        _ => api::operation(op, input),
    }
}
