//! F54: carries the letters of the board between `shared/assignments`, which decides what is due and
//! what an answer does, and `shared/inbox`, which makes the turn. No state of its own: every tick reads
//! both anew, so a restart sends nothing twice.

use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

const TICK: Duration = Duration::from_secs(2);

/// The declared operations of another slice.
pub(super) trait Calls {
    /// `None` when the call did not go through.
    fn call(&self, slice: &str, op: &str, input: Value) -> Option<Value>;
}

/// Where each of the letters stands: `waiting`, `completed`, `gone` or `absent` (no such letter); null when
/// the mailbox cannot be asked. One question and one read of the box for each agent.
fn states(calls: &dyn Calls, letters: &[Value]) -> Vec<Value> {
    let mut boxes: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (n, letter) in letters.iter().enumerate() {
        let agent = letter["agent"].as_str().unwrap_or_default();
        boxes.entry(agent).or_default().push(n);
    }
    let mut told = vec![Value::Null; letters.len()];
    for (agent, held) in boxes {
        let ids: Vec<&Value> = held.iter().map(|&n| &letters[n]["id"]).collect();
        let input = json!({ "agent": agent, "requestIds": ids });
        let Some(answer) = calls.call("shared/inbox", "answer", input) else {
            continue;
        };
        let answers = answer["answers"].as_array().into_iter().flatten();
        for (n, one) in held.into_iter().zip(answers) {
            told[n] = one.clone();
        }
    }
    told
}

/// Each letter with where it stands. A task's letter may lie with any of its assignees (`also`: the
/// owner's button chose one of them): the one whose box holds it is its agent. It is `absent` only when
/// every box says so.
fn found(calls: &dyn Calls, letters: &[Value]) -> Vec<(Value, Value)> {
    let mut asked = Vec::new();
    for (n, letter) in letters.iter().enumerate() {
        let others = letter["also"].as_array().into_iter().flatten();
        for agent in std::iter::once(&letter["agent"]).chain(others) {
            let mut one = letter.clone();
            one["agent"] = agent.clone();
            asked.push((n, one));
        }
    }
    let candidates: Vec<Value> = asked.iter().map(|(_, one)| one.clone()).collect();
    let mut found: Vec<Option<(Value, Value)>> = vec![None; letters.len()];
    for ((n, one), told) in asked.into_iter().zip(states(calls, &candidates)) {
        // Held beats unknown, unknown beats absent; the first assignee otherwise.
        let rank = |told: &Value| match told["state"].as_str() {
            Some("absent") => 0,
            None => 1,
            Some(_) => 2,
        };
        if found[n]
            .as_ref()
            .is_none_or(|(_, was)| rank(&told) > rank(was))
        {
            found[n] = Some((one, told));
        }
    }
    found.into_iter().flatten().collect()
}

fn send(calls: &dyn Calls, letter: &Value) -> bool {
    let mut input = json!({ "agent": letter["agent"], "id": letter["id"], "text": letter["text"] });
    // A letter with no turn (the decision asked of the one responsible) is a plain one.
    if letter["turn"].is_string() {
        input["task"] = json!({ "id": letter["taskId"], "turn": letter["turn"] });
        if letter["responsible"].is_string() {
            input["task"]["responsible"] = letter["responsible"].clone();
        }
    }
    calls.call("shared/inbox", "send", input).is_some()
}

/// Whether the board has written what it was told.
fn report(calls: &dyn Calls, letter: &Value, end: &str, told: &Value) -> bool {
    let mut input = json!({
        "taskId": letter["taskId"], "agent": letter["agent"], "id": letter["id"], "end": end,
    });
    if matches!(end, "gone" | "waits") && told["reason"].is_string() {
        input["why"] = told["reason"].clone();
    }
    if end == "answered" || end == "late" {
        input["answer"] = told["text"].clone();
        if told["handIn"].is_object() {
            input["handIn"] = told["handIn"].clone();
        }
    }
    calls
        .call("shared/assignments", "turn", input)
        .is_some_and(|said| said["outcome"] == "written")
}

