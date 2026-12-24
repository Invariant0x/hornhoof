//! The latest authenticated bridge read covers all tabs of this installation.
//! No session list to clean up, and no clock or lease survives a process restart.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Notify;

const TICK: Duration = Duration::from_millis(500);
// The client polls every 1.5 s. Tolerate one missed poll plus network jitter.
const GRACE: Duration = Duration::from_secs(4);
pub const IDLE: Duration = Duration::from_secs(20);
const MAX_STEP: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Watch {
    expires: Option<Instant>,
    last: Option<(Instant, u64)>,
    unseen: Duration,
    pub wake: Arc<Notify>,
}

impl Watch {
    pub fn visible(&self, now: Instant) -> bool {
        self.expires.is_some_and(|end| now < end)
    }

    pub fn delay(&self, now: Instant) -> Duration {
        if self.visible(now) { TICK } else { IDLE }
    }

    fn elapsed(&mut self, now: Instant, epoch: u64, paused: bool) -> Duration {
        // A Stop followed by a quick resume also changes the epoch. Never
        // attribute time across that boundary to either the clock or a step.
        match self.last.replace((now, epoch)) {
            Some((at, previous)) if previous == epoch && !paused => {
                now.saturating_duration_since(at)
            }
            _ => Duration::ZERO,
        }
    }

    pub fn visit(&mut self, now: Instant, epoch: u64, paused: bool) {
        if !self.visible(now) {
            let gap = self.elapsed(now, epoch, paused);
            self.unseen += gap;
            // notify_one retains a permit even if the worker is still doing I/O.
            self.wake.notify_one();
        }
        self.expires = Some(now + GRACE);
    }

    /// None means metadata only. Polls themselves never consume an active step.
    pub fn sample(&mut self, now: Instant, epoch: u64, paused: bool) -> Option<f64> {
        let elapsed = self.elapsed(now, epoch, paused);
        if self.visible(now) && !paused {
            Some(elapsed.min(MAX_STEP).as_secs_f64())
        } else {
            self.unseen += elapsed;
            None
        }
    }

    pub fn take_gap(&mut self) -> f64 {
        std::mem::take(&mut self.unseen).as_secs_f64()
    }
}
