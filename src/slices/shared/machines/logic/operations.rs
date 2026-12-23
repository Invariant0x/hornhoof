//! What the machines slice offers to other slices (see `contract/operations.json`): the crew asks whether an id is a machine of the
//! fleet, whose it is and whether it is ended, for the list of them, how used the subscriptions of one computer are (`usage`) and which models
//! one of its profiles has (`models`); the inbox asks whether a computer still runs a turn of an agent (`holds_turn`). Read
//! only: the fleet is written only by this slice's own routes.

use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "fleet_machine" => {
            let id = input["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or(OperationError::Invalid("id"))?;
            super::api::found(id)
        }
        "fleet_machines" => super::api::listed(),
        "holds_turn" => super::api::holds_turn(&input),
        "usage" => super::api::usage(who, &input),
        "models" => super::api::models(&input),
        _ => Err(OperationError::UnknownOperation),
    }
}
