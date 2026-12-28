//! What the decor slice offers to other slices (see `contract/operations.json`): a compartment's pieces as they
//! stand, a crew member's move of one and the owner putting one back. The decor record stays written only here, through its own rule
//! (`document::save`, via `documents::commit_as`) as the principal the caller names.

#[path = "furniture.rs"]
mod furniture;
use super::document::{ERR_COLLISION, floor};
use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};
use std::cell::Cell;

const KEY: &str = "directions/ship/decor";

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "pieces" => {
            let room = small(&input["room"], "room")?;
            let records = documents::read_records(&[KEY]).ok_or(OperationError::Internal)?;
            let layout = records.values.get(KEY).unwrap_or(&Value::Null);
            floor::pieces(layout, &records.modules, room).ok_or(OperationError::Invalid("room"))
        }
        "crew_move" => crew_move(who, &input),
        "revert" => revert(who, &input),
        _ => Err(OperationError::UnknownOperation),
    }
}

/// One piece to where a crew member says, signed with their name. A refusal is one sentence they can act on:
/// `{ outcome: "written", revision }` or `{ outcome: "refused", status, message }`.
fn crew_move(who: &Principal, input: &Value) -> Result<Value, OperationError> {
    let code: u16 = small(&input["code"], "code")?;
    let room: u8 = small(&input["room"], "room")?;
    let number = |name| input[name].as_f64().ok_or(OperationError::Invalid(name));
    let (x, y) = (number("x")?, number("y")?);
    let turn: u8 = small(&input["turn"], "turn")?;
    let mut to = json!({ "code": code, "room": room, "x": x, "y": y, "turn": turn });
    if let Some(member) = documents::crew_actor(who) {
        to["by"] = member.into();
    }
    // The built modules are read at the moment of writing: the owner checks the edit against its own data.
    let records = documents::read_records(&[]).ok_or(OperationError::Internal)?;
    if documents::cabin_alone(&records.modules) {
        let message = "Nothing moves in the pilot's cabin until another compartment is aboard.";
        return Ok(json!({ "outcome": "refused", "message": message }));
    }
    let written = documents::commit_as(KEY, who, |old| {
        furniture::crew_move(old, &records.modules, u64::from(code), &to)
    });
    Ok(match written {
        Ok(Some(revision)) => json!({ "outcome": "written", "revision": revision }),
        Ok(None) => json!({ "outcome": "unchanged" }),
        Err((status, mut message)) => {
            if message == ERR_COLLISION {
                let records = documents::read_records(&[KEY]).ok_or(OperationError::Internal)?;
                let layout = records.values.get(KEY).unwrap_or(&Value::Null);
                let at = (x, y, turn);
                if let Some(name) = floor::in_the_way(layout, &records.modules, code, room, at) {
                    message = format!("The {name} is in the way.");
                }
            }
            json!({ "outcome": "refused", "status": status.as_u16(), "message": message })
        }
    })
}

/// The captain's "put back": `{ outcome: "written" | "unchanged" | "mismatch" | "refused" }`.
fn revert(who: &Principal, input: &Value) -> Result<Value, OperationError> {
    let code = input["code"]
        .as_u64()
        .ok_or(OperationError::Invalid("code"))?;
    let from = match &input["from"] {
        Value::Null => None,
        other => Some(pose(other, code)?),
    };
    let to = pose(&input["to"], code)?;
    let records = documents::read_records(&[]).ok_or(OperationError::Internal)?;
    let mismatch = Cell::new(false);
    let written = documents::commit_as(KEY, who, |old| {
        furniture::revert(old, &records.modules, code, from.as_ref(), &to, &mismatch)
    });
    Ok(match written {
        Ok(Some(revision)) => json!({ "outcome": "written", "revision": revision }),
        Ok(None) if mismatch.get() => json!({ "outcome": "mismatch" }),
        Ok(None) => json!({ "outcome": "unchanged" }),
        Err((status, message)) => {
            json!({ "outcome": "refused", "status": status.as_u16(), "message": message })
        }
    })
}

fn pose(value: &Value, code: u64) -> Result<Value, OperationError> {
    let ok = value.is_object()
        && value["code"].as_u64() == Some(code)
        && value["room"].is_u64()
        && value["x"].is_number()
        && value["y"].is_number()
        && value["turn"].is_i64();
    if ok {
        Ok(value.clone())
    } else {
        Err(OperationError::Invalid("pose"))
    }
}

fn small<T: TryFrom<u64>>(value: &Value, field: &'static str) -> Result<T, OperationError> {
    value
        .as_u64()
        .and_then(|n| T::try_from(n).ok())
        .ok_or(OperationError::Invalid(field))
}

#[cfg(test)]
#[path = "../tests/operations_tests.rs"]
mod tests;
