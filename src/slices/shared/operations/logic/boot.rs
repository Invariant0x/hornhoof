//! F73: the duty engineer's round, every ten minutes, and between rounds a look for the engineer's answer.

use std::time::Duration;

const LOOK: Duration = Duration::from_secs(30);
/// Looks from one round to the next: ten minutes.
const ROUND: u32 = 20;

pub(super) fn start(worker: app_platform::work::Dispatch) {
    let port = worker.port();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(LOOK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        for look in (0..ROUND).cycle() {
            ticker.tick().await;
            let port = port.clone();
            // One after another, so the record has one writer.
            let _ = tokio::task::spawn_blocking(move || super::api::round(&port, look == 0)).await;
        }
    });
}
