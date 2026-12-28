//! Rules for carrying conversations between the company and an outside service. Only `std`: no network, no
//! files, no JSON, no clock (the moment is an argument), no names of slices and no texts of refusals. The
//! transport of each service and the shape of its answers stay with the slice that talks to it.

use std::{collections::BTreeSet, future::Future, sync::Mutex};

/// The key of the group that is the whole crew's: the inbox keeps its talk, a service gives it its own place.
pub const LOUNGE: &str = "group:crew";

// ---------- state that is kept only after it was saved ----------

/// The state or its place of keeping cannot be used (a lock was poisoned, or the save failed).
#[derive(Debug, PartialEq, Eq)]
pub struct Unavailable;

/// A state that changes on a copy and is kept only when the copy was saved.
pub struct Journal<S> {
    state: Mutex<S>,
}

impl<S: Clone + PartialEq> Journal<S> {
    pub fn new(state: S) -> Self {
        Self {
            state: Mutex::new(state),
        }
    }

    pub fn read<T>(&self, f: impl FnOnce(&S) -> T) -> Result<T, Unavailable> {
        let state = self.state.lock().map_err(|_| Unavailable)?;
        Ok(f(&state))
    }

    /// Applies `f` to a copy. When the copy differs, `save` writes it (`true` when it was written) and only
    /// then it replaces the state. Nothing is written for a change that changed nothing.
    pub fn change<T>(
        &self,
        save: impl FnOnce(&S) -> bool,
        f: impl FnOnce(&mut S) -> T,
    ) -> Result<T, Unavailable> {
        let mut state = self.state.lock().map_err(|_| Unavailable)?;
        let mut next = state.clone();
        let out = f(&mut next);
        if next != *state {
            if !save(&next) {
                return Err(Unavailable);
            }
            *state = next;
        }
        Ok(out)
    }
}

// ---------- the token of a service ----------

/// The token and the state that goes with it change together: when the state cannot be saved, the former token
/// comes back. `refused` answers a token that cannot be kept, and then nothing changes.
pub fn with_token<T, E>(
    former: Option<String>,
    token: Option<&str>,
    set: impl Fn(Option<&str>) -> Result<(), ()>,
    refused: E,
    change: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    set(token).map_err(|()| refused)?;
    change().inspect_err(|_| {
        let _ = set(former.as_deref());
    })
}

// ---------- retry ----------

const RETRY_MAX_MS: u64 = 60_000;

/// Milliseconds to wait after `attempts` failures: one second, doubling, at most a minute.
pub fn backoff(attempts: u32) -> u64 {
    (1000u64 << attempts.min(6)).min(RETRY_MAX_MS)
}

/// The moment of the next try: what the service asked for (seconds) wins over the doubling.
pub fn retry_at(now: u64, attempts: u32, retry_after_secs: Option<u64>) -> u64 {
    let wait = retry_after_secs.map_or_else(|| backoff(attempts), |s| s.saturating_mul(1000));
    now.saturating_add(wait)
}

/// One more failed try: counted, and the next one put off.
pub fn postpone(attempts: &mut u32, next_at: &mut u64, now: u64, retry_after_secs: Option<u64>) {
    *attempts += 1;
    *next_at = retry_at(now, *attempts, retry_after_secs);
}

// ---------- the queue of sending ----------

/// The first entry of each key, as the list has them, when it is due. A first entry that waits holds the
/// ones behind it, so the order inside a key never changes.
pub fn due_heads<T: Clone, K: Ord>(
    items: &[T],
    key: impl Fn(&T) -> K,
    next_at: impl Fn(&T) -> u64,
    now: u64,
) -> Vec<T> {
    let mut seen = BTreeSet::new();
    items
        .iter()
        .filter(|item| seen.insert(key(item)))
        .filter(|item| next_at(item) <= now)
        .cloned()
        .collect()
}

