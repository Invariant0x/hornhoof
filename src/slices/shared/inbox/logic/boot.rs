//! Delivers the waiting letters on the server, with no tab open.

use std::sync::Arc;
use std::time::Duration;

use super::api::{off_tab_worker, shared};

const TICK: Duration = Duration::from_secs(2);

pub(super) fn start(worker: app_platform::work::Dispatch) {
    super::api::turn_start::lay_files();
    tokio::spawn(async move {
        let runner: Arc<dyn off_tab_worker::OffTabRunner> =
            Arc::new(off_tab_worker::DispatchRunner::new(worker));
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let _ = off_tab_worker::tick_once(&shared(), Arc::clone(&runner)).await;
            // Beside the loop: asking a client for its models takes seconds.
            tokio::spawn(off_tab_worker::hire_round(shared()));
        }
    });
}
