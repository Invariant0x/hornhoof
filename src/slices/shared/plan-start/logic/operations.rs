//! The first officer's plan (`contract/operations.json`): `show_plan` keeps it and sends the captain the letter
//! it goes with, `start_plan` writes what the captain's yes starts. Each slice writes its own record; every id
//! comes from that letter, so the same yes told twice writes nothing twice.

use app_core::access::Principal;
use app_core::fold::fold;
use app_platform::{documents, operations::OperationError, storage::Store};
use std::collections::BTreeSet;
use serde_json::{Value, json};

const CREW: &str = "shared/crew";
const GOALS: &str = "shared/goals";
const MEDIA: &str = "shared/message-media";
const BOARD: &str = "shared/assignments";
const DEPARTMENTS: &str = "shared/departments";
const CAPTAIN: &str = "captain";
/// The roles crew takes for its first officer: in a plan such a role is the officer themselves.
const OFFICER_ROLES: &str = include_str!("../../crew/contract/officer-roles.json");

#[path = "words.rs"]
mod words;

const SETTINGS: &str = "shared/settings";
const PLAN: &str = "shared/plan-start";
const SHOWN: &str = "state/plan-start.json";

fn refused(why: impl Into<Value>) -> Value {
    json!({ "refused": why.into() })
}

fn done(words: &str) -> Value {
    json!({ "done": words })
}

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    if op == "read_plan" {
        return Ok(read(&kept()?));
    }
    if !matches!(op, "show_plan" | "start_plan") {
        return Err(OperationError::UnknownOperation);
    }
    let mut records = documents::read_records(&[CREW, GOALS, SETTINGS])
        .ok_or(OperationError::Internal)?
        .values;
    let mut record = |key| records.remove(key).unwrap_or_default();
    let (crew, goal, settings) = (record(CREW), record(GOALS), record(SETTINGS));
    let officer = documents::officer_of(&crew);
    if officer.is_none() || officer != documents::crew_actor(who) {
        return Ok(refused("the plan is the first officer's"));
    }
    if op == "show_plan" {
        let locale = crew["locale"].as_str().or(settings["locale"].as_str());
        return show(who, input, locale.unwrap_or_default());
    }
    let ask = json!({ "agent": documents::crew_actor(who), "act": "plan" });
    let from = super::resources();
    if app_platform::operations::call(CREW, who, "may", ask, from)?["allowed"] != true {
        return Ok(refused("it takes the captain's word in this turn"));
    }
    let shown = kept()?;
    if shown["plan"].is_null() {
        return Ok(refused("no plan is shown yet"));
    }
    if shown["started"] == true {
        return Ok(done("This plan is started already."));
    }
    // Every owner is written out: the canon reads here which slices this one calls.
    let mut left = String::new();
    let started = approve(&crew, &goal, &shown, |slice, input| match slice {
        MEDIA => app_platform::operations::call(MEDIA, who, "pin", input, from),
        BOARD => app_platform::operations::call(BOARD, who, "plan", input, from),
        CREW => {
            app_platform::operations::call(CREW, who, "join_plan", input, from).inspect(|said| {
                left = said["next"].as_str().unwrap_or_default().to_owned();
            })
        }
        DEPARTMENTS => app_platform::operations::call(DEPARTMENTS, who, "plan", input, from),
        _ => app_platform::operations::call(GOALS, who, "approved", input, from),
    });
    match started {
        Ok(None) => {
            let mut next = shown.clone();
            next["started"] = json!(true);
            keep(&next)?;
            Ok(done(format!("The plan is started.\n{left}").trim_end()))
        }
        Ok(Some(why)) => Ok(refused(why)),
        Err(OperationError::Internal) => Ok(refused(
            "a part of the ship is busy or failed: call start_plan again, nothing is written twice",
        )),
        Err(error) => Err(error),
    }
}

/// The plan shown last, and whether it is started.
fn read(kept: &Value) -> Value {
    if kept["plan"].is_null() {
        return refused("no plan is shown yet");
    }
    let plan = json!({ "started": kept["started"] == true, "plan": kept["plan"] });
    json!({ "done": plan.to_string() })
}

