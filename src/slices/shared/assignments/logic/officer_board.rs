//! F07: once the owner has agreed to the sub-goals and no task is waiting or under way, the first officer is asked
//! for more. Pure: the letters' replies and the board they ask for. He changes the board as the captain does:
//! sub-goals, tasks, executors, states. It is written by the board's own rule.

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Default, Deserialize)]
pub(super) struct Answer {
    /// When the keeper wants the board back, in hours from now.
    #[serde(default, rename = "lookInHours")]
    look_in_hours: Option<f64>,
    #[serde(default)]
    add: Vec<Add>,
    #[serde(default)]
    pub(super) change: Vec<Value>,
    #[serde(default)]
    goals: Vec<Value>,
}

/// What of a row a change sets: what the board's own forms edit, not results, reviews or acceptances.
const FIELDS: [&str; 12] = [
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
    "responsibleId",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Add {
    #[serde(default)]
    goal_id: String,
    title: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    acceptance_criteria: String,
    #[serde(default)]
    owner_ids: Vec<String>,
    #[serde(default)]
    responsible: Option<String>,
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
    if rows(board, "items").any(super::turns::open) {
        return None;
    }
    let words = format!(
        "No task is waiting in the queue.\nYour team:\n{}",
        standing(board, team)
    );
    Some((json!(goals(board)).to_string(), words))
}

/// F103: the same for one department while others have work: it does not wait for the whole board. `None`
/// while it has a task waiting or under way, and while nobody has (the officer's letter is for that).
pub(super) fn department_letter(
    board: &Value,
    department: &Value,
    members: &[&Value],
) -> Option<(String, String)> {
    rows(board, "subgoals").next()?;
    let waiting = || rows(board, "items").filter(|item| super::turns::open(item));
    if members.is_empty()
        || waiting().any(|item| owned_by(item, members))
        || waiting().next().is_none()
    {
        return None;
    }
    let words = format!(
        "No task is waiting or under way in the department {}.\nIts agents:\n{}",
        text(department, "name"),
        standing(board, members)
    );
    Some((json!([department["id"], goals(board)]).to_string(), words))
}

/// Whether the task is one of these members'.
pub(super) fn owned_by(task: &Value, members: &[&Value]) -> bool {
    rows(task, "ownerIds").any(|owner| members.iter().any(|m| m["id"] == *owner))
}

fn goals(board: &Value) -> Vec<&str> {
    rows(board, "subgoals")
        .map(|goal| text(goal, "id"))
        .collect()
}

/// Who may take a task, the sub-goals and the tasks, as a letter tells them.
fn standing(board: &Value, team: &[&Value]) -> String {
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
    format!(
        "{}\nThe owner agreed to these sub-goals:\n{}\nTasks on the board:\n{}\n",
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
    )
}

/// What the tool `board_change` is asked; `None` when it cannot be read.
pub(super) fn asked(input: &Value) -> Option<Answer> {
    Answer::deserialize(input).ok()
}

fn row_id(stamp: u64, number: usize) -> String {
    format!("officer-{stamp}-{number}")
}

/// The files the call sets on its tasks: `(task id, ids or names)`. A task `board` did not take keeps none.
pub(super) fn files(input: &Value, board: &Value, stamp: u64) -> Vec<(String, Vec<String>)> {
    let answer = asked(input).unwrap_or_default();
    let changed = answer.change.into_iter().filter_map(|row| {
        let named: Vec<String> = serde_json::from_value(row["files"].clone()).ok()?;
        Some((row["id"].as_str()?.to_owned(), named))
    });
    let added = answer.add.into_iter().enumerate();
    added
        .map(|(number, add)| (row_id(stamp, number), add.files))
        .chain(changed)
        .filter(|(task, _)| super::super::document::row_of(board, &json!(task)).is_object())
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

/// A task as an answer adds it, without its number; `None` when `ownerIds` names nobody who can take it.
fn row_of(add: &Add, crew: &Value, excluded: &BTreeSet<String>) -> Option<Value> {
    let named = |word: &String| super::turns::named(crew, excluded, word);
    let owners: Vec<&str> = add.owner_ids.iter().filter_map(named).collect();
    if owners.is_empty() {
        return None;
    }
    let mut row = json!({
        "title": add.title,
        "detail": add.detail,
        "ownerIds": owners,
        "status": "pending",
    });
    if !add.goal_id.is_empty() {
        row["goalId"] = json!(add.goal_id);
    }
    if let Some(id) = add.responsible.as_ref().and_then(named) {
        row["responsibleId"] = json!(id);
    }
    if !add.acceptance_criteria.is_empty() {
        row["acceptanceCriteria"] = json!(add.acceptance_criteria);
    }
    Some(row)
}

/// Puts ids for the people a change names, by id or name; the word nobody who can take a task goes by is
/// returned. Whoever stands on the task already may stay.
fn name_people(
    row: &mut Value,
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
) -> Option<String> {
    let was = rows(board, "items").find(|had| had["id"] == row["id"]);
    let stands = |word: &Value| {
        was.is_some_and(|was| {
            was["responsibleId"] == *word || rows(was, "ownerIds").any(|owner| owner == word)
        })
    };
    if let Some(word) = row.get("responsible").filter(|word| word.is_string()) {
        row["responsibleId"] = word.clone();
    }
    for (key, word) in row.as_object_mut()? {
        let words = match (key.as_str(), word) {
            // An empty word names nobody: the usual person answers for the task.
            ("responsibleId", Value::String(word)) if word.trim().is_empty() => continue,
            ("ownerIds", Value::Array(words)) => words.as_mut_slice(),
            ("responsibleId", word) => std::slice::from_mut(word),
            _ => continue,
        };
        for word in words {
            let Some(said) = word.as_str().map(str::to_owned) else {
                continue;
            };
            match super::turns::named(crew, excluded, &said) {
                Some(id) => *word = json!(id),
                None if stands(word) => {}
                None => return Some(said),
            }
        }
    }
    None
}

/// The board as `by` asks, `None` when nothing of it changes it; and why the rest was not taken.
pub(super) fn apply(
    mut answer: Answer,
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    with_goals: bool,
    by: &str,
    stamp: u64,
) -> (Option<Value>, Vec<String>) {
    let mut next = board.clone();
    let mut refused = Vec::new();
    let added = answer.add.len();
    answer.change.retain_mut(|row| {
        if let Some(after) = row.get_mut("after") {
            numbered(after, stamp, added);
        }
        let stranger = name_people(row, board, crew, excluded);
        if let Some(word) = &stranger {
            let id = text(row, "id");
            refused.push(format!("{id}: {word} is nobody of the team"));
        }
        stranger.is_none()
    });
    if let Some(hours) = answer.look_in_hours.filter(|h| *h > 0.0) {
        next["look"] = json!(stamp + (hours * 3_600_000.0) as u64);
    }
    if !with_goals && !answer.goals.is_empty() {
        refused.push("goals change by the first officer, not on a member's word".to_owned());
        answer.goals.clear();
    }
    let goals = answer.goals.iter().map(|row| ("subgoals", row));
    let changes = answer.change.iter().map(|row| ("items", row));
    for (key, row) in goals.chain(changes) {
        if let Err(why) = change(&mut next, board, key, row, by) {
            refused.push(format!("{}: {why}", text(row, "id")));
        }
    }
    for (number, mut add) in answer.add.into_iter().enumerate() {
        let title = add.title.clone();
        let Some(mut row) = row_of(&add, crew, excluded) else {
            refused.push(format!("{title}: ownerIds names nobody of the team"));
            continue;
        };
        if let (Some(word), None) = (&add.responsible, row.get("responsibleId"))
            && !word.trim().is_empty()
        {
            refused.push(format!("{title}: {word} is nobody of the team"));
        }
        row["id"] = json!(row_id(stamp, number));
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
fn change(
    next: &mut Value,
    board: &Value,
    key: &str,
    given: &Value,
    by: &str,
) -> Result<(), &'static str> {
    let id = given["id"].as_str().ok_or("a change without id")?;
    let mut with = next.clone();
    let list = with[key].as_array_mut().ok_or("there is no board")?;
    match list.iter_mut().find(|row| row["id"] == id) {
        Some(row) => {
            let was = row.clone();
            for field in FIELDS {
                if let Some(value) = given.get(field) {
                    row[field] = value.clone();
                }
            }
            // Its doer knows what it changes: anybody else's change is a new letter to them.
            if key == "items" && !rows(&was, "ownerIds").any(|owner| owner == by) {
                super::super::document::revise(&was, row);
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
