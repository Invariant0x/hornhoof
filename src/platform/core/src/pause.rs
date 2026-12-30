//! Process-wide atomic pause gate for the single installed project.
//!
//! Only `shared/control` publishes authoritative pause transitions through [`set`].
//! Other slices must never import `shared/control` or each other; instead they
//! depend solely on `app_core::pause` to stop new work and abort or discard in-flight work.
//!
//! # Wiring stops in other slices
//!
//! 1. **Gate work before starting** (timers, scheduled ticks, background tasks, agent runs):
//!    ```no_run
//!    if app_core::pause::is_paused() {
//!        return;
//!    }
//!    let generation = app_core::pause::epoch();
//!    ```
//! 2. **Guard in-flight operations** before committing results, spawning follow-up steps,
//!    or executing side effects after an `await` or blocking call:
//!    ```no_run
//!    let generation = app_core::pause::epoch();
//!    // ... perform cancellable work ...
//!    if app_core::pause::paused_since(generation) {
//!        // Either still paused, or paused and quickly resumed while in flight.
//!        // Drop the result; do not commit or trigger follow-up work.
//!        return;
//!    }
//!    ```
//! 3. **Resume rules**: resuming never replays external operations with unknown outcomes
//!    and never catches up missed periodic ticks.

use std::sync::atomic::{AtomicU64, Ordering};

/// Single-word atomic pause state.
///
/// Parity encodes pause state (even = running, odd = paused). Every actual
/// pause/resume transition advances the counter by 1, so `paused_since(gen)`
/// detects both an active pause and a fast pause-then-resume cycle.
struct Switch(AtomicU64);

impl Switch {
    const fn new(paused: bool) -> Self {
        Self(AtomicU64::new(if paused { 1 } else { 0 }))
    }

    fn is_paused(&self) -> bool {
        (self.0.load(Ordering::Acquire) & 1) != 0
    }

    fn epoch(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    fn paused_since(&self, generation: u64) -> bool {
        let current = self.0.load(Ordering::Acquire);
        (current & 1) != 0 || current != generation
    }

    fn set(&self, paused: bool) -> u64 {
        let mut current = self.0.load(Ordering::Acquire);
        loop {
            if ((current & 1) != 0) == paused {
                return current;
            }
            let next = current.wrapping_add(1);
            match self
                .0
                .compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return next,
                Err(actual) => current = actual,
            }
        }
    }
}

static GLOBAL: Switch = Switch::new(false);

/// What every slice answers (503) to work asked for or cut short by a pause: one text, one code.
pub const REFUSED_MESSAGE: &str = "Work is paused";
pub const REFUSED_CODE: &str = "paused";
/// The same refusal for a call that had already begun when the pause came: its result is unknown
/// or paid for.
pub const REFUSED_STARTED_MESSAGE: &str = "Work is paused. The turn was interrupted";

/// Returns `true` when company work is currently paused.
pub fn is_paused() -> bool {
    GLOBAL.is_paused()
}

/// Returns the current monotonic pause epoch to snapshot before starting work.
pub fn epoch() -> u64 {
    GLOBAL.epoch()
}

/// Returns `true` if work is currently paused or was paused at any time since
/// `generation` was captured (including when paused and quickly resumed).
pub fn paused_since(generation: u64) -> bool {
    GLOBAL.paused_since(generation)
}

/// Publishes the authoritative pause state from the control slice.
/// Returns the resulting epoch.
pub fn set(paused: bool) -> u64 {
    let epoch = GLOBAL.set(paused);
    let hooks = ON_SET.lock().unwrap_or_else(|e| e.into_inner()).clone();
    hooks.iter().for_each(|hook| hook());
    epoch
}

static ON_SET: std::sync::Mutex<Vec<fn()>> = std::sync::Mutex::new(Vec::new());

/// Who is told at once that a pause was set or lifted.
pub fn on_set(hook: fn()) {
    ON_SET.lock().unwrap_or_else(|e| e.into_inner()).push(hook);
}

/// Moment of the last real resume in milliseconds. Independent of the epoch; 0 means None.
static RESUMED_AT_MS: AtomicU64 = AtomicU64::new(0);

/// Returns the published moment of the last real resume, or None if there was none.
pub fn last_resumed_at_ms() -> Option<u64> {
    match RESUMED_AT_MS.load(Ordering::Acquire) {
        0 => None,
        value => Some(value),
    }
}

/// Publishes the moment of the last real resume. Only shared/control calls this:
/// with Some(stamp) right before set(false) on a real resume, and at startup with the
/// saved last start time if it had at least one pause transition, otherwise with None.
/// Some(0) is indistinguishable from None. Does not touch set or epoch semantics.
pub fn publish_resume_at_ms(value: Option<u64>) {
    RESUMED_AT_MS.store(value.unwrap_or(0), Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_pause_and_quick_resume_invalidate_prior_generation() {
        let gate = Switch::new(false);
        assert!(!gate.is_paused());
        let before = gate.epoch();
        assert!(!gate.paused_since(before));

        let paused_epoch = gate.set(true);
        assert!(gate.is_paused());
        assert_ne!(paused_epoch, before);
        assert!(gate.paused_since(before));
        assert!(gate.paused_since(paused_epoch));

        let resumed_epoch = gate.set(false);
        assert!(!gate.is_paused());
        assert_ne!(resumed_epoch, paused_epoch);
        // Must stay invalidated across a fast pause-and-resume cycle.
        assert!(gate.paused_since(before));
        assert!(gate.paused_since(paused_epoch));
        // Fresh work started after resume is allowed.
        assert!(!gate.paused_since(resumed_epoch));
    }

    #[test]
    fn idempotent_set_preserves_epoch() {
        let gate = Switch::new(false);
        let initial = gate.epoch();
        assert_eq!(gate.set(false), initial);
        assert!(!gate.paused_since(initial));

        let paused = gate.set(true);
        assert_eq!(gate.set(true), paused);
        assert!(gate.is_paused());
        assert!(gate.paused_since(paused));
    }

    #[test]
    fn wraparound_preserves_paused_parity() {
        let gate = Switch(AtomicU64::new(u64::MAX));
        assert!(gate.is_paused());
        let paused_gen = gate.epoch();
        let next = gate.set(false);
        assert_eq!(next, 0);
        assert!(!gate.is_paused());
        assert!(gate.paused_since(paused_gen));
        assert!(!gate.paused_since(next));
    }

    #[test]
    fn global_functions_reflect_pause_and_fast_resume() {
        set(false);
        let g0 = epoch();
        assert!(!is_paused());
        assert!(!paused_since(g0));

        let g1 = set(true);
        assert!(is_paused());
        assert!(paused_since(g0));
        assert!(paused_since(g1));

        let g2 = set(false);
        assert!(!is_paused());
        assert!(paused_since(g0));
        assert!(paused_since(g1));
        assert!(!paused_since(g2));
    }

    #[test]
    fn publish_and_reset_resume_timestamp() {
        publish_resume_at_ms(None);
        assert_eq!(last_resumed_at_ms(), None);

        publish_resume_at_ms(Some(1_700_000_123_456));
        assert_eq!(last_resumed_at_ms(), Some(1_700_000_123_456));

        publish_resume_at_ms(Some(0));
        assert_eq!(last_resumed_at_ms(), None);

        publish_resume_at_ms(Some(42));
        assert_eq!(last_resumed_at_ms(), Some(42));

        publish_resume_at_ms(None);
        assert_eq!(last_resumed_at_ms(), None);
    }
}
