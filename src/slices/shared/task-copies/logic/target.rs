//! Which repository a task works in. A department's `repository` named by the task, confirmed by the department
//! (`repository_of`), else for a task with `code` (of `shared/assignments`) the ship's repository (operation
//! `source` of `shared/repository`). No slice is imported; the record is read and operations are called through
//! the platform.

use super::copies::{Refusal, Target};
use app_core::access::Principal;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) const TASKS: &str = "shared/assignments";
const DEPARTMENTS: &str = "shared/departments";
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

fn task_of<'a>(board: &'a Value, task_id: &str) -> Result<&'a Value, Refusal> {
    board["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["id"].as_str() == Some(task_id))
        .ok_or_else(|| refuse("no_task", "Такой задачи нет"))
}

/// The ship's target for a task with `code` and no repository of its own; `None` when the task names a
/// department's one.
pub(super) fn choose(
    board: &Value,
    task_id: &str,
    ship: Option<Ship>,
) -> Result<Option<Target>, Refusal> {
    let task = task_of(board, task_id)?;
    if task["repository"].is_object() {
        return Ok(None);
    }
    match ship {
        Some(ship) if task["code"] == true => Ok(Some(Target {
            task_id: task_id.to_owned(),
            department_id: SHIP.to_owned(),
            repository_id: SHIP.to_owned(),
            // Another address is another mirror: the folder is named after it.
            folder: Sha256::digest(ship.url.as_bytes())[..8]
                .iter()
                .fold("r".to_owned(), |name, byte| format!("{name}{byte:02x}")),
            url: ship.url,
            base: ship.branch,
        })),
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

pub(super) fn resolve(who: &Principal, task_id: &str) -> Result<Target, Refusal> {
    let records = app_platform::documents::read_records(&[TASKS])
        .ok_or_else(|| refuse("storage", "Задачи не читаются"))?;
    let board = records.values.get(TASKS).cloned().unwrap_or(Value::Null);
    if let Some(target) = choose(&board, task_id, ship())? {
        return Ok(target);
    }
    let (department_id, repository_id) = binding(&board, task_id)?;
    let answer = app_platform::operations::call(
        DEPARTMENTS,
        who,
        "repository_of",
        json!({ "departmentId": department_id, "repositoryId": repository_id }),
        super::super::resources(),
    )
    .map_err(|_| refuse("not_allowed", "Отдел не подтвердил репозиторий задачи"))?;
    target(task_id, &department_id, &answer)
}

/// The rules of the project's checks the department gives the task's repository now: asked again of
/// `repository_of`, as the principal the step acts for; none when the department gives none, does not
/// answer, or gives anything but a whole valid rule.
pub(super) fn rules(who: &Principal, target: &Target) -> Option<super::checks::CheckRule> {
    let answer = app_platform::operations::call(
        DEPARTMENTS,
        who,
        "repository_of",
        json!({ "departmentId": target.department_id, "repositoryId": target.repository_id }),
        super::super::resources(),
    )
    .ok()?;
    if answer["outcome"] != "allowed" {
        return None;
    }
    super::checks::rule_of(&answer["repository"])
}

/// The department and repository a task names.
pub(super) fn binding(board: &Value, task_id: &str) -> Result<(String, String), Refusal> {
    let task = task_of(board, task_id)?;
    let link = &task["repository"];
    match (link["departmentId"].as_str(), link["repositoryId"].as_str()) {
        (Some(d), Some(r)) => Ok((d.to_owned(), r.to_owned())),
        _ => Err(refuse("no_repository", "Задаче не задан репозиторий")),
    }
}

/// The target from the department's answer; anything but `allowed` with a full repository is a refusal.
pub(super) fn target(
    task_id: &str,
    department_id: &str,
    answer: &Value,
) -> Result<Target, Refusal> {
    if answer["outcome"] != "allowed" {
        return Err(refuse(
            "not_allowed",
            "Репозиторий не разрешён отделу задачи",
        ));
    }
    let repo = &answer["repository"];
    let field = |name: &str| {
        repo[name]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| refuse("not_allowed", "Отдел вернул неполный репозиторий"))
    };
    Ok(Target {
        task_id: task_id.to_owned(),
        department_id: department_id.to_owned(),
        repository_id: field("id")?,
        url: field("url")?,
        base: field("branch")?,
        folder: field("folder")?,
    })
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
