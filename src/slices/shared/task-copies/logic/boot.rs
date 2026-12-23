//! At the start of the server the slice begins to make room as the storage monitor asks (F08): copies of finished
//! tasks are removed for what the monitor still finds over the threshold. And it begins to look for the heads
//! the one responsible has said to merge (F54).

use app_platform::work::Dispatch;

pub(super) fn start(_worker: Dispatch) {
    tokio::spawn(super::api::follow_the_limit());
    tokio::spawn(super::api::follow_the_decisions());
}
