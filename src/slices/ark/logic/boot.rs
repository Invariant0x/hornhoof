//! Background startup hook for `worlds/ship/ark`.
//! Starts the flight progression loop as soon as the ship exists in Play,
//! without waiting for the captain to open the Ark screen.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    super::api::start_live();
}
