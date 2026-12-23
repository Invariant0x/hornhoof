//! Startup hook for `directions/ship/ark`.
//! Publishes persisted crew summary (`lost_ids`) and finishes any interrupted
//! cryo enrollment on boot without spawning a parallel flight timer.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    super::api::start_live();
}
