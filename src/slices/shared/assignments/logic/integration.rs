//! F07 D2: the server mark `integration` of a task with a repository, told by task-copies after its
//! integrate and its send (operation `integration`, see the contract). The mark is the server's alone:
//! a client's save never writes, changes or drops it ([`settle`]); only the operation does, through the
//! same rule (`documents::commit_as`), and only for the head of the task's stored review.

use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// What task-copies told: the mark of an integration, or that the integrated commit was sent.
enum Told<'a> {
    Mark(Mark<'a>),
    Sent {
        task: &'a str,
        commit: &'a str,
        at: u64,
    },
    /// The receipt of a run of the project's checks, told by task-copies after its delivery.
    Checks(Receipt<'a>),
}

struct Receipt<'a> {
    task: &'a str,
    run: &'a str,
    seq: u64,
    commit: &'a str,
    result: &'a str,
    at: u64,
}

struct Mark<'a> {
    task: &'a str,
    repository: &'a str,
    base: &'a str,
    base_head: &'a str,
    head: &'a str,
    commit: &'a str,
    at: u64,
    /// The number of the task's merge in task-copies' record (1 and up) when the call named it.
    round: Option<u64>,
}

/// A name of a branch or a commit: not empty, not long, no control character.
fn word(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.chars().count() <= 200 && !s.chars().any(char::is_control))
}

fn only(input: &Map<String, Value>, keys: &[&str]) -> bool {
    input.len() == keys.len() && keys.iter().all(|k| input.contains_key(*k))
}

/// `{ run, seq, commit, result, at }` of a receipt: only these, in these forms.
fn receipt<'a>(task: &'a str, input: &'a Value) -> Option<Receipt<'a>> {
    let fields = input["checks"].as_object()?;
    only(fields, &["run", "seq", "commit", "result", "at"]).then_some(())?;
    let checks = &input["checks"];
    let run = checks["run"].as_str().filter(|run| {
        run.len() == 32 && run.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })?;
    let result = checks["result"]
        .as_str()
        .filter(|r| ["passed", "failed", "timeout", "error"].contains(r))?;
    Some(Receipt {
        task,
        run,
        seq: checks["seq"].as_u64().filter(|n| *n >= 1)?,
        commit: word(&checks["commit"])?,
        result,
        at: checks["at"].as_u64()?,
    })
}

fn read(input: &Value) -> Option<Told<'_>> {
    let fields = input.as_object()?;
    let task = word(&input["taskId"])?;
    if fields.contains_key("checks") {
        return only(fields, &["taskId", "checks"])
            .then(|| receipt(task, input))
            .flatten()
            .map(Told::Checks);
    }
    let at = input["at"].as_u64()?;
    if fields.contains_key("sent") {
        return only(fields, &["taskId", "sent", "at"]).then_some(Told::Sent {
            task,
            commit: word(&input["sent"])?,
            at,
        });
    }
    let named = fields.contains_key("round");
    let mut keys = vec![
        "taskId",
        "repositoryId",
        "base",
        "baseHead",
        "head",
        "commit",
        "at",
    ];
    if named {
        keys.push("round");
    }
    only(fields, &keys).then_some(())?;
    let round = if named {
        Some(input["round"].as_u64().filter(|n| *n >= 1)?)
    } else {
        None
    };
    Some(Told::Mark(Mark {
        task,
        repository: word(&input["repositoryId"])?,
        base: word(&input["base"])?,
        base_head: word(&input["baseHead"])?,
        head: word(&input["head"])?,
        commit: word(&input["commit"])?,
        at,
        round,
    }))
}

/// `board` with `mark` stored as the integration of its item `index`.
fn stored(board: &Value, index: usize, mark: Value) -> Option<Value> {
    let mut next = board.clone();
    next["items"][index]["integration"] = mark;
    Some(next)
}

