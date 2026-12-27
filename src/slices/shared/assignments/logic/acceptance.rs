//! F07 -> F09: how hard a task is, what it has to meet and the acceptance of its result. The server writes an
//! acceptance and nothing changes it. A result is accepted once, also after its task has left the board.

use super::{core, row_of, rows};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Contribution {
    member_id: String,
    share: u8,
}

/// What a page confirms: the result it saw and the shares. The rest is the server's: it comes with a stored
/// acceptance, and of a new one it is not read.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Acceptance {
    output_agent_id: String,
    output_at: u64,
    #[serde(default)]
    contributions: Vec<Contribution>,
    #[serde(default, rename = "id")]
    _id: Option<Value>,
    #[serde(default, rename = "acceptedBy")]
    _accepted_by: Option<Value>,
    #[serde(default, rename = "acceptedAt")]
    _accepted_at: Option<Value>,
    #[serde(default, rename = "resultHash")]
    _result_hash: Option<Value>,
    #[serde(default, rename = "difficulty")]
    _difficulty: Option<Value>,
    #[serde(default, rename = "goalId")]
    _goal_id: Option<Value>,
    /// Both written by earlier versions (an acceptance on a review, or by hand without one): a stored
    /// acceptance with them is read and saved as it is; a new one never takes them.
    #[serde(default, rename = "acceptedWithoutReview")]
    _without_review: Option<Value>,
    #[serde(default, rename = "review")]
    _review: Option<Value>,
}

/// The SHA-256 of the words of a result in lowercase, whatever is between them.
pub(super) fn normalize_and_hash(text: &str) -> String {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|word| word.chars().flat_map(char::to_lowercase).collect())
        .collect();
    let digest = Sha256::digest(words.join(" "));
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn validate_difficulty(raw: &Value) -> Result<(), &'static str> {
    match raw.as_u64() {
        Some(1..=10) => Ok(()),
        _ => Err("Difficulty must be a whole number from 1 to 10"),
    }
}

fn validate_criteria(raw: &Value) -> Result<(), &'static str> {
    let control = |c: char| c.is_control() && c != '\n' && c != '\t';
    match raw.as_str() {
        Some(text) if text.chars().count() <= 2000 && !text.chars().any(control) => Ok(()),
        _ => Err("The done criterion must be text of up to 2000 characters"),
    }
}

fn equal_contributions(allowed: &[&str]) -> Vec<Value> {
    let n = allowed.len() as u32;
    let base = 100 / n;
    let rem = 100 % n;
    allowed
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let share = base + u32::from((i as u32) < rem);
            json!({ "memberId": id, "share": share })
        })
        .collect()
}

/// The shares of the author and the assignees of a task: as asked, or equal ones.
fn validate_contributions(
    asked: &[Contribution],
    owners: &Value,
    author: &str,
) -> Result<Vec<Value>, &'static str> {
    let mut allowed = vec![author];
    let owners = owners.as_array().into_iter().flatten();
    for id in owners.filter_map(Value::as_str) {
        if !id.is_empty() && !allowed.contains(&id) {
            allowed.push(id);
        }
    }
    if allowed.len() > 100 {
        return Err("Check the participants of the acceptance");
    }
    if asked.is_empty() {
        return Ok(equal_contributions(&allowed));
    }
    let mut seen = BTreeSet::new();
    let mut sum: u32 = 0;
    let mut out = Vec::with_capacity(asked.len());
    for entry in asked {
        let id = entry.member_id.as_str();
        if entry.share == 0 || !allowed.contains(&id) || !seen.insert(id) {
            return Err("Check the participants' contribution shares");
        }
        sum += u32::from(entry.share);
        out.push(json!({ "memberId": id, "share": entry.share }));
    }
    if sum != 100 {
        return Err("The contribution shares must add up to 100%");
    }
    Ok(out)
}

/// One save of the board: what was accepted before it and what it accepts.
pub(super) struct BoardPass {
    /// The accepted tasks that left the board, and their results.
    retired_task_ids: BTreeSet<String>,
    retired_hashes: BTreeSet<String>,
    /// Every result accepted so far.
    seen_hashes: BTreeSet<String>,
    stamped: BTreeMap<String, Value>,
}

