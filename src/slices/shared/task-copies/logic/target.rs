//! Which repository a task works in: the one of the department of its first owner, when that department has
//! one of its own, else the ship's: the one the owner named (operation `source` of `shared/repository`) or,
//! with none named, the ship's own, which is the mirror itself. A task once begun stays where it began. No
//! slice is imported; the record is read and operations are called through the platform.

use super::copies::{Refusal, Target, refuse};
use app_core::access::Principal;
use app_platform::{operations::OperationError, ports::linking::hex};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CREW: &str = "shared/crew";
pub(super) const TASKS: &str = "shared/assignments";
const REPOSITORY: &str = "shared/repository";
const VAULT: &str = "shared/vault";
/// The `departmentId` and `repositoryId` of a copy of the ship's own repository.
pub(super) const SHIP: &str = "ship";
/// The mirror's folder and the base of the ship's own repository, which has no address.
const OWN: &str = "own";
const OWN_BASE: &str = "main";

/// A repository as `shared/repository` tells it: its link, its branch and the vault's entry that holds its key.
/// A department's own with no link is kept on the ship.
pub(super) struct Ship {
    pub(super) url: String,
    pub(super) branch: String,
    pub(super) entry: String,
    pub(super) department: Option<String>,
}

pub(super) fn service() -> Principal {
    app_platform::documents::crew_principal("task-copies", "Service")
}

/// What operation `source` answers; none, when the build has no such slice. A record that cannot be read is
/// not "none": a ship with an address must not get a second repository.
fn said(input: Value) -> Result<Value, Refusal> {
    match app_platform::operations::call(
        REPOSITORY,
        &service(),
        "source",
        input,
        super::super::resources(),
    ) {
        Ok(answer) => Ok(answer),
        Err(OperationError::UnknownOwner) => Ok(Value::Null),
        Err(_) => Err(refuse("storage", "The ship's repository cannot be read")),
    }
}

fn repository(answer: &Value) -> Option<Ship> {
    let word = |name: &str| answer[name].as_str().map(str::to_owned);
    Some(Ship {
        url: word("url")?,
        branch: word("branch")?,
        entry: word("entry")?,
        department: word("department"),
    })
}

fn source(input: Value) -> Result<Option<Ship>, Refusal> {
    Ok(repository(&said(input)?))
}

/// The repository the owner named; none, when the ship has none.
fn ship() -> Result<Option<Ship>, Refusal> {
    source(json!({}))
}

/// What `source` of the repository answers to `input`, as a repository.
type Source<'a> = &'a dyn Fn(Value) -> Result<Option<Ship>, Refusal>;

/// Whether a repository a task began in is still one of the ship's.
fn known(target: &Target, source: Source) -> Result<bool, Refusal> {
    if !target.is_own() {
        return Ok(source(json!({ "url": target.url }))?.is_some());
    }
    if target.department_id == SHIP {
        return Ok(source(json!({}))?.is_none());
    }
    let own = source(json!({ "department": target.department_id }))?;
    Ok(own.is_some_and(|own| own.url.is_empty()))
}

/// What the address made of what the ship had kept before it was named, for the page of the repository.
pub(super) fn told(target: &Target, sent: Result<bool, &str>) {
    let (aside, refused) = match sent {
        Ok(apart) => (apart.then(|| format!("hornhoof-{}", target.base)), None),
        Err(why) => (None, Some(why)),
    };
    pushed(json!({ "url": target.url, "aside": aside, "refused": refused }));
}

/// A task's branch went, or why it did not: where the ship's own base went is left as it stands.
pub(super) fn told_task(target: &Target, refused: Option<&str>) {
    pushed(json!({ "url": target.url, "refused": refused }));
}

