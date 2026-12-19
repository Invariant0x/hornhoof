//! Optional server startup hook for `worlds/ship/pathfinding` (F59).
//!
//! Advances active route transit legs according to active unpaused flight time
//! (103 km/s, never altering general ship speed). Never runs in unit tests and
//! never writes to `workspace/inbox`.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    super::api::start_live();
}
