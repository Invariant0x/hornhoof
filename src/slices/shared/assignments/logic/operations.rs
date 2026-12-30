//! What the assignments slice offers to other slices (see `contract/operations.json`). The record stays written
//! only here, through its own rule (`document::save`, via `documents::commit_as`).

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
    storage::Store,
    work::{MachineOfMember, machine_of_member},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tasks::Held;

const KEY: &str = "shared/assignments";

/// To the agent whose push of the own repository's base came after another's: said as git says it.
const BASE_MOVED: &str = "Another task was merged into main before your push, so main did not take it; your task's branch is kept: task-";
/// To the agent whose branch in the own repository holds commits that theirs does not continue.
const BRANCH_MOVED: &str = "The ship's branch of your task holds commits that yours do not continue, so yours were not taken; your copy keeps them. The branch: task-";

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "restore_tasks" => {
            let reason = text(&input["expectedReason"], "expectedReason")?;
            let held = held(&input["tasks"])?;
            Ok(write(who, |old| tasks::release(old, &held, reason)))
        }
        // F54: asked and told by task-turns, which only carries the letters.
        "due" => {
            computers_left();
            due()
        }
        "sent" => mark_sent(&input),
        "board_change" => Ok(board_change(&input)),
        "read_board" => {
            let records = documents::read_records(&["shared/crew", "shared/goals", KEY])
                .ok_or(OperationError::Internal)?;
            Ok(read_board(&records.values))
        }
        "plan" => Ok(write(&tick(), |old| planned(old, &input))),
        _ => Err(OperationError::UnknownOperation),
    }
}

