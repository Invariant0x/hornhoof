//! The round is given to the one timer of the ship.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    app_platform::ports::round::give(super::api::round);
}
