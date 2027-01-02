//! F54: carries the letters of the board from `shared/assignments`, which decides what is due, into the
//! box of `shared/inbox`. No state of its own: the board remembers which letters the box has, and the box
//! takes the same letter once, so a restart sends nothing twice.

use serde_json::{Value, json};
use std::time::Duration;

const TICK: Duration = Duration::from_secs(2);

/// The declared operations of another slice.
pub(super) trait Calls {
    /// `None` when the call did not go through.
    fn call(&self, slice: &str, op: &str, input: Value) -> Option<Value>;
}

/// One tick: puts the letters that are due and tells the board which it has.
pub(super) fn tick(calls: &dyn Calls, paused: bool) {
    if paused {
        return;
    }
    let Some(due) = calls.call("shared/assignments", "due", json!({})) else {
        return;
    };
    // The box takes the same letter of a number once. One it does not take holds back none behind it: it
    // is offered again at the next tick.
    for letter in due["letters"].as_array().into_iter().flatten() {
        let input = json!({ "to": [letter["agent"]], "id": letter["id"], "text": letter["text"] });
        if calls.call("shared/inbox", "send", input).is_some() && letter["taskId"].is_string() {
            let input = json!({ "taskId": letter["taskId"], "id": letter["id"] });
            calls.call("shared/assignments", "sent", input);
        }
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
