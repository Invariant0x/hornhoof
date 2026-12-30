//! One-shot startup hook for `directions/ship/awakening`.
//! Publishes the shared crew handbook and releases any legacy game-suspended
//! task snapshot without spawning a background poller.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    super::api::start_live();
}
