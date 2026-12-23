//! F54: what is due on the board and what a finished turn does to it. The letter's number is made of
//! what the board stores, so the same question after a restart names the same letter, and a report
//! about an older letter changes nothing. Who carries the letters (`shared/task-turns`) decides nothing.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const GONE: &str = "Ход по задаче не удался: письмо снято после трёх неудач или убрано из входящих";

fn rows<'a>(record: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    record[key].as_array().into_iter().flatten()
}

fn over(task: &Value) -> u64 {
    task["output"]["at"].as_u64().unwrap_or(0)
}

fn tries(task: &Value) -> u64 {
    task["tries"].as_u64().unwrap_or(0)
}

/// How many times the reviewer gave the result back.
fn returns(task: &Value) -> u64 {
    task["returns"].as_u64().unwrap_or(0)
}

const RETURNED: &str = "Проверяющий вернул работу три раза";
const REFUSED: &str = "Ответ агента не принят";
/// Why a task's copy was not prepared (`path_of`), in the owner's words.
const NO_COPY: [(&str, &str); 4] = [
    ("copy_key", "Ключ не подходит к репозиторию"),
    ("copy_not_found", "Репозиторий не найден"),
    ("copy_branch", "Такой ветки нет"),
    ("copy_silent", "Репозиторий не отвечает"),
];
/// Any other reason a task's turn did not start.
const UNREADY: &str = "Рабочая копия задачи недоступна";

fn open(task: &Value) -> bool {
    matches!(task["status"].as_str(), Some("active" | "pending"))
}

/// The number of the letter of one turn (`work`, `back`, `review`, `stop`) over the result of time
/// `over`, short enough for the mailbox.
fn letter_id(task: &str, turn: &str, over: u64, tries: u64) -> String {
    let digest = Sha256::digest(format!("{task}\n{turn}\n{over}\n{tries}"));
    let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("wk-{hex}")
}

fn aboard<'a>(crew: &'a Value, id: &str, excluded: &BTreeSet<String>) -> Option<&'a Value> {
    rows(crew, "members")
        .find(|m| m["id"] == id && m["kind"] == "agent" && m["subscriptionId"].is_string())
        .filter(|_| !excluded.contains(id))
}

/// An agent aboard with a subscription, assigned to the task.
fn worker_is(task: &Value, id: &str, crew: &Value, excluded: &BTreeSet<String>) -> bool {
    let assigned = task["ownerIds"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|owner| owner == id));
    assigned && aboard(crew, id, excluded).is_some()
}

/// The provider and the chosen model of a member, as a reviewer is picked by them; the verdict itself
/// is checked against what really ran.
fn model<'a>(crew: &'a Value, member: &'a Value) -> Option<(&'a str, &'a str)> {
    let provider =
        rows(crew, "subscriptions").find(|s| s["id"] == member["subscriptionId"])?["provider"]
            .as_str()?;
    let model = member["model"].as_str().map(str::trim).unwrap_or_default();
    Some((provider, if model.is_empty() { "default" } else { model }))
}

/// Who reviews the result of `author`: an agent aboard, not assigned to the task, on another model.
fn reviewer<'a>(
    task: &Value,
    author: &str,
    crew: &'a Value,
    excluded: &BTreeSet<String>,
) -> Option<&'a str> {
    let theirs = model(crew, aboard(crew, author, excluded)?)?;
    rows(crew, "members")
        .filter_map(|m| m["id"].as_str())
        .find(|id| {
            *id != author
                && !rows(task, "ownerIds").any(|owner| owner == id)
                && aboard(crew, id, excluded)
                    .and_then(|m| model(crew, m))
                    .is_some_and(|m| m != theirs)
        })
}

/// Who decides on an approved result, when it is an agent: the head of the task's department, or with no
/// head the first officer. A head who is a person answers on the task's card, and nobody stands in.
/// `departments` and `officer` are put beside the crew's members by the caller.
fn boss<'a>(task: &Value, crew: &'a Value, excluded: &BTreeSet<String>) -> Option<&'a str> {
    let lead = rows(crew, "departments")
        .find(|d| d["id"] == task["repository"]["departmentId"])
        .and_then(|d| d["leadId"].as_str());
    if lead.is_some_and(|id| rows(crew, "members").any(|m| m["id"] == id && m["kind"] == "human")) {
        return None;
    }
    lead.filter(|id| aboard(crew, id, excluded).is_some())
        .or_else(|| crew["officer"].as_str())
        .filter(|id| aboard(crew, id, excluded).is_some())
}

