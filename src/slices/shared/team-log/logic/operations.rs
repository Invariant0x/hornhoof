//! What other slices may ask of the team-log (see `contract/operations.json`): read only.
use app_core::access::Principal;
use app_platform::{operations::OperationError, storage::SliceStore};
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "meeting_line" => meeting_line(&super::api::operation_store()?, who, &input),
        _ => Err(OperationError::UnknownOperation),
    }
}

/// The reply line `reply` of the meeting `scope`: whose it is, which line of the captain it answers and who is in
/// the meeting now. See the contract for who may ask about what.
pub(super) fn meeting_line(
    store: &SliceStore,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    super::api::ask_meeting_line(store, who, input)
}
