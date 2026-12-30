//! F54: what is due on the board. The letter of a task is numbered by what the board stores, so the same
//! question after a restart names the same letter. Who carries the letters (`shared/task-turns`) decides
//! nothing, and nobody reads an answer: the agent tells the board by its tool.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

fn rows<'a>(record: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    record[key].as_array().into_iter().flatten()
}

fn over(task: &Value) -> u64 {
    task["output"]["at"].as_u64().unwrap_or(0)
}

/// How many times somebody other than its doer changed the task: each time its letter is a new one.
fn revision(task: &Value) -> u64 {
    task["revision"].as_u64().unwrap_or(0)
}

pub(super) const LEFT: &str = "The computer of the agent is not connected";
/// Why a task's copy was not prepared (`path_of`), in words for the card.
const NO_COPY: [(&str, &str); 7] = [
    (
        "invalid_url",
        "The repository address is not an https address",
    ),
    ("copy_key", "The key does not fit the repository"),
    ("copy_not_found", "Repository not found"),
    ("copy_branch", "There is no such branch"),
    ("copy_silent", "The repository does not answer"),
    ("away", "The agent's computer does not answer"),
    ("too_large", "The ship's repository is over 256 MB"),
];
/// Any other reason a task's turn did not start.
const UNREADY: &str = "The task's working copy is unavailable";
/// Whether `why` says that the task's copy cannot be had.
pub(super) fn for_want_of_copy(why: &str) -> bool {
    NO_COPY
        .iter()
        .map(|(_, words)| *words)
        .chain([UNREADY])
        .any(|words| why == words)
}

pub(super) fn open(task: &Value) -> bool {
    matches!(task["status"].as_str(), Some("active" | "pending"))
}

/// The number of a letter of the board, short enough for the mailbox: what it is about, the result of time
/// `over` and the revision of the task.
fn letter_id(task: &str, about: &str, over: u64, revision: u64) -> String {
    let digest = Sha256::digest(format!("{task}\n{about}\n{over}\n{revision}"));
    format!("wk-{}", app_platform::ports::linking::hex(&digest[..16]))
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

/// Room of a work letter in the mailbox, with a little left for the names of its files.
const LETTER: usize = 15_000;
const FILES: usize = 1_300;
const CUT: &str = "… (cut)";

/// `text` cut to `room` bytes, saying so.
fn shortened(text: &str, room: usize) -> String {
    if text.len() <= room {
        return text.to_owned();
    }
    let mut end = room.saturating_sub(CUT.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{CUT}", &text[..end])
}

/// The letter `write` makes when each of its long parts takes up to `room` bytes, with the most room that
/// fits [`LETTER`]: the long parts share what the rest of it leaves, a shorter one stays whole.
fn fitted(write: impl Fn(usize) -> String) -> String {
    let (mut fits, mut most) = (0, LETTER);
    while fits < most {
        let room = (fits + most).div_ceil(2);
        match write(room).len() <= LETTER {
            true => fits = room,
            false => most = room - 1,
        }
    }
    shortened(&write(fits), LETTER)
}

/// A work letter with the names of its task's files, within what the mailbox takes (16 KiB).
pub(super) fn naming(letter: &str, files: &[String]) -> String {
    let files = shortened(&files.join(", "), FILES);
    format!("{letter}\nFiles of this task: {files}")
}

fn name<'a>(crew: &'a Value, id: &str) -> &'a str {
    app_platform::documents::member_name(crew, id).unwrap_or_default()
}

/// What a work letter says beside the task: who answers for it, what came of the tasks it follows and the
/// people aboard.
fn with_facts(mut letter: Value, board: &Value, task: &Value, crew: &Value) -> Value {
    let before: Vec<&Value> = rows(task, "after")
        .filter_map(|id| rows(board, "items").find(|row| row["id"] == *id))
        .filter(|row| row["status"] == "done" && row["output"]["text"].is_string())
        .collect();
    let people: Vec<&Value> = rows(crew, "members")
        .filter(|m| m["kind"] == "human")
        .map(|m| &m["name"])
        .collect();
    let responsible = super::super::document::responsible(task, crew);
    letter["responsible"] = json!(responsible);
    let text = fitted(|room| {
        let cut = |of: &Value| of.as_str().map(|of| shortened(of, room));
        let done: Vec<Value> = before
            .iter()
            .map(|row| {
                let by = row["output"]["agentId"].as_str().unwrap_or_default();
                let said = cut(&row["output"]["text"]);
                let mut done = json!({ "task": row["title"], "by": name(crew, by), "said": said });
                if let Some(asked) = cut(&row["acceptanceCriteria"]) {
                    done["acceptanceCriteria"] = json!(asked);
                }
                done
            })
            .collect();
        let mut facts = json!({
            "responsible": name(crew, responsible),
            "people": people,
        });
        if !done.is_empty() {
            facts["before"] = json!(done);
        }
        format!("{}\n{facts}", letter_text(board, task, room))
    });
    letter["text"] = json!(text);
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

/// The first assignee who can work.
pub(super) fn worker<'a>(
    task: &'a Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
) -> Option<&'a str> {
    task["ownerIds"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .find(|id| worker_is(task, id, crew, excluded))
}

