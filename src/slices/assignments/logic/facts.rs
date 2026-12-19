//! What this slice tells the platform: its part of the operational view of the project.
use app_platform::facts::{Facts, View};
use serde_json::{Value, json};

/// The listed keys of every row of an array.
fn rows(rows: &Value, keys: &[&str]) -> Vec<Value> {
    rows.as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            let mut result = json!({});
            for key in keys {
                if let Some(v) = row.get(*key) {
                    result[*key] = v.clone();
                }
            }
            result
        })
        .collect()
}

fn working_set(view: &View) -> Option<Value> {
    let tasks = view
        .get("workspace/assignments")
        .map(|record| rows(&record["items"], &["id", "ownerIds", "status"]))
        .unwrap_or_default();
    Some(json!({ "tasks": tasks }))
}

pub(super) const FACTS: Facts = Facts {
    working_set: Some(working_set),
    ..Facts::NONE
};
