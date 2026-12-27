//! What the assignments slice offers to other slices (see `contract/operations.json`): tasks are put
//! on hold and given back, and the letters of tasks are named. The record stays written only here, through its own rule (`document::save`,
//! via `documents::commit_as`) as the principal the caller names.

#[path = "officer_board.rs"]
mod officer_board;
#[path = "tasks.rs"]
mod tasks;
#[path = "turns.rs"]
mod turns;
use app_core::access::Principal;
use app_platform::{
    documents,
    operations::{OperationError, text},
    ports::incoming::named,
};
use serde_json::{Value, json};
use tasks::Held;
pub(super) use turns::{count_return, work_id};

const KEY: &str = "shared/assignments";

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "suspend_tasks" => {
            let reason = text(&input["reason"], "reason")?;
            let ids = ids(&input["ids"])?;
            Ok(write(who, |old| tasks::hold(old, &ids, reason)))
        }
        "restore_tasks" => {
            let reason = text(&input["expectedReason"], "expectedReason")?;
            let held = held(&input["tasks"])?;
            Ok(write(who, |old| tasks::release(old, &held, reason)))
        }
        // F54: asked and told by task-turns, which only carries the letters.
        "due" => {
            computers_left();
            due(&input)
        }
        "turn" => told(&input),
        "officer" => officer_says(&input),
        "plan" => Ok(write(&tick(), |old| planned(old, &input))),
        _ => Err(OperationError::UnknownOperation),
    }
}

/// The board with the sub-goals and tasks of an approved plan that are not there yet, by their ids.
fn planned(old: &Value, input: &Value) -> Option<Value> {
    let mut next = old.as_object().cloned().unwrap_or_default();
    next.entry("scope").or_insert_with(|| json!("initial"));
    let mut added = false;
    for (key, from) in [("items", "tasks"), ("subgoals", "subgoals")] {
        let mut rows = next
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for row in input[from].as_array().into_iter().flatten() {
            if !rows.iter().any(|have| have["id"] == row["id"]) {
                rows.push(row.clone());
                added = true;
            }
        }
        next.insert(key.into(), Value::Array(rows));
    }
    added.then_some(Value::Object(next))
}

/// A computer put out runs nobody: what only its agents are on waits, and the keeper of the board hears why.
fn computers_left() {
    let Some(records) = documents::read_records(&["shared/crew"]) else {
        return;
    };
    let members = records.values.get("shared/crew").map(|c| &c["members"]);
    let away: Vec<&Value> = members
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|m| m["machineId"].as_str().is_some_and(|id| id != "local"))
        .collect();
    if away.is_empty() {
        return;
    }
    // A build without computers, or a fleet that cannot be read, holds nothing.
    let Ok(fleet) = app_platform::operations::call(
        "shared/machines",
        &tick(),
        "fleet_machines",
        json!({}),
        super::resources(),
    ) else {
        return;
    };
    let put_out = |id: &Value| {
        let mut rows = fleet.as_array().into_iter().flatten();
        rows.any(|row| row["id"] == *id && row["revoked"] == true)
    };
    let agents: Vec<&str> = away
        .into_iter()
        .filter(|m| put_out(&m["machineId"]))
        .filter_map(|m| m["id"].as_str())
        .collect();
    if !agents.is_empty() {
        write(&tick(), |old| {
            tasks::hold(old, &tasks::only_of(old, &agents), turns::LEFT)
        });
    }
}

/// The letters of the board as it stands; with `taskId`, the one the owner's button asks for.
fn due(input: &Value) -> Result<Value, OperationError> {
    // Unreadable records give no letters this tick: a letter without its goal is not sent.
    let records = documents::read_records(&["shared/crew", "shared/goals", KEY])
        .ok_or(OperationError::Internal)?;
    let (Some(board), Some(crew)) = (records.values.get(KEY), records.values.get("shared/crew"))
    else {
        return Ok(json!({ "letters": [] }));
    };
    let excluded = app_core::exclusion::excluded();
    let officer = first_officer(crew).map(|(id, _)| id);
    // The letter names the main goal beside the task's subgoal.
    let mut board = board.clone();
    if let Some(title) = records.values.get("shared/goals").map(|g| &g["title"]) {
        board["goal"] = title.clone();
    }
    board["now"] = json!(app_core::clock::now_ms());
    let board = &board;
    if input["taskId"].is_null() {
        let mut letters = turns::due(board, crew, &excluded, officer.as_deref());
        // A build without departments asks none of them.
        let departments = app_platform::operations::call(
            "shared/departments",
            &tick(),
            "roster",
            json!({}),
            super::resources(),
        )
        .unwrap_or_default();
        let asked = officer.as_deref();
        let idle = turns::department_letters(board, crew, &excluded, asked, &departments);
        letters.extend(idle);
        let held = turns::held(board, crew, &excluded);
        let left = turns::left(board, crew, &excluded);
        let members = crew["members"].as_array().into_iter().flatten();
        let gone = |id: &str| excluded.contains(id);
        let tell = documents::keeper_of(members, gone, officer.as_deref())
            .map(|keeper| turns::tells(board, crew, &excluded, keeper))
            .unwrap_or_default();
        return Ok(json!({
            "letters": letters.into_iter().map(with_files).collect::<Vec<_>>(),
            "held": held,
            "left": left,
            "tell": tell,
        }));
    }
    let task = text(&input["taskId"], "taskId")?;
    let agent = text(&input["agentId"], "agentId")?;
    let remark = input["remark"].as_str();
    let letters: Vec<Value> = turns::wanted(board, crew, &excluded, task, agent, remark)
        .into_iter()
        .map(with_files)
        .collect();
    Ok(json!({ "letters": letters }))
}

