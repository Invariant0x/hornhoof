//! The server starts the way for the helper of this computer.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    super::api::start();
}
