//! The core's answers about limits and models in the shapes the page has.
use serde_json::{Value, json};

/// A month is 28 to 31 days; the core names it without a length.
const MONTH_MINUTES: u64 = 30 * 24 * 60;

fn without(status: &str) -> Value {
    json!({ "available": false, "status": status, "windows": [] })
}

pub(super) fn signed_out() -> Value {
    without("signed_out")
}

pub(super) fn unknown() -> Value {
    without("unavailable")
}

fn window(told: &Value) -> Option<Value> {
    // A disabled window lets nothing through, whatever was spent.
    let percent = match told["disabled"] == true {
        true => json!(100),
        false => told["used_percent"].is_number().then(|| told["used_percent"].clone())?,
    };
    let month = (told["window"] == "monthly").then_some(MONTH_MINUTES);
    let mut window = json!({ "percent": percent });
    if let Some(minutes) = told["minutes"].as_u64().or(month) {
        window["minutes"] = json!(minutes);
    }
    if let Some(reset) = told["reset_at"].as_u64() {
        window["reset"] = json!(reset);
    }
    Some(window)
}

fn windows(told: &Value) -> Vec<Value> {
    let all = told.as_array().into_iter().flatten();
    all.filter_map(window).collect()
}

/// `subscription.limits`. `Err`: what to say when it brought no figures.
pub(super) fn limits(told: &Value) -> Result<Value, Value> {
    match told["status"].as_str() {
        Some("available" | "blocked" | "recheck_required") => {}
        Some("disconnected") => return Err(signed_out()),
        // The sign-in is fine and may not read its usage.
        Some("no_access") => return Err(without("no_usage")),
        _ => return Err(unknown()),
    }
    let all = windows(&told["windows"]);
    let mut figures = json!({ "available": true, "windows": all });
    let groups: Vec<Value> = told["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| json!({ "name": g["name"], "windows": windows(&g["windows"]) }))
        .collect();
    // A refusal holds the whole subscription; of groups, each counts for itself.
    let refused = told["spend_control_reached"] == true
        || (told["status"] == "blocked" && groups.is_empty());
    if refused {
        figures["spent"] = json!(true);
    }
    if !groups.is_empty() {
        figures["groups"] = json!(groups);
    }
    match refused || !all.is_empty() {
        true => Ok(figures),
        false => Err(unknown()),
    }
}

/// When the refusal of `figures` ends (unix seconds); `None`: nobody can say.
pub(super) fn refused_until(figures: &Value) -> Option<u64> {
    let all = figures["windows"].as_array()?.iter();
    let full = all.filter(|w| w["percent"].as_f64() >= Some(100.0));
    let resets = full.map(|w| w["reset"].as_u64()).collect::<Option<Vec<_>>>()?;
    resets.into_iter().max()
}

/// `subscription.models`: the rows the page and the crew read. `None`: none are named.
pub(super) fn models(told: &Value) -> Option<Value> {
    let row = |id: &str, name: &str, efforts: Value, default: bool| {
        json!({ "id": id, "name": name, "efforts": efforts, "default": default })
    };
    let listed = told["models"].as_array().into_iter().flatten();
    let listed = listed.filter_map(|m| {
        let id = m["id"].as_str()?;
        let name = m["name"].as_str().unwrap_or(id);
        let efforts = m["efforts"].as_array().cloned().unwrap_or_default();
        Some(row(id, name, json!(efforts), m["default"] == true))
    });
    // Claude names aliases only; the crew record calls them `claude-<alias>`, and each takes every level.
    let aliases = told["aliases"].as_array().into_iter().flatten();
    let aliases = aliases.filter_map(Value::as_str).map(|alias| {
        let (first, rest) = alias.split_at(alias.len().min(1));
        let name = format!("Claude {}{rest}", first.to_uppercase());
        let efforts = json!(app_core::EFFORTS);
        row(&format!("claude-{alias}"), &name, efforts, alias == "opus")
    });
    let all: Vec<Value> = listed.chain(aliases).collect();
    (!all.is_empty()).then(|| json!({ "models": all }))
}

#[cfg(test)]
#[path = "../tests/figures_tests.rs"]
mod tests;