fn letter_text(board: &Value, task: &Value, room: usize) -> String {
    let remark = task["remark"].as_str();
    let subgoal = rows(board, "subgoals").find(|g| g["id"] == task["goalId"]);
    let mut facts = Map::new();
    for (name, value) in [
        ("id", Some(&task["id"])),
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
    // What a long letter loses is its end: the remark stands first.
    let mut text = "A task of the board is yours. It is done in your copy of the project's repository, on the branch checked out there: what is committed and pushed to it (git push origin HEAD) is what gets accepted.".to_owned();
    if task["sent"].is_string() {
        text.push_str("\nThe task has changed since you were written: it stands as below.");
    }
    if let Some(remark) = remark {
        // Nothing was handed in yet: the words are more of what is asked, and may find the work under way.
        let why = match task["output"].is_object() {
            true => "It is returned to you with this remark",
            false => "This was added to the task",
        };
        text.push_str(&format!("\n{why}:\n{remark}"));
    }
    text.push_str(&format!("\n{}", Value::Object(facts)));
    if let (Some(_), Some(result)) = (remark, task["output"]["text"].as_str()) {
        let result = shortened(result, room);
        text.push_str(&format!("\nYour previous result:\n{result}"));
    }
    text
}

/// The connected computer where the copy of `task` is for `agent`, empty for the ship's own, and how many times
/// the work has moved since it was first written. Nothing moves while a result waits for a decision, while the
/// agent's turn goes on where it left (`held`), or while its seat is not known.
fn place<'a>(board: &'a Value, task: &'a Value, agent: &str) -> (&'a str, u64) {
    let was = task["on"].as_str().unwrap_or_default();
    let moves = task["moves"].as_u64().unwrap_or(0);
    if undecided(task).is_some() {
        return (was, moves);
    }
    let held = board["held"].as_array().into_iter().flatten();
    let now = match board["computers"][agent].as_str() {
        Some(now) if !held.into_iter().any(|left| *left == json!([agent, was])) => now,
        _ => was,
    };
    let moved = task["sent"].is_string() && now != was;
    (now, moves + u64::from(moved))
}

/// The number of the letter that gives `agent` the task as it stands: a new one for another doer, for a
/// change of somebody else's, once more tasks are to be followed and for a move to another computer.
fn work_id(board: &Value, task: &Value, agent: &str) -> String {
    let id = task["id"].as_str().unwrap_or_default();
    let mut about = format!("work\n{agent}\n{}", task["after"]);
    let (on, moves) = place(board, task, agent);
    if !on.is_empty() || moves > 0 {
        about.push_str(&format!("\n{on}\n{moves}"));
    }
    letter_id(id, &about, 0, revision(task))
}

/// `task` notes that the letter `id` is in the box, and of a work letter where its copy was.
pub(super) fn written(board: &Value, task: &mut Value, id: &str) {
    let agents = task["ownerIds"].as_array().into_iter().flatten();
    let found = agents
        .filter_map(Value::as_str)
        .find(|agent| id.starts_with(&work_id(board, task, agent)))
        .map(|agent| {
            let (on, moves) = place(board, task, agent);
            (on.to_owned(), moves)
        });
    if let Some((on, moves)) = found {
        let row = [("on", json!(on), !on.is_empty()), ("moves", json!(moves), moves > 0)];
        for (name, value, kept) in row {
            match kept {
                true => task[name] = value,
                false => drop(task.as_object_mut().map(|task| task.remove(name))),
            }
        }
    }
    task["sent"] = json!(id);
}

