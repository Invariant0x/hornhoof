//! One-shot startup hook for `directions/ship/awakening`: publishes the shared crew handbook without
//! spawning a background poller.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    super::api::start_live();
}
