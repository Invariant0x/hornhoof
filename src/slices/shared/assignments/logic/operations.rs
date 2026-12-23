//! What the assignments slice offers to other slices (see `contract/operations.json`): tasks are put
//! on hold and given back, and the review of a development task is reported (F91, read only). The record stays written only here, through its own rule (`document::save`,
//! via `documents::commit_as`) as the principal the caller names.

#[path = "officer_board.rs"]
mod officer_board;
#[path = "tasks.rs"]
mod tasks;
#[path = "turns.rs"]
mod turns;
use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};
use tasks::Held;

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
        // F98: asked by machines before an agent goes to another computer, where its task's copy does not follow yet.
        "has_code_task" => {
            if !who.owner {
                return Err(OperationError::Forbidden);
            }
            let agent = text(&input["agentId"], "agentId")?;
            let records = documents::read_records(&[KEY]).ok_or(OperationError::Internal)?;
            Ok(
                json!({ "open": records.values.get(KEY).is_some_and(|board| has_code_task(board, agent)) }),
            )
        }
        // F54: asked and told by task-turns, which only carries the letters.
        "due" => due(&input),
        "turn" => told(&input),
        "review_state" => {
            // F91: asked by task-copies before integrating; only the owner integrates.
            if !who.owner {
                return Err(OperationError::Forbidden);
            }
            let task = text(&input["taskId"], "taskId")?;
            // The branch's head and the packet task-copies built for it (R1): this slice asks nobody.
            let head = match &input["head"] {
                Value::Null => None,
                head => Some(text(head, "head")?),
            };
            super::document::review_state_now(task, head, &input["packet"])
                .ok_or(OperationError::Internal)
        }
        "integration" => {
            // F07: told by task-copies after its integrate and its send; only the owner's calls.
            if !who.owner {
                return Err(OperationError::Forbidden);
            }
            if input["returned"].is_object() {
                let task = text(&input["taskId"], "taskId")?;
                let head = text(&input["returned"]["head"], "head")?;
                let notes = text(&input["returned"]["notes"], "notes")?;
                return Ok(write(&tick(), |old| {
                    turns::not_merged(old, task, head, notes)
                }));
            }
            super::document::integration_answer(who, &input)
        }
        _ => Err(OperationError::UnknownOperation),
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
    let crew = &organisation(crew, officer.as_deref())?;
    // The letter names the main goal beside the task's subgoal.
    let mut board = board.clone();
    if let Some(title) = records.values.get("shared/goals").map(|g| &g["title"]) {
        board["goal"] = title.clone();
    }
    let board = &board;
    if input["taskId"].is_null() {
        let letters = turns::due(board, crew, &excluded, officer.as_deref());
        let held = turns::held(board, crew, &excluded);
        return Ok(json!({ "letters": letters, "held": held }));
    }
    let task = text(&input["taskId"], "taskId")?;
    let agent = text(&input["agentId"], "agentId")?;
    let remark = input["remark"].as_str();
    let letters: Vec<Value> = turns::wanted(board, crew, &excluded, task, agent, remark)
        .into_iter()
        .collect();
    Ok(json!({ "letters": letters }))
}