/// The letter that asks the one who decides, while the approved commit has no decision.
fn decide_letter(task: &Value, crew: &Value, excluded: &BTreeSet<String>) -> Option<Value> {
    let review = &task["review"];
    let head = review["packet"]["commit"].as_str()?;
    if review["status"] != "approved"
        || review["version"]["at"] != task["output"]["at"]
        || task["decision"]["head"] == head
    {
        return None;
    }
    let agent = boss(task, crew, excluded)?;
    let id = task["id"].as_str()?;
    let part = |name: &str| task[name].as_str().unwrap_or_default();
    let text = format!(
        "You decide what happens to a reviewed result of a development task, by the rules of the project.\nTask: {}\nDetails: {}\nCommit: {head}\nResult:\n{}\nReviewer's notes: {}\nAnswer with JSON: {{\"decision\": \"merge\" or \"keep\" (leave the branch) or \"return\", \"notes\": what to fix (required for return)}}.",
        part("title"),
        part("detail"),
        task["output"]["text"].as_str().unwrap_or_default(),
        review["notes"].as_str().unwrap_or_default(),
    );
    let turn = format!("decide\n{head}\n{agent}\n{}", returns(task));
    Some(json!({
        "taskId": id,
        "agent": agent,
        "id": letter_id(id, &turn, over(task), tries(task)),
        "text": text,
        "send": "free",
        "taken": true,
    }))
}

/// The reviewer's letter, while the stored result waits for a verdict.
fn review_letter(task: &Value, crew: &Value, excluded: &BTreeSet<String>) -> Option<Value> {
    let review = &task["review"];
    let agent = review["reviewerId"].as_str()?;
    let result = task["output"]["text"].as_str()?;
    if !task["repository"].is_object()
        || !matches!(review["status"].as_str(), Some("assigned" | "reviewing"))
        || aboard(crew, agent, excluded).is_none()
    {
        return None;
    }
    let id = task["id"].as_str()?;
    let part = |name: &str| task[name].as_str().unwrap_or_default();
    // One who both reviews and decides answers both in one turn.
    let also = if boss(task, crew, excluded) == Some(agent) {
        " You also decide what happens to it: when you approve, add \"decision\": \"merge\" or \"keep\" (leave the branch)."
    } else {
        ""
    };
    let text = format!(
        "You are the independent reviewer of a development task. You did not write this result; judge it only by the task and its readiness criteria.\nTask: {}\nDetails: {}\nReadiness criteria: {}\nResult:\n{result}\nAnswer with JSON: {{\"verdict\": \"approved\" or \"changes\", \"notes\": what to fix (required for changes)}}.{also}",
        part("title"),
        part("detail"),
        part("acceptanceCriteria"),
    );
    // The mailbox keeps a letter it has answered, and `output.at` stands while the words are the
    // same: each commit and each return ask anew.
    let commit = task["handIn"]["commit"].as_str().unwrap_or_default();
    let turn = format!("review\n{agent}\n{commit}\n{}", returns(task));
    Some(json!({
        "taskId": id,
        "agent": agent,
        "id": letter_id(id, &turn, over(task), tries(task)),
        "text": text,
        "send": "free",
        "turn": "review",
        // A review never changes how the task stands when it is taken up.
        "taken": true,
    }))
}

/// The letter of a task's work names the other assignees who can work: it may lie with one of them.
fn with_others(
    mut letter: Value,
    task: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
) -> Value {
    let others: Vec<&Value> = rows(task, "ownerIds")
        .filter(|id| **id != letter["agent"])
        .filter(|id| {
            id.as_str()
                .is_some_and(|id| worker_is(task, id, crew, excluded))
        })
        .collect();
    if !others.is_empty() {
        letter["also"] = json!(others);
    }
    letter
}

/// The first assignee who can work.
fn worker<'a>(task: &'a Value, crew: &Value, excluded: &BTreeSet<String>) -> Option<&'a str> {
    task["ownerIds"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .find(|id| worker_is(task, id, crew, excluded))
}

