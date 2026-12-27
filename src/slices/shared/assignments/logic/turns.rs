//! F54: what is due on the board and what a finished turn does to it. The letter's number is made of
//! what the board stores, so the same question after a restart names the same letter, and a report
//! about an older letter changes nothing. Who carries the letters (`shared/task-turns`) decides nothing.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const GONE: &str = "The turn on the task failed: the letter was taken off after three failures or removed from the inbox";

fn rows<'a>(record: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    record[key].as_array().into_iter().flatten()
}

fn over(task: &Value) -> u64 {
    task["output"]["at"].as_u64().unwrap_or(0)
}

fn tries(task: &Value) -> u64 {
    task["tries"].as_u64().unwrap_or(0)
}

/// F102: how many times the agent asked somebody else for a part.
fn helped(task: &Value) -> u64 {
    task["helped"].as_u64().unwrap_or(0)
}

/// How many times the result was given back.
fn returns(task: &Value) -> u64 {
    task["returns"].as_u64().unwrap_or(0)
}

const DONE_FOR_YOU: &str = "What you asked for is done: go on.";
const REFUSED: &str = "The agent's answer was not accepted";
/// To the agent whose push of the own repository's base came after another's: said as git says it.
const BASE_MOVED: &str = "Another task was merged into main before your push, so main did not take it; your task's branch is kept. Run `git fetch origin`, then `git checkout main && git merge origin/main`, and `git push origin main`, and return to your task with `git checkout task-";
/// To the agent whose branch in the own repository holds commits that theirs does not continue.
const BRANCH_MOVED: &str = "The ship's branch of your task holds commits that yours do not continue, so yours were not taken; your copy keeps them. If you rewrote your own commits, run `git fetch origin` and `git push --force-with-lease origin HEAD`. If a colleague pushed there, run `git pull --no-rebase origin task-";
const UNKEPT: &str = "The result was not written to the repository";
pub(super) const LEFT: &str = "The computer of the agent was disconnected";
/// Why a task's copy was not prepared (`path_of`), in words for the card.
const NO_COPY: [(&str, &str); 6] = [
    (
        "invalid_url",
        "The repository address is not an https address",
    ),
    ("copy_key", "The key does not fit the repository"),
    ("copy_not_found", "Repository not found"),
    ("copy_branch", "There is no such branch"),
    ("copy_silent", "The repository does not answer"),
    ("too_large", "The ship's repository is over 256 MB"),
];
/// Any other reason a task's turn did not start.
const UNREADY: &str = "The task's working copy is unavailable";
/// How the reasons above began on boards stored before the server spoke English only.
#[rustfmt::skip]
const OLD: [&str; 18] = [
    "Ход по задаче не удался", "Ответ агента не принят", "Результат не записан в репозиторий",
    "Ключ не подходит к репозиторию", "Репозиторий не найден", "Такой ветки нет", "Репозиторий не отвечает",
    "Репозиторий корабля больше", "Рабочая копия задачи недоступна",
    "O turno da tarefa falhou", "A resposta do agente não foi aceita", "O resultado não foi gravado",
    "A chave não abre o repositório", "Repositório não encontrado", "Esse ramo não existe",
    "O repositório não responde", "O repositório da nave passa", "A cópia de trabalho da tarefa",
];

/// Whether `why` says that the task's copy cannot be had.
fn for_want_of_copy(why: &str) -> bool {
    NO_COPY
        .iter()
        .map(|(_, words)| *words)
        .chain([UNREADY])
        .any(|words| why == words)
}

/// Whether the turns themselves stopped a task with `why`, and not a person.
fn stopped_by_turns(why: &str) -> bool {
    [GONE, REFUSED, UNKEPT, UNREADY, LEFT]
        .into_iter()
        .chain(NO_COPY.map(|(_, words)| words))
        .chain(OLD)
        .any(|said| why.starts_with(said))
}

pub(super) fn open(task: &Value) -> bool {
    matches!(task["status"].as_str(), Some("active" | "pending"))
}

