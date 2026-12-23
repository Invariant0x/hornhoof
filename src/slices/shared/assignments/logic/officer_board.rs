//! F07: once the owner has agreed to the sub-goals and no task is waiting or under way, the first officer is asked
//! for more. Pure: the letter he gets and the board his reply asks for. He only adds tasks to agreed sub-goals,
//! each for someone of the team; a stopped task has its own letter. The board is written as its owner, so what he may do is limited here.

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Answer {
    add: Vec<Add>,
}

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
    #[serde(default)]
    code: bool,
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
        "No task is waiting in the queue.\nYour team:\n{}\nThe owner agreed to these sub-goals:\n{}\nTasks on the board:\n{}\nTo add tasks, reply with one JSON, in the language of the sub-goals: \
         {{\"action\":\"tasks\",\"add\":[{{\"goalId\":\"…\",\"title\":\"…\",\"detail\":\"…\",\"acceptanceCriteria\":\"…\",\"ownerIds\":[\"…\"],\"code\":false}}]}}. \
         Set code to true when the task changes the project's code. Give each task in ownerIds the id of at least one of the team. When nothing is to be done, say so in words.",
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

/// The board with the tasks the reply asks to add; a task for nobody of the team, or one the board does not take,
/// is left out. `None` when none is added.
pub(super) fn apply(reply: &str, board: &Value, team: &[&Value], stamp: u64) -> Option<Value> {
    let json = reply.get(reply.find('{')?..=reply.rfind('}')?)?;
    let value: Value = serde_json::from_str(json).ok()?;
    if value["action"] != "tasks" {
        return None;
    }
    let answer: Answer = serde_json::from_value(value).ok()?;
    let mut next = board.clone();
    for (number, add) in answer.add.into_iter().enumerate() {
        let mut owners = add.owner_ids;
        owners.retain(|id| team.iter().any(|m| m["id"] == *id));
        if owners.is_empty() {
            continue;
        }
        let mut row = json!({
            "id": format!("officer-{stamp}-{number}"),
            "goalId": add.goal_id,
            "title": add.title,
            "detail": add.detail,
            "ownerIds": owners,
            "status": "pending",
        });
        if !add.acceptance_criteria.is_empty() {
            row["acceptanceCriteria"] = json!(add.acceptance_criteria);
        }
        if add.code {
            row["code"] = json!(true);
        }
        let mut with = next.clone();
        with["items"].as_array_mut()?.push(row);
        if super::super::document::save(&super::tick(), board, with.clone()).is_ok() {
            next = with;
        }
    }
    (next != *board).then_some(next)
}

#[cfg(test)]
#[path = "../tests/officer_board_tests.rs"]
mod tests;
