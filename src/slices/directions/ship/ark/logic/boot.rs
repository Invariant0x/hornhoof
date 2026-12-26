//! Startup hook for `directions/ship/ark`.
//! Publishes persisted crew summary (`lost_ids`), finishes any interrupted cryo enrollment on boot and
//! looks for a goal that failed for good. No flight timer: the flight is the company's clock.

use std::time::Duration;

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    super::api::start_live();
    tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let _ = tokio::task::spawn_blocking(super::api::watch_voyage).await;
        }
    });
}