/// The plan is kept first: the letter's card is drawn from it.
fn show(who: &Principal, input: Value, locale: &str) -> Result<Value, OperationError> {
    let mut plan = json!({});
    for key in ["title", "result", "branches", "departments"] {
        if !input[key].is_null() {
            plan[key] = input[key].clone();
        }
    }
    if let Some(why) = unread(&plan) {
        return Ok(refused(why));
    }
    mask_keys(&mut plan);
    let letter = format!("plan-{}", app_core::clock::now_ms());
    let text = input["text"].as_str().filter(|t| !t.trim().is_empty());
    let text = text
        .or(plan["title"].as_str())
        .unwrap_or_default()
        .to_owned();
    keep(&json!({ "letter": letter, "plan": plan }))?;
    let send = words::letter(&letter, &text, &plan, locale);
    let sent =
        app_platform::operations::call("shared/inbox", who, "send", send, super::resources());
    Ok(match sent {
        Ok(_) => done("The captain has the plan."),
        Err(_) => refused("the letter with the plan could not be sent: call show_plan again"),
    })
}

/// The plan shown last, `{ letter, plan, started? }`: a file of the slice, the captain's alone to read.
pub(super) fn kept() -> Result<Value, OperationError> {
    let store = Store::configured().for_slice(PLAN);
    let kept = store.and_then(|s| Ok(s.read_json::<Value>(SHOWN)?));
    Ok(kept
        .map_err(|_| OperationError::Internal)?
        .unwrap_or_default())
}

fn keep(value: &Value) -> Result<(), OperationError> {
    let store = Store::configured().for_slice(PLAN);
    let written = store.and_then(|s| s.write_json(SHOWN, value));
    written.map_err(|_| OperationError::Internal)
}

/// What the page cannot make a card of.
fn unread(plan: &Value) -> Option<&'static str> {
    let filled = |v: &Value| v.as_str().is_some_and(|s| !s.trim().is_empty());
    let all = |v: &Value, ok: &dyn Fn(&Value) -> bool| {
        v.as_array()
            .is_some_and(|list| !list.is_empty() && list.iter().all(ok))
    };
    if !filled(&plan["title"]) || !filled(&plan["result"]) {
        return Some("it needs a title and a result");
    }
    let whole = all(&plan["branches"], &|branch| {
        filled(&branch["title"])
            && filled(&branch["reason"])
            && all(&branch["tasks"], &|task| {
                ["title", "detail", "role"]
                    .iter()
                    .all(|key| filled(&task[*key]))
            })
    });
    if !whole {
        return Some("every branch needs a title, a reason and tasks with title, detail and role");
    }
    circle(plan).then_some("tasks cannot wait for each other: fix their after")
}

/// Whether some tasks wait for each other: the board would refuse them after the crew is hired.
fn circle(plan: &Value) -> bool {
    let tasks = rows(plan, "branches").flat_map(|branch| rows(branch, "tasks"));
    let mut waiting: Vec<(u64, &Value)> = (1..).zip(tasks).collect();
    loop {
        let left: BTreeSet<u64> = waiting.iter().map(|(n, _)| *n).collect();
        waiting.retain(|(_, task)| {
            let mut after = rows(task, "after").filter_map(number);
            after.any(|n| left.contains(&n))
        });
        if waiting.len() == left.len() {
            return !waiting.is_empty();
        }
    }
}

/// The plan goes to the card and to a messenger, so a real key in it is masked here.
fn mask_keys(value: &mut Value) {
    match value {
        Value::String(text) => *text = app_core::secrets::hide(text, "…"),
        Value::Array(items) => items.iter_mut().for_each(mask_keys),
        Value::Object(fields) => fields.values_mut().for_each(mask_keys),
        _ => {}
    }
}