/// The number of the letter of one turn (`work`, `back`, `stop`) over the result of time
/// `over`, short enough for the mailbox.
fn letter_id(task: &str, turn: &str, over: u64, tries: u64) -> String {
    let digest = Sha256::digest(format!("{task}\n{turn}\n{over}\n{tries}"));
    let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("wk-{hex}")
}

/// A task waits while one it follows is neither done nor dropped.
fn waits(board: &Value, task: &Value) -> bool {
    rows(task, "after")
        .filter(|id| **id != task["id"])
        .filter_map(|id| rows(board, "items").find(|row| row["id"] == *id))
        .any(|row| !matches!(row["status"].as_str(), Some("done" | "cancelled")))
}

/// Somebody of the crew who can be given a part of a task: an agent aboard or a person, by id or by name.
pub(super) fn named<'a>(
    crew: &'a Value,
    excluded: &BTreeSet<String>,
    word: &str,
) -> Option<&'a str> {
    let word = word.trim().trim_start_matches('@').to_lowercase();
    let can = |m: &&Value| {
        let id = m["id"].as_str().unwrap_or_default();
        !excluded.contains(id) && (m["kind"] == "human" || aboard(crew, id, excluded).is_some())
    };
    let is = |m: &&Value, key: &str| m[key].as_str().is_some_and(|s| s.to_lowercase() == word);
    // A hire on its way is given tasks already, as a plan's newcomers are.
    let coming = || {
        rows(crew, "hiring")
            .filter(|q| q["unfit"] != true)
            .map(|q| &q["person"])
    };
    let all = || rows(crew, "members").filter(can).chain(coming());
    all()
        .find(|m| is(m, "id"))
        .or_else(|| all().find(|m| is(m, "name")))?["id"]
        .as_str()
}

/// Room of a work letter in the mailbox, with a little left for the names of its files; and of one result
/// it follows.
const LETTER: usize = 15_000;
const FILES: usize = 1_300;
const BEFORE: usize = 1_500;
/// A result given back to its agent: what follows it in the letter stays whole.
const PREVIOUS: usize = 6_000;
/// The details and the criteria of a task whose result is decided on: the result keeps its room.
const BRIEF: usize = 4_000;

/// `text` cut to `room` bytes, saying where the rest is.
fn shortened(text: &str, room: usize) -> String {
    if text.len() <= room {
        return text.to_owned();
    }
    let mut end = room - 64;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… (the rest is on the board)", &text[..end])
}

/// A work letter with the names of its task's files, within what the mailbox takes (16 KiB).
pub(super) fn naming(letter: &str, files: &[String]) -> String {
    let files = shortened(&files.join(", "), FILES);
    format!("{letter}\nFiles of this task: {files}")
}

const HELP: &str = r#"If somebody else has to do a part of it, a person or a colleague, end your answer with {"action":"tasks","add":[{"title":"…","detail":"what to do","ownerIds":["name"]}]}: your task waits for it and goes on with their words."#;

fn name<'a>(crew: &'a Value, id: &str) -> &'a str {
    app_platform::documents::member_name(crew, id).unwrap_or_default()
}

/// What a work letter says beside the task: who answers for it, what came of the tasks it follows, the
/// people aboard, and how to ask one of them or a colleague for a part.
fn with_facts(mut letter: Value, board: &Value, task: &Value, crew: &Value) -> Value {
    let before: Vec<Value> = rows(task, "after")
        .filter_map(|id| rows(board, "items").find(|row| row["id"] == *id))
        .filter(|row| row["status"] == "done" && row["output"]["text"].is_string())
        .map(|row| {
            let by = row["output"]["agentId"].as_str().unwrap_or_default();
            let said = row["output"]["text"].as_str().unwrap_or_default();
            let mut done = json!({ "task": row["title"], "by": name(crew, by), "said": shortened(said, BEFORE) });
            if let Some(asked) = row["acceptanceCriteria"].as_str() {
                done["acceptanceCriteria"] = json!(shortened(asked, BEFORE));
            }
            done
        })
        .collect();
    let people: Vec<&Value> = rows(crew, "members")
        .filter(|m| m["kind"] == "human")
        .map(|m| &m["name"])
        .collect();
    let responsible = super::super::document::responsible(task, crew);
    letter["responsible"] = json!(responsible);
    let mut facts = json!({
        "responsible": name(crew, responsible),
        "people": people,
    });
    if !before.is_empty() {
        facts["before"] = json!(before);
    }
    if let Some(text) = letter["text"].as_str() {
        let whole = format!("{text}\n{HELP}\n{facts}");
        letter["text"] = json!(shortened(&whole, LETTER));
    }
    letter
}

