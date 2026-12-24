//! What the decor slice offers to other slices (see `contract/operations.json`): the crew moves a
//! group of furniture and the owner puts it back. The decor record stays written only here, through
//! its own rule (`document::save`, via `documents::commit_as`) as the principal the caller names.

#[path = "furniture.rs"]
mod furniture;
use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};
use std::cell::Cell;

const KEY: &str = "directions/ship/decor";

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "crew_move" => {
            let (code, to) = parse_move(&input)?;
            Ok(commit(
                who,
                |old, modules| furniture::crew_move(old, modules, code, &to),
                None,
            ))
        }
        "revert" => {
            let (code, from, to) = parse_revert(&input)?;
            let mismatch = Cell::new(false);
            Ok(commit(
                who,
                |old, modules| furniture::revert(old, modules, code, from.as_ref(), &to, &mismatch),
                Some(&mismatch),
            ))
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// `{ outcome: "written", revision }`, `"unchanged"`, `"mismatch"` (revert only: the group moved since)
/// or `"refused", status, message` (the record's own rule said no, or the write failed).
fn commit(
    who: &Principal,
    edit: impl Fn(&Value, &std::collections::BTreeSet<u8>) -> Option<Value>,
    mismatch: Option<&Cell<bool>>,
) -> Value {
    // The built modules are read at the moment of writing: the owner checks the edit against its own data.
    let modules = documents::read_records(&[])
        .map(|r| r.modules)
        .unwrap_or_default();
    match documents::commit_as(KEY, who, |old| edit(old, &modules)) {
        Ok(Some(revision)) => json!({ "outcome": "written", "revision": revision }),
        Ok(None) if mismatch.is_some_and(Cell::get) => json!({ "outcome": "mismatch" }),
        Ok(None) => json!({ "outcome": "unchanged" }),
        Err((status, message)) => {
            json!({ "outcome": "refused", "status": status.as_u16(), "message": message })
        }
    }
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

fn parse_move(input: &Value) -> Result<(u64, Value), OperationError> {
    let code = input["code"]
        .as_u64()
        .ok_or(OperationError::Invalid("code"))?;
    Ok((code, pose(&input["to"], code)?))
}

fn parse_revert(input: &Value) -> Result<(u64, Option<Value>, Value), OperationError> {
    let code = input["code"]
        .as_u64()
        .ok_or(OperationError::Invalid("code"))?;
    let from = match &input["from"] {
        Value::Null => None,
        other => Some(pose(other, code)?),
    };
    Ok((code, from, pose(&input["to"], code)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crew() -> Principal {
        documents::crew_principal("m0", "Mira")
    }

    #[test]
    fn unknown_operations_and_malformed_input_are_refused_before_any_write() {
        assert_eq!(
            handle(&crew(), "paint", json!({})),
            Err(OperationError::UnknownOperation)
        );
        assert_eq!(
            handle(&crew(), "crew_move", json!({})),
            Err(OperationError::Invalid("code"))
        );
        let bad = json!({"code": 2, "to": {"code": 3, "room": 1, "x": 1.0, "y": 1.0, "turn": 0}});
        assert_eq!(
            handle(&crew(), "crew_move", bad),
            Err(OperationError::Invalid("pose"))
        );
        let no_to = json!({"code": 2, "from": null});
        assert_eq!(
            handle(&crew(), "revert", no_to),
            Err(OperationError::Invalid("pose"))
        );
    }

    #[test]
    fn a_revert_may_come_without_a_previous_pose() {
        let to = json!({"code": 2, "room": 1, "x": 5.2, "y": -3.0, "turn": 0, "by": "m0"});
        let (code, from, parsed) =
            parse_revert(&json!({"code": 2, "from": null, "to": to})).unwrap();
        assert_eq!((code, from), (2, None));
        assert_eq!(parsed, to);
    }
}