/// The steps in their order; a failed one stops the start, which is told again from the first. `Some` is why
/// the start cannot pass as things stand.
fn approve(
    crew: &Value,
    goal: &Value,
    shown: &Value,
    mut ask: impl FnMut(&str, Value) -> Result<Value, OperationError>,
) -> Result<Option<Value>, OperationError> {
    let id = shown["letter"]
        .as_str()
        .ok_or(OperationError::Invalid("letter"))?;
    let plan = &shown["plan"];
    let officer = documents::officer_of(crew).ok_or(OperationError::Internal)?;
    let planned = planned(plan, crew, officer, &seed(id));
    let tasks: Vec<&Value> = planned.tasks.iter().map(|t| &t["id"]).collect();
    let mut steps = vec![
        // First: with nobody to hire on the start is refused before anything is written for the newcomers.
        (
            CREW,
            json!({ "roles": planned.roles, "members": planned.members, "software": planned.software, "seed": seed(id) }),
        ),
        // Before the tasks: the first letter of a task names its files.
        (MEDIA, json!({ "agent": officer, "tasks": tasks })),
        (
            BOARD,
            json!({ "subgoals": planned.subgoals, "tasks": planned.tasks }),
        ),
    ];
    if !planned.departments.is_empty() {
        let departments = json!({ "departments": planned.departments });
        steps.push((DEPARTMENTS, departments));
    }
    // Last: a start that was cut short never looks launched. A goal confirmed already stays as it is and a later
    // plan only adds to it, unless it failed: then the plan's goal takes its place, the same words included.
    if goal["title"].as_str().is_none_or(str::is_empty)
        || goal["confirmed"] == false
        || goal["failed"].is_object()
    {
        let confirmed = json!({ "title": plan["title"], "result": plan["result"] });
        steps.push((GOALS, confirmed));
    }
    for (slice, input) in steps {
        let done = ask(slice, input)?;
        if done["outcome"] == "refused" {
            // A busy or failing owner passes by itself and is asked again in silence; the rest is told.
            return match done["status"].as_u64() {
                Some(409 | 423 | 429 | 500..) => Err(OperationError::Internal),
                _ => Ok(Some(done["message"].clone())),
            };
        }
    }
    Ok(None)
}

struct Planned {
    subgoals: Vec<Value>,
    tasks: Vec<Value>,
    /// The roles nobody aboard has, one newcomer each.
    roles: Vec<Value>,
    /// Who of those there already has work in a department of the plan.
    members: Vec<Value>,
    departments: Vec<Value>,
    software: bool,
}

fn seed(id: &str) -> String {
    let plain: Vec<char> = id.chars().filter(char::is_ascii_alphanumeric).collect();
    plain[plain.len().saturating_sub(24)..].iter().collect()
}

fn key(word: &Value) -> String {
    let words = word.as_str().unwrap_or_default().split_whitespace();
    fold(&words.collect::<Vec<_>>().join(" "))
}

fn rows<'a>(value: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    value[name].as_array().into_iter().flatten()
}

/// A plan writes a number as a number or as a string.
fn number(word: &Value) -> Option<u64> {
    word.as_u64().or_else(|| word.as_str()?.trim().parse().ok())
}

fn clipped(word: &Value, most: usize) -> String {
    let word = word.as_str().unwrap_or_default().trim();
    word.chars().take(most).collect()
}

/// Who aboard, or waiting to come aboard, the word names: by name first, then by role. A hire no model was
/// chosen for never comes.
fn aboard(crew: &Value, word: &str) -> Option<String> {
    let people = || {
        rows(crew, "members")
            .chain(
                rows(crew, "hiring")
                    .filter(|q| q["unfit"] != true)
                    .map(|q| &q["person"]),
            )
            .filter(|m| m["excluded"].is_null())
    };
    people()
        .find(|m| key(&m["name"]) == word)
        .or_else(|| people().find(|m| key(&m["role"]) == word))
        .and_then(|m| m["id"].as_str())
        .map(str::to_owned)
}