/// The number of the letter that says `state` after the letter `sent`; `None` when that one said it. The mailbox
/// takes a number once, so a state the task comes back to carries the letters before it.
fn after_sent(state: String, sent: Option<&str>) -> Option<String> {
    let Some(sent) = sent else {
        return Some(state);
    };
    let before = app_platform::ports::linking::hex(&Sha256::digest(sent)[..8]);
    (!sent.starts_with(&state)).then(|| format!("{state}-{before}"))
}

/// The letter of a task: the work of an open one, or that it was cancelled under the agent it was sent to.
/// `None` when that agent has it already.
fn task_letter(
    board: &Value,
    task: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
) -> Option<Value> {
    let agent = worker(task, crew, excluded)?;
    let cancelled = task["status"] == "cancelled" && task["sent"].is_string();
    // Moved in the middle of a turn: the work is written where it sits once that turn has ended.
    let mut held = board["held"].as_array().into_iter().flatten();
    let at_turn = held.any(|left| left[0] == agent);
    let work = !at_turn && open(task) && (task["status"] == "active" || !waits(board, task));
    let state = match (work, cancelled) {
        (true, _) => work_id(board, task, agent),
        (_, true) => {
            let task = task["id"].as_str().unwrap_or_default();
            letter_id(task, &format!("cancelled\n{agent}"), 0, 0)
        }
        _ => return None,
    };
    let id = after_sent(state, task["sent"].as_str())?;
    let letter = json!({ "taskId": task["id"], "agent": agent, "id": id });
    Some(match work {
        true => {
            let mut letter = with_facts(letter, board, task, crew);
            letter["work"] = json!(true);
            letter
        }
        false => {
            let mut letter = letter;
            let title = task["title"].as_str().unwrap_or_default();
            let id = task["id"].as_str().unwrap_or_default();
            letter["text"] = json!(format!("The task \"{title}\" ({id}) is cancelled."));
            letter
        }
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
        if let Some(why) = task["reason"].as_str()
            && (status == Some("blocked") && why == LEFT || open(task) && for_want_of_copy(why))
        {
            let title = task["title"].as_str().unwrap_or_default();
            events.push((
                letter_id(id, &format!("stop\n{why}"), over(task), revision(task)),
                // The ship stopped it itself: whoever keeps the board is the only one who knows.
                format!("The task \"{title}\" ({id}) is waiting. {why}. Nobody else has been told, neither the officer nor the captain."),
            ));
        }
        if nobody_does(task, crew, excluded) && !waits(board, task) {
            let title = task["title"].as_str().unwrap_or_default();
            events.push((
                letter_id(id, &format!("nobody\n{}", task["ownerIds"]), 0, 0),
                format!("Nobody can do the task \"{title}\" ({id}): it names no person and no agent with a subscription."),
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
                let id = super::super::document::responsible(task, crew);
                let now = app_platform::documents::member_name(crew, id).unwrap_or(id);
                format!(
                    "{} \"{}\", answered for now by {now}",
                    part("id"),
                    part("title")
                )
            })
            .collect();
        let what = format!(
            "{name} {how}. Their open tasks and what they answered for: {}. Work of theirs that was not pushed stays in their copy.",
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
    events(board, crew, excluded, managed)
        .into_iter()
        .map(|(id, what)| {
            json!({
                "agent": keeper,
                "id": id,
                "text": format!("You keep the team's board. {what}"),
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
            let by = name(crew, task["output"]["agentId"].as_str().unwrap_or_default());
            let text = fitted(|room| {
                format!(
                    "A result of your team waits for a decision.\nTask {id}: {}\nDetails: {}\nReadiness criteria: {}\nBy: {by}\nResult:\n{}",
                    part("title"),
                    shortened(part("detail"), room),
                    shortened(part("acceptanceCriteria"), room),
                    shortened(result, room),
                )
            });
            let turn = format!("result\n{reader}");
            Some(json!({
                "agent": reader,
                "id": letter_id(id, &turn, over(task), revision(task)),
                "text": text,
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
    let mut letters: Vec<Value> = rows(board, "items")
        .filter_map(|task| task_letter(board, task, crew, excluded))
        .collect();
    let gone = |id: &str| excluded.contains(id);
    let keeper = app_platform::documents::keeper_of(rows(crew, "members"), gone, officer);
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

/// The words for a code of why a task's turn did not start.
pub(super) fn no_copy(code: &str) -> &'static str {
    NO_COPY
        .iter()
        .find(|(c, _)| *c == code)
        .map_or(UNREADY, |(_, w)| *w)
}

#[cfg(test)]
#[path = "../tests/turns_tests.rs"]
mod tests;
