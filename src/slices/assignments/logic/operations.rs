//! What the assignments slice offers to other slices (see `contract/operations.json`): tasks are put
//! on hold and given back. The record stays written only here, through its own rule (`document::save`,
//! via `documents::commit_as`) as the principal the caller names.

#[path = "tasks.rs"]
mod tasks;
use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};
use tasks::Held;

const KEY: &str = "workspace/assignments";

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "suspend_tasks" => {
            let reason = text(&input["reason"], "reason")?;
            let ids = ids(&input["ids"])?;
            Ok(write(who, |old| tasks::hold(old, &ids, reason)))
        }
        "restore_tasks" => {
            let reason = text(&input["expectedReason"], "expectedReason")?;
            let held = held(&input["tasks"])?;
            Ok(write(who, |old| tasks::release(old, &held, reason)))
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// `{ outcome: "written", revision }`, `"unchanged"` (nothing to change) or `"refused", status, message`.
fn write(who: &Principal, edit: impl Fn(&Value) -> Option<Value>) -> Value {
    match documents::commit_as(KEY, who, edit) {
        Ok(Some(revision)) => json!({ "outcome": "written", "revision": revision }),
        Ok(None) => json!({ "outcome": "unchanged" }),
        Err((status, message)) => {
            json!({ "outcome": "refused", "status": status.as_u16(), "message": message })
        }
    }
}

fn text<'a>(value: &'a Value, field: &'static str) -> Result<&'a str, OperationError> {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(OperationError::Invalid(field))
}

fn ids(value: &Value) -> Result<Vec<&str>, OperationError> {
    let list = value.as_array().ok_or(OperationError::Invalid("ids"))?;
    list.iter().map(|id| text(id, "ids")).collect()
}

fn held(value: &Value) -> Result<Vec<Held<'_>>, OperationError> {
    let list = value.as_array().ok_or(OperationError::Invalid("tasks"))?;
    list.iter()
        .map(|task| {
            let reason = match &task["reason"] {
                Value::Null => None,
                other => Some(text(other, "tasks.reason")?),
            };
            Ok(Held {
                id: text(&task["id"], "tasks.id")?,
                status: text(&task["status"], "tasks.status")?,
                reason,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner() -> Principal {
        Principal {
            id: "captain".into(),
            name: "Captain".into(),
            email: String::new(),
            owner: true,
        }
    }

    #[test]
    fn unknown_operations_and_malformed_input_are_refused_before_any_write() {
        assert_eq!(
            handle(&owner(), "delete", json!({})),
            Err(OperationError::UnknownOperation)
        );
        assert_eq!(
            handle(&owner(), "suspend_tasks", json!({})),
            Err(OperationError::Invalid("reason"))
        );
        assert_eq!(
            handle(
                &owner(),
                "suspend_tasks",
                json!({"reason": "r", "ids": "t-1"})
            ),
            Err(OperationError::Invalid("ids"))
        );
        let bad = json!({"expectedReason": "r", "tasks": [{"id": "t", "status": ""}]});
        assert_eq!(
            handle(&owner(), "restore_tasks", bad),
            Err(OperationError::Invalid("tasks.status"))
        );
    }
}
