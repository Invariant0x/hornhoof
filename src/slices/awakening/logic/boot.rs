//! Background startup hook for `worlds/ship/awakening`.
//! Publishes the shared crew handbook and watches active crew survival
//! so real crew tasks suspend automatically on zero active crew and
//! restore on awakening — even when the Awakening panel is closed.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    super::api::start_live();
}
