//! F73: the duty engineer's round, every ten minutes.

use std::time::Duration;

const TICK: Duration = Duration::from_secs(10 * 60);

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    tokio::spawn(async {
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let _ = tokio::task::spawn_blocking(super::api::round).await;
        }
    });
}
