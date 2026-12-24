//! F54: what is due on the board and what a finished turn does to it. The letter's number is made of
//! what the board stores, so the same question after a restart names the same letter, and a report
//! about an older letter changes nothing. Who carries the letters (`shared/task-turns`) decides nothing.

use app_core::crew_words::language_name;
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

/// How many times the result was given back.
fn returns(task: &Value) -> u64 {
    task["returns"].as_u64().unwrap_or(0)
}

const REFUSED: &str = "Ответ агента не принят";
/// To the agent whose push of the own repository's base came after another's: said as git says it.
const BASE_MOVED: &str = "Another task was merged into main before your push, so main did not take it; your task's branch is kept. Run `git fetch origin`, then `git checkout main && git merge origin/main`, and `git push origin main`, and return to your task with `git checkout task-";
const UNKEPT: &str = "Результат не записан в репозиторий";
/// Why a task's copy was not prepared (`path_of`), in the owner's words.
const NO_COPY: [(&str, &str); 5] = [
    ("copy_key", "Ключ не подходит к репозиторию"),
    ("copy_not_found", "Репозиторий не найден"),
    ("copy_branch", "Такой ветки нет"),
    ("copy_silent", "Репозиторий не отвечает"),
    ("too_large", "Репозиторий корабля больше 256 МБ"),
];
/// Any other reason a task's turn did not start.
const UNREADY: &str = "Рабочая копия задачи недоступна";
/// The reasons above in Portuguese and English. The turn writes them in Russian, `in_language` says them in the
/// crew's language, and `due` knows a stopped task by any of the three.
#[rustfmt::skip]
const SAID: [(&str, &str, &str); 9] = [
    (GONE, "O turno da tarefa falhou: a carta foi retirada após três falhas ou removida da caixa de entrada", "The turn on the task failed: the letter was taken off after three failures or removed from the inbox"),
    (REFUSED, "A resposta do agente não foi aceita", "The agent's answer was not accepted"),
    (UNKEPT, "O resultado não foi gravado no repositório", "The result was not written to the repository"),
    (NO_COPY[0].1, "A chave não abre o repositório", "The key does not fit the repository"),
    (NO_COPY[1].1, "Repositório não encontrado", "Repository not found"),
    (NO_COPY[2].1, "Esse ramo não existe", "There is no such branch"),
    (NO_COPY[3].1, "O repositório não responde", "The repository does not answer"),
    (NO_COPY[4].1, "O repositório da nave passa de 256 MB", "The ship's repository is over 256 MB"),
    (UNREADY, "A cópia de trabalho da tarefa não está disponível", "The task's working copy is unavailable"),
];

/// The board with the reason of `task` in the language of `locale`; what follows the reason stays as it is.
pub(super) fn in_language(mut board: Value, task: &str, locale: &str) -> Value {
    let rows = board["items"].as_array_mut().into_iter().flatten();
    if let Some(row) = rows.into_iter().find(|row| row["id"] == task)
        && !locale.starts_with("ru")
        && let Some(reason) = row["reason"].as_str()
        && let Some((words, rest)) = SAID
            .iter()
            .find_map(|words| Some((words, reason.strip_prefix(words.0)?)))
    {
        let said = if locale.starts_with("pt") {
            words.1
        } else {
            words.2
        };
        row["reason"] = json!(format!("{said}{rest}"));
    }
    board
}

fn open(task: &Value) -> bool {
    matches!(task["status"].as_str(), Some("active" | "pending"))
}

/// The number of the letter of one turn (`work`, `back`, `stop`) over the result of time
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
    let mut text = format!(
        "Do the task in your copy of the project's repository, on the branch checked out there. Your answer is its result, the files you hand in lie beside it.\n{}\nThe work is done when it is committed and pushed to your branch (git push origin HEAD): that is what gets accepted. If the push is refused, `git pull --no-rebase origin` your branch first: what was handed in lies there. Then report what you did.",
        Value::Object(facts)
    );
    if let (Some(remark), Some(result)) = (remark, task["output"]["text"].as_str()) {
        text.push_str(&format!(
            "\nYour previous result:\n{result}\nIt is returned to you with this remark, redo it:\n{remark}"
        ));
    }
    text
}