fn letter_text(board: &Value, task: &Value, remark: Option<&str>) -> String {
    let subgoal = rows(board, "subgoals").find(|g| g["id"] == task["goalId"]);
    let mut facts = Map::new();
    for (name, value) in [
        ("goal", Some(&board["goal"])),
        ("subgoal", subgoal.map(|g| &g["title"])),
        ("reason", subgoal.map(|g| &g["reason"])),
        ("task", Some(&task["title"])),
        ("detail", Some(&task["detail"])),
        ("dueOn", Some(&task["dueOn"])),
        ("difficulty", Some(&task["difficulty"])),
        ("acceptanceCriteria", Some(&task["acceptanceCriteria"])),
    ] {
        if let Some(value) = value.filter(|v| !v.is_null()) {
            facts.insert(name.into(), value.clone());
        }
    }
    // With `code` and no department's repository the pushed branch is the result: nobody else sends it.
    let pushes = task["code"] == true && !task["repository"].is_object();
    let ask = if pushes {
        "Do the task in your copy of the project's repository, on the branch checked out there. Use only the provided context and that repository. If data is missing say exactly what is missing. Never claim an action you did not perform, and never move funds or place a trade."
    } else {
        "Produce the requested work as a written deliverable. Use only the provided context. If data is missing say exactly what is missing. Never claim to have performed an external action, moved funds or placed a trade."
    };
    let mut text = format!("{ask}\n{}", Value::Object(facts));
    // What is not committed is not handed in: only a development task has a copy to commit in.
    if task["repository"].is_object() {
        text.push_str("\nCommit your work before you end the turn.");
    } else if pushes {
        text.push_str(
            "\nCommit your work and push your branch (git push origin HEAD) before you end the turn, then report what you did.",
        );
    }
    if let (Some(remark), Some(result)) = (remark, task["output"]["text"].as_str()) {
        text.push_str(&format!(
            "\nYour previous result:\n{result}\nIt is returned to you with this remark, redo it:\n{remark}"
        ));
    }
    text
}

fn work_letter(board: &Value, task: &Value, agent: &str, remark: Option<&str>) -> Value {
    let id = task["id"].as_str().unwrap_or_default();
    let review = &task["review"];
    // Given back by the reviewer or by the one who decides: the same result once more, with what to fix.
    let decided = &task["decision"];
    let notes = if review["status"] == "changes" && review["version"]["at"] == task["output"]["at"]
    {
        review["notes"].as_str()
    } else if decided["value"] == "return" && decided["head"] == review["packet"]["commit"] {
        decided["notes"].as_str()
    } else {
        None
    };
    let back = notes.is_some();
    let remark = remark.or(notes);
    let turn = if back {
        format!("back\n{}", returns(task))
    } else {
        "work".to_owned()
    };
    json!({
        "taskId": id,
        "agent": agent,
        "id": letter_id(id, &turn, over(task), tries(task)),
        "text": letter_text(board, task, remark),
        // A task with a result is run again only when it is given back, or by the owner's button.
        "send": if back || task["output"].is_null() { "free" } else { "never" },
        "turn": "work",
        "taken": task["status"] == "active",
    })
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

/// F76: the letter about a task handed over because its assignee was excluded. The id comes from the
/// mark on the board, so a tick or a restart puts none twice. A mark written `handoff:…` belongs to a
/// letter an earlier release has already delivered.
fn handoff_letter(task: &Value, crew: &Value) -> Option<Value> {
    let mark = &task["handoff"];
    let letter = mark["letter"].as_str()?;
    if !letter.starts_with("handoff-")
        || matches!(task["status"].as_str(), Some("done" | "cancelled"))
    {
        return None;
    }
    let (id, title) = (task["id"].as_str()?, task["title"].as_str()?);
    let name = |who: &str| {
        rows(crew, "members")
            .find(|m| m["id"] == who)
            .and_then(|m| m["name"].as_str())
            .unwrap_or(who)
            .to_owned()
    };
    let from = name(mark["from"].as_str()?);
    let mut left: Vec<String> = rows(task, "ownerIds")
        .filter_map(|o| o.as_str().map(name))
        .collect();
    if left.is_empty() {
        left.push("-".to_owned());
    }
    let left = left.join(", ");
    let progress = match task["output"]["text"].as_str() {
        Some(text) => format!("Result so far: {}", brief(text)),
        None => "No result yet.".to_owned(),
    };
    let locale = crew["locale"].as_str().unwrap_or("en");
    let text = if locale.starts_with("ru") {
        format!(
            "Задача передана вам: «{title}» ({id}). Исполнитель {from} исключён из экипажа. Остались исполнители: {left}. Ход работы: {progress}\nПереназначьте задачу; уже выполненные шаги заново не запускайте."
        )
    } else if locale.starts_with("pt") {
        format!(
            "Tarefa entregue a você: «{title}» ({id}). O responsável {from} foi excluído da tripulação. Responsáveis restantes: {left}. Andamento: {progress}\nReatribua a tarefa; não repita as etapas já concluídas."
        )
    } else {
        format!(
            "Task handed to you: \"{title}\" ({id}). Assignee {from} was excluded from the crew. Remaining assignees: {left}. Progress: {progress}\nReassign the task; do not rerun steps that are already done."
        )
    };
    Some(json!({
        "agent": mark["to"].as_str()?,
        "id": letter_id(id, letter, 0, 0),
        "text": text,
        "send": "now",
    }))
}

/// Who of the crew can take a task.
pub(super) fn team<'a>(crew: &'a Value, excluded: &BTreeSet<String>) -> Vec<&'a Value> {
    rows(crew, "members")
        .filter(|m| {
            m["id"]
                .as_str()
                .is_some_and(|id| aboard(crew, id, excluded).is_some())
        })
        .collect()
}

