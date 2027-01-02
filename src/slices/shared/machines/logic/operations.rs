//! What the machines slice offers to other slices (see `contract/operations.json`): the list of the machines, how used the
//! subscriptions of one computer are (`usage`) and which models one of its profiles has (`models`), what is asked of the
//! terminals there (`program`), and the copy of a task there (`task_bring`, `task_take`). Nothing here writes the fleet:
//! that is this slice's own routes.

use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "fleet_machines" => super::api::listed(),
        "task_bring" => super::api::task_files(&input, false),
        "task_take" => super::api::task_files(&input, true),
        "usage" => super::api::usage(who, &input),
        "limits" => super::api::limits(who),
        "models" => super::api::models(&input),
        _ => Err(OperationError::UnknownOperation),
    }
}
