//! F69: a numbered letter to an agent of a machine of the fleet, from before its lane is asked until the work slice is told how it ended.
use super::{DataResult, Directory, Error, Result, Shared, answer_of, fleet, has_reply};
use app_core::access::Principal;
use axum::{Json, http::StatusCode};
use serde_json::{Value, json};

/// The answer to a letter that is under way already: the words and the code of a busy chat of `shared/providers`.
pub(super) fn busy() -> DataResult {
    let told = json!({"error": "An operation is already running, try again later", "code": "busy"});
    Ok((StatusCode::CONFLICT, Json(told)))
}

/// A numbered letter under way, held by (agent, number): a repeat of it meanwhile is not taken. When it is dropped the work slice is told how
/// it ended, if it gave a lane and that can be said, and then the number is free.
pub(super) struct Underway {
    dir: Shared,
    agent: String,
    pub(super) letter: fleet::LetterId,
    /// Whom the end is owed to: set when a lane is given, taken back when nothing can be said of the end.
    owed: Option<Principal>,
    reply: Option<String>,
    /// The machine answered the order: it had it, with a reply or without one.
    answered: bool,
}
impl Underway {
    /// A lane was given to this person for the letter: the work slice holds its mark until it is told.
    pub(super) fn began(&mut self, user: Principal) {
        self.owed = Some(user);
    }
    /// What the call of the letter was when it was finished, `None` when the book cannot say.
    pub(super) fn ended(&mut self, ended: Option<fleet::Ended>) {
        match ended {
            // The machine never had the order: there is no reply and there will be none.
            Some(fleet::Ended::Queued) => {}
            Some(fleet::Ended::Answered(data)) => {
                self.answered = true;
                self.reply = reply_of(&data);
            }
            // The machine had it and gave no answer, or what became of it cannot be known: the mark stays.
            Some(fleet::Ended::Given | fleet::Ended::Gone) | None => self.owed = None,
        }
    }
}
/// The reply in what a machine said, when the person gets it as an answer with a text.
fn reply_of(data: &Value) -> Option<String> {
    let (status, Json(body)) = answer_of(data).ok()?;
    if status != StatusCode::OK || !has_reply(&body) {
        return None;
    }
    body["reply"].as_str().map(str::to_owned)
}
impl Drop for Underway {
    fn drop(&mut self) {
        if let Some(user) = &self.owed {
            let mut input = json!({"agent": self.agent, "request": self.letter});
            if let Some(reply) = &self.reply {
                input["reply"] = json!(reply);
            }
            // Still owed and not answered: the machine never got the order, whether it was not queued or was taken out of the queue.
            if !self.answered {
                input["unsent"] = json!(true);
            }
            let kept = (self.dir.done().0)(user, input);
            // Without the operation, or with any other answer, the reply is not kept; the person gets it all the same. The line says
            // nothing of the letter.
            if self.reply.is_some()
                && !matches!(&kept, Ok(answer) if *answer == json!({"kept": true}))
            {
                eprintln!("machines: the reply of a letter was not kept for a repeat");
            }
        }
        // Last: a repeat that came before the work slice was told would be given a lane.
        if let Ok(mut held) = self.dir.letters.lock() {
            held.remove(&(
                std::mem::take(&mut self.agent),
                std::mem::take(&mut self.letter.id),
            ));
        }
    }
}
/// The number of the letter of a call, as it was found.
pub(super) enum Taken {
    /// It is this call's now; `None` for a letter without one.
    Free(Option<Underway>),
    /// A call with it is under way.
    Busy,
}
impl Directory {
    /// Takes the number (`requestId`) of a letter of an agent, with the task it is of.
    pub(super) fn take_letter(
        self: &std::sync::Arc<Self>,
        agent: &str,
        request: &Value,
        task: Option<&str>,
    ) -> Result<Taken> {
        let Some(id) = request.get("requestId").and_then(Value::as_str) else {
            return Ok(Taken::Free(None));
        };
        let key = (agent.to_owned(), id.to_owned());
        if !self.letters.lock().map_err(|_| Error::STORAGE)?.insert(key) {
            return Ok(Taken::Busy);
        }
        // Made only when the number is taken: dropping one frees it.
        Ok(Taken::Free(Some(Underway {
            dir: self.clone(),
            agent: agent.to_owned(),
            letter: fleet::LetterId {
                id: id.to_owned(),
                task: task.map(str::to_owned),
            },
            owed: None,
            reply: None,
            answered: false,
        })))
    }
}