/// Writes the mark (or `sent`) of `input` into `board`: `Ok(Some(board))` written, `Ok(None)` unchanged,
/// `Err(code)` refused. `allowed(department, repository)` asks whether the department still allows it.
/// A mark is taken only for the task's own repository and only for the head of its approved review; the
/// same mark again changes nothing (it is sent again after a failure), another merge of that head is
/// refused, and a mark of a head the review has left (a late one) never covers the review of a newer one.
pub(super) fn record(
    board: &Value,
    input: &Value,
    allowed: &dyn Fn(&str, &str) -> bool,
) -> Result<Option<Value>, &'static str> {
    let told = read(input).ok_or("invalid_input")?;
    let id = match &told {
        Told::Mark(m) => m.task,
        Told::Sent { task, .. } => *task,
        Told::Checks(c) => c.task,
    };
    let index = board["items"]
        .as_array()
        .and_then(|rows| rows.iter().position(|t| t["id"].as_str() == Some(id)))
        .ok_or("no_task")?;
    let task = &board["items"][index];
    if !task["repository"].is_object() {
        return Err("not_development");
    }
    let department = task["repository"]["departmentId"].as_str().unwrap_or("");
    let repository = task["repository"]["repositoryId"].as_str().unwrap_or("");
    let current = task["integration"]
        .as_object()
        .map(|_| &task["integration"]);
    match told {
        Told::Mark(m) => {
            if m.repository != repository {
                return Err("other_repository");
            }
            if !allowed(department, repository) {
                return Err("repository_revoked");
            }
            let review = &task["review"];
            if review["status"] != "approved" {
                return Err("no_review");
            }
            match review["version"]["commit"].as_str() {
                None => return Err("no_review"),
                Some(head) if head != m.head => return Err("other_head"),
                Some(_) => {}
            }
            let mut mark = json!({
                "repositoryId": m.repository,
                "base": m.base,
                "baseHead": m.base_head,
                "head": m.head,
                "commit": m.commit,
                "at": m.at,
            });
            if let Some(round) = m.round {
                mark["round"] = json!(round);
            }
            if let Some(held) = current.filter(|h| h["head"] == mark["head"]) {
                let (round, held_round) =
                    (m.round.unwrap_or(1), held["round"].as_u64().unwrap_or(1));
                if round < held_round {
                    return Err("stale_round");
                }
                if round == held_round {
                    let same = ["repositoryId", "base", "baseHead", "head", "commit"]
                        .iter()
                        .all(|key| held[*key] == mark[*key]);
                    return if same { Ok(None) } else { Err("mark_differs") };
                }
                // A later merge of the same head replaces the mark, and the checks under it go; what was
                // sent is not rewritten.
                if held["sent"].is_object() {
                    return Err("mark_differs");
                }
            }
            Ok(stored(board, index, mark))
        }
        Told::Checks(c) => {
            if !allowed(department, repository) {
                return Err("repository_revoked");
            }
            let held = current.ok_or("no_mark")?;
            if held["commit"].as_str() != Some(c.commit) {
                return Err("checks_other_commit");
            }
            // The order of runs is the number task-copies gave them, never the clock of the call.
            if let Some(kept) = held["checks"].as_object() {
                let kept_seq = kept.get("seq").and_then(Value::as_u64).unwrap_or(0);
                if kept.get("run").and_then(Value::as_str) == Some(c.run) {
                    let same = kept_seq == c.seq
                        && kept.get("result").and_then(Value::as_str) == Some(c.result);
                    return if same { Ok(None) } else { Err("checks_differ") };
                }
                if c.seq < kept_seq {
                    return Err("stale_run");
                }
                if c.seq == kept_seq {
                    return Err("checks_differ");
                }
            }
            let mut mark = held.clone();
            mark["checks"] = json!({
                "run": c.run,
                "seq": c.seq,
                "commit": c.commit,
                "result": c.result,
                "at": c.at,
            });
            Ok(stored(board, index, mark))
        }
        Told::Sent { commit, at, .. } => {
            if !allowed(department, repository) {
                return Err("repository_revoked");
            }
            let held = current.ok_or("no_mark")?;
            if held["commit"].as_str() != Some(commit) {
                return Err("sent_other_commit");
            }
            if held["sent"].is_object() {
                return Ok(None);
            }
            let mut mark = held.clone();
            mark["sent"] = json!({ "commit": commit, "at": at });
            Ok(stored(board, index, mark))
        }
    }
}

/// Whether the task carries a mark of the head of its approved review now, in its own repository.
pub(super) fn stands(task: &Value) -> bool {
    let (mark, review) = (&task["integration"], &task["review"]);
    mark.is_object()
        && review["status"] == "approved"
        && review["version"]["commit"].is_string()
        && review["version"]["commit"] == mark["head"]
        && mark["repositoryId"] == task["repository"]["repositoryId"]
}

