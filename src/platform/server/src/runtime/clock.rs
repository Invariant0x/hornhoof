//! Pause-aware deterministic simulation clock persisted per session.

use serde::{Deserialize, Serialize};

/// Serializable snapshot of a session's simulation clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockSnapshot {
    pub elapsed_ms: u64,
    pub tick: u64,
    pub paused: bool,
    pub pause_epoch: u64,
}

/// Monotonic simulation clock that advances only while unpaused.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SimClock {
    state: ClockSnapshot,
}

impl SimClock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_snapshot(state: ClockSnapshot) -> Self {
        Self { state }
    }

    pub fn snapshot(&self) -> ClockSnapshot {
        self.state
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.state.elapsed_ms
    }

    pub fn tick(&self) -> u64 {
        self.state.tick
    }

    pub fn is_paused(&self) -> bool {
        self.state.paused
    }

    pub fn pause_epoch(&self) -> u64 {
        self.state.pause_epoch
    }

    /// Idempotently pauses the clock; bumps `pause_epoch` only on active → paused.
    pub fn pause(&mut self) -> u64 {
        if !self.state.paused {
            self.state.paused = true;
            self.state.pause_epoch = self.state.pause_epoch.saturating_add(1);
        }
        self.state.pause_epoch
    }

    /// Idempotently resumes the clock.
    pub fn resume(&mut self) {
        self.state.paused = false;
    }

    /// Advances simulation time by `delta_ms` and increments `tick` by 1 if unpaused.
    /// Returns `None` without modifying state when paused.
    pub fn advance(&mut self, delta_ms: u64) -> Option<ClockSnapshot> {
        if self.state.paused {
            return None;
        }
        self.state.elapsed_ms = self.state.elapsed_ms.saturating_add(delta_ms);
        self.state.tick = self.state.tick.saturating_add(1);
        Some(self.state)
    }
}
