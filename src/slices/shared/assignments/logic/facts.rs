//! What this slice tells the platform: its part of the operational view of the project.
use app_platform::facts::{Facts, View, rows};
use serde_json::{Value, json};

fn working_set(view: &View) -> Option<Value> {
    let tasks = view
        .get("shared/assignments")
        .map(|record| rows(&record["items"], &["id", "ownerIds", "status"]))
        .unwrap_or_default();
    Some(json!({ "tasks": tasks }))
}

pub(super) const FACTS: Facts = Facts {
    working_set: Some(working_set),
    ..Facts::NONE
};
