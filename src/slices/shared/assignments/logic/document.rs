use app_core::access::Principal;
use app_core::clock::now_ms;
use app_platform::documents::Change;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[path = "acceptance.rs"]
mod acceptance;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Task {
    id: String,
    goal_id: Option<String>,
    #[serde(default, deserialize_with = "object_only")]
    output: Option<Output>,
    title: String,
    detail: String,
    owner_ids: Vec<String>,
    /// F102: the person who answers for the task, when somebody was named (see [`responsible`]).
    #[serde(default, rename = "responsibleId")]
    _responsible_id: Option<String>,
    /// F102: how many times the task's agent asked somebody else for a part, so the next letter has a new
    /// number. Server's own.
    #[serde(default, rename = "helped")]
    _helped: Option<u64>,
    /// F102: when the row last changed. Server's own.
    #[serde(default, rename = "since")]
    _since: Option<u64>,
    /// F102: agents taken off the task (`who`) with the number of the `letter` they had then, still to be
    /// asked about, and what they answered. Server's own.
    #[serde(default, rename = "left")]
    _left: Option<Vec<Value>>,
    #[serde(default, rename = "late")]
    _late: Option<Value>,
    /// F102: the people told that the task is theirs. Server's own.
    #[serde(default, rename = "told")]
    _told: Option<Vec<String>>,
    /// A person wrote what the task asks, or part of it (see [`mark_edit`]). Server's own.
    #[serde(default, rename = "edited")]
    _edited: Option<bool>,
    status: String,
    priority: Option<String>,
    due_on: Option<String>,
    difficulty: Option<u8>,
    acceptance_criteria: Option<String>,
    #[serde(default, deserialize_with = "object_only")]
    acceptance: Option<acceptance::Acceptance>,
    reason: Option<String>,
    /// The tasks this one follows. The graph draws them; no rule here stands on them.
    after: Option<Vec<String>>,
    #[serde(default, deserialize_with = "object_only")]
    handoff: Option<Mark>,
    /// Written by earlier versions ("with code"): kept as it is; every task now works in a copy.
    #[serde(default, rename = "code")]
    _code: Option<bool>,
    /// Written by earlier versions (a department's repository, its review and merge): kept as it is, read
    /// by nobody here.
    #[serde(default, rename = "repository")]
    _repository: Option<Value>,
    #[serde(default, rename = "review")]
    _review: Option<Value>,
    #[serde(default, rename = "integration")]
    _integration: Option<Value>,
    #[serde(default, rename = "turnAt")]
    _turn_at: Option<u64>,
    #[serde(default, rename = "returns")]
    _returns: Option<u64>,
    #[serde(default, rename = "decision")]
    _decision: Option<Value>,
    /// F91: how the work of the last turn was handed into the task's branch, as the client got it. Shown
    /// only: nothing the server decides stands on it; dropped with a new result or a new turn.
    #[serde(default, deserialize_with = "object_only")]
    hand_in: Option<HandIn>,
    /// F54: how many letters of this task the mailbox gave up, so the next one has a new number. Written
    /// only by the report of a turn ([`TICK_ACTOR`]).
    #[serde(default)]
    tries: Option<u64>,
    /// What the first officer gave the result back with, until the next one.
    #[serde(default, rename = "remark")]
    _remark: Option<String>,
}

/// The board holds no more closed tasks than the first number; past it, all but the newest of the second
/// leave for a file of the ship.
const CLOSED_MOST: usize = 300;
const CLOSED_KEPT: usize = 200;

/// Takes the longest closed tasks off a board that holds too many and counts the done ones by sub-goal in
/// `past`, so the numbers of a goal stay. A task that an open one follows stays.
fn retire(value: &mut Value) -> Vec<Value> {
    let closed = |row: &Value| matches!(row["status"].as_str(), Some("done" | "cancelled"));
    let age = |row: &Value| {
        let id = row["id"].as_str().unwrap_or_default().to_owned();
        (row["since"].as_u64().unwrap_or(0), id)
    };
    let Some(items) = value["items"].as_array_mut() else {
        return Vec::new();
    };
    let mut ages: Vec<_> = items.iter().filter(|r| closed(r)).map(age).collect();
    if ages.len() <= CLOSED_MOST {
        return Vec::new();
    }
    ages.sort_unstable();
    let kept_from = ages.swap_remove(ages.len() - CLOSED_KEPT);
    let followed: Vec<Value> = items
        .iter()
        .filter(|r| !closed(r))
        .flat_map(|r| r["after"].as_array().into_iter().flatten().cloned())
        .collect();
    let (left, stay): (Vec<_>, Vec<_>) = std::mem::take(items)
        .into_iter()
        .partition(|r| closed(r) && age(r) < kept_from && !followed.contains(&r["id"]));
    *items = stay;
    for row in left.iter().filter(|row| row["status"] == "done") {
        let goal = row["goalId"].as_str().unwrap_or_default();
        let had = value["past"][goal].as_u64().unwrap_or(0);
        value["past"][goal] = Value::from(had + 1);
    }
    left
}

/// The principal a reported turn is written as.
pub(super) const TICK_ACTOR: &str = "assignments";

/// A nested part of a task (output, acceptance, handoff, hand-in) is an object or nothing: a
/// derived struct would also take a sequence (`["taken"]`, its fields by position), which
/// `deny_unknown_fields` does not reach, so only an object is read as `T`; anything else is a shape the
/// board refuses.
fn object_only<'de, D, T>(from: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    match Option::<Value>::deserialize(from)? {
        None | Some(Value::Null) => Ok(None),
        Some(object @ Value::Object(_)) => serde_json::from_value(object)
            .map(Some)
            .map_err(serde::de::Error::custom),
        Some(_) => Err(serde::de::Error::custom("expected an object")),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HandIn {
    outcome: String,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    commit: Option<String>,
}

const HAND_IN_FORMAT: &str = "Check the hand-in details";

/// A hand-in's shape: one of the three outcomes, a reason that is a short code, a commit that is a short
/// name without spaces.
fn hand_in_ok(hand_in: &HandIn) -> bool {
    matches!(hand_in.outcome.as_str(), "taken" | "unchanged" | "refused")
        && hand_in.reason.as_ref().is_none_or(|r| {
            !r.is_empty() && r.len() <= 64 && r.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        })
        && hand_in.commit.as_ref().is_none_or(|c| {
            !c.is_empty()
                && c.chars().count() <= 100
                && !c.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        })
}
/// F76: an excluded assignee's task as earlier versions handed it on: kept as it is.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Mark {
    from: String,
    to: String,
    at: u64,
    letter: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Output {
    text: String,
    agent_id: String,
    at: u64,
}

fn valid_day(day: &str) -> bool {
    day.len() == 10
        && !day.starts_with("0000")
        && day
            .parse::<chrono::NaiveDate>()
            .is_ok_and(|date| date.to_string() == day)
}

