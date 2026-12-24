//! What the start of an approved plan writes of the goal (`contract/operations.json`).

use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};

const KEY: &str = "shared/goals";

pub(super) fn handle(_: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "approved" => {
            let written = documents::commit_as(KEY, &writer(), |old| confirmed(old, &input));
            Ok(match written {
                Ok(_) => json!({}),
                Err((status, why)) => {
                    json!({ "outcome": "refused", "status": status.as_u16(), "message": why })
                }
            })
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// The record takes the goal from the owner alone; the captain's yes is written as one.
fn writer() -> Principal {
    Principal {
        id: "goals".into(),
        name: "Goals".into(),
        email: String::new(),
        owner: true,
    }
}

/// The goal as the approved plan states it, confirmed, its board empty; None when it is so already.
fn confirmed(old: &Value, input: &Value) -> Option<Value> {
    let clip = |key: &str, most| -> String {
        let word = input[key].as_str().unwrap_or_default().trim();
        word.chars().take(most).collect()
    };
    let (title, result) = (clip("title", 140), clip("result", 1200));
    if old["confirmed"] == true
        && old["title"] == title.as_str()
        && old["result"] == result.as_str()
    {
        return None;
    }
    Some(json!({
        "title": title,
        "result": result,
        "board": { "v": 2, "label": "", "glyph": "overview", "blocks": [] },
        "name": old["name"].as_str().unwrap_or("Hornhoof"),
        "onboarded": true,
        "confirmed": true,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_approved_goal_is_confirmed_once_and_passes_the_rule_of_the_record() {
        let input = json!({ "title": "Shop", "result": "It sells" });
        let goal = confirmed(&Value::Null, &input).unwrap();
        assert!(super::super::document::save(&writer(), &Value::Null, goal.clone()).is_ok());
        assert_eq!(confirmed(&goal, &input), None);
    }
}