/// [`stands`] for the mark stored before a save and the review and repository the save leaves.
pub(super) fn stands_for(
    stored: Option<&Value>,
    review: Option<&Value>,
    repository: Option<&str>,
) -> bool {
    stands(&json!({
        "integration": stored.map(|task| task["integration"].clone()),
        "review": review,
        "repository": { "repositoryId": repository },
    }))
}

/// Whether the project's checks of the task are confirmed: the mark stands for the head of the task's approved
/// review (as [`stands_for`] says of the stored mark and the review and repository a save leaves), and its
/// `checks` passed for the mark's own commit. The only source is the server's mark, written by the operation
/// from the receipt task-copies delivered; failed, timeout, error or no receipt confirm nothing.
pub(super) fn checks_confirmed_for(
    stored: Option<&Value>,
    review: Option<&Value>,
    repository: Option<&str>,
) -> bool {
    let task = json!({
        "integration": stored.map(|task| task["integration"].clone()),
        "review": review,
        "repository": { "repositoryId": repository },
    });
    let mark = &task["integration"];
    stands(&task)
        && mark["checks"]["result"] == "passed"
        && mark["checks"]["commit"].is_string()
        && mark["checks"]["commit"] == mark["commit"]
}

thread_local! {
    /// The mark the operation is writing right now, for the one task: the rule of the save takes it from
    /// here and from nowhere else (a save of a client has none).
    static TOLD: RefCell<Option<(String, Value)>> = const { RefCell::new(None) };
}

/// Empties [`TOLD`] when the write ends, however it ends.
struct EndTold;

impl Drop for EndTold {
    fn drop(&mut self) {
        TOLD.with(|told| *told.borrow_mut() = None);
    }
}

/// The items of `old` by id.
pub(super) fn items_of(old: &Value) -> BTreeMap<&str, &Value> {
    old["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| Some((item["id"].as_str()?, item)))
        .collect()
}

/// The server's mark of `row` in a save: the one the operation is writing for this task, else the stored
/// one while the task keeps its repository; whatever the client sent (or dropped) is not taken.
pub(super) fn settle(before: &BTreeMap<&str, &Value>, row: &mut Value) {
    let Some(id) = row["id"].as_str().map(str::to_owned) else {
        return;
    };
    let told = TOLD.with(|told| told.borrow().clone());
    let mark = match told {
        Some((task, mark)) if task == id => Some(mark),
        _ => before
            .get(id.as_str())
            .filter(|old| old["repository"].is_object() && old["repository"] == row["repository"])
            .map(|old| old["integration"].clone())
            .filter(Value::is_object),
    };
    if let Some(fields) = row.as_object_mut() {
        match mark {
            Some(mark) => fields.insert("integration".into(), mark),
            None => fields.remove("integration"),
        };
    }
}

/// The answer of the operation: `{ outcome: written | unchanged | refused, reason }`; the write goes
/// through the rule of the board as the principal the caller names. A store that fails is an internal
/// error, never its text.
pub(super) fn answer(
    who: &Principal,
    input: &Value,
    allowed: &dyn Fn(&str, &str) -> bool,
) -> Result<Value, OperationError> {
    if read(input).is_none() {
        return Err(OperationError::Invalid("input"));
    }
    let _end = EndTold;
    let refused = RefCell::new(None);
    let task = input["taskId"].as_str().unwrap_or_default();
    let written =
        app_platform::documents::commit_as("shared/assignments", who, |old| {
            match record(old, input, allowed) {
                Ok(Some(next)) => {
                    let mark = items_of(&next)[task]["integration"].clone();
                    TOLD.with(|told| *told.borrow_mut() = Some((task.to_owned(), mark)));
                    Some(next)
                }
                Ok(None) => None,
                Err(reason) => {
                    *refused.borrow_mut() = Some(reason);
                    None
                }
            }
        });
    if let Some(reason) = refused.into_inner() {
        return Ok(json!({ "outcome": "refused", "reason": reason }));
    }
    // What the store said stays with the store: the caller learns only that it failed.
    match written.map_err(|_| OperationError::Internal)? {
        Some(_) => Ok(json!({ "outcome": "written" })),
        None => Ok(json!({ "outcome": "unchanged" })),
    }
}
