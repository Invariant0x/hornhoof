//! Rules for carrying conversations between the company and an outside service. Only `std`: no network, no
//! files, no JSON, no clock (the moment is an argument), no names of slices and no texts of refusals. The
//! transport of each service and the shape of its answers stay with the slice that talks to it.

use std::sync::Mutex;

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

#[cfg(test)]
#[path = "relay_tests.rs"]
mod tests;