fn work_letter(board: &Value, task: &Value, agent: &str, remark: Option<&str>) -> Value {
    let id = task["id"].as_str().unwrap_or_default();
    // Given back by the first officer: the same result once more, with what to fix.
    let notes = task["remark"].as_str();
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
    }))
}

/// A result of the team that nobody has decided on goes to the first officer.
pub(super) fn result_letters(
    board: &Value,
    crew: &Value,
    excluded: &BTreeSet<String>,
    officer: &str,
) -> Vec<Value> {
    if aboard(crew, officer, excluded).is_none() {
        return Vec::new();
    }
    rows(board, "items")
        .filter(|task| {
            open(task)
                && task["remark"].is_null()
                && !rows(task, "ownerIds").any(|owner| owner == officer)
        })
        .filter_map(|task| {
            let id = task["id"].as_str()?;
            let result = task["output"]["text"].as_str()?;
            let part = |key: &str| task[key].as_str().unwrap_or_default();
            let text = format!(
                "A result of your team. You head the crew: decide what happens to it.\nTask {id}: {}\nDetails: {}\nReadiness criteria: {}\nBy: {}\nResult:\n{result}\nYou can change the board with this JSON: {{\"action\":\"tasks\",\"change\":[{{\"id\":\"{id}\",\"status\":\"done\"}}],\"add\":[],\"goals\":[]}}. Status done accepts a result; \"remark\" gives it back to its executor with what to fix or what was missing. A change may also set title, detail, acceptanceCriteria, ownerIds, status and after (ids of the tasks it follows); add puts new tasks (goalId, title, detail, ownerIds, after), goals adds or changes sub-goals (id, title, reason).",
                part("title"),
                part("detail"),
                part("acceptanceCriteria"),
                rows(crew, "members")
                    .find(|m| m["id"] == task["output"]["agentId"])
                    .and_then(|m| m["name"].as_str())
                    .unwrap_or_default(),
            );
            let turn = format!("result\n{officer}");
            Some(json!({
                "agent": officer,
                "id": letter_id(id, &turn, over(task), returns(task)),
                "text": text,
                "send": "free",
            }))
        })
        .collect()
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
            SAID.iter()
                .any(|(ru, pt, en)| [ru, pt, en].iter().any(|said| why.starts_with(*said)))
        });
        if open(task) {
            if let Some(agent) = worker(task, crew, excluded) {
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
                "text": format!(
                    "The task \"{}\" ({id}) is waiting. {why}. Answer in {}.",
                    task["title"].as_str().unwrap_or_default(),
                    language_name(crew["locale"].as_str().unwrap_or_default()),
                ),
                "send": "now",
            }));
        }
    }
    if let Some(officer) = officer {
        letters.extend(result_letters(board, crew, excluded, officer));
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
            )
        })
        .flat_map(|task| {
            rows(task, "ownerIds")
                .filter_map(Value::as_str)
                .filter(|id| worker_is(task, id, crew, excluded))
                .map(|agent| work_letter(board, task, agent, None))
                .filter(|letter| task["status"] != "done" || letter["send"] == "free")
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

/// How many times the result was given back: each time the letters of the task are new ones.
pub(super) fn count_return(row: &mut Value) {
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
/// owner, it has three tries again.
fn not_copied(row: &mut Value, why: &str) {
    row["tries"] = json!(tries(row) + 1);
    if tries(row).is_multiple_of(3) {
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
    let row = next["items"]
        .as_array_mut()?
        .iter_mut()
        .find(|row| row["id"] == task)
        .filter(|row| open(row))?;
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
            row.as_object_mut()?.remove("remark");
            if let Some(hand_in) = hand_in {
                row["handIn"] = hand_in.clone();
                // Back to the agent by itself, three times at most: then the card says it.
                if hand_in["reason"] == "base_moved" && returns(row) < 3 {
                    row["status"] = json!("pending");
                    row["remark"] = json!(format!("{BASE_MOVED}{task}`."));
                    count_return(row);
                }
            }
        }
        // The mailbox has already tried three times.
        End::Gone => failed(row, 0),
        End::NoCopy(why) => not_copied(row, why),
    }
    Some(next)
}

#[cfg(test)]
#[path = "../tests/turns_tests.rs"]
mod tests;
