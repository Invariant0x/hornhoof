//! At the start of the server the refusals that were counted but not yet written (a restart came before the window of
//! the principal closed) become their `suppressed` links.
use app_platform::work::Dispatch;

pub(super) fn start(_worker: Dispatch) {
    super::api::flush_pending_at_start();
}