fn states(value: &Value) -> BTreeMap<&str, &str> {
    value["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| Some((item["id"].as_str()?, item["status"].as_str()?)))
        .collect()
}

// The captain cancels any saved task; others only pending/blocked work without a result. Reopen only to pending.
// A task that stays cancelled is savable by everyone.
fn cancel_ok(captain: bool, was: Option<&str>, now: &str, has_result: bool) -> bool {
    let free = captain || !has_result;
    match now {
        "cancelled" if captain => was.is_some(),
        "cancelled" => {
            was == Some("cancelled") || free && matches!(was, Some("pending" | "blocked"))
        }
        _ => free && was == Some("cancelled") && now == "pending",
    }
}

// Keep results attached to the same task even when the team reorders the board.
// A non-owner may change a task's state without replacing or deleting its result.
fn outputs(value: &Value) -> BTreeMap<&str, &Value> {
    value["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| Some((item["id"].as_str()?, item.get("output")?)))
        .collect()
}

/// The part of a result that identifies it: the time is the server's, so it never decides whether a result changed.
fn core(output: &Value) -> (Option<&str>, Option<&str>) {
    (output["text"].as_str(), output["agentId"].as_str())
}

/// Who the task rules see: the crew member behind a crew principal, otherwise the account itself.
fn acting_id(actor: &Principal) -> &str {
    app_platform::documents::crew_actor(actor).unwrap_or(&actor.id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Subgoal {
    id: String,
    title: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    scope: String,
    items: Vec<Task>,
    #[serde(default)]
    subgoals: Vec<Subgoal>,
    /// How many done tasks of each sub-goal have left the board (see [`retire`]). Server's own.
    #[serde(default, rename = "past")]
    _past: Option<Value>,
    /// Accepted only so clients echoing stored boards pass `deny_unknown_fields`;
    /// the server always reloads and overwrites this ledger from `old`.
    #[serde(default, rename = "retiredAcceptances")]
    _retired_acceptances: Option<Value>,
    /// F102: when the keeper asked for the board back. Server's own.
    #[serde(default, rename = "look")]
    _look: Option<u64>,
}

/// A person of the crew, by id.
fn person<'a>(crew: &'a Value, id: &Value) -> Option<&'a str> {
    crew["members"]
        .as_array()?
        .iter()
        .find(|m| m["id"] == *id && m["kind"] == "human" && m["excluded"].is_null())?["id"]
        .as_str()
}

/// F102: who answers for a task, always a person: the one named; else the person who does it; else whose
/// agent does it; else the captain.
pub(super) fn responsible<'a>(task: &Value, crew: &'a Value) -> &'a str {
    let doers = || task["ownerIds"].as_array().into_iter().flatten();
    let members = crew["members"].as_array().map_or(&[][..], Vec::as_slice);
    let subscriptions = crew["subscriptions"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    person(crew, &task["responsibleId"])
        .or_else(|| doers().find_map(|doer| person(crew, doer)))
        .or_else(|| {
            doers().find_map(|doer| {
                let owner =
                    app_platform::documents::agent_owner(members, subscriptions, doer.as_str()?)?;
                person(crew, &Value::from(owner))
            })
        })
        .unwrap_or("captain")
}

fn crew_now() -> Value {
    app_platform::documents::read_records(&["shared/crew"])
        .and_then(|mut records| records.values.remove("shared/crew"))
        .unwrap_or_default()
}

fn row_of<'a>(board: &'a Value, id: &Value) -> &'a Value {
    let rows = board["items"].as_array().map_or(&[][..], Vec::as_slice);
    rows.iter()
        .find(|row| row["id"] == *id)
        .unwrap_or(&Value::Null)
}

/// What a person who is not the captain changes beyond a task's state: who answers, when they answer for it;
/// the result, when they do the task themselves.
fn members_rights(
    actor: &Principal,
    old: &Value,
    value: &Value,
    crew: impl Fn() -> Value,
) -> Result<(), &'static str> {
    let by = acting_id(actor);
    let person = app_platform::documents::crew_actor(actor).is_none();
    for row in value["items"].as_array().into_iter().flatten() {
        let was = row_of(old, &row["id"]);
        if row["responsibleId"] != was["responsibleId"] && by != responsible(was, &crew()) {
            return Err("Only the captain or the one who answers for the task names another");
        }
    }
    let (before, after) = (outputs(old), outputs(value));
    if before.keys().any(|id| !after.contains_key(id)) {
        return Err("Only the owner changes an agent's work result");
    }
    for (id, output) in &after {
        let same = before.get(id).is_some_and(|was| core(was) == core(output));
        // A person writes a result where they did the task already and nobody else's result stands.
        let theirs = person
            && output["agentId"] == by
            && before.get(id).is_none_or(|was| was["agentId"] == by)
            && row_of(old, &Value::from(*id))["ownerIds"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|doer| doer == by));
        if !same && !theirs {
            return Err("Only the owner changes an agent's work result");
        }
    }
    Ok(())
}

pub(super) fn save(actor: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
    save_with(actor, old, value, crew_now)
}

/// F102: whether a task that now follows something new would, through others, follow itself: it would wait
/// for ever.
fn circles(old: &Value, value: &Value) -> bool {
    let follows = |id: &Value| {
        let after = &row_of(value, id)["after"];
        after.as_array().cloned().unwrap_or_default()
    };
    let rows = value["items"].as_array().into_iter().flatten();
    rows.filter(|row| row["after"] != row_of(old, &row["id"])["after"])
        .any(|row| {
            let (mut next, mut seen) = (follows(&row["id"]), Vec::new());
            while let Some(id) = next.pop() {
                if id == row["id"] {
                    return true;
                }
                if !seen.contains(&id) {
                    next.extend(follows(&id));
                    seen.push(id);
                }
            }
            false
        })
}

/// F102: whoever is taken off a task is remembered with the letter they had, until it is asked about: the
/// task's next letter has another number.
fn note_left(was: &Value, row: &mut Value) {
    let listed = |row: &Value, key: &str| row[key].as_array().cloned().unwrap_or_default();
    let owners = listed(row, "ownerIds");
    let mut left = listed(row, "left");
    let letter = super::operations::work_id(was);
    for who in listed(was, "ownerIds") {
        if !left.iter().any(|gone| gone["who"] == who) {
            left.push(serde_json::json!({ "who": who, "letter": letter }));
        }
    }
    left.retain(|gone| gone["who"].is_string() && !owners.contains(&gone["who"]));
    if let Some(fields) = row.as_object_mut() {
        if left.is_empty() {
            fields.remove("left");
        } else {
            fields.insert("left".to_owned(), left.into());
        }
    }
}

/// F102: where a task stood is not where it stands once its status changed without new words. A waiting or
/// a dropped one says its own.
fn drop_reason(was: &Value, row: &mut Value) {
    let moved = !was.is_null() && was["status"] != row["status"];
    if moved
        && row["status"] != "blocked"
        && row["reason"] == was["reason"]
        && let Some(fields) = row.as_object_mut()
    {
        fields.remove("reason");
    }
}

/// The words of a task that say what it asks.
const ASKS: [&str; 2] = ["detail", "acceptanceCriteria"];

