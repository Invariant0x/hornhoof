//! F91 gates of a development task (one with a `repository`):
//! - an agent's turn on it starts only with readiness criteria and, for a turn on this machine, with a
//!   manager actually assigned (`path_of`);
//! - its work is integrated only on a valid independent review of exactly the checked head (`integrate`).
//!
//! An ordinary task or a question has no stages and never reaches here. The crew, the board and the
//! review are read through the platform; no slice is imported.

use super::copies::Refusal;
use app_core::access::Principal;
use serde_json::Value;
use std::collections::BTreeSet;

/// The machine of this installation (`crew/ui/web/people.ts`): a turn there works in a local copy.
const LOCAL: &str = "local";

fn task<'a>(board: &'a Value, task_id: &str) -> Option<&'a Value> {
    board["items"]
        .as_array()?
        .iter()
        .find(|t| t["id"].as_str() == Some(task_id))
}

fn by_id<'a>(rows: &'a Value, id: &str) -> Option<&'a Value> {
    rows.as_array()?
        .iter()
        .find(|r| r["id"].as_str() == Some(id))
}

/// Whether the gate holds a turn of `executor`. Only a turn known to run elsewhere skips it: the
/// member's subscription is listed and names another machine. Anything the crew does not tell (no
/// member, no subscription, an unlisted one, no machine) counts as local: the gate fails closed. A person
/// runs no turn.
fn local(crew: &Value, executor: &str) -> bool {
    let Some(member) = by_id(&crew["members"], executor) else {
        return true;
    };
    if member["kind"] == "human" {
        return false;
    }
    let machine = member["subscriptionId"]
        .as_str()
        .and_then(|id| by_id(&crew["subscriptions"], id))
        .and_then(|sub| sub["machineId"].as_str())
        .filter(|m| !m.is_empty());
    machine.is_none_or(|m| m == LOCAL)
}

/// R5 (Liza): who may read a task's review packet — one rule, in one place. The owner; or the task's
/// reviewer (`review.reviewerId`) while the review is assigned or under way, a member of the crew now,
/// an agent, not excluded. Nobody else: not the executor, not a reviewer replaced.
pub(super) fn may_read_packet(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    task_id: &str,
    who: &Principal,
) -> bool {
    if who.owner {
        return true;
    }
    let (Some(member), Some(task)) = (
        app_platform::documents::crew_actor(who),
        task(board, task_id),
    ) else {
        return false;
    };
    let review = &task["review"];
    review["reviewerId"].as_str() == Some(member)
        && matches!(review["status"].as_str(), Some("assigned" | "reviewing"))
        && by_id(&crew["members"], member).is_some_and(|m| m["kind"] == "agent")
        && !excluded.contains(member)
}

/// The gate of one turn on `task_id` by `executors` (the crew member of the turn, or the assignees when
/// the owner asks): `no_criteria`, `no_manager`, `manager_unknown` or `manager_excluded`.
pub(super) fn turn(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    task_id: &str,
    executors: &[String],
) -> Result<(), &'static str> {
    let Some(task) = task(board, task_id) else {
        return Err("no_task");
    };
    if !task["repository"].is_object() {
        return Ok(());
    }
    if task["acceptanceCriteria"]
        .as_str()
        .is_none_or(|c| c.trim().is_empty())
    {
        return Err("no_criteria");
    }
    if executors.is_empty() {
        // Nobody to hold to the gate is no reason to let the turn through.
        return Err("no_manager");
    }
    for executor in executors.iter().filter(|e| local(crew, e)) {
        let manager = by_id(&crew["members"], executor)
            .and_then(|m| m["managerId"].as_str())
            .filter(|m| !m.trim().is_empty())
            .ok_or("no_manager")?;
        if by_id(&crew["members"], manager).is_none() {
            return Err("manager_unknown");
        }
        if excluded.contains(manager) {
            return Err("manager_excluded");
        }
    }
    Ok(())
}

/// The gate of integrating `head`: the assignments slice answers whether the stored review of the task
/// is valid now (`review_state`), and it must name this very commit. A manual acceptance without a
/// review never stands in for it, nor does any answer when the packet of the head (`packet`, built here)
/// is not built: then its outcome is the reason. A refusal carries why as one code (Liza): that, else
/// review_state's sub-reason when it has one (`review_unverified`'s `binary_files`, `no_packet`, …),
/// else its outcome; what is not a code is `unavailable` (`no_packet` for the packet), never echoed.
pub(super) fn integrate(answer: &Value, head: &str, packet: &Value) -> Result<(), Refusal> {
    let code_of = |field: &str| answer[field].as_str().filter(|c| is_code(c));
    let unbuilt = packet["outcome"]
        .as_str()
        .filter(|outcome| *outcome != "built")
        .map(|outcome| Some(outcome).filter(|c| is_code(c)).unwrap_or("no_packet"));
    let outcome = code_of("outcome").unwrap_or("unavailable");
    if outcome != "valid" || unbuilt.is_some() {
        let reason = unbuilt.or(code_of("reason")).unwrap_or(outcome);
        return Err(Refusal {
            code: "review_required",
            message: format!("no valid independent review of this version ({reason})"),
            files: Vec::new(),
            reason: Some(reason.to_owned()),
        });
    }
    if answer["commit"].as_str() != Some(head) {
        return Err(Refusal {
            code: "review_stale",
            message: "the review names another commit of the task branch".into(),
            files: Vec::new(),
            reason: None,
        });
    }
    Ok(())
}

/// A code of another slice's answer: 1–64 of `a-z`, `0-9`, `_`.
fn is_code(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