/// The letter of a task with the names of its files: the one who works on it takes them with its files command.
fn with_files(mut letter: Value) -> Value {
    let Some(task) = letter["taskId"]
        .as_str()
        .filter(|_| letter["send"] != "never")
    else {
        return letter;
    };
    let input = json!({ "thread": format!("meeting:task/{task}") });
    let told = app_platform::operations::call(
        "shared/message-media",
        &tick(),
        "names",
        input,
        super::resources(),
    );
    let names: Vec<String> = told
        .ok()
        .and_then(|told| serde_json::from_value(told["names"].clone()).ok())
        .unwrap_or_default();
    if let (false, Some(text)) = (names.is_empty(), letter["text"].as_str()) {
        letter["text"] = json!(turns::naming(text, &names));
    }
    letter
}

/// What became of a task's letter. The board is written as its owner: the turn is the one it asked for.
fn told(input: &Value) -> Result<Value, OperationError> {
    let task = text(&input["taskId"], "taskId")?;
    let agent = text(&input["agent"], "agent")?;
    let id = text(&input["id"], "id")?;
    // Neither the board nor the branch opens a file of the answer: it is named there.
    let answer = named(input["answer"].as_str().unwrap_or_default());
    let end = match input["end"].as_str() {
        Some("started") => turns::End::Started,
        Some("answered") => turns::End::Answered(
            text(&input["answer"], "answer").map(|_| answer.as_str())?,
            Some(&input["handIn"]).filter(|h| h.is_object()),
        ),
        Some("late") => turns::End::Late(input["answer"].as_str().map(|_| answer.as_str())),
        Some("told") => turns::End::Told,
        Some("waits") => turns::End::Waits(turns::no_copy(text(&input["why"], "why")?)),
        // `turns_lost`: the mailbox has had its three tries. Any other `why`: the turn did not start.
        Some("gone") => match input["why"].as_str().filter(|why| *why != "turns_lost") {
            Some(why) => turns::End::NoCopy(turns::no_copy(why)),
            None => turns::End::Gone,
        },
        _ => return Err(OperationError::Invalid("end")),
    };
    let owner = tick();
    let now = app_core::clock::now_ms().max(1);
    let answered = matches!(end, turns::End::Answered(..));
    let asked = match end {
        turns::End::Answered(answer, _) => {
            let records =
                documents::read_records(&["shared/crew"]).ok_or(OperationError::Internal)?;
            let crew = records
                .values
                .get("shared/crew")
                .cloned()
                .unwrap_or_default();
            turns::asks(&crew, &app_core::exclusion::excluded(), answer, now)
        }
        _ => None,
    };
    let end = asked.as_ref().map_or(end, |(added, note)| {
        turns::End::Asked(added, note.as_deref())
    });
    // The answer and the files go onto the task's branch first. What passes by itself is asked again; a
    // result the repository will not take stops the task and is told.
    if answered && let Some(why) = keep_result(task, &json!(answer))? {
        return Ok(write(&owner, |old| {
            turns::turn(old, task, agent, id, end, now).map(|next| turns::unkept(next, task, &why))
        }));
    }
    let written = write(&owner, |old| turns::turn(old, task, agent, id, end, now));
    // A rule that refuses the answer would refuse it at every tick: it is a failed turn instead. A
    // conflict and a failure of the server are asked again.
    let status = written["status"].as_u64().unwrap_or(0);
    if answered && (400..500).contains(&status) && status != 409 {
        let why = written["message"].as_str().unwrap_or_default();
        return Ok(write(&owner, |old| turns::refused(old, task, why)));
    }
    Ok(written)
}

/// `Some(why)`: the result is refused for good.
fn keep_result(task: &str, answer: &Value) -> Result<Option<String>, OperationError> {
    match app_platform::operations::call(
        "shared/task-copies",
        &tick(),
        "keep_result",
        json!({ "taskId": task, "answer": answer }),
        super::resources(),
    ) {
        // A build without copies has no branch to keep it on.
        Ok(_) | Err(OperationError::UnknownOwner) => Ok(None),
        Err(OperationError::Invalid(why)) if why != "busy" => Ok(Some(why.to_owned())),
        Err(_) => Err(OperationError::Internal),
    }
}