/// The goal, the sub-goals and the tasks as they stand, with who is aboard or waits to be, and on which
/// subscriptions somebody can be.
fn read_board(records: &std::collections::BTreeMap<String, Value>) -> Value {
    let of = |key: &str, field: &str| records.get(key).map_or(&Value::Null, |r| &r[field]);
    let list = |field| of("shared/crew", field).as_array().into_iter().flatten();
    let name = |field, id: &Value| {
        list(field)
            .find(|row| row["id"] == *id)
            .map(|row| &row["name"])
    };
    let member = |m: &Value| {
        let mut row = json!({
            "id": m["id"], "name": m["name"], "kind": m["kind"], "role": m["role"],
            "department": m["department"], "subscription": name("subscriptions", &m["subscriptionId"]),
            "round": m["memoryResetAt"], "votes": m["memoryVotes"], "excluded": m["excluded"],
        });
        if let Some(row) = row.as_object_mut() {
            row.retain(|_, value| !value.is_null());
        }
        row
    };
    let waiting = list("hiring").map(|hire| {
        let mut row = member(&hire["person"]);
        row["waiting"] = json!(true);
        row
    });
    let members: Vec<Value> = list("members").map(member).chain(waiting).collect();
    let subscriptions: Vec<Value> = list("subscriptions")
        .filter(|s| s["enabled"] == true)
        .map(|s| {
            json!({ "id": s["id"], "name": s["name"], "provider": s["provider"],
                "computer": name("machines", &s["machineId"]) })
        })
        .collect();
    let board = json!({
        "goal": of("shared/goals", "title"),
        "subgoals": of(KEY, "subgoals"),
        "tasks": of(KEY, "items"),
        "members": members,
        "subscriptions": subscriptions,
    });
    json!({ "done": board.to_string() })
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

/// The letters of the board as it stands.
fn due() -> Result<Value, OperationError> {
    // Unreadable records give no letters this tick: a letter without its goal is not sent.
    let records = documents::read_records(&["shared/crew", "shared/goals", KEY])
        .ok_or(OperationError::Internal)?;
    let (Some(board), Some(crew)) = (records.values.get(KEY), records.values.get("shared/crew"))
    else {
        return Ok(json!({ "letters": [] }));
    };
    let excluded = app_core::exclusion::excluded();
    let officer = documents::officer_of(crew);
    // The letter names the main goal beside the task's subgoal.
    let mut board = board.clone();
    if let Some(title) = records.values.get("shared/goals").map(|g| &g["title"]) {
        board["goal"] = title.clone();
    }
    board["now"] = json!(app_core::clock::now_ms());
    let board = &seated(board);
    let mut letters = turns::due(board, crew, &excluded, officer);
    // A build without departments asks none of them.
    let departments = app_platform::operations::call(
        "shared/departments",
        &tick(),
        "roster",
        json!({}),
        super::resources(),
    )
    .unwrap_or_default();
    letters.extend(turns::department_letters(
        board,
        crew,
        &excluded,
        officer,
        &departments,
    ));
    Ok(json!({
        "letters": letters.into_iter().filter_map(|letter| with_copy(letter, board)).collect::<Vec<_>>(),
    }))
}

/// The letter of a task's work names the folder of its copy and its files; `None` while the copy cannot be
/// had, which the card says.
fn with_copy(mut letter: Value, board: &Value) -> Option<Value> {
    if letter["work"] != true {
        // The only other letter of a task says that it is cancelled.
        if let (Some(task), Some(agent)) = (letter["taskId"].as_str(), letter["agent"].as_str()) {
            release_copy(task, agent);
        }
        return Some(letter);
    }
    let task = letter["taskId"].as_str()?.to_owned();
    let agent = letter["agent"].as_str()?.to_owned();
    let answer = app_platform::operations::call(
        "shared/task-copies",
        &app_platform::documents::crew_principal(&agent, &agent),
        "path_of",
        json!({ "taskId": task }),
        super::resources(),
    );
    // A build without copies has no folder to name.
    let mut answer = match answer {
        Err(OperationError::UnknownOwner) => Value::Null,
        answer => answer.ok()?,
    };
    if answer["outcome"] == "ready" && away(&agent) {
        answer = brought(&task, &agent, answer);
    }
    // `busy` passes by itself.
    if answer["reason"] == "busy" {
        return None;
    }
    let why = (answer["outcome"] == "refused")
        .then(|| turns::no_copy(answer["reason"].as_str().unwrap_or_default()));
    let had = board["items"].as_array().into_iter().flatten();
    let had = had.into_iter().find(|row| row["id"] == task.as_str())?;
    let shown = had["reason"].as_str();
    if why != shown && (why.is_some() || shown.is_some_and(turns::for_want_of_copy)) {
        write(&tick(), |old| {
            on_task(old, &task, |row| match why {
                Some(why) => row["reason"] = json!(why),
                None => drop(row.as_object_mut().map(|row| row.remove("reason"))),
            })
        });
    }
    if why.is_some() || answer["outcome"] == "ready" && !hold_copy(&task, &agent) {
        return None;
    }
    let mut text = letter["text"].as_str()?.to_owned();
    text.push_str(&copy_lines(&answer));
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
    if !names.is_empty() {
        text = turns::naming(&text, &names);
    }
    letter["text"] = json!(text);
    Some(letter)
}

/// `board` with what the place of a task's letter is judged by: `computers` and `held` (see `turns::place`).
fn seated(mut board: Value) -> Value {
    let computers = computers();
    let mut held = Vec::new();
    let tasks = board["items"].as_array().into_iter().flatten();
    for task in tasks.filter(|task| task["sent"].is_string() && turns::open(task)) {
        let was = task["on"].as_str().unwrap_or_default();
        for agent in task["ownerIds"].as_array().into_iter().flatten() {
            let Some(agent) = agent.as_str() else {
                continue;
            };
            let moved = computers[agent].as_str().is_some_and(|now| now != was);
            if moved && at_turn(agent, was) {
                held.push(json!([agent, was]));
            }
        }
    }
    board["computers"] = computers;
    board["held"] = held.into();
    board
}

/// Whether a letter that the agent is not done with is still with the core of `computer`.
fn at_turn(agent: &str, computer: &str) -> bool {
    let input = json!({ "agent": agent, "computer": computer });
    app_platform::operations::call("shared/inbox", &tick(), "at_turn", input, super::resources())
        .is_ok_and(|said| said["yes"] == true)
}

/// Where each member sits: the id of a connected computer, empty for the ship, nothing while that is not known.
fn computers() -> Value {
    let crew = documents::crew_snapshot(&Store::current()).ok().flatten();
    let on = |member: &Value| {
        let id = member["id"].as_str()?;
        match machine_of_member(crew.as_ref()?, id) {
            MachineOfMember::Machine(machine) => Some((id.to_owned(), json!(machine))),
            MachineOfMember::Local => Some((id.to_owned(), json!(""))),
            MachineOfMember::Unbound => None,
        }
    };
    let members = crew.iter().flat_map(|crew| &crew.members);
    Value::Object(members.filter_map(on).collect())
}

/// Whether `agent` works on a connected computer.
fn away(agent: &str) -> bool {
    computers()[agent].as_str().is_some_and(|id| !id.is_empty())
}

/// The ship's copy of `task` brought to the computer of `agent`: the answer of `path_of` as it stands there.
/// Refused while the computer does not answer: the letter waits and the card says why.
fn brought(task: &str, agent: &str, answer: Value) -> Value {
    let input = json!({ "agent": agent, "taskId": task });
    let told = app_platform::operations::call(
        "shared/machines",
        &tick(),
        "task_bring",
        input,
        super::resources(),
    );
    match told {
        Ok(told) => match told["folder"].as_str() {
            Some(folder) => moved(answer, folder),
            None => json!({ "outcome": "refused", "reason": told["refused"] }),
        },
        Err(_) => json!({ "outcome": "refused", "reason": "away" }),
    }
}

/// The paths of a copy of the ship, under `folder` instead.
fn moved(mut answer: Value, folder: &str) -> Value {
    let Some(from) = answer["folder"].as_str().map(str::to_owned) else {
        return answer;
    };
    for field in ["folder", "rules", "skills"] {
        if let Some(path) = answer[field].as_str() {
            answer[field] = json!(path.replacen(&from, folder, 1));
        }
    }
    answer
}

/// What the letter says of the copy: its folder, and the rules and skills it holds.
fn copy_lines(answer: &Value) -> String {
    [
        ("folder", "\nThe folder of your copy: "),
        ("rules", "\nIts rules: "),
        ("skills", "\nIts skills: "),
    ]
    .into_iter()
    .filter_map(|(field, name)| Some(format!("{name}{}", answer[field].as_str()?)))
    .collect()
}

/// The token of the mark that keeps the copy of `task` busy: one for the task, so another doer's mark takes
/// the place of the earlier one.
fn copy_token(task: &str) -> String {
    app_platform::ports::linking::hex(&Sha256::digest(task)[..16])
}

/// The copy of `task` is busy from its letter on. `false`: it cannot be had now, and the letter waits.
fn hold_copy(task: &str, agent: &str) -> bool {
    app_platform::operations::open(
        "shared/task-copies",
        &app_platform::documents::crew_principal(agent, agent),
        "open_copy",
        json!({ "taskId": task, "taskTurn": "work", "turnToken": copy_token(task) }),
        super::resources(),
    )
    .is_ok()
}

/// The work on `task` is handed in, or the task is taken off: its copy is busy no more.
fn release_copy(task: &str, agent: &str) {
    let _ = app_platform::operations::call(
        "shared/task-copies",
        &app_platform::documents::crew_principal(agent, agent),
        "end_turn",
        json!({ "taskId": task, "turnToken": copy_token(task) }),
        super::resources(),
    );
}

/// The board with the row of `task` changed; `None` when nothing is.
fn on_task(old: &Value, task: &str, edit: impl Fn(&mut Value)) -> Option<Value> {
    let mut next = old.clone();
    let mut rows = next["items"].as_array_mut()?.iter_mut();
    let row = rows.find(|row| row["id"] == task)?;
    edit(row);
    (next != *old).then_some(next)
}

/// The letter of a task is in its agent's box: the same one is not put again.
fn mark_sent(input: &Value) -> Result<Value, OperationError> {
    let task = text(&input["taskId"], "taskId")?;
    let id = text(&input["id"], "id")?;
    let records = documents::read_records(&[KEY]).ok_or(OperationError::Internal)?;
    let seen = seated(records.values.get(KEY).cloned().unwrap_or_default());
    Ok(write(&tick(), |old| {
        let mut board = old.clone();
        board["computers"] = seen["computers"].clone();
        board["held"] = seen["held"].clone();
        on_task(old, task, |row| turns::written(&board, row, id))
    }))
}

/// The tool of the agents: changes the board, and says how a task of one's own stands.
fn board_change(input: &Value) -> Value {
    change(input).unwrap_or_else(|why| json!({ "refused": why }))
}

fn change(input: &Value) -> Result<Value, String> {
    let agent = input["agent"].as_str().unwrap_or_default();
    let records = documents::read_records(&["shared/crew"]).ok_or("the crew cannot be read now")?;
    let crew = records
        .values
        .get("shared/crew")
        .cloned()
        .unwrap_or_default();
    let excluded = app_core::exclusion::excluded();
    let officer = documents::officer_of(&crew) == Some(agent);
    if !officer && turns::aboard(&crew, agent, &excluded).is_none() {
        return Err("you are not aboard".into());
    }
    let mut input = input.clone();
    let handed = own_states(&mut input, agent)?;
    officer_board::asked(&input).ok_or("the change could not be read")?;
    // Every agent aboard changes the board; its goals are the first officer's, and not beyond the right of the
    // people whose letters are being answered.
    let goals = officer && may_change_goals(agent);
    let now = app_core::clock::now_ms().max(1);
    // Why the parts not taken were not; read again if the write is tried again.
    let refused = std::cell::RefCell::new(Vec::new());
    let written = write(&tick(), |old| {
        let answer = officer_board::asked(&input)?;
        let (next, why) = officer_board::apply(answer, old, &crew, &excluded, goals, agent, now);
        refused.replace(why);
        next
    });
    let mut refused = refused.into_inner();
    if written["outcome"] == "refused" {
        refused.push(written["message"].as_str().unwrap_or_default().to_owned());
    }
    // A file may be all that is new.
    if let Some(board) = documents::read_records(&[KEY]).and_then(|r| r.values.get(KEY).cloned()) {
        pass_files(agent, officer_board::files(&input, &board, now));
    }
    if !refused.is_empty() {
        return Err(refused.join("; "));
    }
    Ok(json!({ "done": match handed {
        0 => "The board is written.".to_owned(),
        _ => "The result is taken; it waits for a decision.".to_owned(),
    } }))
}

/// Takes the states of the agent's own tasks out of the change: `begun` is the board's "active", and `done`
/// hands the work in. How many were handed in.
fn own_states(input: &mut Value, agent: &str) -> Result<usize, String> {
    // `get_mut`: indexing would write `"change": null`, with which no answer can be read.
    let Some(rows) = input.get_mut("change").and_then(Value::as_array_mut) else {
        return Ok(0);
    };
    let board = documents::read_records(&[KEY])
        .and_then(|mut records| records.values.remove(KEY))
        .unwrap_or_default();
    let mut handed = 0;
    for row in rows {
        let task = board["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|task| task["id"] == row["id"]);
        match row["status"].as_str() {
            Some("begun") => row["status"] = json!("active"),
            // Only somebody else's "done" accepts a result: the doer's own hands the work in, again too.
            Some("done") if task.is_some_and(|task| hands_in(task, agent)) => {
                let id = row["id"].as_str().unwrap_or_default().to_owned();
                hand_in(&id, agent, row["result"].as_str().unwrap_or_default())?;
                handed += 1;
                if let Some(fields) = row.as_object_mut() {
                    fields.remove("status");
                    fields.remove("remark");
                }
            }
            _ => {}
        }
    }
    Ok(handed)
}

/// Whether `done` of `agent` hands their work in: the task is theirs and no result of it is closed already.
fn hands_in(task: &Value, agent: &str) -> bool {
    let owners = task["ownerIds"].as_array();
    let theirs = owners.is_some_and(|owners| owners.iter().any(|owner| owner == agent));
    theirs && (task["status"] != "done" || turns::undecided(task).is_none())
}

/// The work of `agent` on `task` goes onto the task's branch and its result onto the card.
fn hand_in(task: &str, agent: &str, result: &str) -> Result<(), String> {
    // Neither the board nor the branch opens a file of the result: it is named there.
    let result = named(result);
    if result.trim().is_empty() {
        return Err("\"result\" says what was done".into());
    }
    let mut asked = json!({ "agent": agent, "taskId": task });
    // The work is where the copy of the last letter is: it may be a computer the agent has left.
    let records = documents::read_records(&[KEY]).ok_or("the board cannot be read now")?;
    let rows = records.values.get(KEY).and_then(|board| board["items"].as_array());
    let row = rows.into_iter().flatten().find(|row| row["id"] == task);
    let computer = match row.filter(|row| row["sent"].is_string()) {
        Some(row) => row["on"].clone(),
        None => computers()[agent].clone(),
    };
    let told = if computer.as_str().is_some_and(|id| !id.is_empty()) {
        asked["computer"] = computer;
        app_platform::operations::call(
            "shared/machines",
            &tick(),
            "task_take",
            asked,
            super::resources(),
        )
    } else {
        app_platform::operations::call(
            "shared/providers",
            &tick(),
            "hand_in",
            asked,
            super::resources(),
        )
    };
    let handed = match told {
        Ok(said) if said["refused"].is_string() => {
            json!({ "outcome": "refused", "reason": said["refused"] })
        }
        Ok(said) => said["handIn"].clone(),
        // A build without copies has nothing to take.
        Err(OperationError::UnknownOwner) => Value::Null,
        Err(_) => return Err("the work cannot be taken now".into()),
    };
    if handed["outcome"] == "refused" {
        return Err(match handed["reason"].as_str() {
            Some("base_moved") => format!("{BASE_MOVED}{task}."),
            Some("branch_moved") => format!("{BRANCH_MOVED}{task}."),
            why => format!("the work was not taken: {}", why.unwrap_or("unknown")),
        });
    }
    // The result and the files go onto the task's branch first.
    match app_platform::operations::call(
        "shared/task-copies",
        &tick(),
        "keep_result",
        json!({ "taskId": task, "answer": result }),
        super::resources(),
    ) {
        Ok(_) | Err(OperationError::UnknownOwner) => {}
        Err(OperationError::Invalid(why)) => {
            return Err(format!(
                "the result is not written to the repository: {why}"
            ));
        }
        Err(_) => return Err("the result cannot be written now".into()),
    }
    let now = app_core::clock::now_ms().max(1);
    let written = write(&tick(), |old| {
        on_task(old, task, |row| {
            row["status"] = json!("active");
            row["output"] = json!({ "agentId": agent, "text": result, "at": now });
            if let Some(fields) = row.as_object_mut() {
                fields.remove("remark");
                fields.remove("reason");
                fields.remove("handIn");
            }
            if handed.is_object() {
                row["handIn"] = handed.clone();
            }
        })
    });
    if written["outcome"] == "refused" {
        return Err(written["message"].as_str().unwrap_or_default().to_owned());
    }
    release_copy(task, agent);
    Ok(())
}

/// Whether nobody whose letters `agent` answers lacks the right to the goals; asked of crew.
fn may_change_goals(agent: &str) -> bool {
    app_platform::operations::call(
        "shared/crew",
        &app_platform::documents::crew_principal(agent, agent),
        "may",
        json!({ "agent": agent, "act": "goals" }),
        super::resources(),
    )
    .is_ok_and(|said| said["allowed"] == true)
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
    #[test]
    fn the_paths_of_a_copy_are_those_of_the_computer_it_was_brought_to() {
        let ship = json!({ "outcome": "ready", "folder": "/a/t", "rules": "/a/t/AGENTS.md" });
        let there = moved(ship, "/b/t");
        assert_eq!((&there["folder"], &there["rules"]), (&json!("/b/t"), &json!("/b/t/AGENTS.md")));
    }

    use super::*;

    #[test]
    fn a_doers_own_done_never_accepts_their_result() {
        let task = |status: &str, result: Option<&str>| {
            let mut task = json!({ "id": "t1", "ownerIds": ["a"], "status": status });
            if let Some(text) = result {
                task["output"] = json!({ "agentId": "a", "text": text, "at": 1 });
            }
            task
        };
        for open in ["pending", "active", "blocked"] {
            for result in [None, Some("waits")] {
                assert!(hands_in(&task(open, result), "a"), "{open} {result:?}");
                let other = hands_in(&task(open, result), "b");
                assert!(!other, "somebody else's accepts");
            }
        }
        // Closed by another: a repeat opens nothing again.
        assert!(!hands_in(&task("done", Some("accepted")), "a"));
        assert!(hands_in(&task("done", None), "a"));
    }

    fn owner() -> Principal {
        Principal {
            id: "captain".into(),
            name: "Captain".into(),
            email: String::new(),
            owner: true,
        }
    }

    #[test]
    fn the_letter_names_what_the_copy_holds() {
        let folder = "\nThe folder of your copy: /c";
        let all = json!({ "folder": "/c", "rules": "/c/AGENTS.md", "skills": "/c/.agents/skills" });
        assert_eq!(
            copy_lines(&all),
            format!("{folder}\nIts rules: /c/AGENTS.md\nIts skills: /c/.agents/skills")
        );
        assert_eq!(copy_lines(&json!({ "folder": "/c" })), folder);
        assert_eq!(
            copy_lines(&json!({ "folder": "/c", "rules": "/c/CLAUDE.md" })),
            format!("{folder}\nIts rules: /c/CLAUDE.md")
        );
    }

    #[test]
    fn a_call_that_only_adds_can_be_read() {
        let mut input = json!({ "add": [{ "title": "Pages", "ownerIds": ["a"] }] });
        own_states(&mut input, "a").unwrap();
        assert!(officer_board::asked(&input).is_some());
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
            handle(&owner(), "restore_tasks", json!({})),
            Err(OperationError::Invalid("expectedReason"))
        );
        let bad = json!({"expectedReason": "r", "tasks": [{"id": "t", "status": ""}]});
        assert_eq!(
            handle(&owner(), "restore_tasks", bad),
            Err(OperationError::Invalid("tasks.status"))
        );
    }

    #[test]
    fn the_board_is_read_with_who_the_ids_are() {
        let records = [
            (
                "shared/crew",
                json!({ "members": [{ "id": "a1", "name": "Ada", "prompt": "secret" }] }),
            ),
            ("shared/goals", json!({ "title": "Shop" })),
            (
                KEY,
                json!({ "subgoals": [], "items": [{ "id": "t1", "ownerIds": ["a1"] }] }),
            ),
        ];
        let records = records
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
        let done = read_board(&records);
        let board: Value = serde_json::from_str(done["done"].as_str().unwrap()).unwrap();
        assert_eq!(board["goal"], "Shop");
        assert_eq!(board["tasks"][0]["id"], "t1");
        assert_eq!(board["members"], json!([{ "id": "a1", "name": "Ada" }]));
    }

    #[test]
    fn the_board_names_who_waits_and_where_one_can_be_hired() {
        let crew = json!({
            "members": [{ "id": "a1", "name": "Ada", "role": "Pilot", "subscriptionId": "s1" }],
            "hiring": [{ "person": { "id": "h1", "name": "Bo" } }],
            "machines": [{ "id": "local", "name": "Ship" }],
            "subscriptions": [
                { "id": "s1", "name": "Max", "provider": "Claude", "machineId": "local", "enabled": true },
                { "id": "s2", "name": "Off", "enabled": false },
            ],
        });
        let records = [("shared/crew".to_owned(), crew)].into_iter().collect();
        let done = read_board(&records);
        let board: Value = serde_json::from_str(done["done"].as_str().unwrap()).unwrap();
        assert_eq!(board["members"][0]["subscription"], "Max");
        assert_eq!(
            board["members"][1],
            json!({ "id": "h1", "name": "Bo", "waiting": true })
        );
        assert_eq!(
            board["subscriptions"],
            json!([{ "id": "s1", "name": "Max", "provider": "Claude", "computer": "Ship" }])
        );
    }
}