fn planned(plan: &Value, crew: &Value, officer: &str, seed: &str) -> Planned {
    let mut subgoals = Vec::new();
    let mut tasks: Vec<Value> = Vec::new();
    let mut roles: Vec<Value> = Vec::new();
    // Every role of the plan that is no captain or officer, in order: a newcomer's number stays the same
    // when some of them have joined already.
    let mut seen: Vec<String> = Vec::new();
    let mut software = false;
    let officers: Vec<String> = serde_json::from_str(OFFICER_ROLES).unwrap_or_default();
    for branch in rows(plan, "branches") {
        let goal = format!("{seed}-s{}", subgoals.len() + 1);
        subgoals.push(json!({
            "id": goal,
            "title": clipped(&branch["title"], 140),
            "reason": clipped(&branch["reason"], 1200),
        }));
        for task in rows(branch, "tasks") {
            let role = key(&task["role"]);
            software |= task["area"] == "software";
            let owner = match role.as_str() {
                "captain" | "капитан" | "capitão" => CAPTAIN.to_owned(),
                word if officers.iter().any(|o| o == word) => officer.to_owned(),
                _ => {
                    let number = match seen.iter().position(|r| *r == role) {
                        Some(at) => at,
                        None => {
                            seen.push(role.clone());
                            seen.len() - 1
                        }
                    };
                    aboard(crew, &role).unwrap_or_else(|| {
                        let id = format!("{seed}-r{}", number + 1);
                        let at = roles.iter().position(|r| r["id"] == id).unwrap_or_else(|| {
                            roles.push(json!({
                                "id": id, "role": clipped(&task["role"], 100), "skills": [],
                            }));
                            roles.len() - 1
                        });
                        if task["subscriptionId"].is_string() {
                            roles[at]["subscriptionId"] = task["subscriptionId"].clone();
                        }
                        if let Some(skills) = roles[at]["skills"].as_array_mut() {
                            for skill in rows(task, "skills") {
                                if skills.len() < 5 && !skills.contains(skill) {
                                    skills.push(skill.clone());
                                }
                            }
                        }
                        id
                    })
                }
            };
            let mut row = json!({
                "id": format!("{seed}-t{}", tasks.len() + 1),
                "goalId": goal,
                "title": clipped(&task["title"], 300),
                "detail": clipped(&task["detail"], 8000),
                "ownerIds": [owner],
                "status": "pending",
            });
            // As much as the board takes: a longer one would keep the whole plan from starting.
            let criteria = clipped(&task["criteria"], 2000);
            if !criteria.is_empty() {
                row["acceptanceCriteria"] = json!(criteria);
            }
            if let Some(level @ 1..=10) = number(&task["difficulty"]) {
                row["difficulty"] = json!(level);
            }
            // The plan numbers its tasks from 1 across the branches.
            let after: Vec<Value> = rows(task, "after")
                .filter_map(number)
                .filter(|n| *n >= 1)
                .map(|n| json!(format!("{seed}-t{n}")))
                .collect();
            if !after.is_empty() {
                row["after"] = json!(after);
            }
            tasks.push(row);
        }
    }
    let departments = rows(plan, "departments")
        .map(|department| {
            let mut draft = json!({ "name": department["name"], "purpose": clipped(&department["purpose"], 400) });
            let lead = number(&department["lead"])
                .and_then(|n| tasks.get(usize::try_from(n).ok()?.checked_sub(1)?))
                .map(|task| &task["ownerIds"][0]);
            if let Some(lead) = lead.filter(|id| **id != CAPTAIN) {
                draft["leadId"] = lead.clone();
            }
            draft
        })
        .collect();
    // An agent joins in the first department that names a task of theirs.
    let department = |agent: &Value| {
        let theirs = |n: u64| {
            let task = usize::try_from(n)
                .ok()
                .and_then(|n| tasks.get(n.checked_sub(1)?));
            task.is_some_and(|t| t["ownerIds"][0] == *agent)
        };
        let mut named = rows(plan, "departments").filter(|d| {
            let tasks = rows(d, "tasks").chain([&d["lead"]]);
            tasks.filter_map(number).any(theirs)
        });
        named.next().map(|d| d["name"].clone())
    };
    for role in &mut roles {
        if let Some(name) = department(&role["id"]) {
            role["department"] = name;
        }
    }
    let members = rows(crew, "members")
        .chain(rows(crew, "hiring").map(|q| &q["person"]))
        .filter(|m| m["kind"] == "agent" && m["id"] != officer)
        .filter_map(|m| Some(json!({ "id": m["id"], "department": department(&m["id"])? })))
        .collect();
    Planned {
        subgoals,
        tasks,
        roles,
        members,
        departments,
        software,
    }
}

#[cfg(test)]
#[path = "../tests/approve_tests.rs"]
mod tests;
