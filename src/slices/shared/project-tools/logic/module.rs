//! What a module is given and what is taken of its answer.
use super::model::{Report, Row};
use app_platform::storage::{SliceStore, StoreError};
use serde_json::{Map, Value, json};

const MAX_SOURCE_BYTES: usize = 64 * 1024;
/// The runner takes no more.
const MAX_INPUT_BYTES: usize = 512 * 1024;
const MAX_ROWS: usize = 50;
const MAX_POINTS: usize = 200;
const MAX_LABEL_CHARS: usize = 120;
const MAX_TEXT_CHARS: usize = 500;
/// Of one task's result.
const MAX_RESULT_CHARS: usize = 1_000;

pub(super) fn source_path(tool_id: &str, version: u32) -> String {
    format!("project-tools/{tool_id}/v{version}.json")
}

pub(super) fn check_source(source: &str) -> Result<(), &'static str> {
    if source.trim().is_empty() {
        return Err("The module source code cannot be empty");
    }
    if source.len() > MAX_SOURCE_BYTES {
        return Err("The module source code is larger than 64 KiB");
    }
    Ok(())
}

pub(super) fn save_source(
    storage: &SliceStore,
    path: &str,
    source: &str,
) -> Result<(), StoreError> {
    storage.write_json(path, &json!({ "source": source }))
}

pub(super) fn load_source(storage: &SliceStore, path: &str) -> std::io::Result<Option<String>> {
    let kept: Option<Value> = storage.read_json(path)?;
    Ok(kept.and_then(|k| k["source"].as_str().map(str::to_owned)))
}

/// The project as a module gets it, made of the board: the goal, the sub-goals, the tasks and their results.
/// A board too large for the runner goes without the results' texts.
pub(super) fn input_of(board: &Value) -> Value {
    let list = |key: &str| board[key].as_array().into_iter().flatten();
    let name_of = |key: &str, id: &Value, field: &str| {
        list(key)
            .find(|row| row["id"] == *id)
            .map_or_else(|| id.clone(), |row| row[field].clone())
    };
    let mut results = Vec::new();
    let mut tasks: Vec<Value> = list("tasks")
        .map(|task| {
            let owners = task["ownerIds"].as_array().into_iter().flatten();
            let owners: Vec<Value> = owners.map(|id| name_of("members", id, "name")).collect();
            let mut row =
                json!({ "title": task["title"], "status": task["status"], "owners": owners });
            if !task["goalId"].is_null() {
                row["subgoal"] = name_of("subgoals", &task["goalId"], "title");
            }
            let text = task["output"]["text"].as_str().unwrap_or_default().trim();
            if !text.is_empty() {
                let text: String = text.chars().take(MAX_RESULT_CHARS).collect();
                row["resultText"] = json!(text);
                results.push(row["resultText"].clone());
            }
            row
        })
        .collect();
    let goal = board["goal"].as_str().unwrap_or_default();
    let subgoals: Vec<&Value> = list("subgoals").map(|g| &g["title"]).collect();
    let input = json!({ "goals": goal, "goalTitle": goal, "subgoals": subgoals, "tasks": tasks, "results": results });
    if input.to_string().len() <= MAX_INPUT_BYTES {
        return input;
    }
    for task in &mut tasks {
        if let Some(task) = task.as_object_mut() {
            task.remove("resultText");
        }
    }
    json!({ "goals": goal, "goalTitle": goal, "subgoals": subgoals, "tasks": tasks, "results": [] })
}

fn clean(raw: &str, max: usize) -> String {
    let kept = raw
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    kept.take(max).collect::<String>().trim().to_owned()
}

fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(s) => Some(clean(s, MAX_TEXT_CHARS)),
        other => Some(clean(&other.to_string(), MAX_TEXT_CHARS)),
    }
}

/// A percent: a number, or a text such as `-1.2%`.
fn change_of(value: &Value) -> Option<f64> {
    let said = |s: &str| {
        s.trim()
            .trim_end_matches('%')
            .trim()
            .replace('−', "-")
            .parse()
            .ok()
    };
    let number = value.as_f64().or_else(|| value.as_str().and_then(said));
    number.filter(|n: &f64| n.is_finite())
}

fn row_of(row: &Map<String, Value>) -> Option<Row> {
    let label = row.get("label").or_else(|| row.get("title"))?.as_str()?;
    let label = clean(label, MAX_LABEL_CHARS);
    let value = text_of(row.get("value")?)?;
    let all = row.get("points").and_then(Value::as_array);
    let mut points: Vec<f64> = all
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .collect();
    // The latest ones: a series grows at its end.
    points.drain(..points.len().saturating_sub(MAX_POINTS));
    let change = row.get("change").and_then(change_of);
    (!label.is_empty()).then_some(Row {
        label,
        value,
        change,
        points,
    })
}

/// `{ summary, rows }` of a module's answer; one with neither shows nothing and counts as failed.
pub(super) fn report_of(output: &Value, now: u64) -> Result<Report, String> {
    let summary = output["summary"]
        .as_str()
        .map_or_else(String::new, |s| clean(s, MAX_TEXT_CHARS));
    let rows = output["rows"].as_array().into_iter().flatten();
    let rows: Vec<Row> = rows
        .filter_map(Value::as_object)
        .filter_map(row_of)
        .take(MAX_ROWS)
        .collect();
    if summary.is_empty() && rows.is_empty() {
        return Err("The module returned no summary and no rows".into());
    }
    Ok(Report {
        summary,
        rows,
        checked_at: now,
        rest: Map::new(),
    })
}