/// What became of a task's letter. The board is written as its owner: the turn is the one it asked for.
fn told(input: &Value) -> Result<Value, OperationError> {
    // A reply about the board as a whole names no task.
    if input["taskId"].is_null() {
        return board_told(input);
    }
    let task = text(&input["taskId"], "taskId")?;
    let agent = text(&input["agent"], "agent")?;
    let id = text(&input["id"], "id")?;
    let end = match input["end"].as_str() {
        Some("started") => turns::End::Started,
        Some("answered") => turns::End::Answered(
            text(&input["answer"], "answer")?,
            Some(&input["handIn"]).filter(|h| h.is_object()),
        ),
        // `turns_lost`: the mailbox has had its three tries. Any other `why`: the turn did not start.
        Some("gone") => match input["why"].as_str().filter(|why| *why != "turns_lost") {
            Some(why) => turns::End::NoCopy(turns::no_copy(why)),
            None => turns::End::Gone,
        },
        _ => return Err(OperationError::Invalid("end")),
    };
    let owner = tick();
    let now = app_core::clock::now_ms().max(1);
    let records = documents::read_records(&["shared/crew"]).ok_or(OperationError::Internal)?;
    let crew = records
        .values
        .get("shared/crew")
        .cloned()
        .unwrap_or_default();
    let excluded = app_core::exclusion::excluded();
    let officer = first_officer(&crew).map(|(id, _)| id);
    let crew = organisation(&crew, officer.as_deref())?;
    let answered = matches!(end, turns::End::Answered(..));
    let written = write(&owner, |old| {
        turns::turn(old, &crew, &excluded, task, agent, id, end, now)
    });
    // A rule that refuses the answer would refuse it at every tick: it is a failed turn instead. A
    // conflict and a failure of the server are asked again.
    let status = written["status"].as_u64().unwrap_or(0);
    if answered && (400..500).contains(&status) && status != 409 {
        let why = written["message"].as_str().unwrap_or_default();
        let hopeless = super::document::model_refusal(why);
        return Ok(write(&owner, |old| {
            turns::refused(old, task, why, hopeless)
        }));
    }
    Ok(written)
}

/// The first officer's reply to the letter about the board: written only while that very letter is due.
fn board_told(input: &Value) -> Result<Value, OperationError> {
    let agent = text(&input["agent"], "agent")?;
    let id = text(&input["id"], "id")?;
    let answer = text(&input["answer"], "answer")?;
    let records = documents::read_records(&["shared/crew"]).ok_or(OperationError::Internal)?;
    let crew = records
        .values
        .get("shared/crew")
        .cloned()
        .unwrap_or_default();
    let officer = first_officer(&crew).map(|(id, _)| id);
    let now = app_core::clock::now_ms().max(1);
    let excluded = app_core::exclusion::excluded();
    let team = turns::team(&crew, &excluded);
    Ok(write(&tick(), |old| {
        let letter = turns::board_letter(old, officer.as_deref()?, &team)?;
        if letter["id"] != id || letter["agent"] != agent {
            return None;
        }
        officer_board::apply(answer, old, &team, now)
    }))
}

/// «Слить» or «оставить веткой» from the card: the person who decides answers there.
pub(super) fn decide(task: &str, value: &str, head: &str) -> Value {
    write(&tick(), |old| {
        turns::answered_on_card(old, task, value, head)
    })
}

/// The first officer as crew answers it in its record (`firstOfficer`): `(id, name)`, `None` when there
/// is nobody: the tasks then stay in the queue until someone reassigns them (F76).
pub(super) fn first_officer(crew: &Value) -> Option<(String, String)> {
    let id = documents::officer_of(crew)?;
    let name = crew["members"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["id"] == id)
        .and_then(|m| m["name"].as_str());
    Some((id.to_owned(), name.unwrap_or(id).to_owned()))
}

/// The writer of what the server itself decides: the tick and the card's answer.
fn tick() -> Principal {
    Principal {
        id: super::document::TICK_ACTOR.into(),
        name: "Assignments".into(),
        email: String::new(),
        owner: true,
    }
}