pub(super) fn aboard<'a>(
    crew: &'a Value,
    id: &str,
    excluded: &BTreeSet<String>,
) -> Option<&'a Value> {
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
    // What a long letter loses is its end: the remark stands first, the previous result last.
    let mut text = "Do the task in your copy of the project's repository, on the branch checked out there. Your answer is its result, the files you hand in lie beside it.".to_owned();
    if let Some(remark) = remark {
        // Nothing was handed in yet: the words are more of what is asked, and may find the work under way.
        let why = match task["output"].is_object() {
            true => "It is returned to you with this remark, redo it",
            false => "This was added to the task, go on with it",
        };
        text.push_str(&format!("\n{why}:\n{remark}"));
    }
    text.push_str(&format!(
        "\n{}\nThe work is done when it is committed and pushed to your branch (git push origin HEAD): that is what gets accepted. If the push is refused, `git pull --no-rebase origin` your branch first: what was handed in lies there. Then report what you did, answering the acceptance criteria point by point.",
        Value::Object(facts)
    ));
    if let (Some(_), Some(result)) = (remark, task["output"]["text"].as_str()) {
        let result = shortened(result, PREVIOUS);
        text.push_str(&format!("\nYour previous result:\n{result}"));
    }
    text
}

/// The number of the letter a task's work goes by now.
pub(in super::super) fn work_id(task: &Value) -> String {
    let back = task["remark"].is_string();
    let turn = if back && helped(task) > 0 {
        format!("back\n{}\n{}", returns(task), helped(task))
    } else if back {
        format!("back\n{}", returns(task))
    } else if helped(task) > 0 {
        format!("work\n{}", helped(task))
    } else {
        "work".to_owned()
    };
    let id = task["id"].as_str().unwrap_or_default();
    letter_id(id, &turn, over(task), tries(task))
}

fn work_letter(board: &Value, task: &Value, agent: &str, remark: Option<&str>) -> Value {
    // Given back by the first officer: the same result once more, with what to fix.
    let notes = task["remark"].as_str();
    let back = notes.is_some();
    let remark = remark.or(notes);
    json!({
        "taskId": task["id"],
        "agent": agent,
        "id": work_id(task),
        "text": letter_text(board, task, remark),
        // A task with a result is run again only when it is given back, or by the owner's button.
        "send": if (back || task["output"].is_null()) && !waits(board, task) { "free" } else { "never" },
        "turn": "work",
        "taken": task["status"] == "active",
    })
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

/// F07: what the first officer is asked about the board itself. Its number follows why he is asked and which
/// task was added last, not the words: his answer is read though the board moved on, and tasks once added are
/// not added again. A count of the tasks would come round again once old ones leave the board.
pub(super) fn board_letter(board: &Value, officer: &str, team: &[&Value]) -> Option<Value> {
    let (reason, text) = super::officer_board::letter(board, team)?;
    let last = rows(board, "items").last();
    Some(asking(officer, last, &reason, text))
}

/// The letter that asks `agent` for tasks, numbered by why and by the task added last.
fn asking(agent: &str, last: Option<&Value>, reason: &str, text: String) -> Value {
    let last = last.and_then(|task| task["id"].as_str());
    json!({
        "agent": agent,
        "id": letter_id(last.unwrap_or_default(), reason, 0, 0),
        "text": text,
        "send": "free",
    })
}

/// F103: each department with nothing waiting or under way, asked of its head, or of the officer when no
/// agent aboard heads it. Its number follows the task last added for it, so it is asked once.
pub(super) fn department_letters(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    officer: Option<&str>,
    departments: &Value,
) -> Vec<Value> {
    let aboard_team = team(crew, excluded);
    let officer = officer.filter(|id| aboard(crew, id, excluded).is_some());
    let letter = |department: &Value| {
        let members: Vec<&Value> = aboard_team
            .iter()
            .filter(|m| rows(department, "agentIds").any(|id| *id == m["id"]))
            .copied()
            .collect();
        let (reason, text) = super::officer_board::department_letter(board, department, &members)?;
        let head = department["leadId"].as_str();
        let head = head.filter(|id| aboard(crew, id, excluded).is_some());
        let theirs =
            rows(board, "items").filter(|item| super::officer_board::owned_by(item, &members));
        let agent = head.or(officer)?;
        Some(asking(agent, theirs.last(), &reason, text))
    };
    let all = departments.as_array().into_iter().flatten();
    all.filter_map(letter).collect()
}

/// Aboard at all: a member of the crew who was not excluded, agent or person.
fn present(crew: &Value, id: &str, excluded: &BTreeSet<String>) -> bool {
    !excluded.contains(id)
        && rows(crew, "members").any(|m| m["id"] == id && m["excluded"].is_null())
}

/// The hire of this id still in the crew's queue.
fn hire<'a>(crew: &'a Value, id: &str) -> Option<&'a Value> {
    rows(crew, "hiring").find(|q| q["person"]["id"] == id)
}