fn pushed(said: Value) {
    let _ = app_platform::operations::call(
        REPOSITORY,
        &service(),
        "pushed",
        said,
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
    let ship = source(json!({ "url": target.url })).ok()??;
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

/// The target of a task of the board in the repository `ship`. An address is one mirror whoever names it;
/// only a repository kept on the ship is a department's own folder.
pub(super) fn choose(board: &Value, task_id: &str, ship: Option<Ship>) -> Result<Target, Refusal> {
    task_of(board, task_id)?;
    // Another address is another mirror: the folder is named after it.
    let (department, folder, url, base) = match ship {
        Some(ship) if !ship.url.is_empty() => (
            SHIP.to_owned(),
            format!("r{}", hex(&Sha256::digest(ship.url.as_bytes())[..8])),
            ship.url,
            ship.branch,
        ),
        kept => (
            kept.and_then(|k| k.department)
                .unwrap_or_else(|| SHIP.to_owned()),
            OWN.to_owned(),
            String::new(),
            OWN_BASE.to_owned(),
        ),
    };
    Ok(Target {
        task_id: task_id.to_owned(),
        department_id: department.clone(),
        repository_id: department,
        url,
        base,
        folder,
    })
}

/// Whether the task has a repository to work in at all.
pub(super) fn works(board: &Value, task_id: &str) -> Result<(), Refusal> {
    choose(board, task_id, ship()?).map(drop)
}

/// The repository kept on the ship that `input` of `source` names; `None` when that one has an address.
pub(super) fn own_target(input: &Value) -> Result<Option<Target>, Refusal> {
    let board = json!({ "items": [{ "id": SHIP }] });
    Ok(Some(choose(&board, SHIP, source(input.clone())?)?).filter(Target::is_own))
}

/// What each adoption goes from and to: the ship's own repository and the address named for the ship, and the
/// same for each department that kept its repository on the ship and has an address now.
pub(super) fn named_later() -> Vec<(Target, Target)> {
    let board = json!({ "items": [{ "id": SHIP }] });
    let pair = |department: Option<String>, to: Ship| {
        let kept = department.map(|id| Ship {
            url: String::new(),
            branch: OWN_BASE.to_owned(),
            entry: String::new(),
            department: Some(id),
        });
        let from = choose(&board, SHIP, kept).ok()?;
        Some((from, choose(&board, SHIP, Some(to)).ok()?))
    };
    let mut all: Vec<_> = ship()
        .ok()
        .flatten()
        .and_then(|to| pair(None, to))
        .into_iter()
        .collect();
    let departments = said(json!({ "all": true })).unwrap_or_default();
    for (id, record) in departments["departments"].as_object().into_iter().flatten() {
        let to = repository(record).filter(|to| !to.url.is_empty());
        all.extend(to.and_then(|to| pair(Some(id.clone()), to)));
    }
    all
}

pub(super) fn resolve(_: &Principal, task_id: &str) -> Result<Target, Refusal> {
    let records = app_platform::documents::read_records(&[TASKS, CREW])
        .ok_or_else(|| refuse("storage", "The tasks cannot be read"))?;
    let get = |key: &str| records.values.get(key).cloned().unwrap_or(Value::Null);
    let begun = super::begun(task_id);
    resolve_in(&get(TASKS), &get(CREW), task_id, begun, &source)
}

/// A task once begun stays where it began; else its first owner who is an agent says which department's.
pub(super) fn resolve_in(
    board: &Value,
    crew: &Value,
    task_id: &str,
    begun: Option<Target>,
    source: Source,
) -> Result<Target, Refusal> {
    task_of(board, task_id)?;
    if let Some(begun) = begun
        && known(&begun, source)?
    {
        return Ok(begun);
    }
    let agent = owners_in(board, task_id).into_iter().find(|owner| {
        let members = crew["members"].as_array().into_iter().flatten();
        members
            .filter(|m| m["kind"] == "agent")
            .any(|m| m["id"] == owner.as_str())
    });
    let found = match agent {
        Some(agent) => source(json!({ "agent": agent }))?,
        None => source(json!({}))?,
    };
    choose(board, task_id, found)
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
