//! What the machines slice offers to other slices (see `contract/operations.json`): the duty engineer reads the list of the machines,
//! the crew asks how used the subscriptions of one computer are (`usage`) and which models one of its profiles has (`models`); the inbox
//! asks whether a computer still runs a turn of an agent (`holds_turn`) and what it asks of the core's program there (`program`). Nothing
//! here writes the fleet: that is this slice's own routes.

use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "fleet_machines" => super::api::listed(),
        "holds_turn" => super::api::holds_turn(&input),
        "turn_outcome" => super::api::turn_outcome(&input),
        "program" => super::api::program(&input),
        "usage" => super::api::usage(who, &input),
        "models" => super::api::models(&input),
        _ => Err(OperationError::UnknownOperation),
    }
}