fn rewritten(was: &Value, row: &Value) -> bool {
    let said = |of: &Value, key: &str| of[key].as_str().unwrap_or("").trim().to_owned();
    ASKS.iter().any(|key| said(was, key) != said(row, key))
}

/// Agents write a task's words from the talk, and words from the card are not in it: a task a person wrote or
/// rewrote is marked for good, and the officer is always shown its words as they stand.
fn mark_edit(was: &Value, row: &mut Value, person: bool) {
    if person && rewritten(was, row) {
        row["edited"] = true.into();
    }
}

/// What a task asks was rewritten, in the card or by the officer, under a doer who has begun it: the words
/// added to a task take it to them once.
fn tell_rewritten(was: &Value, row: &mut Value) {
    let begun = was["status"] == "active" && row["status"] == "active" && was["output"].is_null();
    if begun && rewritten(was, row) && row["remark"] == was["remark"] {
        row["remark"] = "The text or the criteria of the task have changed: they are below.".into();
        super::operations::count_return(row);
    }
}

/// F102: a row that changed says when; one that did not keeps what it said.
fn stamp_changes(old: &Value, value: &mut Value, person: bool) {
    let now = now_ms().max(1);
    let bare = |row: &Value| {
        let mut row = row.clone();
        if let Some(fields) = row.as_object_mut() {
            fields.remove("since");
            // Telling somebody is no change of the task.
            fields.remove("told");
        }
        row
    };
    for row in value["items"].as_array_mut().into_iter().flatten() {
        let was = row_of(old, &row["id"]);
        note_left(was, row);
        drop_reason(was, row);
        tell_rewritten(was, row);
        mark_edit(was, row, person);
        let same = bare(was) == bare(row);
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        match (same, was.get("since")) {
            (true, Some(since)) => drop(fields.insert("since".to_owned(), since.clone())),
            (true, None) => drop(fields.remove("since")),
            (false, _) => drop(fields.insert("since".to_owned(), now.into())),
        }
    }
}

