//! F07: once the owner has agreed to the sub-goals and no task is waiting or under way, the first officer is asked
//! for more. Pure: the letters' replies and the board they ask for. He changes the board as the captain does:
//! sub-goals, tasks, executors, states. It is written by the board's own rule.

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    add: Vec<Add>,
    #[serde(default)]
    change: Vec<Value>,
    #[serde(default)]
    goals: Vec<Value>,
}

/// What of a row a change sets: what the board's own forms edit, not results, reviews or acceptances.
const FIELDS: [&str; 11] = [
    "title",
    "detail",
    "acceptanceCriteria",
    "ownerIds",
    "status",
    "goalId",
    "priority",
    "dueOn",
    "remark",
    "reason",
    "after",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Add {
    goal_id: String,
    title: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    acceptance_criteria: String,
    #[serde(default)]
    owner_ids: Vec<String>,
    /// The tasks it follows: an id on the board, or the number of a task added by this answer, from 1.
    #[serde(default)]
    after: Value,
    /// Files of the officer's that go with the task, by id or name.
    #[serde(default)]
    files: Vec<String>,
}

fn rows<'a>(board: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    board[key].as_array().into_iter().flatten()
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or("")
}

/// Why he is asked, and the words he is asked with; `None` when there is nothing to ask. `team` is who may take a
/// task: it is told in the words only.
pub(super) fn letter(board: &Value, team: &[&Value]) -> Option<(String, String)> {
    rows(board, "subgoals").next()?;
    if rows(board, "items").any(|item| matches!(text(item, "status"), "pending" | "active")) {
        return None;
    }
    let goals: Vec<&str> = rows(board, "subgoals")
        .map(|goal| text(goal, "id"))
        .collect();
    let listed = |key: &str| -> String {
        rows(board, key)
            .map(|row| {
                format!(
                    "- {} «{}» {}",
                    text(row, "id"),
                    text(row, "title"),
                    text(row, "status")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let words = format!(
        "No task is waiting in the queue.\nYour team:\n{}\nThe owner agreed to these sub-goals:\n{}\nTasks on the board:\n{}\nAdd tasks with the board's {{\"action\":\"tasks\"}} JSON. When nothing is to be done, say so in words.",
        team.iter()
            .map(|m| format!(
                "- {} «{}» {}",
                text(m, "id"),
                text(m, "name"),
                text(m, "role")
            ))
            .collect::<Vec<_>>()
            .join("\n"),
        listed("subgoals"),
        listed("items")
    );
    Some((json!(goals).to_string(), words))
}

fn answered(reply: &str) -> Option<Answer> {
    let json = reply.get(reply.find('{')?..=reply.rfind('}')?)?;
    let value: Value = serde_json::from_str(json).ok()?;
    (value["action"] == "tasks").then(|| serde_json::from_value(value).ok())?
}

fn row_id(stamp: u64, number: usize) -> String {
    format!("officer-{stamp}-{number}")
}

/// The files the reply sets on its tasks: `(task id, ids or names)`.
pub(super) fn files(reply: &str, stamp: u64) -> Vec<(String, Vec<String>)> {
    let added = answered(reply).map(|a| a.add).unwrap_or_default();
    let changed = answered(reply).map(|a| a.change).unwrap_or_default();
    let changed = changed.into_iter().filter_map(|row| {
        let named: Vec<String> = serde_json::from_value(row["files"].clone()).ok()?;
        Some((row["id"].as_str()?.to_owned(), named))
    });
    added
        .into_iter()
        .enumerate()
        .map(|(number, add)| (row_id(stamp, number), add.files))
        .chain(changed)
        .collect()
}

/// In a list of what a task follows, the number of a task added by this answer becomes its id.
fn numbered(after: &mut Value, stamp: u64, added: usize) {
    for word in after.as_array_mut().into_iter().flatten() {
        let named = word
            .as_str()
            .map_or_else(|| word.to_string(), str::to_owned);
        *word = json!(match named.parse() {
            Ok(n @ 1..) if n <= added => row_id(stamp, n - 1),
            _ => named,
        });
    }
}

/// The board as the reply asks, `None` when nothing of it changes it; and why the rest was not taken.
pub(super) fn apply(
    reply: &str,
    board: &Value,
    team: &[&Value],
    stamp: u64,
) -> (Option<Value>, Vec<String>) {
    let Some(mut answer) = answered(reply) else {
        return (None, vec!["the act could not be read".to_owned()]);
    };
    let mut next = board.clone();
    let mut refused = Vec::new();
    let added = answer.add.len();
    for row in &mut answer.change {
        if let Some(after) = row.get_mut("after") {
            numbered(after, stamp, added);
        }
    }
    let goals = answer.goals.iter().map(|row| ("subgoals", row));
    let changes = answer.change.iter().map(|row| ("items", row));
    for (key, row) in goals.chain(changes) {
        if let Err(why) = change(&mut next, board, key, row) {
            refused.push(format!("{}: {why}", text(row, "id")));
        }
    }
    for (number, mut add) in answer.add.into_iter().enumerate() {
        let mut owners = add.owner_ids;
        owners.retain(|id| team.iter().any(|m| m["id"] == *id));
        if owners.is_empty() {
            refused.push(format!("{}: ownerIds names nobody of the team", add.title));
            continue;
        }
        let title = add.title.clone();
        let mut row = json!({
            "id": row_id(stamp, number),
            "goalId": add.goal_id,
            "title": add.title,
            "detail": add.detail,
            "ownerIds": owners,
            "status": "pending",
        });
        if !add.acceptance_criteria.is_empty() {
            row["acceptanceCriteria"] = json!(add.acceptance_criteria);
        }
        numbered(&mut add.after, stamp, added);
        if add.after.as_array().is_some_and(|after| !after.is_empty()) {
            row["after"] = add.after;
        }
        let mut with = next.clone();
        if let Some(items) = with["items"].as_array_mut() {
            items.push(row);
        }
        match super::super::document::save(&super::tick(), board, with.clone()) {
            Ok(_) => next = with,
            Err(why) => refused.push(format!("{title}: {why}")),
        }
    }
    ((next != *board).then_some(next), refused)
}

/// The row of `key` with the id of `given`, set by it; a sub-goal not there yet is added. A change the
/// board does not take is left out.
fn change(next: &mut Value, board: &Value, key: &str, given: &Value) -> Result<(), &'static str> {
    let id = given["id"].as_str().ok_or("a change without id")?;
    let mut with = next.clone();
    let list = with[key].as_array_mut().ok_or("there is no board")?;
    match list.iter_mut().find(|row| row["id"] == id) {
        Some(row) => {
            let back = !given["remark"].is_null() && given["remark"] != row["remark"];
            for field in FIELDS {
                if let Some(value) = given.get(field) {
                    row[field] = value.clone();
                }
            }
            if back {
                super::turns::count_return(row);
            }
        }
        None if key == "subgoals" => list.push(given.clone()),
        None => return Err("no such task"),
    }
    super::super::document::save(&super::tick(), board, with.clone())?;
    *next = with;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/officer_board_tests.rs"]
mod tests;