pub(super) struct StampInput<'a> {
    /// The captain, or the one who answers for the task.
    pub may_accept: bool,
    pub acting_id: &'a str,
    pub scope: &'a str,
    pub stamp: u64,
    /// The task as it is stored, and as it comes with the acceptance it asks for.
    pub was: &'a Value,
    pub row: &'a Value,
    pub asked: Option<&'a Acceptance>,
}

/// The hash of the result a task was accepted with.
fn accepted(task: &Value) -> Option<String> {
    task["acceptance"]["resultHash"].as_str().map(str::to_owned)
}

impl BoardPass {
    pub(super) fn begin(old: &Value) -> Self {
        let kept = |key: &str| -> BTreeSet<String> {
            let kept = old["retiredAcceptances"][key].as_array();
            let kept = kept.into_iter().flatten().filter_map(Value::as_str);
            kept.map(str::to_owned).collect()
        };
        let retired_hashes = kept("resultHashes");
        Self {
            retired_task_ids: kept("taskIds"),
            seen_hashes: rows(old)
                .filter_map(accepted)
                .chain(retired_hashes.iter().cloned())
                .collect(),
            retired_hashes,
            stamped: BTreeMap::new(),
        }
    }

    pub(super) fn validate_and_stamp(&mut self, input: StampInput<'_>) -> Result<(), &'static str> {
        let (was, row) = (input.was, input.row);
        row.get("difficulty").map_or(Ok(()), validate_difficulty)?;
        row.get("acceptanceCriteria")
            .map_or(Ok(()), validate_criteria)?;
        if was.get("acceptance").is_some() {
            return match was["acceptance"] == row["acceptance"] {
                true => Ok(()),
                false => Err("A confirmed acceptance cannot be changed or deleted"),
            };
        }
        if row.get("acceptance").is_none() {
            return Ok(());
        }
        let asked = input
            .asked
            .ok_or("Check the format of the acceptance confirmation")?;
        let id = row["id"].as_str().unwrap_or_default();
        if self.retired_task_ids.contains(id) {
            return Err("A result of this task was already accepted");
        }
        if !input.may_accept {
            return Err("Only the captain or the one who answers for the task accepts the result");
        }
        if row["status"] != "done" {
            return Err("To be accepted, the task must have the status “Done”");
        }
        let Some((Some(text), Some(author))) = core(was) else {
            return Err("Only a result saved beforehand can be accepted");
        };
        let at = &was["output"]["at"];
        if core(row) != core(was) || asked.output_agent_id != author || *at != asked.output_at {
            return Err("The confirmation does not match the saved result");
        }
        let hash = normalize_and_hash(text);
        if !self.seen_hashes.insert(hash.clone()) {
            return Err("This result is already accepted in another task");
        }
        let contributions = validate_contributions(&asked.contributions, &row["ownerIds"], author)?;
        let mut stamped = json!({
            "id": format!("acc:{}:{}:{id}", input.scope.len(), input.scope),
            "acceptedBy": input.acting_id,
            "acceptedAt": input.stamp,
            "resultHash": hash,
            "outputAgentId": author,
            "outputAt": at,
            "contributions": contributions,
        });
        for key in ["difficulty", "goalId"] {
            if let Some(said) = row.get(key).filter(|said| !said.is_null()) {
                stamped[key] = said.clone();
            }
        }
        self.stamped.insert(id.to_owned(), stamped);
        Ok(())
    }

    /// Puts the new acceptances on the board and remembers those of the tasks of `old` that are not there any more.
    pub(super) fn apply(mut self, old: &Value, value: &mut Value) {
        for row in value["items"].as_array_mut().into_iter().flatten() {
            if let Some(acceptance) = row["id"].as_str().and_then(|id| self.stamped.remove(id)) {
                row["acceptance"] = acceptance;
            }
        }
        for gone in rows(old).filter(|row| row_of(value, &row["id"]).is_null()) {
            if let (Some(id), Some(hash)) = (gone["id"].as_str(), accepted(gone)) {
                self.retired_task_ids.insert(id.to_owned());
                self.retired_hashes.insert(hash);
            }
        }
        if let Some(board) = value.as_object_mut() {
            board.remove("retiredAcceptances");
            if !self.retired_task_ids.is_empty() {
                let retired = json!({
                    "taskIds": self.retired_task_ids,
                    "resultHashes": self.retired_hashes,
                });
                board.insert("retiredAcceptances".into(), retired);
            }
        }
    }
}
