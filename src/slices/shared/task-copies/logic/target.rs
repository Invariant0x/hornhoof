//! Which repository a task works in: a task with `code` (of `shared/assignments`) works in the ship's
//! repository (operation `source` of `shared/repository`). No slice is imported; the record is read and
//! operations are called through the platform.

use super::copies::{Refusal, Target};
use app_core::access::Principal;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) const TASKS: &str = "shared/assignments";
const REPOSITORY: &str = "shared/repository";
const VAULT: &str = "shared/vault";
/// The `departmentId` and `repositoryId` of a copy of the ship's own repository.
pub(super) const SHIP: &str = "ship";

/// The ship's repository: its link, its branch and the vault's entry that holds its key.
pub(super) struct Ship {
    pub(super) url: String,
    pub(super) branch: String,
    pub(super) entry: String,
}

fn service() -> Principal {
    app_platform::documents::crew_principal("task-copies", "Service")
}

fn ship() -> Option<Ship> {
    let answer = app_platform::operations::call(
        REPOSITORY,
        &service(),
        "source",
        json!({}),
        super::super::resources(),
    )
    .ok()?;
    let word = |name: &str| answer[name].as_str().map(str::to_owned);
    Some(Ship {
        url: word("url")?,
        branch: word("branch")?,
        entry: word("entry")?,
    })
}

/// The login and key the server's own git reaches the ship's repository with; the vault writes it down.
pub(super) fn key(target: &Target) -> Option<(String, String)> {
    if target.department_id != SHIP {
        return None;
    }
    let ship = ship().filter(|ship| ship.url == target.url)?;
    let reason = format!("git: копия задачи {}", target.task_id);
    let got = app_platform::operations::call(
        VAULT,
        &service(),
        "secret",
        json!({ "entry": ship.entry, "reason": reason }),
        super::super::resources(),
    )
    .ok()?;
    Some((
        got["login"].as_str()?.to_owned(),
        got["secret"].as_str()?.to_owned(),
    ))
}

pub(super) fn task_of<'a>(board: &'a Value, task_id: &str) -> Result<&'a Value, Refusal> {
    board["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["id"].as_str() == Some(task_id))
        .ok_or_else(|| refuse("no_task", "Такой задачи нет"))
}

/// The ship's target for a task with `code`. A task that names a repository of a department (an earlier
/// version's) has none, like a task without code: `no_repository`.
pub(super) fn choose(board: &Value, task_id: &str, ship: Option<Ship>) -> Result<Target, Refusal> {
    let task = task_of(board, task_id)?;
    match ship {
        Some(ship) if task["code"] == true && !task["repository"].is_object() => Ok(Target {
            task_id: task_id.to_owned(),
            department_id: SHIP.to_owned(),
            repository_id: SHIP.to_owned(),
            // Another address is another mirror: the folder is named after it.
            folder: Sha256::digest(ship.url.as_bytes())[..8]
                .iter()
                .fold("r".to_owned(), |name, byte| format!("{name}{byte:02x}")),
            url: ship.url,
            base: ship.branch,
        }),
        _ => Err(refuse("no_repository", "Задаче не задан репозиторий")),
    }
}

/// Whether the task has a repository to work in at all.
pub(super) fn works(board: &Value, task_id: &str) -> Result<(), Refusal> {
    choose(board, task_id, ship()).map(drop)
}

fn refuse(code: &'static str, message: &str) -> Refusal {
    Refusal {
        code,
        message: message.to_owned(),
        files: Vec::new(),
        reason: None,
    }
}

pub(super) fn resolve(_: &Principal, task_id: &str) -> Result<Target, Refusal> {
    let records = app_platform::documents::read_records(&[TASKS])
        .ok_or_else(|| refuse("storage", "Задачи не читаются"))?;
    let board = records.values.get(TASKS).cloned().unwrap_or(Value::Null);
    choose(&board, task_id, ship())
}

/// The board of tasks as stored (empty when there is none yet), when the records can be read.
pub(super) fn board() -> Option<Value> {
    app_platform::documents::read_records(&[TASKS])
        .map(|records| records.values.get(TASKS).cloned().unwrap_or(Value::Null))
}

/// The crew members a task is assigned to (`ownerIds`), or none when the task is unknown.
pub(super) fn owners_in(board: &Value, task_id: &str) -> Vec<String> {
    board["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["id"].as_str() == Some(task_id))
        .and_then(|t| t["ownerIds"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
#[path = "../tests/ship_tests.rs"]
mod ship_tests;
