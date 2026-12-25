//! Which repository a task works in: every task of `shared/assignments` works in the ship's
//! repository: the one the owner named (operation `source` of `shared/repository`) or, with none named,
//! the ship's own, which is the mirror itself. No slice is imported; the record is read and operations are
//! called through the platform.

use super::copies::{Refusal, Target};
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) const TASKS: &str = "shared/assignments";
const REPOSITORY: &str = "shared/repository";
const VAULT: &str = "shared/vault";
/// The `departmentId` and `repositoryId` of a copy of the ship's own repository.
pub(super) const SHIP: &str = "ship";
/// The mirror's folder and the base of the ship's own repository, which has no address.
const OWN: &str = "own";
const OWN_BASE: &str = "main";

/// The ship's repository: its link, its branch and the vault's entry that holds its key.
pub(super) struct Ship {
    pub(super) url: String,
    pub(super) branch: String,
    pub(super) entry: String,
}

pub(super) fn service() -> Principal {
    app_platform::documents::crew_principal("task-copies", "Service")
}

/// The repository the owner named; none, when the ship has none or the build has no such slice. A record
/// that cannot be read is not "none": a ship with an address must not get a second repository.
fn ship() -> Result<Option<Ship>, Refusal> {
    let answer = match app_platform::operations::call(
        REPOSITORY,
        &service(),
        "source",
        json!({}),
        super::super::resources(),
    ) {
        Ok(answer) => answer,
        Err(OperationError::UnknownOwner) => return Ok(None),
        Err(_) => return Err(refuse("storage", "The ship's repository cannot be read")),
    };
    let word = |name: &str| answer[name].as_str().map(str::to_owned);
    Ok(word("url").and_then(|url| {
        Some(Ship {
            url,
            branch: word("branch")?,
            entry: word("entry")?,
        })
    }))
}

/// What the address made of what the ship had kept before it was named, for the page of the repository.
pub(super) fn told(target: &Target, sent: Result<bool, &str>) {
    let (aside, refused) = match sent {
        Ok(apart) => (apart.then(|| format!("hornhoof-{}", target.base)), None),
        Err(why) => (None, Some(why)),
    };
    let _ = app_platform::operations::call(
        REPOSITORY,
        &service(),
        "pushed",
        json!({ "url": target.url, "aside": aside, "refused": refused }),
        super::super::resources(),
    );
}

/// Who the server's own commits are made by: as the lines of the agents are.
pub(super) fn author() -> Option<(String, String)> {
    let got = app_platform::operations::call(
        REPOSITORY,
        &service(),
        "line",
        json!({}),
        super::super::resources(),
    )
    .ok()?;
    let said = |key: &str| Some(got["env"][key].as_str()?.to_owned());
    Some((said("GIT_AUTHOR_NAME")?, said("GIT_AUTHOR_EMAIL")?))
}

/// The login and key the server's own git reaches the ship's repository with; the vault writes it down.
pub(super) fn key(target: &Target) -> Option<(String, String)> {
    if target.department_id != SHIP {
        return None;
    }
    let ship = ship().ok()?.filter(|ship| ship.url == target.url)?;
    let reason = format!("git: working copy of task {}", target.task_id);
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
        .ok_or_else(|| refuse("no_task", "There is no such task"))
}

/// The ship's target for a task of the board.
pub(super) fn choose(board: &Value, task_id: &str, ship: Option<Ship>) -> Result<Target, Refusal> {
    task_of(board, task_id)?;
    // Another address is another mirror: the folder is named after it.
    let (folder, url, base) = match ship {
        Some(ship) => (
            Sha256::digest(ship.url.as_bytes())[..8]
                .iter()
                .fold("r".to_owned(), |name, byte| format!("{name}{byte:02x}")),
            ship.url,
            ship.branch,
        ),
        None => (OWN.to_owned(), String::new(), OWN_BASE.to_owned()),
    };
    Ok(Target {
        task_id: task_id.to_owned(),
        department_id: SHIP.to_owned(),
        repository_id: SHIP.to_owned(),
        url,
        base,
        folder,
    })
}

/// Whether the task has a repository to work in at all.
pub(super) fn works(board: &Value, task_id: &str) -> Result<(), Refusal> {
    choose(board, task_id, ship()?).map(drop)
}

fn refuse(code: &'static str, message: &str) -> Refusal {
    Refusal {
        code,
        message: message.to_owned(),
        files: Vec::new(),
        reason: None,
    }
}

/// The ship's own repository, which a line works in from its start; `None` once an address is named.
pub(super) fn own_target() -> Result<Option<Target>, Refusal> {
    let board = json!({ "items": [{ "id": SHIP }] });
    Ok(Some(choose(&board, SHIP, ship()?)?).filter(Target::is_own))
}

/// The ship's own repository and, when an address is named, the target of that address: what an adoption
/// goes from and to. `None` without an address.
pub(super) fn named_later() -> Option<(Target, Target)> {
    let board = json!({ "items": [{ "id": SHIP }] });
    let to = choose(&board, SHIP, Some(ship().ok()??)).ok()?;
    let from = choose(&board, SHIP, None).ok()?;
    Some((from, to))
}

pub(super) fn resolve(_: &Principal, task_id: &str) -> Result<Target, Refusal> {
    let records = app_platform::documents::read_records(&[TASKS])
        .ok_or_else(|| refuse("storage", "The tasks cannot be read"))?;
    let board = records.values.get(TASKS).cloned().unwrap_or(Value::Null);
    choose(&board, task_id, ship()?)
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
