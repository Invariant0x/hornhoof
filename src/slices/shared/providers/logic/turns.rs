//! F70 without a ring (F70-NO-RING-CONTRACT.md §1): providers tells `shared/phones` when a turn with an identity (the
//! executor's work turn on a task with a copy) opens and closes, and phones asks providers nothing. An error of
//! phones never stops a turn: phones then knows no such turn, and the phone is not to be had in it.
use super::{phone_turn::Identity, task_copy::Call};
use app_core::access::Principal;
use serde_json::json;

/// providers itself, as its service member: an agent cannot open a turn for itself.
fn itself() -> Principal {
    app_platform::documents::crew_principal("providers", "Service")
}

/// The turn while it is held: dropped without [`Guard::over`] it is closed as cancelled.
pub(super) struct Guard {
    call: Call,
    token: String,
    answered: bool,
}

/// Tells phones that the turn of `who` is open, and returns before anything of the turn starts. The call is direct,
/// as the close is: phones keeps both in memory under a short lock.
pub(super) fn begin(call: Call, who: &Identity) -> Guard {
    let input = json!({ "agent": who.agent, "task": who.task, "turnToken": who.token });
    let _ = call(&itself(), "turn_opened", input);
    Guard {
        call,
        token: who.token.clone(),
        answered: false,
    }
}

impl Guard {
    /// The turn was answered.
    pub(super) fn over(mut self) {
        self.answered = true;
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let state = if self.answered { "over" } else { "cancelled" };
        let input = json!({ "turnToken": self.token, "state": state });
        let _ = (self.call)(&itself(), "turn_closed", input);
    }
}
