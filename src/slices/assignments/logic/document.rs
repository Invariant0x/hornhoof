use app_core::access::Principal;
use app_platform::documents::Change;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Task {
    id: String,
    goal_id: Option<String>,
    output: Option<Output>,
    title: String,
    detail: String,
    owner_ids: Vec<String>,
    status: String,
    priority: Option<String>,
    due_on: Option<String>,
    reason: Option<String>,
    handoff: Option<Mark>,
}
/// F76: the excluded assignee's task was handed to the orchestrator (see [`reconcile`]).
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

// Cancel only pending/blocked work without a result; reopen only to pending.
fn cancel_ok(was: Option<&str>, now: &str, has_result: bool) -> bool {
    !has_result
        && match now {
            "cancelled" => matches!(was, Some("pending" | "blocked" | "cancelled")),
            _ => was == Some("cancelled") && now == "pending",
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

fn same_outputs(a: &BTreeMap<&str, &Value>, b: &BTreeMap<&str, &Value>) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(id, x)| b.get(id).is_some_and(|y| core(x) == core(y)))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
        .max(1)
}

/// Who the task rules see: the crew member behind a crew principal, otherwise the account itself.
fn acting_id(actor: &Principal) -> &str {
    app_platform::documents::crew_actor(actor).unwrap_or(&actor.id)
}

/// The owners of a stored task, by task id.
fn owners(value: &Value) -> BTreeMap<&str, Vec<&str>> {
    value["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let ids = item["ownerIds"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .collect();
            Some((item["id"].as_str()?, ids))
        })
        .collect()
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
}

// Branches whose tasks are all done or cancelled, with at least one done.
fn closed(value: &Value) -> BTreeSet<&str> {
    let mut seen = BTreeMap::new();
    for item in value["items"].as_array().into_iter().flatten() {
        let (Some(goal), Some(status)) = (item["goalId"].as_str(), item["status"].as_str()) else {
            continue;
        };
        let row = seen.entry(goal).or_insert((false, true));
        row.0 |= status == "done";
        row.1 &= matches!(status, "done" | "cancelled");
    }
    seen.into_iter()
        .filter(|(_, (done, all))| *done && *all)
        .map(|(goal, _)| goal)
        .collect()
}

