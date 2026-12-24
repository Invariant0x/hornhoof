//! F73: the duty engineer's round, every ten minutes.

use std::time::Duration;

const TICK: Duration = Duration::from_secs(10 * 60);

pub(super) fn start(worker: app_platform::work::Dispatch) {
    let port = worker.port();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let port = port.clone();
            let _ = tokio::task::spawn_blocking(move || super::api::round(&port)).await;
        }
    });
}
