//! What the start of an approved plan and the captain's word of a failure write of the goal
//! (`contract/operations.json`).

use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};
use std::cell::Cell;

const KEY: &str = "shared/goals";
const CREW: &str = "shared/crew";

fn refused(why: &str) -> Value {
    json!({ "refused": why })
}

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "approved" => Ok(write(|old| confirmed(old, &input))),
        "fail_goal" => {
            let crew = documents::read_records(&[CREW]).ok_or(OperationError::Internal)?;
            let officer = documents::officer_of(&crew.values[CREW]);
            if officer.is_none() || officer != documents::crew_actor(who) {
                return Ok(refused("only the first officer marks the goal as failed"));
            }
            let ask = json!({ "agent": documents::crew_actor(who), "act": "goal" });
            if app_platform::operations::call(CREW, who, "may", ask, super::resources())?["allowed"]
                != true
            {
                return Ok(refused("it takes the captain's word in this turn"));
            }
            let (now, nothing) = (app_core::clock::now_ms(), Cell::new(false));
            let done = write(|old| {
                let next = failed(old, now);
                nothing.set(next.is_none() && !old["failed"].is_object());
                next
            });
            Ok(match done["message"].as_str() {
                _ if nothing.get() => refused("there is no confirmed goal to mark"),
                Some(why) => refused(why),
                None => json!({ "done": "The goal is marked as failed." }),
            })
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

fn write(change: impl Fn(&Value) -> Option<Value>) -> Value {
    match documents::commit_as(KEY, &writer(), change) {
        Ok(_) => json!({}),
        Err((status, why)) => {
            json!({ "outcome": "refused", "status": status.as_u16(), "message": why })
        }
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
        && old["failed"].is_null()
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

/// The goal marked as failed for good; None when there is no goal or it is marked already.
fn failed(old: &Value, now: u64) -> Option<Value> {
    let title = old["title"].as_str().filter(|title| !title.is_empty())?;
    if old["confirmed"] == false || old["failed"].is_object() {
        return None;
    }
    let mut goal = old.clone();
    goal["failed"] = json!({ "title": title, "at": now });
    Some(goal)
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

    #[test]
    fn a_goal_fails_once_and_no_page_save_adds_or_takes_the_failure() {
        let input = json!({ "title": "Shop", "result": "It sells" });
        let goal = confirmed(&Value::Null, &input).unwrap();
        let lost = failed(&goal, 7).unwrap();
        assert_eq!(lost["failed"], json!({ "title": "Shop", "at": 7 }));
        assert_eq!(failed(&lost, 8), None);
        assert_eq!(failed(&Value::Null, 7), None);
        let page = Principal {
            id: "captain".into(),
            ..writer()
        };
        let kept = super::super::document::save(&page, &lost, goal.clone()).unwrap();
        assert_eq!(kept.value["failed"], lost["failed"]);
        let forged = super::super::document::save(&page, &goal, lost.clone()).unwrap();
        assert!(forged.value.get("failed").is_none());
        // The same goal tried again, or another one, is written without the failure.
        let again = confirmed(&lost, &input).unwrap();
        assert!(again.get("failed").is_none());
        assert_eq!(confirmed(&again, &input), None);
        let mut renamed = lost.clone();
        renamed["title"] = json!("Next");
        let renamed = super::super::document::save(&page, &lost, renamed).unwrap();
        assert!(renamed.value.get("failed").is_none());
    }
}