/// One tick: tells the board what became of its letters, then puts the ones that are due.
pub(super) fn tick(calls: &dyn Calls, paused: bool) {
    let Some(due) = calls.call("shared/assignments", "due", json!({})) else {
        return;
    };
    // What is held by hand is taken off the box, paused or not.
    let mut held: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for one in due["held"].as_array().into_iter().flatten() {
        let agent = one["agent"].as_str().unwrap_or_default();
        held.entry(agent).or_default().push(&one["id"]);
    }
    for (agent, ids) in held {
        let input = json!({ "agent": agent, "ids": ids });
        calls.call("shared/inbox", "withdraw", input);
    }
    let mut busy = BTreeSet::new();
    let mut unsent = Vec::new();
    let letters = due["letters"].as_array().map_or(&[][..], Vec::as_slice);
    let found = found(calls, letters);
    for (letter, told) in &found {
        let agent = letter["agent"].as_str().unwrap_or_default();
        let task = letter["taskId"].is_string();
        match told["state"].as_str() {
            Some("absent") => unsent.push(letter),
            Some("completed") if task => {
                // A reply the mailbox no longer holds is no result: the task waits, nothing is run again.
                let end = if told["text"].as_str().is_some_and(|a| !a.is_empty()) {
                    "answered"
                } else {
                    "gone"
                };
                // The board has the reply: the mailbox need not keep its text.
                if report(calls, letter, end, told) && end == "answered" {
                    let input = json!({ "agent": letter["agent"], "id": letter["id"] });
                    calls.call("shared/inbox", "taken", input);
                }
            }
            Some("gone") if task => {
                report(calls, letter, "gone", told);
            }
            // Nobody can tell how the turn on the board's own letter ended: the captain hears it once, and the
            // letter lies closed under its number, so it is not put again.
            Some("gone") if told["reason"] == "outcome_unknown" => {
                let id = format!("{}-lost", letter["id"].as_str().unwrap_or_default());
                let word = json!({
                    "agent": letter["agent"], "person": "captain", "id": id, "text": due["lostWord"],
                });
                calls.call("shared/inbox", "tell", word);
            }
            Some("completed" | "gone") => {}
            // Waiting, or the mailbox cannot be asked: the agent gets nothing new.
            waiting => {
                // One that waits for its copy holds nothing back: other tasks and the keeper's word go.
                if told["reason"].is_null() {
                    busy.insert(agent);
                }
                // The mailbox takes the same letter once; one still waiting gets the task's new words. The one
                // of the owner's button keeps its own: the remark is in it only.
                if task && waiting == Some("waiting") && letter["send"] == "free" && !paused {
                    send(calls, letter);
                }
                if task && waiting.is_some() && letter["taken"] == false {
                    report(calls, letter, "started", &Value::Null);
                }
                // Why it waits goes onto the card.
                if task && told["reason"].is_string() {
                    report(calls, letter, "waits", told);
                }
            }
        }
    }
    // Somebody taken off a task: their answer goes to the board, a letter not yet taken goes off their box.
    let left = due["left"].as_array().map_or(&[][..], Vec::as_slice);
    for (letter, told) in self::found(calls, left) {
        match told["state"].as_str() {
            Some("completed" | "gone" | "absent") => {
                report(calls, &letter, "late", &told);
            }
            Some("waiting") => {
                let input = json!({ "agent": letter["agent"], "ids": [letter["id"]] });
                calls.call("shared/inbox", "withdraw", input);
            }
            _ => {}
        }
    }
    if paused {
        return;
    }
    // The board remembers who was told; the same id again tells nobody twice.
    for word in due["tell"].as_array().into_iter().flatten() {
        if calls.call("shared/inbox", "tell", word.clone()).is_some() {
            let person =
                json!({ "taskId": word["taskId"], "agent": word["person"], "id": word["id"] });
            report(calls, &person, "told", &Value::Null);
        }
    }
    for letter in unsent {
        let agent = letter["agent"].as_str().unwrap_or_default();
        // A letter the box does not take holds back none behind it: it is offered again at the next
        // tick, and no turn is paid for it.
        if letter["send"] == "free" && !busy.contains(agent) && send(calls, letter) {
            busy.insert(agent);
        }
    }
}

/// The owner's button "Start" (and "Return", with its remark).
pub(super) fn run_now(calls: &dyn Calls, paused: bool, asked: Value) -> Result<(), &'static str> {
    if paused {
        return Err("Work is paused");
    }
    let remarked = asked["remark"].is_string();
    let due = calls
        .call("shared/assignments", "due", asked)
        .ok_or("Tasks are unavailable now")?;
    let letter = due["letters"]
        .get(0)
        .ok_or("This task cannot be started now")?;
    let (held, told) = found(calls, std::slice::from_ref(letter)).remove(0);
    match told["state"].as_str() {
        Some("absent") => {}
        // The letter is already there: the tick was first. It carries no remark written now, so that one is not told as taken.
        Some("waiting") if held["agent"] == letter["agent"] && !remarked => return Ok(()),
        Some(_) => return Err("The agent is already doing this task"),
        None => return Err("The agent's mailbox is unavailable"),
    }
    if send(calls, letter) {
        Ok(())
    } else {
        Err("Could not put the letter in the mailbox")
    }
}

pub(super) struct Live;

impl Calls for Live {
    fn call(&self, slice: &str, op: &str, input: Value) -> Option<Value> {
        let me = app_platform::documents::crew_principal("task-turns", "Task turns");
        // The owner is a literal at each call: the canon reads who calls whom.
        match slice {
            "shared/inbox" => {
                app_platform::operations::call("shared/inbox", &me, op, input, super::resources())
            }
            _ => app_platform::operations::call(
                "shared/assignments",
                &me,
                op,
                input,
                super::resources(),
            ),
        }
        .ok()
    }
}

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    tokio::spawn(async {
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let _ = tokio::task::spawn_blocking(|| tick(&Live, app_core::pause::is_paused())).await;
        }
    });
}

#[cfg(test)]
#[path = "../tests/tick_tests.rs"]
mod tests;