/// What the company's feed gave for one portion: its lines, "begin again at the end" (the cursor fell out of
/// the history, 410) or nothing this time (any other answer, or none).
pub enum Page<V> {
    Lines(V),
    Restart,
    Skip,
}

pub fn page<V, E>(answer: Result<(u16, V), E>) -> Page<V> {
    match answer {
        Ok((200, lines)) => Page::Lines(lines),
        Ok((410, _)) => Page::Restart,
        _ => Page::Skip,
    }
}

/// Sends the due heads one by one, in order; a pause stops the walk before each of them.
pub async fn send_heads<T: Clone, K: Ord, F: Future<Output = ()>>(
    items: &[T],
    key: impl Fn(&T) -> K,
    next_at: impl Fn(&T) -> u64,
    now: u64,
    paused: impl Fn() -> bool,
    mut send: impl FnMut(T) -> F,
) {
    for item in due_heads(items, key, next_at, now) {
        if paused() {
            return;
        }
        send(item).await;
    }
}

// ---------- long texts ----------

/// What the inbox's answer to a message carried from a service means.
#[derive(Debug, PartialEq, Eq)]
pub enum Taken {
    Kept,
    Refused,
    /// The message stays and is offered again.
    Later,
}

/// A refusal closes a message only when the same request would always get it: a time limit, a paused
/// company (423) and too many requests wait.
pub fn taken<V, E>(answer: &Result<(u16, V), E>) -> Taken {
    match answer {
        Ok((200..300, _)) => Taken::Kept,
        Ok((408 | 423 | 429, _)) => Taken::Later,
        Ok((400..500, _)) => Taken::Refused,
        _ => Taken::Later,
    }
}

/// The text in pieces of at most `max` units (`measure` says how many one character is), after a line end
/// when one falls in the second half of a piece. A piece of only whitespace is left out: a messenger refuses
/// it. A character wider than `max` goes alone.
pub fn split(text: &str, max: usize, measure: fn(char) -> usize) -> Vec<String> {
    if max == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut used = 0;
        let mut end = rest.len();
        let mut line_end = None;
        for (at, c) in rest.char_indices() {
            let width = measure(c);
            if used > 0 && used + width > max {
                end = at;
                break;
            }
            if c == '\n' && used >= max / 2 {
                line_end = Some(at + 1);
            }
            used += width;
        }
        let cut = if end < rest.len() {
            line_end.unwrap_or(end)
        } else {
            end
        };
        if !rest[..cut].trim().is_empty() {
            out.push(rest[..cut].to_owned());
        }
        rest = &rest[cut..];
    }
    out
}

// ---------- who may be served ----------

/// What the company says about a person, as the slice got it from membership.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Person {
    pub active: bool,
    pub owner: bool,
}

/// Whether a linked person may be served now. The company's answer is the only thing that opens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    NotLinked,
    /// The company gave no answer: wait, neither serve nor refuse.
    Wait,
    /// The person is no longer active.
    Revoked,
    Pass(Person),
}

pub fn gate(linked: bool, person: Option<Person>) -> Gate {
    match (linked, person) {
        (false, _) => Gate::NotLinked,
        (true, None) => Gate::Wait,
        (true, Some(p)) if !p.active => Gate::Revoked,
        (true, Some(p)) => Gate::Pass(p),
    }
}

// ---------- the answer of an agent ----------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Wait,
    /// The text to send to the person.
    Send(String),
    /// Finished with nothing to send, or nobody may receive it any more.
    Done,
    /// It waits at a limit of the subscription: the person is told, once, and the answer is still waited for.
    Held,
    /// Nobody can tell how its turn ended: the person is told, and it is waited for no more.
    Unknown,
}

/// What to do with a letter in the state the inbox reports, for a person who is served. The answer is bare:
/// the slice names who speaks.
pub fn letter_reply(state: &str, text: Option<&str>) -> Reply {
    let text = text.filter(|t| !t.trim().is_empty());
    match (state, text) {
        ("completed", Some(text)) => Reply::Send(text.to_owned()),
        ("completed" | "abandoned", _) => Reply::Done,
        _ => Reply::Wait,
    }
}