/// F07: what the first officer is asked about the board itself. Its number follows why he is asked and how many
/// tasks there are, not the words: his answer is read though the board moved on, and tasks once added are not
/// added again.
pub(super) fn board_letter(board: &Value, officer: &str, team: &[&Value]) -> Option<Value> {
    let (reason, text) = super::officer_board::letter(board, team)?;
    let tasks = rows(board, "items").count() as u64;
    Some(json!({
        "agent": officer,
        "id": letter_id("", &reason, tasks, 0),
        "text": text,
        "send": "free",
        "board": true,
    }))
}

/// The letters of the board as it stands, in its order: the work of each open task, one to the
/// officer about each task that stopped after its turns failed, and one about each task handed over.
pub(super) fn due(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    officer: Option<&str>,
) -> Vec<Value> {
    let mut letters = Vec::new();
    for task in rows(board, "items") {
        let Some(id) = task["id"].as_str() else {
            continue;
        };
        letters.extend(handoff_letter(task, crew));
        let stop = task["reason"].as_str().filter(|why| {
            [GONE, RETURNED, UNREADY].contains(why)
                || why.starts_with(REFUSED)
                || NO_COPY.iter().any(|(_, words)| words == why)
        });
        if open(task) {
            let asked =
                review_letter(task, crew, excluded).or_else(|| decide_letter(task, crew, excluded));
            if let Some(letter) = asked {
                letters.push(letter);
            } else if let Some(agent) = worker(task, crew, excluded) {
                let letter = work_letter(board, task, agent, None);
                letters.push(with_others(letter, task, crew, excluded));
            }
        } else if let (Some(officer), Some(why), true) =
            (officer, stop, task["status"] == "blocked")
        {
            let count = tries(task) + 100 * returns(task);
            letters.push(json!({
                "agent": officer,
                "id": format!("{}-stop", letter_id(id, "stop", over(task), count)),
                "text": format!("Задача «{}» ({id}) ждёт. {why}.", task["title"].as_str().unwrap_or_default()),
                "send": "now",
            }));
        }
    }
    letters.extend(
        officer
            .filter(|id| aboard(crew, id, excluded).is_some())
            .and_then(|officer| board_letter(board, officer, &team(crew, excluded))),
    );
    letters
}

/// The letters of the tasks held by hand or cancelled: what of them still waits in a box is taken off.
pub(super) fn held(board: &Value, crew: &Value, excluded: &BTreeSet<String>) -> Vec<Value> {
    rows(board, "items")
        .filter(|task| matches!(task["status"].as_str(), Some("blocked" | "cancelled")))
        .flat_map(|task| {
            rows(task, "ownerIds")
                .filter_map(Value::as_str)
                .filter(|id| worker_is(task, id, crew, excluded))
                .map(|agent| work_letter(board, task, agent, None))
                .chain(review_letter(task, crew, excluded))
                .chain(decide_letter(task, crew, excluded))
        })
        .map(|letter| json!({ "agent": letter["agent"], "id": letter["id"] }))
        .collect()
}

/// The letter the owner's button puts for a task and one of its agents, with the remark when the
/// result is given back.
pub(super) fn wanted(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    task: &str,
    agent: &str,
    remark: Option<&str>,
) -> Option<Value> {
    let row = rows(board, "items")
        .find(|row| row["id"] == task)
        .filter(|row| open(row))?;
    if let Some(letter) = review_letter(row, crew, excluded).filter(|l| l["agent"] == agent) {
        return Some(letter);
    }
    worker_is(row, agent, crew, excluded).then(|| {
        let letter = work_letter(board, row, agent, remark);
        with_others(letter, row, crew, excluded)
    })
}

