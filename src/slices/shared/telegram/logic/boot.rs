//! Starts polling Telegram and the worker of shared/telegram once, at server start.

pub(super) fn start(worker: app_platform::work::Dispatch) {
    super::api::start(worker.port());
}
