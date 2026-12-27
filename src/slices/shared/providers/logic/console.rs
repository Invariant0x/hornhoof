//! Bookkeeping of the work a profile does for an employee: which (user, assistant) pairs a lane
//! has already answered, and whether a turn is running. It holds no screen: the terminal
//! mirror shows the CLI's own TUI (`mirror.rs`), never a tape written here.
use super::runtime;
use ring::digest::{SHA256, digest};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::Instant,
};

const MAX_COMPLETED: usize = 64;
const LANES: usize = 128;
/// The name of an agent's second line, for what colleagues, the board and the ship write: the first is left
/// to people, who so wait for nobody but a person. A line is named by nothing (the talk), by this, or by
/// its task, whose id holds no control character.
pub(super) const CREW: &str = "\ncrew";

/// The task of a line's name, when it is a task's line.
pub(super) fn of_task(line: Option<&str>) -> Option<&str> {
    line.filter(|line| *line != CREW)
}

/// Whether a terminal shows the crew's line rather than the talk's: only the crew's is at work, or it is
/// all there is. Each is whether that line is at work, `None` without one.
pub(super) fn shows_crew(talk: Option<bool>, crew: Option<bool>) -> bool {
    crew.map(|busy| (busy, false)) > talk.map(|busy| (busy, true))
}

/// Which of an agent's lines is shown, of those there are, each with whether it is at work: the talk's, unless
/// only the crew's is at work, or is all there is. With `tasks` (the duty engineer's look and key) a task's line at
/// work when neither of those is: it may stand on a question of its CLI.
pub(super) fn shown_line<'a>(lines: &[(Option<&'a str>, bool)], tasks: bool) -> Option<&'a str> {
    let busy = |line: Option<&str>| lines.iter().find(|l| l.0 == line).map(|l| l.1);
    let shown = Some(CREW).filter(|_| shows_crew(busy(None), busy(Some(CREW))));
    let task = lines
        .iter()
        .find(|l| tasks && l.1 && of_task(l.0).is_some());
    match task {
        Some(task) if busy(shown) != Some(true) => task.0,
        _ => shown,
    }
}
type Lane = Arc<Mutex<Session>>;
type Failure = axum::http::StatusCode;

pub(super) fn agent_id(id: &str) -> bool {
    runtime::filters::agent_id(id)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Talk,
    Crew,
    Task,
}

#[derive(Default)]
pub(super) struct Hub(Mutex<HashMap<(String, String, Kind), Lane>>);
impl Hub {
    fn lane(&self, profile: &str, agent: &str, kind: Kind) -> Result<Lane, Failure> {
        let mut map = self.0.lock().map_err(|_| Failure::BAD_GATEWAY)?;
        let key = (profile.into(), agent.into(), kind);
        if let Some(existing) = map.get(&key) {
            return Ok(existing.clone());
        }
        if map.len() >= LANES {
            let Some(old) = map
                .iter()
                .filter_map(|(key, lane)| {
                    if Arc::strong_count(lane) > 1 {
                        return None;
                    }
                    let s = lane.lock().ok()?;
                    (!s.busy).then_some((key.clone(), s.last))
                })
                .min_by_key(|(_, t)| *t)
                .map(|(key, _)| key)
            else {
                return Err(Failure::CONFLICT);
            };
            map.remove(&old);
        }
        Ok(map.entry(key).or_default().clone())
    }
    pub(super) fn busy(&self, id: &str) -> bool {
        self.busy_where(id, |_| true)
    }
    /// A turn of this agent on the profile, its talk's or a task's.
    pub(super) fn busy_of(&self, id: &str, agent: &str) -> bool {
        self.busy_where(id, |of| of == agent)
    }
    fn busy_where(&self, id: &str, whose: impl Fn(&str) -> bool) -> bool {
        self.0
            .lock()
            .map(|map| {
                map.iter()
                    .any(|((p, a, _), s)| p == id && whose(a) && s.lock().is_ok_and(|s| s.busy))
            })
            .unwrap_or(true)
    }
    pub(super) fn forget_agent(&self, agent: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(_, a, _), _| a != agent);
    }
    pub(super) fn forget(&self, id: &str) {
        if let Ok(mut map) = self.0.lock() {
            map.retain(|(p, ..), _| p != id)
        }
    }
    /// One turn at a time of each kind of line, named as [`CREW`] says: the talk, the crew's, a task's.
    pub(super) fn reserve(
        &self,
        profile: &str,
        agent: &str,
        line: Option<&str>,
    ) -> Result<Turn, Failure> {
        let kind = match line {
            None => Kind::Talk,
            Some(CREW) => Kind::Crew,
            Some(_) => Kind::Task,
        };
        let lane = self.lane(profile, agent, kind)?;
        {
            let mut session = lane.lock().map_err(|_| Failure::BAD_GATEWAY)?;
            if session.busy {
                return Err(Failure::CONFLICT);
            }
            session.busy = true;
            session.pending_user = None;
        }
        Ok(Turn {
            lane,
            agent: agent.into(),
            crew: kind == Kind::Crew,
        })
    }
}

