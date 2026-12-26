//! The turns of agents that run now: a server that leaves for another version or stops lets no new one begin.
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

static TURNS: AtomicUsize = AtomicUsize::new(0);
/// The counter of a server that leaves: no turn begins any more.
const CLOSED: usize = usize::MAX;

/// A turn of an agent that is running, counted until it is dropped. A turn has no time limit.
pub struct Turn(());
impl Drop for Turn {
    fn drop(&mut self) {
        // A stop closes the door over turns that still run: it stays closed.
        let _ = TURNS.fetch_update(SeqCst, SeqCst, |n| (n != CLOSED).then(|| n - 1));
    }
}

/// None once the server leaves for another version: the turn is refused, and its letter waits.
pub fn turn() -> Option<Turn> {
    TURNS
        .fetch_update(SeqCst, SeqCst, |n| (n != CLOSED).then(|| n + 1))
        .ok()
        .map(|_| Turn(()))
}

/// Closes the door to turns if none runs, in one step; true when it is closed.
pub(crate) fn close_turns() -> bool {
    TURNS.compare_exchange(0, CLOSED, SeqCst, SeqCst).is_ok() || TURNS.load(SeqCst) == CLOSED
}

/// The stop of the process by a signal: the door closes at once, whatever runs.
pub fn stop_turns() {
    TURNS.store(CLOSED, SeqCst);
}

/// Whether the server is going, for another version or on a signal: the door to turns is closed for good.
pub fn leaving() -> bool {
    TURNS.load(SeqCst) == CLOSED
}

/// How many turns run: for a test of what must not be cut by an update.
#[cfg(any(test, feature = "test-support"))]
pub fn running() -> usize {
    TURNS.load(SeqCst)
}

/// For the test that closes the door: the other tests of the process have turns of their own.
#[cfg(test)]
pub(crate) fn open_turns() {
    TURNS.store(0, SeqCst);
}
