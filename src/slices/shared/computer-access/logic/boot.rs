//! The server starts the way for the helper of this computer.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    app_core::crew_words::lay("computers.md", super::api::HOW);
    super::api::start();
}
