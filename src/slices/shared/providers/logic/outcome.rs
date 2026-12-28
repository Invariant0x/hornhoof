//! F72: how the turn of a letter ended, for a letter that stands blocked because its answer was lost, where no
//! turn of the core's program is named by its mark: what is kept (`replay.rs`) says it; no model is ever asked.
use super::{
    profiles::Target,
    replay::{self, Record as Kept, Replays},
};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Answered(String),
    Running,
    /// Proven never given to a client: it may be sent with the same id.
    NotSent,
    /// The client that was asked is gone and left no answer.
    Unanswered,
    /// The client itself recorded that it cut the turn off with no answer: it is over, wherever it ran.
    Interrupted,
    /// Not to be sent again; a later question may find the answer.
    Unknown,
}

pub(super) struct Asked<'a> {
    pub(super) agent: &'a str,
    /// The profile the letter was sent to.
    pub(super) profile: &'a str,
    pub(super) request: &'a str,
    pub(super) letter: replay::Letter,
    /// When the letter was first handed to this slice, in ms.
    pub(super) since: Option<u64>,
}

pub(super) fn outcome(
    replays: &Replays,
    asked: &Asked,
    target: impl Fn(&str) -> Option<Target>,
) -> Outcome {
    // A turn moved to another profile (a reserve) is kept under that one.
    let begun = replays.begun_on(asked.agent, asked.request);
    let profile = begun.as_deref().unwrap_or(asked.profile);
    let key = replay::key(profile, asked.agent, asked.request);
    match replays.record(&key, &asked.letter) {
        Kept::Running => Outcome::Running,
        Kept::Reply(reply) => Outcome::Answered(reply),
        // A turn with no answer is over only when whoever asked it is: one that lives may write on.
        Kept::Marked(_) if replays.earlier(&key, asked.since) => Outcome::Unanswered,
        Kept::Marked(_) | Kept::Unclear => Outcome::Unknown,
        Kept::Nothing => {
            // The memory comes first: a mark of this letter would be on the disk. A turn on another
            // computer's own sign-in is marked there: no mark here proves nothing of it.
            let unsent = asked
                .since
                .is_some_and(|since| replays.remembers_since(since));
            match unsent && begun.is_none() && target(profile).is_some() {
                true => Outcome::NotSent,
                false => Outcome::Unknown,
            }
        }
    }
}
