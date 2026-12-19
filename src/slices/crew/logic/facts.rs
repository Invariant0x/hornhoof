//! What this slice tells the platform: its instruction compiler is the agent's own, the part of the
//! operational view that comes from the crew, and the crew bindings that workers run on.
use app_platform::{
    documents::CrewSnapshot,
    facts::{Facts, View},
};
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

fn explicit_locale(value: &Value) -> Option<String> {
    value
        .get("locale")
        .or_else(|| value.get("language"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 32
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
        .map(str::to_owned)
}

fn working_set(view: &View) -> Option<Value> {
    let crew = view.get("workspace/crew")?;
    Some(json!({
        "members": rows(&crew["members"], &["id", "kind", "managerId", "subscriptionId", "skills"]),
        "subscriptions": rows(&crew["subscriptions"], &["id", "enabled", "machineId"]),
        "machines": rows(&crew["machines"], &["id", "online"]),
    }))
}

fn crew_view(view: &View) -> Option<CrewSnapshot> {
    let crew = view.get("workspace/crew")?;
    // The language of the crew itself wins; the company settings are the fallback.
    let locale =
        explicit_locale(crew).or_else(|| view.get("workspace/settings").and_then(explicit_locale));
    Some(CrewSnapshot {
        members: rows(
            &crew["members"],
            &[
                "id",
                "name",
                "role",
                "kind",
                "subscriptionId",
                "machineId",
                "model",
                "effort",
                "prompt",
                "skills",
                "customSkills",
                "locale",
                "language",
            ],
        ),
        subscriptions: rows(
            &crew["subscriptions"],
            &[
                "id",
                "profileId",
                "provider",
                "ownerId",
                "machineId",
                "enabled",
            ],
        ),
        locale,
    })
}

pub(super) const FACTS: Facts = Facts {
    primary_instructions: true,
    working_set: Some(working_set),
    crew_view: Some(crew_view),
    ..Facts::NONE
};
