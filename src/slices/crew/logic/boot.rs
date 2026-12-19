//! Server startup hook: the stored crew record is the truth about who was excluded; other slices
//! mirror it through `app_core::exclusion`, so it is published again after every restart.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    super::api::publish_stored();
}