/// The crew with what the turns need of the departments: who is at the head of each, and the first officer.
/// Departments that cannot be asked are no departments without a head: nothing is done until they answer.
fn organisation(crew: &Value, officer: Option<&str>) -> Result<Value, OperationError> {
    let departments = app_platform::operations::call(
        "shared/departments",
        &tick(),
        "roster",
        json!({}),
        super::resources(),
    )?;
    let mut crew = crew.clone();
    crew["departments"] = departments;
    crew["officer"] = json!(officer);
    Ok(crew)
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

/// An unfinished task of `agent` that works in a repository.
fn has_code_task(board: &Value, agent: &str) -> bool {
    board["items"].as_array().into_iter().flatten().any(|task| {
        !task["repository"].is_null()
            && !matches!(task["status"].as_str(), Some("done" | "cancelled"))
            && task["ownerIds"]
                .as_array()
                .is_some_and(|owners| owners.iter().any(|o| o == agent))
    })
}

fn text<'a>(value: &'a Value, field: &'static str) -> Result<&'a str, OperationError> {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(OperationError::Invalid(field))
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
    fn only_an_unfinished_task_in_a_repository_holds_its_agent() {
        let task = |status: &str, repository: Value| json!({"items":[{"ownerIds":["mira"],"status":status,"repository":repository}]});
        assert!(has_code_task(&task("blocked", json!({"id":"r"})), "mira"));
        assert!(!has_code_task(&task("done", json!({"id":"r"})), "mira"));
        assert!(!has_code_task(&task("active", Value::Null), "mira"));
        assert!(!has_code_task(&task("active", json!({"id":"r"})), "hugo"));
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

    /// The head is asked of the departments that keep it. Their store is the one of the process, so each
    /// case runs in a process of its own with the data folder given.
    #[test]
    fn the_head_kept_by_the_departments_is_asked_and_without_one_the_first_officer() {
        if let Ok(want) = std::env::var("HH_F54_HEAD") {
            super::super::ensure_catalog();
            let answer = handle(&tick(), "due", json!({})).unwrap();
            assert_eq!(answer["letters"][0]["agent"], want.as_str(), "{answer}");
            return;
        }
        // A selective build without these slices has nothing to ask.
        if option_env!("APP_SLICE").is_some_and(|ids| {
            !["shared/crew", "shared/departments"]
                .iter()
                .all(|need| ids.split(',').any(|id| id == *need))
        }) {
            return;
        }
        let (_, module) = module_path!().split_once("::").unwrap();
        let name = format!(
            "{module}::the_head_kept_by_the_departments_is_asked_and_without_one_the_first_officer"
        );
        for (lead, want) in [(Some("oleg"), "oleg"), (None, "mira")] {
            let dir =
                std::env::temp_dir().join(format!("hh-f54-head-{}-{want}", std::process::id()));
            std::fs::create_dir_all(dir.join("state")).unwrap();
            let member = |id: &str, role: &str| json!({"id": id, "name": id, "kind": "agent", "role": role, "subscriptionId": "s"});
            let crew = json!({"firstOfficer": "mira", "subscriptions": [{"id": "s", "provider": "p"}],
                "members": [{"id": "ann", "name": "Ann", "kind": "human", "role": "Координатор"},
                    member("mira", "Первый помощник"), member("dev", "dev"), member("oleg", "lead")]});
            let board = json!({"scope": "site", "subgoals": [], "items": [{"id": "t", "title": "T",
                "detail": "", "status": "active", "ownerIds": ["dev"],
                "repository": {"departmentId": "d", "repositoryId": "r"},
                "output": {"agentId": "dev", "text": "Done", "at": 5},
                "review": {"reviewerId": "oleg", "status": "approved", "version": {"at": 5},
                    "packet": {"commit": "abc"}}}]});
            let project = json!({"revision": 1, "records": {
                "shared/crew": {"revision": 1, "value": crew},
                "shared/assignments": {"revision": 1, "value": board}}});
            let mut department =
                json!({"id": "d", "name": "D", "purpose": "", "createdAt": 1, "updatedAt": 1});
            if let Some(lead) = lead {
                department["leadId"] = json!(lead);
            }
            let departments = json!({"revision": 1, "departments": [department]});
            std::fs::write(dir.join("state/project.json"), project.to_string()).unwrap();
            std::fs::write(dir.join("state/departments.json"), departments.to_string()).unwrap();
            let ran = std::process::Command::new(std::env::current_exe().unwrap())
                .args([name.as_str(), "--exact", "--nocapture"])
                .env("APP_DATA_DIR", &dir)
                .env("HH_F54_HEAD", want)
                .output()
                .unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            let said = String::from_utf8_lossy(&ran.stdout);
            assert!(ran.status.success() && said.contains("1 passed"), "{said}");
        }
    }
}