/// What became of a letter.
#[derive(Debug, Clone, Copy)]
pub(super) enum End<'a> {
    /// It waits in the mailbox: the task is taken up.
    Started,
    /// The reply, and how the work was handed into the task's branch.
    Answered(&'a str, Option<&'a Value>),
    /// The mailbox gave it up: three turns failed, or the owner took it out.
    Gone,
    /// The turn did not start, and why in the owner's words.
    NoCopy(&'a str),
}

/// The owner's words for a code of why a task's turn did not start.
pub(super) fn no_copy(code: &str) -> &'static str {
    NO_COPY
        .iter()
        .find(|(c, _)| *c == code)
        .map_or(UNREADY, |(_, w)| *w)
}

/// The verdict names the stored result.
fn stamp_version(row: &mut Value, reviewer: &str) -> Option<()> {
    let hash = super::super::document::result_hash(row["output"]["text"].as_str()?);
    row["review"] = json!({
        "reviewerId": reviewer,
        "status": "approved",
        "version": {"at": over(row), "resultHash": hash},
    });
    Some(())
}

/// The JSON of a reply, which may wrap it in words, and its `notes`.
fn answer_in(reply: &str) -> Option<(Value, String)> {
    let json = reply.get(reply.find('{')?..=reply.rfind('}')?)?;
    let value: Value = serde_json::from_str(json).ok()?;
    let notes = value["notes"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    Some((value, notes))
}

/// `merge` or `keep`, when the reply says one.
fn decision(value: &Value) -> Option<&str> {
    value["decision"]
        .as_str()
        .filter(|d| matches!(*d, "merge" | "keep"))
}

/// The result goes back to its author with what to fix; the third time the task waits instead.
fn give_back(row: &mut Value, notes: String) {
    row["review"]["status"] = json!("changes");
    row["review"]["notes"] = json!(notes);
    count_return(row);
}

/// The reviewer's returns and those of the one who decides are counted together.
fn count_return(row: &mut Value) {
    row["returns"] = json!(returns(row) + 1);
    if returns(row) >= 3 {
        row["status"] = json!("blocked");
        row["reason"] = json!(RETURNED);
    }
}

/// A turn that gave nothing: after `limit` of them the task waits.
fn failed(row: &mut Value, limit: u64) {
    row["tries"] = json!(tries(row) + 1);
    if tries(row) >= limit {
        row["status"] = json!("blocked");
        row["reason"] = json!(GONE);
    }
}

/// A copy that was not prepared is a failed turn. Every third one stops the task with why: put back by the
/// owner, it has three tries again.
fn not_copied(row: &mut Value, why: &str) {
    row["tries"] = json!(tries(row) + 1);
    if tries(row).is_multiple_of(3) {
        row["status"] = json!("blocked");
        row["reason"] = json!(why);
    }
}

/// The board could not take what the answered turn gave, and `why`: a turn that gave nothing. With
/// `hopeless` another turn would be refused the same way, so none is asked for.
pub(super) fn refused(board: &Value, task: &str, why: &str, hopeless: bool) -> Option<Value> {
    let mut next = board.clone();
    let row = next["items"]
        .as_array_mut()?
        .iter_mut()
        .find(|row| row["id"] == task)
        .filter(|row| open(row))?;
    failed(row, if hopeless { 0 } else { 3 });
    if row["status"] == "blocked" {
        row["reason"] = json!(format!("{REFUSED}: {why}"));
    }
    Some(next)
}

/// The board after `end` of the letter `id`; `None` when the task has moved on since that letter.
#[allow(clippy::too_many_arguments)]
pub(super) fn turn(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    task: &str,
    agent: &str,
    id: &str,
    end: End<'_>,
    now: u64,
) -> Option<Value> {
    let mut next = board.clone();
    let row = next["items"]
        .as_array_mut()?
        .iter_mut()
        .find(|row| row["id"] == task)
        .filter(|row| open(row))?;
    let is = |letter: Option<Value>| letter.is_some_and(|l| l["id"] == id && l["agent"] == agent);
    if is(review_letter(row, crew, excluded)) {
        match end {
            End::Started => return None,
            // The mailbox has already tried three times.
            End::Gone => failed(row, 0),
            End::NoCopy(why) => not_copied(row, why),
            End::Answered(text, _) => match answer_in(text) {
                Some((said, notes)) if said["verdict"] == "changes" && !notes.is_empty() => {
                    stamp_version(row, agent)?;
                    give_back(row, notes);
                }
                Some((said, notes)) if said["verdict"] == "approved" => {
                    stamp_version(row, agent)?;
                    row["review"]["notes"] = json!(notes);
                    let both = boss(row, crew, excluded) == Some(agent);
                    if let Some(value) = decision(&said).filter(|_| both) {
                        row["decision"] = json!({"value": value, "by": agent});
                    }
                }
                _ => failed(row, 3),
            },
        }
        return Some(next);
    }
    if is(decide_letter(row, crew, excluded)) {
        match end {
            End::Started => return None,
            End::Gone => failed(row, 0),
            End::NoCopy(why) => not_copied(row, why),
            End::Answered(text, _) => match answer_in(text) {
                Some((said, _)) if decision(&said).is_some() => {
                    let head = row["review"]["packet"]["commit"].clone();
                    row["decision"] = json!({"value": said["decision"], "by": agent, "head": head});
                }
                Some((said, notes)) if said["decision"] == "return" && !notes.is_empty() => {
                    let head = row["review"]["packet"]["commit"].clone();
                    row["decision"] =
                        json!({"value": "return", "by": agent, "head": head, "notes": notes});
                    count_return(row);
                }
                _ => failed(row, 3),
            },
        }
        return Some(next);
    }
    let theirs = rows(row, "ownerIds").any(|owner| owner == agent);
    if !theirs || work_letter(board, row, agent, None)["id"] != id {
        return None;
    }
    match end {
        End::Started if row["status"] == "pending" => row["status"] = json!("active"),
        End::Started => return None,
        End::Answered(text, hand_in) => {
            row["status"] = json!("active");
            row["output"] = json!({ "agentId": agent, "text": text, "at": now });
            row.as_object_mut()?.remove("handIn");
            if let Some(hand_in) = hand_in {
                row["handIn"] = hand_in.clone();
            }
            // Given back, or committed anew: the same reviewer looks again, though the words are the same.
            let head = &row["review"]["packet"]["commit"];
            let moved = head.is_string()
                && row["handIn"]["commit"].is_string()
                && row["handIn"]["commit"] != *head;
            if row["review"]["status"] == "changes" || row["decision"]["value"] == "return" || moved
            {
                row["review"] =
                    json!({"reviewerId": row["review"]["reviewerId"], "status": "assigned"});
                row.as_object_mut()?.remove("decision");
            }
            // A finished development result goes to a reviewer; the one already named stays. With no new
            // commit there is nothing to look at.
            if row["repository"].is_object()
                && row["handIn"]["outcome"] != "unchanged"
                && row["review"].is_null()
                && let Some(reviewer) = reviewer(row, agent, crew, excluded)
            {
                row["review"] = json!({"reviewerId": reviewer, "status": "assigned"});
            }
        }
        // The mailbox has already tried three times.
        End::Gone => failed(row, 0),
        End::NoCopy(why) => not_copied(row, why),
    }
    Some(next)
}

/// The commit that was to be merged could not be: a return with what was wrong. Told again it changes
/// nothing, for by then the decision is no longer to merge.
pub(super) fn not_merged(board: &Value, task: &str, head: &str, notes: &str) -> Option<Value> {
    let mut next = board.clone();
    let row = next["items"]
        .as_array_mut()?
        .iter_mut()
        .find(|row| row["id"] == task)
        .filter(|row| {
            open(row) && row["decision"]["value"] == "merge" && row["decision"]["head"] == head
        })?;
    row["decision"] = json!({"value": "return", "by": "ship", "head": head, "notes": notes});
    count_return(row);
    Some(next)
}

/// The owner's answer on the card about the approved commit `head`.
pub(super) fn answered_on_card(
    board: &Value,
    task: &str,
    value: &str,
    head: &str,
) -> Option<Value> {
    let mut next = board.clone();
    let row = next["items"]
        .as_array_mut()?
        .iter_mut()
        .find(|row| row["id"] == task)
        .filter(|row| {
            open(row)
                && row["review"]["status"] == "approved"
                && row["review"]["packet"]["commit"] == head
        })?;
    row["decision"] = json!({"value": value, "by": "owner", "head": head});
    Some(next)
}

#[cfg(test)]
#[path = "../tests/turns_tests.rs"]
mod tests;
