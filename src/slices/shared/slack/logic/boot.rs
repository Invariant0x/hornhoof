//! Starts the loop of shared/slack once, at server start.

pub(super) fn start(worker: app_platform::work::Dispatch) {
    super::api::start(worker.port());
}
