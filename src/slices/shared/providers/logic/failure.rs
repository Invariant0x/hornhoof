//! Why a failed turn is the owner's to act on: the `reason` of its 502. It is told by the kind of the failure (the
//! status a model answered with, a lane's [`Said::Limit`](super::lane::Said)), never by the words said of it.
//! Every other failure has no reason and is answered as ever.

/// The mark of a failure's words that carry their reason from the line to the answer of the turn.
const MARK: &str = "turn_failed:";

/// A reason the screen has words of its own for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reason {
    /// The limit is used up for now.
    Limit,
    /// The sign-in or the key is not accepted.
    SignIn,
}

impl Reason {
    /// The reason a model's status names: 429 the limit, 401 and 403 the sign-in; any other none.
    pub(super) fn of(status: u16) -> Option<Self> {
        match status {
            429 => Some(Self::Limit),
            401 | 403 => Some(Self::SignIn),
            _ => None,
        }
    }

    /// The `reason` of the answer.
    fn code(self) -> &'static str {
        match self {
            Self::Limit => "limit",
            Self::SignIn => "sign_in",
        }
    }
}

/// The words of a failed turn with their reason, for [`of`] to take apart again.
pub(super) fn marked(reason: Option<Reason>, said: String) -> String {
    match reason {
        Some(reason) => format!("{MARK}{}:{said}", reason.code()),
        None => said,
    }
}

/// F45: the mark of a turn the limit refused before any work, with when to ask again: it is answered as the
/// project's threshold is, so that its letter waits and goes out by itself.
const WAITS: &str = "turn_waits:";
pub(super) fn waits(until: i64, said: &str) -> String {
    format!("{WAITS}{until}:{said}")
}

/// `(until, words)` of [`waits`].
pub(super) fn waiting(error: &str) -> Option<(i64, &str)> {
    let (until, said) = error.strip_prefix(WAITS)?.split_once(':')?;
    Some((until.parse().ok()?, said))
}

/// F45: the words of a turn a lane failed. `until`: the limit refused it. After work the words go as they are,
/// with no mark to give the letter again; with nothing done a refused letter waits for its time.
pub(super) fn left(
    worked: bool,
    until: Option<i64>,
    reason: Option<Reason>,
    said: String,
) -> String {
    match until {
        _ if worked => said,
        Some(until) => waits(until, &said),
        None => marked(reason, said),
    }
}

/// Whether the same letter may be given again: the client refused the turn and nothing of it was done. A
/// task's turn (`task`) may have worked unseen, so only a limit known to have come first counts for it.
/// A busy line was never asked at all.
pub(super) fn nothing_done(error: &str, task: bool) -> bool {
    // A line that waits for its owner was given nothing.
    error == super::lane::BUSY
        || super::codex::never_asked(error)
        || super::consent::refused(error).is_some()
        || waiting(error).is_some()
        || !task && of(error).is_some()
}

/// The client said its sign-in is gone: in its own screen, or by the turn it failed.
pub(super) fn signed_out(error: &str) -> bool {
    super::consent::refused(error) == Some("login")
        || of(error).is_some_and(|(reason, _)| reason == Reason::SignIn.code())
}

/// The reason's code and the words of a marked failure; `None` for any other error.
pub(super) fn of(error: &str) -> Option<(&'static str, &str)> {
    let rest = error.strip_prefix(MARK)?;
    [Reason::Limit, Reason::SignIn]
        .into_iter()
        .find_map(|reason| {
            let said = rest.strip_prefix(reason.code())?.strip_prefix(':')?;
            Some((reason.code(), said))
        })
}

#[cfg(test)]
#[path = "../tests/failure_tests.rs"]
mod tests;
