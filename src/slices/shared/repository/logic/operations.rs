//! What `contract/operations.json` lets other slices ask.
use super::api;
use app_core::access::Principal;
use app_core::fold::fold;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "line" => Ok(json!({ "env": api::line_env(&input) })),
        "told" => api::told(&input)
            .map(|()| json!({}))
            .ok_or(OperationError::Internal),
        "pushed" => api::pushed(&input)
            .map(|()| json!({}))
            .ok_or(OperationError::Internal),
        "source" => api::source(&input).ok_or(OperationError::Internal),
        "repository_shown" => Ok(json!({ "shown": documents::crew_actor(who).is_some() })),
        "name" => name_repository(who, input),
        "connect" => Ok(api::connect(&input)),
        _ => Err(OperationError::Invalid("operation")),
    }
}

fn refused(why: impl Into<Value>) -> Value {
    json!({ "refused": why.into() })
}

/// The id of the department `name` as `agent` may say where it works: its head, or the first officer.
fn headed(rows: &Value, name: &str, agent: &str, officer: bool) -> Result<String, &'static str> {
    let mut rows = rows.as_array().into_iter().flatten();
    let found = rows.find(|d| {
        d["name"]
            .as_str()
            .is_some_and(|n| fold(n) == fold(name.trim()))
    });
    let found = found.ok_or("there is no department of that name")?;
    if !officer && found["leadId"].as_str() != Some(agent) {
        return Err("only the department's head or the first officer says where it works");
    }
    Ok(found["id"].as_str().unwrap_or_default().to_owned())
}

fn name_repository(who: &Principal, mut input: Value) -> Result<Value, OperationError> {
    let agent = documents::crew_actor(who).ok_or(OperationError::Forbidden)?;
    let from = super::resources();
    let rows =
        app_platform::operations::call("shared/departments", who, "roster", json!({}), from)?;
    let officer = documents::first_officer("shared/crew").as_deref() == Some(agent);
    let name = input["department"].as_str().unwrap_or_default().to_owned();
    let id = match headed(&rows, &name, agent, officer) {
        Ok(id) => id,
        Err(why) => return Ok(refused(why)),
    };
    input["department"] = json!(id);
    let said = api::named(&input).ok_or(OperationError::Internal)?;
    if let Some(why) = said["message"].as_str() {
        return Ok(refused(why));
    }
    let done = match said["outcome"] == "keyless" {
        true => format!(
            "The address for {name} has no key, so it is not taken up: the department works in the repository it had, or in one of its own on the ship."
        ),
        false => format!("{name} has its repository."),
    };
    Ok(json!({ "department": id, "done": done }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_department_is_named_by_its_head_or_the_first_officer() {
        let rows =
            json!([{ "id": "d1", "name": "Ops", "leadId": "lev" }, { "id": "d2", "name": "Учёт" }]);
        assert_eq!(headed(&rows, " ops ", "mira", true), Ok("d1".to_owned()));
        assert_eq!(headed(&rows, "Ops", "lev", false), Ok("d1".to_owned()));
        assert!(headed(&rows, "Ops", "zed", false).is_err());
        assert_eq!(headed(&rows, "учет", "mira", true), Ok("d2".to_owned()));
        assert!(headed(&rows, "Design", "mira", true).is_err());
    }
}