/// Neither aboard nor on the way: a hire of the queue is waited for unless it could not be made.
fn gone(crew: &Value, id: &str, excluded: &BTreeSet<String>) -> bool {
    !present(crew, id, excluded) && hire(crew, id).is_none_or(|q| q["unfit"] == true)
}

/// Whether nobody named on an open task can do it, and no other letter says so: somebody gone has their own.
fn nobody_does(task: &Value, crew: &Value, excluded: &BTreeSet<String>) -> bool {
    let does = |who: &str| {
        aboard(crew, who, excluded).is_some()
            || hire(crew, who).is_some()
            || gone(crew, who, excluded)
            || rows(crew, "members").any(|m| m["id"] == who && m["kind"] == "human")
    };
    open(task) && !rows(task, "ownerIds").filter_map(Value::as_str).any(does)
}

/// What those taken off the task answered since; boards before 2.0.28 kept the last one alone.
fn lates(task: &Value) -> &[Value] {
    match &task["late"] {
        Value::Array(all) => all,
        Value::Null => &[],
        one => std::slice::from_ref(one),
    }
}

/// What the keeper is told happened: a number of the letter, and a sentence.
fn events(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    managed: bool,
) -> Vec<(String, String)> {
    let mut events = Vec::new();
    let mut left_us = BTreeSet::new();
    for task in rows(board, "items") {
        let (Some(id), status) = (task["id"].as_str(), task["status"].as_str()) else {
            continue;
        };
        if let Some(why) = task["reason"].as_str().filter(|why| stopped_by_turns(why))
            && (status == Some("blocked") || open(task) && for_want_of_copy(why))
        {
            let count = tries(task) + 100 * returns(task);
            let title = task["title"].as_str().unwrap_or_default();
            events.push((
                letter_id(id, "stop", over(task), count),
                // The ship stopped it itself: whoever keeps the board is the only one who knows.
                format!("The task \"{title}\" ({id}) is waiting. {why}. Nobody else has been told, neither the officer nor the captain. To tell the captain: {{\"action\":\"captain\",\"text\":\"…\"}}"),
            ));
        }
        for late in lates(task) {
            let part = |key: &str| late[key].as_str().unwrap_or_default();
            let (by, said) = (part("by"), part("said"));
            let title = task["title"].as_str().unwrap_or_default();
            events.push((
                letter_id(&format!("{id}\n{by}\n{said}"), "late", 0, 0),
                format!(
                    "{}, who is no longer on the task \"{title}\" ({id}), answered: {said}",
                    name(crew, by)
                ),
            ));
        }
        if nobody_does(task, crew, excluded) && !waits(board, task) {
            let title = task["title"].as_str().unwrap_or_default();
            events.push((
                letter_id(id, &format!("nobody\n{}", task["ownerIds"]), 0, 0),
                format!("Nobody can do the task \"{title}\" ({id}): it names no person and no agent with a subscription. Decide who takes it."),
            ));
        }
        if !matches!(status, Some("done" | "cancelled")) {
            let named = rows(task, "ownerIds").chain(Some(&task["responsibleId"]));
            left_us.extend(
                named
                    .filter_map(Value::as_str)
                    .filter(|who| gone(crew, who, excluded)),
            );
        }
    }
    for who in left_us {
        let queued = hire(crew, who);
        let name = app_platform::documents::member_name(crew, who)
            .or_else(|| queued?["person"]["name"].as_str())
            .unwrap_or(who);
        let how = match queued {
            Some(_) => "could not be hired",
            None => "is no longer aboard",
        };
        let theirs: Vec<String> = rows(board, "items")
            .filter(|task| !matches!(task["status"].as_str(), Some("done" | "cancelled")))
            .filter(|task| {
                task["responsibleId"] == who || rows(task, "ownerIds").any(|owner| owner == who)
            })
            .take(20)
            .map(|task| {
                let part = |key: &str| task[key].as_str().unwrap_or_default();
                format!("{} \"{}\"", part("id"), part("title"))
            })
            .collect();
        let what = format!(
            "{name} {how}. Decide who takes their open tasks and what they answered for ({}); until then the usual person answers. Work of theirs that was not pushed stays in their copy.",
            theirs.join(", ")
        );
        events.push((letter_id(who, "gone", 0, 0), what));
    }
    if let Some(at) = board["look"].as_u64()
        && board["now"].as_u64().is_some_and(|now| now >= at)
    {
        let words = "It is the time you set to look at the board.".to_owned();
        events.push((letter_id("", "look", at, 0), words));
    }
    // The officer hears of goals where they are made; a task manager of their own is told.
    let goals: Vec<Value> = rows(board, "subgoals")
        .map(|g| json!({ "id": g["id"], "title": g["title"] }))
        .collect();
    if managed && !goals.is_empty() {
        let goals = json!(goals);
        events.push((
            letter_id(&goals.to_string(), "goals", 0, 0),
            format!("The sub-goals now: {goals}"),
        ));
    }
    events
}