pub(super) struct Turn {
    lane: Lane,
    pub agent: String,
    pub crew: bool,
}
impl Turn {
    /// The name of the line this turn goes on; `task` is the task it works on.
    pub(super) fn line<'a>(&self, task: Option<&'a str>) -> Option<&'a str> {
        task.or(self.crew.then_some(CREW))
    }
    /// The message this turn answers (its digest pairs it with the answer later).
    pub(super) fn begin(&self, text: &str) {
        if let Ok(mut s) = self.lane.lock() {
            s.pending_user = public_digest(text);
        }
    }
    /// The turn was answered: the pair counts as seen by the lane.
    pub(super) fn complete(&self, text: &str) {
        if let Ok(mut s) = self.lane.lock()
            && let (Some(user), Some(answer)) = (s.pending_user.take(), public_digest(text))
        {
            s.completed.push_back((user, answer));
            if s.completed.len() > MAX_COMPLETED {
                s.completed.pop_front();
            }
        }
    }
    /// A new lane starts without the earlier conversation: no pair counts as seen.
    pub(super) fn reset_completed(&self) {
        if let Ok(mut s) = self.lane.lock() {
            s.completed.clear();
        }
    }
    /// Returns the index in caller-supplied public history right after the
    /// latest exact already-successful (user, assistant) pair on this
    /// (profile, agent) lane, or 0 if no reliable match exists.
    pub(super) fn unseen_offset<'a>(
        &self,
        pairs: impl DoubleEndedIterator<Item = (usize, &'a str, &'a str)>,
    ) -> usize {
        let Ok(s) = self.lane.lock() else {
            return 0;
        };
        if s.completed.is_empty() {
            return 0;
        }
        for (end, user, assistant) in pairs.rev() {
            let (Some(u), Some(a)) = (public_digest(user), public_digest(assistant)) else {
                continue;
            };
            if s.completed.iter().any(|(cu, ca)| *cu == u && *ca == a) {
                return end;
            }
        }
        0
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        if let Ok(mut s) = self.lane.lock() {
            s.pending_user = None;
            s.busy = false;
            s.last = Some(Instant::now());
        }
    }
}
fn public_digest(text: &str) -> Option<[u8; 32]> {
    let clean: String = text
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return None;
    }
    let hash = digest(&SHA256, trimmed.as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(hash.as_ref());
    Some(out)
}

pub(super) fn visible(text: &str) -> String {
    text.lines()
        .map(|line| {
            let lower = line.to_ascii_lowercase();
            // A line of a sign-in goes whole, as does one that holds a secret.
            if app_core::secrets::hide(line, "") != line
                || [
                    "bearer ",
                    "access_token",
                    "refresh_token",
                    "authorization:",
                    "oauth/authorize?",
                    "api_key=",
                    "api-key:",
                    "user_code=",
                    "/o/oauth2/",
                ]
                .iter()
                .any(|key| lower.contains(key))
            {
                return "[…]".to_owned();
            }
            line.chars()
                .filter(|c| *c == '\t' || !c.is_control())
                .collect()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
#[derive(Default)]
struct Session {
    completed: VecDeque<([u8; 32], [u8; 32])>,
    pending_user: Option<[u8; 32]>,
    busy: bool,
    last: Option<Instant>,
}
