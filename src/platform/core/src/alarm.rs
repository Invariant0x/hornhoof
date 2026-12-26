//! Process-wide evacuation alarm for the single installed project.
//!
//! A producer (the captain's muster in `directions/ship/routines` today, the
//! emergency in `directions/ship/evacuation` later) raises an evacuation of some
//! compartments towards a safe one. Consumers (crew life, flight, sound) read
//! [`current`] and react without importing the producer. Producers persist
//! their own alarm and raise it again after a restart; this module only holds
//! the live value in memory.
//!
//! Every raise gets a new id, so a consumer that saw alarm `n` can tell that a
//! later alarm is a different event even if it covers the same rooms.

use std::collections::BTreeSet;
use std::sync::RwLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evacuation {
    /// Unique per raise within the process.
    pub id: u64,
    /// Compartments everyone must leave.
    pub rooms: BTreeSet<u8>,
    /// Where people gather; `None` lets each consumer choose the nearest room not evacuated.
    pub safe: Option<u8>,
    /// Stable reason key (for example `"muster"` or `"breach"`), never free text.
    pub reason: String,
    /// Who raised it (member id or slice id).
    pub by: String,
}

struct State {
    next: u64,
    current: Option<Evacuation>,
}

static STATE: RwLock<State> = RwLock::new(State {
    next: 1,
    current: None,
});

/// Raises an evacuation, replacing any current one, and returns its id.
/// An empty room set is refused (returns `None`).
pub fn raise(rooms: BTreeSet<u8>, safe: Option<u8>, reason: &str, by: &str) -> Option<u64> {
    if rooms.is_empty() || safe.is_some_and(|s| rooms.contains(&s)) {
        return None;
    }
    let mut state = STATE.write().ok()?;
    let id = state.next;
    state.next += 1;
    state.current = Some(Evacuation {
        id,
        rooms,
        safe,
        reason: reason.to_owned(),
        by: by.to_owned(),
    });
    Some(id)
}

/// Ends the evacuation with this id. A stale id never clears a newer alarm.
pub fn clear(id: u64) -> bool {
    let Ok(mut state) = STATE.write() else {
        return false;
    };
    if state.current.as_ref().is_some_and(|e| e.id == id) {
        state.current = None;
        return true;
    }
    false
}

/// The evacuation in force, if any.
pub fn current() -> Option<Evacuation> {
    STATE.read().ok().and_then(|s| s.current.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raise_replace_and_clear_only_by_the_live_id() {
        assert!(raise(BTreeSet::new(), None, "muster", "captain").is_none());
        assert!(raise(BTreeSet::from([10]), Some(10), "muster", "captain").is_none());
        let first = raise(BTreeSet::from([10]), Some(1), "muster", "captain").unwrap();
        let second = raise(
            BTreeSet::from([10, 12]),
            None,
            "breach",
            "directions/ship/evacuation",
        )
        .unwrap();
        assert_ne!(first, second);
        assert!(!clear(first), "a stale id must not clear the newer alarm");
        let live = current().unwrap();
        assert_eq!((live.id, live.reason.as_str()), (second, "breach"));
        assert!(clear(second));
        assert_eq!(current(), None);
    }
}