/// F102: one letter to the keeper of the board for each thing that happened; the board itself is in their turn.
fn keeper_letters(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    keeper: &str,
    managed: bool,
) -> Vec<Value> {
    let events = events(board, crew, excluded, managed);
    if events.is_empty() {
        return Vec::new();
    }
    events
        .into_iter()
        .map(|(id, what)| {
            json!({
                "agent": keeper,
                "id": id,
                "text": format!("You keep the team's board. {what}"),
                "send": "free",
            })
        })
        .collect()
}

/// The handed-in result that waits for a decision: not one given back with a remark.
pub(super) fn undecided(task: &Value) -> Option<&str> {
    task["output"]["text"]
        .as_str()
        .filter(|_| task["remark"].is_null())
}

/// A result of the team that nobody has decided on goes to the keeper of the board.
pub(super) fn result_letters(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    keeper: &str,
    officer: Option<&str>,
) -> Vec<Value> {
    rows(board, "items")
        .filter(|task| open(task))
        .filter_map(|task| {
            let id = task["id"].as_str()?;
            let result = undecided(task)?;
            // Nobody decides on their own work: the keeper's goes to the first officer.
            let theirs = |who: &str| rows(task, "ownerIds").any(|owner| owner == who);
            let reader = match theirs(keeper) {
                true => officer.filter(|officer| !theirs(officer))?,
                false => keeper,
            };
            aboard(crew, reader, excluded)?;
            let part = |key: &str| task[key].as_str().unwrap_or_default();
            let text = format!(
                "A result of your team: decide what happens to it. Status done accepts a result, and only one that meets every point of the details and the readiness criteria: check them one by one; \"remark\" gives it back to its executor with what to fix or what was missing.\nTask {id}: {}\nDetails: {}\nReadiness criteria: {}\nBy: {}\nResult:\n{result}",
                part("title"),
                shortened(part("detail"), BRIEF),
                shortened(part("acceptanceCriteria"), BRIEF),
                rows(crew, "members")
                    .find(|m| m["id"] == task["output"]["agentId"])
                    .and_then(|m| m["name"].as_str())
                    .unwrap_or_default(),
            );
            let turn = format!("result\n{reader}");
            Some(json!({
                "agent": reader,
                "id": letter_id(id, &turn, over(task), returns(task)),
                "text": shortened(&text, LETTER),
                "send": "free",
            }))
        })
        .collect()
}