/// Takes the letter's entry off the list of those waited for, as the reply says. `Wait` and `Held` leave the
/// list as it is; `Done` takes the entry off; `Send` takes it off and gives it back with the text to send.
/// An entry that is not there any more (taken off before) gives nothing and changes nothing.
pub fn settle<T>(
    awaiting: &mut Vec<T>,
    is: impl Fn(&T) -> bool,
    reply: Reply,
) -> Option<(T, String)> {
    let at = awaiting.iter().position(is)?;
    match reply {
        Reply::Wait | Reply::Held => None,
        Reply::Done | Reply::Unknown => {
            awaiting.remove(at);
            None
        }
        Reply::Send(text) => Some((awaiting.remove(at), text)),
    }
}

/// What the inbox says of one letter: its state and the text of the answer, if there is one.
pub struct Letter {
    pub state: String,
    pub text: Option<String>,
    /// It waits at a limit of the subscription.
    pub held: bool,
    /// It was closed because nobody can tell how its turn ended.
    pub unknown: bool,
}

/// The letters a service waits answers for. The slice knows its own entries, its people and its inbox calls;
/// the order of the walk and what each answer means is the contract's.
pub trait Answers {
    type Item;
    /// What a question about the letter needs (the person to ask as, say).
    type Served;
    fn waiting(&self) -> Vec<Self::Item>;
    /// `Ok` for a person who is served now; else why not (`NotLinked`, `Revoked`, `Wait`).
    fn serve(&self, item: &Self::Item) -> Result<Self::Served, Gate>;
    /// The letter, or `None` when the inbox did not answer.
    fn letter(
        &self,
        item: &Self::Item,
        served: &Self::Served,
    ) -> impl Future<Output = Option<Letter>> + Send;
    /// Puts the result in the slice's state: the entry off the list and, for `Send`, the line to send.
    fn settle(&self, item: &Self::Item, reply: Reply);
}

/// One walk over the waiting letters. Whom nobody serves any more is dropped; no answer of the company or of
/// the inbox waits; an answer is settled once.
pub async fn answers_once(a: &impl Answers) {
    for item in a.waiting() {
        let served = match a.serve(&item) {
            Ok(served) => served,
            Err(Gate::Wait) => continue,
            Err(_) => {
                a.settle(&item, Reply::Done);
                continue;
            }
        };
        let Some(letter) = a.letter(&item, &served).await else {
            continue;
        };
        let said = match letter_reply(&letter.state, letter.text.as_deref()) {
            Reply::Wait if letter.held => Reply::Held,
            Reply::Done if letter.unknown => Reply::Unknown,
            said => said,
        };
        if said != Reply::Wait {
            a.settle(&item, said);
        }
    }
}

// ---------- the order of a round ----------

const INCOMING_PER_ROUND: usize = 50;

/// The steps of one round of work. The slice does the steps; the order and the pause are here.
pub trait Round {
    fn paused(&self) -> bool;
    /// Takes the next incoming message; `false` when nothing is ready.
    fn incoming_once(&self) -> impl Future<Output = bool> + Send;
    fn answers_once(&self) -> impl Future<Output = ()> + Send;
    fn feed_once(&self) -> impl Future<Output = ()> + Send;
    fn send_ready(&self) -> impl Future<Output = ()> + Send;
}

/// A pause holds the whole round; then at most 50 incoming messages, the answers, the feed, the sending.
pub async fn round(r: &impl Round) {
    if r.paused() {
        return;
    }
    for _ in 0..INCOMING_PER_ROUND {
        if r.paused() || !r.incoming_once().await {
            break;
        }
    }
    r.answers_once().await;
    r.feed_once().await;
    r.send_ready().await;
}

#[path = "relay_feed.rs"]
mod feed;
pub use feed::*;

#[cfg(test)]
#[path = "relay_tests.rs"]
mod tests;
