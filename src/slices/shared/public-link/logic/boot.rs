pub(super) fn start(worker: app_platform::work::Dispatch) {
    tokio::spawn(super::api::maintain(worker.publication()));
}