/// [`save`], with the crew it asks about who answers.
fn save_with(
    actor: &Principal,
    old: &Value,
    mut value: Value,
    crew: impl Fn() -> Value,
) -> Result<Change, &'static str> {
    // Store the exact JSON the preview consumes. Serde structs by themselves
    // would also accept positional arrays, which do not expose named fields.
    if !value.is_object()
        || ["items", "subgoals"].iter().any(|key| {
            value
                .get(*key)
                .and_then(Value::as_array)
                .is_some_and(|rows| rows.iter().any(|row| !row.is_object()))
        })
    {
        return Err("Check the format of tasks and subgoals");
    }
    // What the server counts and notes is its own: whatever another writer sends is not taken.
    if actor.id != TICK_ACTOR {
        if let Some(fields) = value.as_object_mut() {
            for key in ["look", "past"] {
                match old.get(key) {
                    Some(kept) => drop(fields.insert(key.to_owned(), kept.clone())),
                    None => drop(fields.remove(key)),
                }
            }
        }
        for row in value["items"].as_array_mut().into_iter().flatten() {
            let was = row_of(old, &row["id"]);
            let Some(fields) = row.as_object_mut() else {
                continue;
            };
            for key in ["tries", "helped", "left", "late", "told", "edited"] {
                match was.get(key) {
                    Some(kept) => drop(fields.insert(key.to_owned(), kept.clone())),
                    None => drop(fields.remove(key)),
                }
            }
        }
    }
    let person = actor.id != TICK_ACTOR && app_platform::documents::crew_actor(actor).is_none();
    stamp_changes(old, &mut value, person);
    let record: Record = serde_json::from_value(value.clone())
        .map_err(|_| "Check the list of tasks and subgoals")?;
    let previous = outputs(old);
    let results = outputs(&value);
    let statuses = states(old);
    let old_reasons: BTreeMap<&str, &str> = old["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| Some((item["id"].as_str()?, item["reason"].as_str().unwrap_or(""))))
        .collect();
    if !actor.owner {
        members_rights(actor, old, &value, &crew)?;
    }
    if !actor.owner {
        // Only the project owner removes a task: it would take its work with it.
        let kept: BTreeSet<&str> = value["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["id"].as_str())
            .collect();
        if statuses.keys().any(|id| !kept.contains(id)) {
            return Err("Only the project owner deletes a task");
        }
    }
    if record.scope.trim().is_empty() || record.scope.len() > 640 {
        return Err("The project is missing");
    }
    if !actor.owner {
        if old.get("scope") != value.get("scope") {
            return Err("Only the owner sets the goal");
        }
        // A legacy document and an explicit empty list both mean no subgoals.
        let empty = Vec::new();
        let before = old
            .get("subgoals")
            .and_then(Value::as_array)
            .unwrap_or(&empty);
        let after = value
            .get("subgoals")
            .and_then(Value::as_array)
            .unwrap_or(&empty);
        if before != after {
            return Err("Only the owner changes subgoals");
        }
    }
    // Older clients used the mutable objective title as a reward namespace.
    // Keep the board's original key for its lifetime, including legacy saves,
    // so adopting a first plan or renaming it cannot pay for past work again.
    let scope = old
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or(&record.scope);
    let mut goals = BTreeSet::new();
    for goal in record.subgoals {
        if goal.id.trim().is_empty()
            || goal.id.trim() != goal.id
            || goal.id.chars().count() > 96
            || goal.id.chars().any(char::is_control)
            || !goals.insert(goal.id)
            || goal.title.trim().is_empty()
            || goal.title.chars().count() > 140
            || goal.reason.trim().is_empty()
            || goal.reason.chars().count() > 1200
        {
            return Err("Check the subgoal's code, name and purpose");
        }
    }
    if circles(old, &value) {
        return Err("Tasks cannot wait for each other");
    }
    let stamp = now_ms().max(1);
    let mut pass = acceptance::BoardPass::begin(old, &value);
    let mut ids = BTreeSet::new();
    let mut grants = vec![];
    for task in record.items {
        if task
            .goal_id
            .as_deref()
            .is_some_and(|id| !goals.contains(id))
        {
            return Err("The task's subgoal is not found");
        }
        if task.id.trim().is_empty()
            || task.id.len() > 100
            || !ids.insert(task.id.clone())
            || task.title.trim().is_empty()
            || task.title.chars().count() > 300
            || task.detail.chars().count() > 8000
            || task.owner_ids.len() > 100
            || task.reason.as_ref().is_some_and(|s| s.len() > 8000)
            || task
                .after
                .as_ref()
                .is_some_and(|ids| ids.len() > 100 || ids.iter().any(|id| id.len() > 100))
            || task.due_on.as_deref().is_some_and(|s| !valid_day(s))
            || task.priority.is_some_and(|s| s != "high" && s != "normal")
            || !matches!(
                task.status.as_str(),
                "active" | "pending" | "done" | "blocked" | "cancelled" | "handed-off"
            )
            || task.handoff.as_ref().is_some_and(|m| {
                [&m.from, &m.to, &m.letter]
                    .iter()
                    .any(|v| v.trim().is_empty() || v.chars().count() > 200)
                    || m.at == 0
            })
        {
            return Err("Check the name, status and assignees");
        }
        let _ = (task.difficulty, task.tries);
        if task.hand_in.as_ref().is_some_and(|h| !hand_in_ok(h)) {
            return Err(HAND_IN_FORMAT);
        }
        let was = statuses.get(task.id.as_str()).copied();
        // Waiting needs an explanation. A task that already waited without one (older data) is left alone.
        if task.status == "blocked"
            && task.reason.as_deref().is_none_or(|r| r.trim().is_empty())
            && !(was == Some("blocked")
                && old_reasons
                    .get(task.id.as_str())
                    .is_none_or(|r| r.trim().is_empty()))
        {
            return Err("Give the reason for waiting");
        }
        if (task.status == "cancelled" || was == Some("cancelled"))
            && !cancel_ok(
                // The server writes as the owner too, the keeper's acts with it: they drop a task only saying why.
                actor.owner
                    && (actor.id != TICK_ACTOR
                        || task.reason.as_deref().is_some_and(|r| !r.trim().is_empty())),
                was,
                &task.status,
                previous.contains_key(task.id.as_str()) || results.contains_key(task.id.as_str()),
            )
        {
            return Err(
                "Only a waiting task without a result can be cancelled. Return a cancelled task to the queue first.",
            );
        }
        if let Some(raw) = results.get(task.id.as_str()) {
            let output = task.output.ok_or("The work result is missing")?;
            let changed = previous
                .get(task.id.as_str())
                .is_none_or(|p| core(p) != core(raw));
            if !raw.is_object()
                || output.text.trim().is_empty()
                || output.text.len() > app_platform::TEXT_BYTES
                || output.agent_id.trim().is_empty()
                || output.agent_id.trim() != output.agent_id
                || output.agent_id.chars().count() > 100
                || output.agent_id.chars().any(char::is_control)
                || !(1..=8_640_000_000_000_000).contains(&output.at)
                || (changed && !task.owner_ids.contains(&output.agent_id))
            {
                return Err("Check the work result, author and time");
            }
        }
        let may_accept = actor.owner
            || task.acceptance.is_some()
                && acting_id(actor)
                    == responsible(row_of(old, &Value::from(task.id.as_str())), &crew());
        pass.validate_and_stamp(acceptance::StampInput {
            may_accept,
            acting_id: acting_id(actor),
            scope,
            stamp,
            task_id: &task.id,
            task_status: &task.status,
            task_owner_ids: &task.owner_ids,
            task_goal_id: task.goal_id.as_deref(),
            task_criteria: task.acceptance_criteria.as_deref(),
            prev_output: previous.get(task.id.as_str()).copied(),
            new_output: results.get(task.id.as_str()).copied(),
            req: task.acceptance.as_ref(),
        })?;
        if task.status == "done" {
            // Moving or renaming a branch never changes a task's reward key.
            grants.push((format!("{}:{scope}:{}", scope.len(), task.id), 3));
        }
    }
    // The time of a result is the server's: a new or replaced result is stamped now, an unchanged one keeps its time.
    if let Some(rows) = value["items"].as_array_mut() {
        for row in rows {
            let Some(id) = row["id"].as_str().map(str::to_owned) else {
                continue;
            };
            // F91: a hand-in tells of the result of the last turn: a new result or a new turn drops it (the
            // client writes the turn's hand-in over its stored result in a save of its own).
            let new_turn =
                row["status"] == "active" && statuses.get(id.as_str()) != Some(&"active");
            let new_result = match (
                previous.get(id.as_str()),
                row.get("output").filter(|o| o.is_object()),
            ) {
                (Some(was), Some(now)) => core(was) != core(now),
                (None, None) => false,
                _ => true,
            };
            // A reported turn writes its result and hand-in in one save.
            let told = new_result && actor.id == TICK_ACTOR;
            if (new_turn || new_result)
                && !told
                && let Some(fields) = row.as_object_mut()
            {
                fields.remove("handIn");
            }
            let Some(output) = row.get_mut("output").filter(|o| o.is_object()) else {
                continue;
            };
            let at = match previous.get(id.as_str()) {
                Some(p) if core(p) == core(output) => p["at"].clone(),
                _ => Value::from(stamp),
            };
            output["at"] = at;
        }
    }
    pass.apply(&mut value);
    value["scope"] = Value::from(scope);
    let left = retire(&mut value);
    Ok(Change {
        aside: (!left.is_empty()).then_some(("tasks-done", left)),
        value,
        grants,
        ..Change::default()
    })
}

#[cfg(test)]
#[path = "../tests/acceptance_tests.rs"]
mod acceptance_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn user(owner: bool) -> Principal {
        Principal {
            id: "member".into(),
            name: "Team".into(),
            email: "".into(),
            owner,
        }
    }
    fn task() -> Value {
        json!({"id":"first","title":"Design","detail":"","ownerIds":[],"status":"pending"})
    }
    fn goal() -> Value {
        json!({"id":"launch","title":"Launch","reason":"Collect initial feedback"})
    }
    fn project() -> Value {
        let mut task = task();
        task["goalId"] = json!("launch");
        json!({"scope":"site","items":[task],"subgoals":[goal()]})
    }

    fn board(items: Value) -> Value {
        json!({"scope":"site","items":items})
    }

    #[test]
    fn the_longest_closed_tasks_leave_a_full_board_and_its_numbers_stay() {
        let mut rows: Vec<Value> = (0..301)
            .map(|n| {
                json!({"id":format!("t{n}"),"goalId":"launch","title":"Design","detail":"","ownerIds":[],
                    "status": if n == 0 { "cancelled" } else { "done" },"since":1000 + n})
            })
            .collect();
        let mut open = task();
        // An open task follows one of the oldest: that one stays.
        open["after"] = json!(["t5"]);
        rows.push(open);
        let mut old = json!({"scope":"site","items":rows,"subgoals":[goal()]});
        old["past"] = json!({"launch": 7});
        // What a client says of the past is not taken.
        let mut sent = old.clone();
        sent["past"] = json!({"launch": 9000});
        let change = save(&user(true), &old, sent).unwrap();
        let (folder, left) = change.aside.unwrap();
        let ids: Vec<_> = left.iter().map(|row| row["id"].as_str().unwrap()).collect();
        assert_eq!(folder, "tasks-done");
        assert_eq!(ids.len(), 100);
        assert!(!ids.contains(&"t5") && ids.contains(&"t100") && !ids.contains(&"t101"));
        assert_eq!(left[1], old["items"][1]);
        assert_eq!(change.value["items"].as_array().unwrap().len(), 202);
        // 99 done ones left (one was cancelled), beside the 7 of before.
        assert_eq!(change.value["past"], json!({"launch": 106}));
        let again = save(&user(true), &change.value, change.value.clone()).unwrap();
        assert!(again.aside.is_none());
        assert_eq!(again.value["past"], change.value["past"]);
    }

    #[test]
    fn open_tasks_have_no_limit() {
        let rows: Vec<Value> = (0..600)
            .map(|n| json!({"id":format!("t{n}"),"title":"Design","detail":"","ownerIds":[],"status":"pending"}))
            .collect();
        assert!(save(&user(true), &board(json!([])), board(json!(rows))).is_ok());
    }

    #[test]
    fn a_task_names_what_it_follows_as_a_list_of_ids() {
        let mut after = task();
        after["after"] = json!(["gone"]);
        assert!(save(&user(true), &board(json!([])), board(json!([after]))).is_ok());
        for wrong in [json!("first"), json!([1]), json!(["x".repeat(101)])] {
            let mut bad = task();
            bad["after"] = wrong.clone();
            assert!(
                save(&user(true), &board(json!([])), board(json!([bad]))).is_err(),
                "{wrong}"
            );
        }
    }

    #[test]
    fn a_company_pause_does_not_change_what_the_board_rule_accepts() {
        // The board is data: the server stores a task during a pause and starts nothing; launching
        // a task is the host's action, and the host and the model gateway refuse it while paused.
        let guard = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(app_platform::work::pause_test_guard());
        app_core::pause::set(true);
        let old = board(json!([]));
        let next = board(json!([task()]));
        let saved = save(&user(true), &old, next).unwrap();
        app_core::pause::set(false);
        drop(guard);
        assert_eq!(saved.value["items"][0]["status"], "pending");
        assert_eq!(saved.value["items"][0]["id"], "first");
    }

    #[test]
    fn the_count_of_given_up_letters_is_written_by_the_tick_alone() {
        let mut counted = task();
        counted["tries"] = json!(2);
        let tick = Principal {
            id: TICK_ACTOR.into(),
            ..user(true)
        };
        let old = board(json!([task()]));
        let stored = save(&tick, &old, board(json!([counted.clone()])))
            .unwrap()
            .value;
        assert_eq!(stored["items"][0]["tries"], 2);
        // A screen drops or invents it: the stored value stays.
        let dropped = save(&user(true), &stored, board(json!([task()]))).unwrap();
        assert_eq!(dropped.value["items"][0]["tries"], 2);
        let invented = save(&user(true), &old, board(json!([counted]))).unwrap();
        assert!(invented.value["items"][0].get("tries").is_none());
    }

    #[test]
    fn a_reported_result_keeps_the_hand_in_written_with_it() {
        let tick = Principal {
            id: TICK_ACTOR.into(),
            ..user(true)
        };
        let mut before = task();
        before["status"] = json!("active");
        before["ownerIds"] = json!(["a"]);
        let mut after = before.clone();
        after["output"] = json!({"agentId": "a", "text": "Report", "at": 5});
        after["handIn"] = json!({"outcome": "refused", "reason": "busy"});
        let old = board(json!([before]));
        let saved = save(&tick, &old, board(json!([after]))).unwrap();
        assert_eq!(saved.value["items"][0]["handIn"]["outcome"], "refused");
    }

    #[test]
    fn contract_task_with_every_stored_field_is_accepted() {
        // The same fields as `assignments/contract.test.ts` (typed by `WorkItem` in shared/contract.ts).
        let stored = json!({
            "id":"t1","goalId":"g1","title":"Report","detail":"Chapter two","ownerIds":["a","b"],
            "status":"blocked","dueOn":"2026-12-31","priority":"high","reason":"Waiting for access",
            "output":{"text":"Draft","agentId":"a","at":1700000000001u64}
        });
        let board = json!({"scope":"site","items":[stored.clone()],"subgoals":[{"id":"g1","title":"Launch","reason":"Why"}]});
        let saved = save(&user(true), &Value::Null, board).unwrap().value;
        // F07: the server stamps the time of a new result itself; every other field is stored as sent.
        let mut expected = stored.clone();
        expected["since"] = saved["items"][0]["since"].clone();
        let stamped = saved["items"][0]["output"]["at"].as_u64().unwrap();
        assert_ne!(stamped, 1700000000001u64);
        expected["output"]["at"] = json!(stamped);
        // A person's words of a new task are marked, see `mark_edit`.
        expected["edited"] = json!(true);
        assert_eq!(saved["items"][0], expected);
        // `action` is a client-only field of the contract: the server never stores it.
        let mut with_action = stored;
        with_action["action"] = json!({"id":"open","label":"Open"});
        let board = json!({"scope":"site","items":[with_action],"subgoals":[{"id":"g1","title":"Launch","reason":"Why"}]});
        assert!(save(&user(true), &Value::Null, board).is_err());
    }

    #[test]
    fn changing_objectives_cannot_mint_another_completion_grant() {
        for original in ["initial", "Старый проект"] {
            let mut work = task();
            work["status"] = json!("done");
            let board = json!({"scope":original,"items":[work]});
            let first = save(&user(true), &Value::Null, board).unwrap();
            let mut next = project();
            next["items"][0]["status"] = json!("done");
            let plan = save(&user(true), &first.value, next).unwrap();
            assert_eq!(plan.value["scope"], original);
            assert_eq!(plan.grants, first.grants);
            let mut another = plan.value.clone();
            another["scope"] = json!("A different goal");
            let renamed = save(&user(true), &plan.value, another).unwrap();
            assert_eq!(renamed.grants, first.grants);
        }
    }

    #[test]
    fn unscoped_tasks_and_legacy_data_keep_working() {
        let old = json!({"scope":"initial","items":[task()]});
        assert!(save(&user(true), &Value::Null, old.clone()).is_ok());
        let next = json!({"scope":"initial","items":[task()],"subgoals":[]});
        assert!(save(&user(false), &old, next.clone()).is_ok());
        assert!(save(&user(false), &next, old.clone()).is_ok());
        assert!(save(&user(true), &old, project()).is_ok());
    }

    #[test]
    fn only_owner_can_create_rename_or_remove_subgoals() {
        let old = project();
        let other = user(false);
        let mut edit = old.clone();
        edit["subgoals"][0]["reason"] = json!("New reason");
        assert!(save(&other, &old, edit.clone()).is_err());
        assert!(save(&user(true), &old, edit).is_ok());
        let clean = json!({"scope":"site","items":[task()]});
        assert!(save(&other, &old, clean.clone()).is_err());
        assert!(save(&other, &clean, old.clone()).is_err());
        assert!(save(&user(true), &old, clean).is_ok());
        let mut changed = old.clone();
        changed["scope"] = json!("other");
        assert!(save(&other, &old, changed).is_err());
    }

    #[test]
    fn validate_subgoal_size_uniqueness_and_membership() {
        let actor = user(true);
        assert!(save(&actor, &Value::Null, json!(["site", [], []])).is_err());
        assert!(
            save(
                &actor,
                &Value::Null,
                json!({"scope":"site","items":[],"subgoals":[["one","Title","Why"]]})
            )
            .is_err()
        );
        let mut boundary = project();
        let id = "ж".repeat(96);
        boundary["subgoals"][0] =
            json!({"id":id,"title":"Я".repeat(140),"reason":"á".repeat(1200)});
        boundary["items"][0]["goalId"] = json!(id);
        assert!(save(&actor, &Value::Null, boundary).is_ok());
        for (field, value) in [
            ("id", "".to_owned()),
            ("title", " ".into()),
            ("reason", "".into()),
            ("id", "x".repeat(97)),
            ("title", "x".repeat(141)),
            ("reason", "x".repeat(1201)),
        ] {
            let mut invalid = project();
            invalid["subgoals"][0][field] = json!(value);
            invalid["items"] = json!([]);
            assert!(save(&actor, &Value::Null, invalid).is_err(), "{field}");
        }
        let mut invalid = project();
        invalid["subgoals"] = json!([goal(), goal()]);
        assert!(save(&actor, &Value::Null, invalid).is_err());
        let mut invalid = project();
        invalid["items"][0]["goalId"] = json!("missing");
        assert!(save(&actor, &Value::Null, invalid).is_err());
        assert!(
            save(
                &actor,
                &Value::Null,
                json!({"scope":"site","items":[task(),task()]})
            )
            .is_err()
        );
    }

    #[test]
    fn member_can_finish_or_move_work_without_a_second_reward() {
        let mut before = project();
        before["items"][0]["status"] = json!("done");
        let first = save(&user(false), &project(), before.clone()).unwrap();
        let mut moved = before.clone();
        moved["items"][0].as_object_mut().unwrap().remove("goalId");
        let next = save(&user(false), &before, moved).unwrap();
        assert_eq!(first.grants, vec![("4:site:first".to_string(), 3)]);
        assert_eq!(next.grants, first.grants);
    }
    #[test]
    fn the_work_that_closes_a_task_a_subgoal_and_the_goal_pays_once() {
        let owner = user(true);
        let mut done = project();
        done["items"][0]["status"] = json!("done");
        let first = save(&owner, &project(), done.clone()).unwrap();
        assert_eq!(first.grants, vec![("4:site:first".to_string(), 3)]);
        // Another subgoal for the same work, the work moved to it: the same key, nothing more.
        let mut moved = done.clone();
        moved["subgoals"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"other","title":"Other","reason":"Same work"}));
        moved["items"][0]["goalId"] = json!("other");
        assert_eq!(save(&owner, &done, moved).unwrap().grants, first.grants);
        let mut cancelled = project();
        cancelled["items"][0]["status"] = json!("cancelled");
        assert!(
            save(&owner, &project(), cancelled)
                .unwrap()
                .grants
                .is_empty()
        );
    }

    #[test]
    fn a_person_answers_for_every_task_and_the_one_who_does_may_accept() {
        let crew = json!({
            "members": [
                {"id":"captain","kind":"human"}, {"id":"member","kind":"human"},
                {"id":"anna","kind":"agent","subscriptionId":"s1"}, {"id":"boris","kind":"human"},
            ],
            "subscriptions": [{"id":"s1","ownerId":"boris"}],
        });
        for (task, who) in [
            (json!({"ownerIds":["anna"]}), "boris"),
            (json!({"ownerIds":["anna","member"]}), "member"),
            (
                json!({"ownerIds":["anna"],"responsibleId":"member"}),
                "member",
            ),
            (json!({"ownerIds":[],"responsibleId":"gone"}), "captain"),
        ] {
            assert_eq!(responsible(&task, &crew), who, "{task}");
        }
        let member = user(false);
        let mut named = project();
        named["items"][0]["responsibleId"] = json!("member");
        let refused = save_with(&member, &project(), named.clone(), || crew.clone());
        assert!(refused.is_err());
        // Theirs already: they may name another.
        let mut other = named.clone();
        other["items"][0]["responsibleId"] = json!("boris");
        assert!(save_with(&member, &named, other, || crew.clone()).is_ok());
        // A person who does the task says what was done: their own result, and nobody else's.
        let mut theirs = project();
        theirs["items"][0]["ownerIds"] = json!(["member"]);
        let mut done = theirs.clone();
        done["items"][0]["status"] = json!("done");
        done["items"][0]["output"] =
            json!({"agentId": "member", "at": 1_800_000_000_000_u64, "text": "Signed"});
        assert!(save_with(&member, &theirs, done.clone(), || crew.clone()).is_ok());
        done["items"][0]["output"]["agentId"] = json!("boris");
        assert!(save_with(&member, &theirs, done.clone(), || crew.clone()).is_err());
        // Nor over the result of the agent they share the task with.
        theirs["items"][0]["ownerIds"] = json!(["member", "anna"]);
        theirs["items"][0]["output"] =
            json!({"agentId": "anna", "at": 1_800_000_000_000_u64, "text": "Draft"});
        done["items"][0]["ownerIds"] = json!(["member", "anna"]);
        done["items"][0]["output"]["agentId"] = json!("member");
        assert!(save_with(&member, &theirs, done, || crew.clone()).is_err());
    }

    #[test]
    fn whoever_is_taken_off_is_remembered_with_the_letter_they_had() {
        let mut before = project();
        before["items"][0]["ownerIds"] = json!(["anna"]);
        let had = super::super::operations::work_id(&before["items"][0]);
        let mut next = before.clone();
        next["items"][0]["ownerIds"] = json!(["boris"]);
        let mut now = save(&user(true), &before, next).unwrap().value;
        let left = json!([{ "who": "anna", "letter": had }]);
        assert_eq!(now["items"][0]["left"], left);
        let old = now.clone();
        now["items"][0]["output"] = json!({"agentId": "boris", "text": "Done", "at": 5});
        let later = save(&user(true), &old, now).unwrap().value;
        assert_eq!(later["items"][0]["left"], left);
        let mut back = later.clone();
        back["items"][0]["ownerIds"] = json!(["anna"]);
        let back = save(&user(true), &later, back).unwrap().value;
        assert_eq!(back["items"][0]["left"][0]["who"], "boris");
        // A board of an earlier version named the agents alone.
        let mut earlier = before.clone();
        earlier["items"][0]["left"] = json!(["carl"]);
        assert!(save(&user(true), &earlier, earlier.clone()).is_ok());
    }

    #[test]
    fn tasks_cannot_wait_for_each_other() {
        let after = |id: &str, follows: &str| json!({"id":id,"title":"T","detail":"","ownerIds":[],"status":"pending","after":[follows]});
        let circle = board(json!([after("a", "b"), after("b", "a")]));
        assert_eq!(
            save(&user(true), &board(json!([])), circle).err(),
            Some("Tasks cannot wait for each other")
        );
        let line = board(json!([after("a", "b"), after("b", "c")]));
        assert!(save(&user(true), &board(json!([])), line).is_ok());
    }

    fn completed_work() -> Value {
        let mut next = project();
        next["items"][0]["ownerIds"] = json!(["engineer"]);
        next["items"][0]["output"] = json!({
            "agentId": "engineer", "at": 1_800_000_000_000_u64, "text": "Ready for review."
        });
        next
    }

    #[test]
    fn output_is_owner_only_and_does_not_grant_materials_until_accepted() {
        let owner = user(true);
        let member = user(false);
        let output = completed_work();
        let stored = save(&owner, &project(), output.clone()).unwrap();
        assert!(stored.grants.is_empty());
        assert_eq!(stored.cost, 0);
        assert!(save(&member, &project(), output.clone()).is_err());
        let mut next = output.clone();
        next["items"][0]["output"]["text"] = json!("replacement");
        assert!(save(&member, &output, next.clone()).is_err());
        assert!(save(&owner, &output, next).is_ok());
        assert!(save(&member, &output, project()).is_err());
        let mut dropped = output.clone();
        dropped["items"] = json!([]);
        assert!(save(&member, &output, dropped).is_err());
        let mut approved = output.clone();
        approved["items"][0]["status"] = json!("done");
        approved["items"][0]["ownerIds"] = json!(["member"]);
        let closed = save(&member, &output, approved).unwrap();
        assert_eq!(
            closed.value["items"][0]["output"],
            output["items"][0]["output"]
        );
        assert_eq!(closed.grants, vec![("4:site:first".into(), 3)]);
    }

    #[test]
    fn output_checks_unicode_size_time_shape_and_assigned_author() {
        let mut task = completed_work();
        task["items"][0]["output"]["text"] = json!("ю".repeat(app_platform::TEXT_BYTES / 2));
        let owner = user(true);
        assert!(save(&owner, &project(), task.clone()).is_ok());
        for (field, bad) in [
            ("text", json!("ю".repeat(app_platform::TEXT_BYTES / 2 + 1))),
            ("text", json!("   ")),
            ("agentId", json!("unknown")),
            ("at", json!(0)),
            ("at", json!(-1)),
            ("extra", json!(true)),
        ] {
            let mut invalid = task.clone();
            invalid["items"][0]["output"][field] = bad;
            assert!(save(&owner, &project(), invalid).is_err(), "{field}");
        }
        for bad in [json!(null), json!(["text", "engineer", 1])] {
            task["items"][0]["output"] = bad;
            assert!(save(&owner, &project(), task.clone()).is_err());
        }
    }

    #[test]
    fn due_on_accepts_only_real_calendar_days() {
        let actor = user(true);
        assert!(save(&actor, &Value::Null, project()).is_ok());
        for day in ["0001-01-01", "2024-02-29", "9999-12-31"] {
            let mut board = project();
            board["items"][0]["dueOn"] = json!(day);
            let saved = save(&actor, &Value::Null, board).unwrap();
            assert_eq!(saved.value["items"][0]["dueOn"], day);
        }
        for bad in [
            "",
            "0000-01-01",
            "2023-02-29",
            "2100-02-29",
            "2024-13-01",
            "2024-04-31",
            "2024-1-01",
            " 2024-01-01",
            "2024-01-01T00:00:00Z",
            "10000-01-01",
            "２０２４-01-01",
        ] {
            let mut board = project();
            board["items"][0]["dueOn"] = json!(bad);
            assert!(save(&actor, &Value::Null, board).is_err(), "{bad}");
        }
        let mut number = project();
        number["items"][0]["dueOn"] = json!(20240101);
        assert!(save(&actor, &Value::Null, number).is_err());
    }

    #[test]
    fn cancelled_is_a_safe_exit_from_pending_or_blocked_only() {
        let actor = user(false);
        let board = |status: &str| {
            let mut next = project();
            next["items"][0]["status"] = json!(status);
            next
        };
        assert!(save(&actor, &Value::Null, board("cancelled")).is_err());
        let mut added = project();
        let mut extra = task();
        extra["id"] = json!("second");
        extra["status"] = json!("cancelled");
        added["items"].as_array_mut().unwrap().push(extra);
        assert!(save(&actor, &project(), added).is_err());
        for from in ["pending", "blocked"] {
            let cancelled = save(&actor, &board(from), board("cancelled")).unwrap();
            assert!(cancelled.grants.is_empty(), "{from}");
            assert!(save(&actor, &cancelled.value, board("cancelled")).is_ok());
            let back = save(&actor, &cancelled.value, board("pending")).unwrap();
            assert!(back.grants.is_empty());
            assert!(back.value["items"][0].get("output").is_none());
            for next in ["active", "done", "blocked"] {
                let moved = save(&actor, &cancelled.value, board(next));
                assert!(moved.is_err(), "cancelled->{next}");
            }
        }
        for from in ["active", "done"] {
            assert!(
                save(&actor, &board(from), board("cancelled")).is_err(),
                "{from}"
            );
        }
        for from in ["pending", "blocked"] {
            let mut result = completed_work();
            result["items"][0]["status"] = json!(from);
            let mut cancel = result.clone();
            cancel["items"][0]["status"] = json!("cancelled");
            assert!(save(&actor, &result, cancel).is_err(), "output {from}");
        }
        let cancelled = save(&actor, &board("pending"), board("cancelled")).unwrap();
        let mut forged = completed_work();
        forged["items"][0]["status"] = json!("pending");
        assert!(save(&actor, &cancelled.value, forged).is_err());
    }

    #[test]
    fn the_owner_cancels_any_saved_task_and_its_result_stays() {
        let owner = user(true);
        for from in ["pending", "active", "blocked", "done"] {
            let mut was = completed_work();
            was["items"][0]["status"] = json!(from);
            if from == "blocked" {
                was["items"][0]["reason"] = json!("Waiting");
            }
            let stored = save(&owner, &Value::Null, was).unwrap().value;
            let mut cancel = stored.clone();
            cancel["items"][0]["status"] = json!("cancelled");
            let cancelled = save(&owner, &stored, cancel.clone()).unwrap();
            assert_eq!(
                cancelled.value["items"][0]["output"],
                stored["items"][0]["output"]
            );
            let mut tick = user(true);
            tick.id = TICK_ACTOR.into();
            assert!(save(&tick, &stored, cancel.clone()).is_err(), "{from}");
            assert!(save(&user(false), &stored, cancel).is_err(), "{from}");
            let kept = &cancelled.value;
            assert!(save(&user(false), kept, kept.clone()).is_ok(), "{from}");
            assert!(save(&tick, kept, kept.clone()).is_ok(), "{from}");
            let mut back = cancelled.value.clone();
            back["items"][0]["status"] = json!("pending");
            assert!(save(&owner, &cancelled.value, back).is_ok(), "{from}");
        }
        let mut added = project();
        added["items"][0]["status"] = json!("cancelled");
        assert!(save(&owner, &Value::Null, added).is_err());
    }

    fn blocked(reason: Option<&str>) -> Value {
        let mut next = project();
        next["items"][0]["status"] = json!("blocked");
        if let Some(reason) = reason {
            next["items"][0]["reason"] = json!(reason);
        }
        next
    }

    #[test]
    fn waiting_needs_an_explanation_but_old_waiting_tasks_stay_savable() {
        let owner = user(true);
        for bad in [None, Some(""), Some("   ")] {
            assert_eq!(
                save(&owner, &project(), blocked(bad)).err(),
                Some("Give the reason for waiting"),
                "{bad:?}"
            );
        }
        assert!(save(&owner, &project(), blocked(Some("Waiting for the logo"))).is_ok());
        // Older data: already waiting without a reason. Saving the board for another reason is not refused.
        let legacy = blocked(None);
        let mut renamed = legacy.clone();
        renamed["items"][0]["title"] = json!("Design v2");
        assert!(save(&owner, &legacy, renamed).is_ok());
        // ...but a new task cannot join them without a reason, and a waiting task cannot lose its reason.
        let mut lost = blocked(Some("why"));
        lost["items"][0]["reason"] = json!("");
        assert!(save(&owner, &blocked(Some("why")), lost).is_err());
    }

    #[test]
    fn the_server_stamps_the_time_of_a_result_and_keeps_it_while_the_result_is_unchanged() {
        let owner = user(true);
        let before = now_ms();
        let mut sent = completed_work();
        sent["items"][0]["output"]["at"] = json!(1_800_000_000_000_u64);
        let stored = save(&owner, &project(), sent).unwrap().value;
        let at = stored["items"][0]["output"]["at"].as_u64().unwrap();
        assert!(
            at >= before && at <= now_ms(),
            "the client's clock is not used"
        );
        // The same result sent back with another time keeps the stored time, for the owner and for a member.
        for actor in [user(true), user(false)] {
            let mut again = stored.clone();
            again["items"][0]["output"]["at"] = json!(1_900_000_000_000_u64);
            let kept = save(&actor, &stored, again).unwrap().value;
            assert_eq!(kept["items"][0]["output"]["at"].as_u64(), Some(at));
        }
        // A replaced result is stamped again.
        let mut replaced = stored.clone();
        replaced["items"][0]["output"]["text"] = json!("Second draft");
        replaced["items"][0]["output"]["at"] = json!(1);
        let next = save(&owner, &stored, replaced).unwrap().value;
        assert!(next["items"][0]["output"]["at"].as_u64().unwrap() >= at);
        assert_ne!(next["items"][0]["output"]["at"].as_u64(), Some(1));
    }

    fn owned(owner: &str, status: &str) -> Value {
        json!({"scope":"site","items":[
            {"id":"mine","title":"Mine","detail":"","ownerIds":[owner],"status":status},
            {"id":"other","title":"Other","detail":"","ownerIds":["somebody"],"status":"pending"}
        ]})
    }

    fn member(id: &str) -> Principal {
        Principal {
            id: id.into(),
            ..user(false)
        }
    }

    #[test]
    fn only_the_owner_removes_a_task_and_a_member_cancels_any() {
        let me = member("anna");
        let board = owned("anna", "pending");
        // Deleting any task: the owner only (even a task without a result).
        let mut without = board.clone();
        without["items"].as_array_mut().unwrap().remove(1);
        assert_eq!(
            save(&me, &board, without.clone()).err(),
            Some("Only the project owner deletes a task")
        );
        assert!(save(&user(true), &board, without).is_ok());
        // Cancelling and returning are any member's, whoever's task it is.
        let mut cancel_mine = board.clone();
        cancel_mine["items"][0]["status"] = json!("cancelled");
        let mut cancel_other = board.clone();
        cancel_other["items"][1]["status"] = json!("cancelled");
        assert!(save(&me, &board, cancel_other.clone()).is_ok());
        let mut back = cancel_other.clone();
        back["items"][1]["status"] = json!("pending");
        assert!(save(&me, &cancel_other, back).is_ok());
        // Other changes of someone else's task stay open to a member (status, assignees): F07 §5.
        let mut done = board.clone();
        done["items"][1]["status"] = json!("done");
        assert!(save(&me, &board, done).is_ok());
        // A crew member acts through the crew principal: the same id counts.
        let crew = app_platform::documents::crew_principal("anna", "Anna");
        assert!(save(&crew, &board, cancel_mine).is_ok());
    }

    #[test]
    fn returned_and_closed_again_pays_once() {
        let owner = user(true);
        let open = project();
        let mut done = open.clone();
        done["items"][0]["status"] = json!("done");
        let first = save(&owner, &open, done.clone()).unwrap();
        let mut returned = done.clone();
        returned["items"][0]["status"] = json!("pending");
        let back = save(&owner, &done, returned.clone()).unwrap();
        assert!(back.grants.is_empty());
        let second = save(&owner, &returned, done.clone()).unwrap();
        // The same key and the same amount: the store keeps the larger value per key, so the second close adds nothing.
        assert_eq!(second.grants, first.grants);
    }

    fn with_repository(repository: Value) -> Value {
        json!({"scope":"site","items":[{
            "id":"t1","title":"Fix","detail":"","ownerIds":["a"],"status":"pending","repository":repository
        }]})
    }

    #[test]
    fn a_persons_words_are_marked_and_stay_so_when_an_agent_rewrites() {
        let tick = Principal {
            id: TICK_ACTOR.into(),
            ..user(true)
        };
        let stored = |actor: &Principal, old: &Value, key: &str, words: Value| {
            let mut next = old.clone();
            next["items"][0][key] = words;
            save(actor, old, next).unwrap().value
        };
        let old = project();
        // Who does it and by when are no words of the task.
        let dated = stored(&user(true), &old, "dueOn", json!("2030-01-01"));
        assert!(dated["items"][0].get("edited").is_none());
        let edited = stored(&user(true), &dated, "acceptanceCriteria", json!("Seventh"));
        assert_eq!(edited["items"][0]["edited"], true);
        // The mark is the server's own: a page that drops it changes nothing.
        let mut dropped = edited.clone();
        dropped["items"][0]
            .as_object_mut()
            .unwrap()
            .remove("edited");
        let kept = save(&user(true), &edited, dropped).unwrap().value;
        assert_eq!(kept["items"][0]["edited"], true);
        let again = stored(&tick, &kept, "detail", json!("All of it, and the seventh"));
        assert_eq!(again["items"][0]["edited"], true);
        // A task a person starts with words of their own, and one with a name only.
        let mut new = again.clone();
        for (id, detail) in [("worded", "Both halves"), ("named", "")] {
            let mut row = task();
            row["id"] = json!(id);
            row["goalId"] = json!("launch");
            row["detail"] = json!(detail);
            new["items"].as_array_mut().unwrap().push(row);
        }
        let added = save(&user(true), &again, new.clone()).unwrap().value;
        assert_eq!(added["items"][1]["edited"], true);
        assert!(added["items"][2].get("edited").is_none());
        // The tasks of an approved plan come from an agent.
        let planned = save(&tick, &again, new).unwrap().value;
        assert!(planned["items"][1].get("edited").is_none());
    }

    #[test]
    fn a_task_may_be_marked_as_one_with_code() {
        let mut board = with_repository(Value::Null);
        board["items"][0]["code"] = json!(true);
        // Stored under this very name: shared/task-copies reads it from the saved board.
        let stored = save(&user(true), &Value::Null, board.clone())
            .unwrap()
            .value;
        assert_eq!(stored["items"][0]["code"], true);
        board["items"][0]["code"] = json!("yes");
        assert!(save(&user(true), &Value::Null, board).is_err());
    }
}
