//! What the crew slice offers to other slices (see `contract/operations.json`): an agent joins the
//! crew and an unsubscribed agent leaves it. The crew record stays written only here, through its own
//! rule (`document::save`, via `documents::commit_as`) as the principal the caller names.

#[path = "agents.rs"]
mod agents;
use agents::{Enrolled, Enrollment};
use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};
use std::cell::RefCell;

const KEY: &str = "shared/crew";

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "vote" => Ok(super::api::decisions::vote(who, input)),
        "hire_step" => super::api::hire::step(who, &input),
        "enroll_agent" => {
            let spec = parse_enroll(&input)?;
            let seen = RefCell::new(None);
            let written = documents::commit_as(KEY, who, |old| agents::enroll(old, &spec, &seen));
            Ok(match (written, seen.into_inner()) {
                (Err((status, message)), _) => refused(status.as_u16(), &message),
                (Ok(_), Some(Enrolled::Added(name))) => {
                    json!({ "outcome": "enrolled", "name": name })
                }
                (Ok(_), Some(Enrolled::Exists)) => json!({ "outcome": "exists" }),
                (Ok(_), Some(Enrolled::Collision)) => json!({ "outcome": "collision" }),
                (Ok(_), None) => json!({ "outcome": "unchanged" }),
            })
        }
        "remove_unsubscribed_agent" => {
            let id = text(&input["id"], "id")?;
            let prefix = text(&input["promptPrefix"], "promptPrefix")?;
            Ok(
                match documents::commit_as(KEY, who, |old| agents::remove_agent(old, id, prefix)) {
                    Ok(Some(_)) => json!({ "outcome": "removed" }),
                    Ok(None) => json!({ "outcome": "not_removable" }),
                    Err((status, message)) => refused(status.as_u16(), &message),
                },
            )
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

fn refused(status: u16, message: &str) -> Value {
    json!({ "outcome": "refused", "status": status, "message": message })
}

fn text<'a>(value: &'a Value, field: &'static str) -> Result<&'a str, OperationError> {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(OperationError::Invalid(field))
}

fn parse_enroll(input: &Value) -> Result<Enrollment<'_>, OperationError> {
    let member = &input["member"];
    text(&member["id"], "member.id")?;
    text(&member["name"], "member.name")?;
    if member["kind"] != "agent" {
        return Err(OperationError::Invalid("member.kind"));
    }
    Ok(Enrollment {
        member,
        name_suffix: text(&input["nameSuffix"], "nameSuffix")?,
        origin_prefix: text(&input["originPrefix"], "originPrefix")?,
        origin_contains: text(&input["originContains"], "originContains")?,
    })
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
            handle(&owner(), "hire", json!({})),
            Err(OperationError::UnknownOperation)
        );
        assert_eq!(
            handle(&owner(), "enroll_agent", json!({})),
            Err(OperationError::Invalid("member.id"))
        );
        let human = json!({"member": {"id": "a", "name": "A", "kind": "human"}});
        assert_eq!(
            handle(&owner(), "enroll_agent", human),
            Err(OperationError::Invalid("member.kind"))
        );
        let no_origin =
            json!({"member": {"id": "a", "name": "A", "kind": "agent"}, "nameSuffix": "p"});
        assert_eq!(
            handle(&owner(), "enroll_agent", no_origin),
            Err(OperationError::Invalid("originPrefix"))
        );
        assert_eq!(
            handle(&owner(), "remove_unsubscribed_agent", json!({"id": "a"})),
            Err(OperationError::Invalid("promptPrefix"))
        );
    }
}