// A branch pays only when it becomes closed in this save, had a real
// pending->done transition, existed before, and holds no done task that was
// moved in from another branch (rebinding old results never pays).
fn earned(old: &Value, new: &Value) -> Vec<String> {
    let (was, had) = (states(old), closed(old));
    let homes: BTreeMap<&str, &str> = old["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| Some((item["id"].as_str()?, item["goalId"].as_str()?)))
        .collect();
    let known: BTreeSet<&str> = old["subgoals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|goal| goal["id"].as_str())
        .collect();
    let (mut fresh, mut moved) = (BTreeSet::new(), BTreeSet::new());
    for item in new["items"].as_array().into_iter().flatten() {
        let (Some(id), Some(goal)) = (item["id"].as_str(), item["goalId"].as_str()) else {
            continue;
        };
        if item["status"] != "done" {
            continue;
        }
        if was.get(id).copied() != Some("done") {
            fresh.insert(goal);
        } else if homes.get(id).copied() != Some(goal) {
            moved.insert(goal);
        }
    }
    closed(new)
        .into_iter()
        .filter(|goal| {
            fresh.contains(goal)
                && !moved.contains(goal)
                && !had.contains(goal)
                && known.contains(goal)
        })
        .map(str::to_owned)
        .collect()
}

const UNFINISHED: [&str; 3] = ["active", "pending", "blocked"];
/// Lower-case roles of the orchestrator (the same set the scheduler delegates to).
const ORCHESTRATOR_ROLES: &[&str] = &[
    "orchestrator",
    "first officer",
    "first-officer",
    "chief of staff",
    "coordinator",
    "старпом",
    "оркестратор",
    "координатор",
];
/// Recipient when the crew has no orchestrator.
const FALLBACK_ORCHESTRATOR: &str = "mira";

/// The orchestrator: the first member by id with an orchestrator role who is not excluded,
/// otherwise `mira`. Two such members are ambiguous; the smaller id wins.
pub(super) fn orchestrator(crew: &Value, excluded: &BTreeSet<String>) -> (String, String) {
    let mut found: Vec<(&str, &str)> = crew["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m.get("excluded").is_none_or(Value::is_null))
        .filter(|m| {
            m["role"]
                .as_str()
                .is_some_and(|r| ORCHESTRATOR_ROLES.contains(&r.trim().to_lowercase().as_str()))
        })
        .filter_map(|m| Some((m["id"].as_str()?, m["name"].as_str().unwrap_or_default())))
        .filter(|(id, _)| !excluded.contains(*id))
        .collect();
    found.sort_by_key(|(id, _)| *id);
    match found.first() {
        Some((id, name)) => ((*id).to_owned(), (*name).to_owned()),
        None => (FALLBACK_ORCHESTRATOR.to_owned(), String::new()),
    }
}

/// Hands every unfinished task of an excluded assignee to `to`: the excluded id leaves `ownerIds`,
/// co-assignees stay, `handoff` records who and when, and a task left without assignees becomes
/// `handed-off`. Output, history and detail are untouched. `None` when nothing changes, so a repeat is a no-op.
pub(super) fn reconcile(
    value: &Value,
    excluded: &BTreeSet<String>,
    to: &str,
    now: u64,
) -> Option<Value> {
    let mut next = value.clone();
    let mut changed = false;
    for task in next["items"].as_array_mut()?.iter_mut() {
        let unfinished = task["status"]
            .as_str()
            .is_some_and(|s| UNFINISHED.contains(&s));
        let before = task["handoff"]["from"].as_str().map(str::to_owned);
        let owners: Vec<String> = task["ownerIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| o.as_str().map(str::to_owned))
            .collect();
        let gone: Vec<&String> = owners
            .iter()
            .filter(|o| excluded.contains(*o) && before.as_deref() != Some(o.as_str()))
            .collect();
        let (true, Some(from)) = (unfinished, gone.first()) else {
            continue;
        };
        let Some(id) = task["id"].as_str().map(str::to_owned) else {
            continue;
        };
        let left: Vec<&String> = owners.iter().filter(|o| !gone.contains(o)).collect();
        task["handoff"] = serde_json::json!({
            "from": from,
            "to": to,
            "at": now,
            "letter": app_core::exclusion::handoff_id(from, &id),
        });
        if left.is_empty() {
            task["status"] = Value::from("handed-off");
        }
        task["ownerIds"] = Value::from(left.into_iter().cloned().collect::<Vec<_>>());
        changed = true;
    }
    changed.then_some(next)
}

fn brief(text: &str) -> String {
    // Secrets never travel in a handoff: long opaque tokens are masked, the text is cut short.
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| {
            let opaque = w.chars().count() >= 24
                && w.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.=+/".contains(c));
            if opaque {
                "…".to_owned()
            } else {
                w.to_owned()
            }
        })
        .collect();
    let joined = words.join(" ");
    let mut out: String = joined.chars().take(300).collect();
    if joined.chars().count() > 300 {
        out.push('…');
    }
    out
}

/// Handoffs still relevant on this board (task unfinished or waiting): the inbox dedupes by id, so
/// publishing all of them again after a restart is safe.
pub(super) fn pending(value: &Value) -> Vec<app_core::exclusion::Handoff> {
    value["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| {
            t["status"]
                .as_str()
                .is_some_and(|s| s == "handed-off" || UNFINISHED.contains(&s))
        })
        .filter_map(|t| {
            let mark = t.get("handoff").filter(|m| m.is_object())?;
            let remaining: Vec<String> = t["ownerIds"]
                .as_array()?
                .iter()
                .filter_map(|o| o.as_str().map(str::to_owned))
                .collect();
            let progress = match t["output"]["text"].as_str() {
                Some(text) => format!("Result so far: {}", brief(text)),
                None => "No result yet.".to_owned(),
            };
            Some(app_core::exclusion::Handoff {
                id: mark["letter"].as_str()?.to_owned(),
                task: t["id"].as_str()?.to_owned(),
                title: t["title"].as_str()?.to_owned(),
                from: mark["from"].as_str()?.to_owned(),
                to: mark["to"].as_str()?.to_owned(),
                remaining,
                progress,
            })
        })
        .collect()
}

pub(super) fn save(
    actor: &Principal,
    old: &Value,
    mut value: Value,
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
        return Err("Проверьте формат задач и подцелей");
    }
    let record: Record =
        serde_json::from_value(value.clone()).map_err(|_| "Проверьте список задач и подцелей")?;
    let previous = outputs(old);
    let results = outputs(&value);
    let statuses = states(old);
    let old_reasons: BTreeMap<&str, &str> = old["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| Some((item["id"].as_str()?, item["reason"].as_str().unwrap_or(""))))
        .collect();
    if !actor.owner && !same_outputs(&previous, &results) {
        return Err("Результат работы агента меняет владелец");
    }
    if !actor.owner {
        // Only the project owner removes a task. A member cancels (or reopens) only a task of their own.
        let kept: BTreeSet<&str> = value["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["id"].as_str())
            .collect();
        if statuses.keys().any(|id| !kept.contains(id)) {
            return Err("Задачу удаляет владелец проекта");
        }
        let mine = owners(old);
        let me = acting_id(actor);
        for item in value["items"].as_array().into_iter().flatten() {
            let (Some(id), Some(now)) = (item["id"].as_str(), item["status"].as_str()) else {
                continue;
            };
            let was = statuses.get(id).copied();
            if was.is_some()
                && (was == Some("cancelled")) != (now == "cancelled")
                && !mine.get(id).is_some_and(|ids| ids.contains(&me))
            {
                return Err("Отменить или вернуть можно только свою задачу");
            }
        }
    }
    if record.scope.trim().is_empty() || record.scope.len() > 640 {
        return Err("Не указан проект");
    }
    if !actor.owner {
        if old.get("scope") != value.get("scope") {
            return Err("Цель задаёт владелец");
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
            return Err("Подцели меняет владелец");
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
            return Err("Проверьте код, название и назначение подцели");
        }
    }
    if record.items.len() > 500 {
        return Err("Слишком много задач");
    }
    let mut ids = BTreeSet::new();
    let mut grants = vec![];
    for task in record.items {
        if task.goal_id.is_some_and(|id| !goals.contains(&id)) {
            return Err("Подцель для задачи не найдена");
        }
        if task.id.trim().is_empty()
            || task.id.len() > 100
            || !ids.insert(task.id.clone())
            || task.title.trim().is_empty()
            || task.title.chars().count() > 300
            || task.detail.chars().count() > 8000
            || task.owner_ids.len() > 100
            || task.reason.as_ref().is_some_and(|s| s.len() > 8000)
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
            return Err("Проверьте название, статус и исполнителей");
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
            return Err("Укажите причину ожидания");
        }
        if (task.status == "cancelled" || was == Some("cancelled"))
            && !cancel_ok(
                was,
                &task.status,
                previous.contains_key(task.id.as_str()) || results.contains_key(task.id.as_str()),
            )
        {
            return Err(
                "Отменить можно только ожидающую задачу без результата. Сначала верните отменённую задачу в очередь.",
            );
        }
        if let Some(raw) = results.get(task.id.as_str()) {
            let output = task.output.ok_or("Не указан результат работы")?;
            let changed = previous
                .get(task.id.as_str())
                .is_none_or(|p| core(p) != core(raw));
            if !raw.is_object()
                || output.text.trim().is_empty()
                || output.text.chars().count() > 20_000
                || output.agent_id.trim().is_empty()
                || output.agent_id.trim() != output.agent_id
                || output.agent_id.chars().count() > 100
                || output.agent_id.chars().any(char::is_control)
                || !(1..=8_640_000_000_000_000).contains(&output.at)
                || (changed && !task.owner_ids.contains(&output.agent_id))
            {
                return Err("Проверьте результат работы, автора и время");
            }
        }
        if task.status == "done" {
            // Moving or renaming a branch never changes a task's reward key.
            grants.push((format!("{}:{scope}:{}", scope.len(), task.id), 3));
        }
    }
    // Stable key per branch id under the board's original scope; the host dedupes forever.
    let milestones = earned(old, &value)
        .into_iter()
        .map(|goal| format!("{}:{scope}:goal:{goal}", scope.len()))
        .collect();
    // The time of a result is the server's: a new or replaced result is stamped now, an unchanged one keeps its time.
    let stamp = now_ms();
    if let Some(rows) = value["items"].as_array_mut() {
        for row in rows {
            let Some(id) = row["id"].as_str().map(str::to_owned) else {
                continue;
            };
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
    value["scope"] = Value::from(scope);
    Ok(Change {
        value,
        grants,
        milestones,
        ..Change::default()
    })
}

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
    fn gone(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| (*s).to_owned()).collect()
    }
    fn work(id: &str, status: &str, owners: &[&str]) -> Value {
        json!({"id":id,"title":"Report","detail":"d","ownerIds":owners,"status":status})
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
    fn handoff_keeps_coassignee_output_and_status() {
        let mut shared = work("t1", "active", &["qa-x", "qa-z"]);
        shared["output"] = json!({"text":"draft","agentId":"qa-z","at":5});
        let old = board(json!([shared]));
        let next = reconcile(&old, &gone(&["qa-x"]), "mira", 9).unwrap();
        let t = &next["items"][0];
        assert_eq!(t["ownerIds"], json!(["qa-z"]));
        assert_eq!(
            t["status"], "active",
            "a co-assignee remains: status is unchanged"
        );
        assert_eq!(t["output"], old["items"][0]["output"]);
        assert_eq!(
            t["handoff"],
            json!({"from":"qa-x","to":"mira","at":9,"letter":"handoff:qa-x:t1"})
        );
        // The document rule accepts the result for a non-owner (the orchestrator acts as crew).
        save(&user(false), &old, next).unwrap();
    }

    #[test]
    fn task_without_assignees_is_handed_off_and_a_repeat_is_a_noop() {
        let old = board(json!([
            work("t1", "blocked", &["qa-x"]),
            work("t2", "pending", &["qa-x", "qa-x"])
        ]));
        let next = reconcile(&old, &gone(&["qa-x"]), "mira", 9).unwrap();
        assert_eq!(next["items"][0]["status"], "handed-off");
        assert_eq!(next["items"][0]["ownerIds"], json!([]));
        assert_eq!(next["items"][1]["status"], "handed-off");
        save(&user(false), &old, next.clone()).unwrap();
        assert!(
            reconcile(&next, &gone(&["qa-x"]), "mira", 10).is_none(),
            "second exclusion changes nothing"
        );
        assert_eq!(pending(&next).len(), 2);
        assert_eq!(pending(&next)[0].id, "handoff:qa-x:t1");
    }

    #[test]
    fn finished_cancelled_and_unrelated_tasks_stay() {
        let old = board(json!([
            work("d", "done", &["qa-x"]),
            work("c", "cancelled", &["qa-x"]),
            work("o", "active", &["qa-y"]),
        ]));
        assert!(reconcile(&old, &gone(&["qa-x"]), "mira", 9).is_none());
        assert!(
            reconcile(&old, &gone(&[]), "mira", 9).is_none(),
            "nobody excluded: nothing to do"
        );
        assert!(pending(&old).is_empty());
    }

    #[test]
    fn a_handed_off_task_is_unfinished_for_goal_rewards() {
        let mut old = project();
        old["items"][0]["status"] = json!("handed-off");
        old["items"][0]["handoff"] =
            json!({"from":"x","to":"mira","at":1,"letter":"handoff:x:first"});
        let mut other = task();
        other["id"] = json!("second");
        other["goalId"] = json!("launch");
        other["status"] = json!("done");
        old["items"].as_array_mut().unwrap().push(other);
        assert!(
            closed(&old).is_empty(),
            "a branch with a handed-off task is not closed"
        );
        assert!(
            save(&user(true), &Value::Null, old)
                .unwrap()
                .milestones
                .is_empty()
        );
    }

    #[test]
    fn orchestrator_is_the_first_active_one_or_mira() {
        let crew = json!({"members":[
            {"id":"z-lead","name":"Z","role":"Orchestrator"},
            {"id":"b-lead","name":"B","role":"старпом"},
            {"id":"a-lead","name":"A","role":"coordinator","excluded":{"at":1,"by":"owner"}},
            {"id":"w","name":"W","role":"tester"},
        ]});
        assert_eq!(
            orchestrator(&crew, &gone(&[])).0,
            "b-lead",
            "two candidates: the smaller id"
        );
        assert_eq!(orchestrator(&crew, &gone(&["b-lead"])).0, "z-lead");
        assert_eq!(orchestrator(&crew, &gone(&["b-lead", "z-lead"])).0, "mira");
        assert_eq!(orchestrator(&json!({}), &gone(&[])).0, "mira");
    }

    #[test]
    fn progress_is_short_and_masks_secrets() {
        let mut t = work("t1", "handed-off", &[]);
        t["handoff"] = json!({"from":"qa-x","to":"mira","at":1,"letter":"handoff:qa-x:t1"});
        t["output"] = json!({"text":"done step one sk-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 ok","agentId":"qa-x","at":2});
        let p = &pending(&board(json!([t])))[0];
        assert!(
            p.progress.contains("done step one") && !p.progress.contains("sk-ABCDEF"),
            "{}",
            p.progress
        );
    }

    #[test]
    fn contract_task_with_every_stored_field_is_accepted() {
        // The same fields as `assignments/contract.test.ts` (typed by `WorkItem` in workspace/contract.ts).
        let stored = json!({
            "id":"t1","goalId":"g1","title":"Report","detail":"Chapter two","ownerIds":["a","b"],
            "status":"blocked","dueOn":"2026-12-31","priority":"high","reason":"Waiting for access",
            "output":{"text":"Draft","agentId":"a","at":1700000000001u64}
        });
        let board = json!({"scope":"site","items":[stored.clone()],"subgoals":[{"id":"g1","title":"Launch","reason":"Why"}]});
        let saved = save(&user(true), &Value::Null, board).unwrap().value;
        // F07: the server stamps the time of a new result itself; every other field is stored as sent.
        let mut expected = stored.clone();
        let stamped = saved["items"][0]["output"]["at"].as_u64().unwrap();
        assert_ne!(stamped, 1700000000001u64);
        expected["output"]["at"] = json!(stamped);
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
    fn finished_branch_earns_one_stable_milestone() {
        let owner = user(true);
        let mut done = project();
        done["items"][0]["status"] = json!("done");
        let first = save(&owner, &project(), done.clone()).unwrap();
        assert_eq!(first.milestones, vec!["4:site:goal:launch".to_string()]);
        assert_eq!(first.grants, vec![("4:site:first".to_string(), 3)]);
        let again = save(&owner, &done, done.clone()).unwrap();
        assert!(again.milestones.is_empty());
    }

    #[test]
    fn rebinding_or_cancelling_does_not_earn_milestones() {
        let owner = user(true);
        let mut done = project();
        done["items"][0]["status"] = json!("done");
        let mut fake = done.clone();
        fake["subgoals"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"fake","title":"Fake","reason":"Same work"}));
        let staged = save(&owner, &done, fake.clone()).unwrap();
        assert!(staged.milestones.is_empty());
        fake["items"][0]["goalId"] = json!("fake");
        let moved = save(&owner, &staged.value, fake).unwrap();
        assert!(moved.milestones.is_empty());
        let mut cancelled = project();
        cancelled["items"][0]["status"] = json!("cancelled");
        let skipped = save(&owner, &project(), cancelled).unwrap();
        assert!(skipped.milestones.is_empty());
    }

    #[test]
    fn milestone_waits_for_every_task_in_the_branch() {
        let mut old = project();
        let mut extra = task();
        extra["id"] = json!("second");
        extra["goalId"] = json!("launch");
        old["items"].as_array_mut().unwrap().push(extra);
        let mut half = old.clone();
        half["items"][0]["status"] = json!("done");
        let one = save(&user(false), &old, half.clone()).unwrap();
        assert!(one.milestones.is_empty());
        assert_eq!(one.grants.len(), 1);
        let mut all = half.clone();
        all["items"][1]["status"] = json!("done");
        let two = save(&user(false), &half, all).unwrap();
        assert_eq!(two.milestones, vec!["4:site:goal:launch".to_string()]);
        assert_eq!(two.grants.len(), 2);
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
        task["items"][0]["output"]["text"] = json!("ю".repeat(20_000));
        let owner = user(true);
        assert!(save(&owner, &project(), task.clone()).is_ok());
        for (field, bad) in [
            ("text", json!("ю".repeat(20_001))),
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
        let actor = user(true);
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
                Some("Укажите причину ожидания"),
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
    fn only_the_owner_removes_a_task_and_a_member_cancels_only_their_own() {
        let me = member("anna");
        let board = owned("anna", "pending");
        // Deleting any task: the owner only (even a task without a result).
        let mut without = board.clone();
        without["items"].as_array_mut().unwrap().remove(1);
        assert_eq!(
            save(&me, &board, without.clone()).err(),
            Some("Задачу удаляет владелец проекта")
        );
        assert!(save(&user(true), &board, without).is_ok());
        // Cancelling: own task yes, someone else's no.
        let mut cancel_mine = board.clone();
        cancel_mine["items"][0]["status"] = json!("cancelled");
        assert!(save(&me, &board, cancel_mine.clone()).is_ok());
        let mut cancel_other = board.clone();
        cancel_other["items"][1]["status"] = json!("cancelled");
        assert_eq!(
            save(&me, &board, cancel_other.clone()).err(),
            Some("Отменить или вернуть можно только свою задачу")
        );
        assert!(save(&user(true), &board, cancel_other.clone()).is_ok());
        // Returning a cancelled task to the queue follows the same rule.
        let mut back = cancel_other.clone();
        back["items"][1]["status"] = json!("pending");
        assert!(save(&me, &cancel_other, back.clone()).is_err());
        assert!(save(&user(true), &cancel_other, back).is_ok());
        let mut back_mine = cancel_mine.clone();
        back_mine["items"][0]["status"] = json!("pending");
        assert!(save(&me, &cancel_mine, back_mine).is_ok());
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
        assert_eq!(second.milestones, first.milestones);
    }
}