/// The letters of the board as it stands, in its order: the work of each open task, then what its keeper is
/// asked, then what the first officer is asked about the board itself.
pub(super) fn due(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    officer: Option<&str>,
) -> Vec<Value> {
    let mut letters = Vec::new();
    for task in rows(board, "items") {
        if open(task)
            && (task["status"] == "active" || !waits(board, task))
            && let Some(agent) = worker(task, crew, excluded)
        {
            let letter = work_letter(board, task, agent, None);
            let letter = with_facts(letter, board, task, crew);
            letters.push(with_others(letter, task, crew, excluded));
        }
    }
    let members = crew["members"].as_array().into_iter().flatten();
    let keeper = app_platform::documents::keeper_of(members, |id| excluded.contains(id), officer);
    if let Some(keeper) = keeper {
        letters.extend(result_letters(board, crew, excluded, keeper, officer));
        let managed = officer != Some(keeper);
        letters.extend(keeper_letters(board, crew, excluded, keeper, managed));
    }
    letters.extend(
        officer
            .filter(|id| aboard(crew, id, excluded).is_some())
            .and_then(|officer| board_letter(board, officer, &team(crew, excluded))),
    );
    letters
}

/// The letters of the tasks held by hand, cancelled or closed before their turn: what of them still waits in a box is
/// taken off, a closed task is not worked on.
pub(super) fn held(board: &Value, crew: &Value, excluded: &BTreeSet<String>) -> Vec<Value> {
    rows(board, "items")
        .filter(|task| {
            matches!(
                task["status"].as_str(),
                Some("blocked" | "cancelled" | "done")
            ) || task["status"] == "pending" && waits(board, task)
        })
        .flat_map(|task| {
            rows(task, "ownerIds")
                .filter_map(Value::as_str)
                .filter(|id| worker_is(task, id, crew, excluded))
                .map(|agent| work_letter(board, task, agent, None))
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
        .filter(|row| open(row) && !waits(board, row))?;
    worker_is(row, agent, crew, excluded).then(|| {
        let letter = work_letter(board, row, agent, remark);
        let letter = with_facts(letter, board, row, crew);
        with_others(letter, row, crew, excluded)
    })
}

/// F102: what an answer asks others to do: the tasks it adds, and the word to the agent when it named
/// nobody who can take one. `None` when it asks for nothing.
pub(super) fn asks(
    crew: &Value,
    excluded: &BTreeSet<String>,
    answer: &str,
    now: u64,
) -> Option<(Vec<Value>, Option<String>)> {
    let (mut added, unknown) = super::officer_board::asked(crew, excluded, answer);
    for (number, task) in added.iter_mut().enumerate() {
        task["id"] = json!(format!("help-{now}-{}", number + 1));
    }
    let note = unknown.then(|| {
        let names: Vec<&str> = rows(crew, "members")
            .filter_map(|m| named(crew, excluded, m["id"].as_str()?).and(m["name"].as_str()))
            .collect();
        format!(
            "Nobody here goes by a name you put in \"ownerIds\"; the names are {}.",
            names.join(", ")
        )
    });
    (!added.is_empty() || note.is_some()).then_some((added, note))
}

/// The word to each person about a task that is theirs to do now, from the keeper of the board, as the task
/// was written.
pub(super) fn tells(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    keeper: &str,
) -> Vec<Value> {
    let mut tells = Vec::new();
    for task in rows(board, "items").filter(|task| open(task) && !waits(board, task)) {
        let Some(id) = task["id"].as_str() else {
            continue;
        };
        let text: Vec<&str> = [&task["title"], &task["detail"]]
            .into_iter()
            .filter_map(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .collect();
        let people = rows(task, "ownerIds")
            .filter_map(Value::as_str)
            .filter(|who| {
                rows(crew, "members").any(|m| m["id"] == *who && m["kind"] == "human")
                    && present(crew, who, excluded)
                    && !rows(task, "told").any(|told| told == who)
            });
        for person in people {
            tells.push(json!({
                "taskId": id,
                "agent": keeper,
                "person": person,
                "id": letter_id(id, &format!("tell\n{person}"), 0, 0),
                "text": shortened(&text.join("\n"), LETTER),
            }));
        }
    }
    tells
}

/// What became of a letter.
#[derive(Debug, Clone, Copy)]
pub(super) enum End<'a> {
    /// It waits in the mailbox: the task is taken up.
    Started,
    /// The reply, and how the work was handed into the task's branch.
    Answered(&'a str, Option<&'a Value>),
    /// The reply asked others for a part: the tasks it added. The task waits for them.
    Asked(&'a [Value], Option<&'a str>),
    /// The letter of somebody taken off the task: what they answered, if anything came.
    Late(Option<&'a str>),
    /// The letter waits for the task's copy, and why in words for the card.
    Waits(&'a str),
    /// The person `agent` has the word that the task is theirs: not to be told again.
    Told,
    /// The mailbox gave it up: three turns failed, or the owner took it out.
    Gone,
    /// The turn did not start, and why in words for the card.
    NoCopy(&'a str),
}

/// How much of a late answer goes to the keeper.
const LATE: usize = 2_000;

/// F102: the letters of those taken off a task, to be asked about: their answer is work nobody else would see.
pub(super) fn left(board: &Value, crew: &Value, excluded: &BTreeSet<String>) -> Vec<Value> {
    rows(board, "items")
        .flat_map(|task| {
            rows(task, "left")
                .filter(|gone| {
                    let who = gone["who"].as_str();
                    who.is_some_and(|who| aboard(crew, who, excluded).is_some())
                })
                .map(|gone| json!({ "taskId": task["id"], "agent": gone["who"], "id": gone["letter"] }))
        })
        .collect()
}

/// The words for a code of why a task's turn did not start.
pub(super) fn no_copy(code: &str) -> &'static str {
    NO_COPY
        .iter()
        .find(|(c, _)| *c == code)
        .map_or(UNREADY, |(_, w)| *w)
}

/// How many times the result was given back: each time the letters of the task are new ones.
pub(in super::super) fn count_return(row: &mut Value) {
    row["returns"] = json!(returns(row) + 1);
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
/// owner, it has three tries again. A task with a result was run by the owner's button, which nothing
/// presses again: it stops at once.
fn not_copied(row: &mut Value, why: &str) {
    row["tries"] = json!(tries(row) + 1);
    let by_button = row["output"].is_object() && row["remark"].is_null();
    if by_button || tries(row).is_multiple_of(3) {
        row["status"] = json!("blocked");
        row["reason"] = json!(why);
    }
}

/// The board could not take what the answered turn gave, and `why`: a turn that gave nothing.
pub(super) fn refused(board: &Value, task: &str, why: &str) -> Option<Value> {
    let mut next = board.clone();
    let row = next["items"]
        .as_array_mut()?
        .iter_mut()
        .find(|row| row["id"] == task)
        .filter(|row| open(row))?;
    failed(row, 3);
    if row["status"] == "blocked" {
        row["reason"] = json!(format!("{REFUSED}: {why}"));
    }
    Some(next)
}

/// The board with the answered task stopped: its result is on the card and not in the repository.
pub(super) fn unkept(mut board: Value, task: &str, why: &str) -> Value {
    let rows = board["items"].as_array_mut().into_iter().flatten();
    if let Some(row) = rows.into_iter().find(|row| row["id"] == task) {
        row["status"] = json!("blocked");
        row["reason"] = json!(format!("{UNKEPT}: {why}"));
    }
    board
}

/// The board after `end` of the letter `id`; `None` when the task has moved on since that letter.
pub(super) fn turn(
    board: &Value,
    task: &str,
    agent: &str,
    id: &str,
    end: End<'_>,
    now: u64,
) -> Option<Value> {
    let mut next = board.clone();
    if let End::Late(said) = end {
        let rows = next["items"].as_array_mut()?;
        let row = rows.iter_mut().find(|row| row["id"] == task)?;
        let left = row["left"].as_array_mut()?;
        let at = left.iter().position(|gone| gone["who"] == agent)?;
        left.remove(at);
        if let Some(said) = said.filter(|said| !said.trim().is_empty()) {
            let said: String = said.chars().take(LATE).collect();
            let mut late = lates(row).to_vec();
            late.push(json!({ "by": agent, "said": said }));
            row["late"] = json!(late);
        }
        return Some(next);
    }
    if let End::Told = end {
        let rows = next["items"].as_array_mut()?;
        let row = rows.iter_mut().find(|row| row["id"] == task)?;
        let mut told = row["told"].as_array().cloned().unwrap_or_default();
        if told.iter().any(|who| who == agent) {
            return None;
        }
        told.push(json!(agent));
        row["told"] = json!(told);
        return Some(next);
    }
    let row = next["items"]
        .as_array_mut()?
        .iter_mut()
        .find(|row| row["id"] == task)
        .filter(|row| open(row))?;
    let theirs = rows(row, "ownerIds").any(|owner| owner == agent);
    if !theirs || work_letter(board, row, agent, None)["id"] != id {
        return None;
    }
    // An answer came: the copy was had.
    if matches!(end, End::Answered(..) | End::Asked(..))
        && row["reason"].as_str().is_some_and(for_want_of_copy)
    {
        row.as_object_mut()?.remove("reason");
    }
    match end {
        End::Waits(why) if row["reason"] == why => return None,
        End::Waits(why) => row["reason"] = json!(why),
        End::Started if row["status"] == "pending" => row["status"] = json!("active"),
        End::Started => return None,
        End::Asked(added, note) => {
            // A result already there is not run again by itself: with a remark it is.
            if let Some(note) = note {
                row["remark"] = json!(note);
            } else if row["output"].is_object() && row["remark"].is_null() {
                row["remark"] = json!(DONE_FOR_YOU);
            }
            let mut after = row["after"].as_array().cloned().unwrap_or_default();
            after.extend(added.iter().map(|task| task["id"].clone()));
            row["status"] = json!("pending");
            row["after"] = json!(after);
            row["helped"] = json!(helped(row) + 1);
            let goal = row.get("goalId").cloned();
            for mut task in added.iter().cloned() {
                if let Some(goal) = &goal {
                    task["goalId"] = goal.clone();
                }
                next["items"].as_array_mut()?.push(task);
            }
        }
        End::Answered(text, hand_in) => {
            row["status"] = json!("active");
            // New words of the task are counted too, and take nothing from its first result.
            let first = row["output"].is_null();
            row["output"] = json!({ "agentId": agent, "text": text, "at": now });
            row.as_object_mut()?.remove("handIn");
            row.as_object_mut()?.remove("remark");
            if let Some(hand_in) = hand_in {
                row["handIn"] = hand_in.clone();
                // Back to the agent by itself, three times at most: then the card says it.
                let remark = match hand_in["reason"].as_str() {
                    Some("base_moved") => Some(format!("{BASE_MOVED}{task}`.")),
                    Some("branch_moved") => Some(format!(
                        "{BRANCH_MOVED}{task}`, then `git push origin HEAD`."
                    )),
                    _ => None,
                };
                if let Some(remark) = remark.filter(|_| first || returns(row) < 3) {
                    row["status"] = json!("pending");
                    row["remark"] = json!(remark);
                    count_return(row);
                }
            }
        }
        End::Late(_) | End::Told => return None,
        // The mailbox has already tried three times.
        End::Gone => failed(row, 0),
        End::NoCopy(why) => not_copied(row, why),
    }
    Some(next)
}

#[cfg(test)]
#[path = "../tests/turns_tests.rs"]
mod tests;