/// A change of the board from an agent's answer, which the mailbox has cut out.
fn officer_says(input: &Value) -> Result<Value, OperationError> {
    let agent = text(&input["agent"], "agent")?;
    let answer = text(&input["answer"], "answer")?;
    let records = documents::read_records(&["shared/crew"]).ok_or(OperationError::Internal)?;
    let crew = records
        .values
        .get("shared/crew")
        .cloned()
        .unwrap_or_default();
    let excluded = app_core::exclusion::excluded();
    let officer = documents::officer_of(&crew) == Some(agent);
    // Every agent aboard changes the board; its goals stay the first officer's, and not on a member's word.
    let goals = officer && input["member"] != true;
    if !officer && turns::aboard(&crew, agent, &excluded).is_none() {
        return Err(OperationError::Forbidden);
    }
    let now = app_core::clock::now_ms().max(1);
    // Why the parts not taken were not; read again if the write is tried again.
    let refused = std::cell::RefCell::new(Vec::new());
    let mut written = write(&tick(), |old| {
        let (next, why) = officer_board::apply(answer, old, &crew, &excluded, goals, now);
        refused.replace(why);
        next
    });
    let mut refused = refused.into_inner();
    if written["outcome"] == "refused" {
        refused.push(written["message"].as_str().unwrap_or_default().to_owned());
    }
    written["refused"] = json!(refused.join("; "));
    // A file may be all that is new.
    pass_files(agent, officer_board::files(answer, now));
    Ok(written)
}

/// The files the officer named go to their tasks; one they do not have is left out.
fn pass_files(agent: &str, files: Vec<(String, Vec<String>)>) {
    let who = app_platform::documents::crew_principal(agent, agent);
    for (task, files) in files {
        let thread = format!("meeting:task/{task}");
        for file in files {
            let input = json!({ "agent": agent, "file": file, "thread": thread });
            let _ = app_platform::operations::call(
                "shared/message-media",
                &who,
                "hand",
                input,
                super::resources(),
            );
        }
    }
}

/// The first officer as crew answers it in its record (`firstOfficer`): `(id, name)`, `None` when there
/// is nobody: the tasks then stay in the queue until someone reassigns them (F76).
pub(super) fn first_officer(crew: &Value) -> Option<(String, String)> {
    let id = documents::officer_of(crew)?;
    let name = documents::member_name(crew, id);
    Some((id.to_owned(), name.unwrap_or(id).to_owned()))
}

/// The writer of what the server itself decides.
fn tick() -> Principal {
    Principal {
        id: super::document::TICK_ACTOR.into(),
        name: "Assignments".into(),
        email: String::new(),
        owner: true,
    }
}

/// `{ outcome: "written", revision }`, `"unchanged"` (nothing to change) or `"refused", status, message`.
fn write(who: &Principal, edit: impl Fn(&Value) -> Option<Value>) -> Value {
    match documents::commit_as(KEY, who, edit) {
        Ok(Some(revision)) => json!({ "outcome": "written", "revision": revision }),
        Ok(None) => json!({ "outcome": "unchanged" }),
        Err((status, message)) => {
            json!({ "outcome": "refused", "status": status.as_u16(), "message": message })
        }
    }
}

fn ids(value: &Value) -> Result<Vec<&str>, OperationError> {
    let list = value.as_array().ok_or(OperationError::Invalid("ids"))?;
    list.iter().map(|id| text(id, "ids")).collect()
}

fn held(value: &Value) -> Result<Vec<Held<'_>>, OperationError> {
    let list = value.as_array().ok_or(OperationError::Invalid("tasks"))?;
    list.iter()
        .map(|task| {
            let reason = match &task["reason"] {
                Value::Null => None,
                other => Some(text(other, "tasks.reason")?),
            };
            Ok(Held {
                id: text(&task["id"], "tasks.id")?,
                status: text(&task["status"], "tasks.status")?,
                reason,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner() -> Principal {
        Principal {
            id: "captain".into(),
            name: "Captain".into(),
            email: String::new(),
            owner: true,
        }
    }

    #[test]
    fn a_plan_is_added_once() {
        let input = json!({ "subgoals": [{ "id": "s1", "title": "Site", "reason": "to sell" }],
            "tasks": [{ "id": "t1", "goalId": "s1", "title": "Pages", "detail": "", "ownerIds": ["a"], "status": "pending" }] });
        let board = planned(&Value::Null, &input).unwrap();
        assert_eq!(board["items"][0]["id"], "t1");
        assert!(super::super::document::save(&tick(), &Value::Null, board.clone()).is_ok());
        assert_eq!(planned(&board, &input), None);
    }

    #[test]
    fn unknown_operations_and_malformed_input_are_refused_before_any_write() {
        assert_eq!(
            handle(&owner(), "delete", json!({})),
            Err(OperationError::UnknownOperation)
        );
        assert_eq!(
            handle(&owner(), "suspend_tasks", json!({})),
            Err(OperationError::Invalid("reason"))
        );
        assert_eq!(
            handle(
                &owner(),
                "suspend_tasks",
                json!({"reason": "r", "ids": "t-1"})
            ),
            Err(OperationError::Invalid("ids"))
        );
        let bad = json!({"expectedReason": "r", "tasks": [{"id": "t", "status": ""}]});
        assert_eq!(
            handle(&owner(), "restore_tasks", bad),
            Err(OperationError::Invalid("tasks.status"))
        );
    }
}
