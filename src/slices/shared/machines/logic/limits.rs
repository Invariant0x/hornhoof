//! The tool `limits`: how much is left of each subscription of the ship, on whichever computer it is, by the same
//! figures as the subscription's card (`rates`).
use serde_json::{Value, json};

/// The subscriptions of the crew record with what `rates(machine, profile)` says of each.
pub(super) fn told(crew: &Value, rates: impl Fn(&str, &str) -> Option<Value>) -> Value {
    let rows = crew["subscriptions"].as_array().into_iter().flatten();
    let rows = rows.filter_map(|sub| {
        let profile = sub["profileId"].as_str()?;
        let machine = sub["machineId"].as_str().unwrap_or("local");
        let mut row = json!({ "name": sub["name"], "provider": sub["provider"] });
        let Some(said) = rates(machine, profile) else {
            row["status"] = json!("its computer does not answer");
            return Some(row);
        };
        row["limits"] = said;
        Some(row)
    });
    json!({ "done": Value::Array(rows.collect()).to_string() })
}

#[cfg(test)]
#[path = "../tests/limits_tests.rs"]
mod tests;
