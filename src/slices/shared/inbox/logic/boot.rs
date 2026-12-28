//! Delivers the waiting letters on the server, with no tab open.

use std::sync::Arc;
use std::time::Duration;

use super::api::{core_turn, late_answers, off_tab_worker, shared};

const TICK: Duration = Duration::from_secs(2);

pub(super) fn start(worker: app_platform::work::Dispatch) {
    hear_late();
    super::api::turn_start::lay_files();
    tokio::spawn(async move {
        let runner: Arc<dyn off_tab_worker::OffTabRunner> =
            Arc::new(off_tab_worker::DispatchRunner::new(worker));
        tokio::spawn(core_turn::run(shared(), TICK));
        off_tab_worker::run(shared(), runner, TICK).await;
    });
}

/// Late answers are looked for beside the deliveries: a computer may take seconds to answer.
fn hear_late() {
    tokio::spawn(async {
        // One past the returns of computers looked at; nothing yet, so the start is a look too.
        let mut looked = 0;
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let returns = app_core::returns::count() + 1;
            if looked != returns && late_answers(&shared()).await {
                looked = returns;
            }
        }
    });
}
