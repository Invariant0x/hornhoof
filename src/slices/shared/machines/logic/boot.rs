//! F69 step 4A: starts the life of this installation as a computer of a fleet. Where the line of joining and the description of the
//! computer come from is the host's contract; until it names them the client has nothing to join and only waits. The `Port` for the
//! calls of the fleet (step 4C) comes from `worker.port()`: the client keeps it for the calls it does.

pub(super) fn start(worker: app_platform::work::Dispatch) {
    tokio::spawn(super::api::keep_client(worker.port()));
    tokio::spawn(super::api::keep_releasing());
}
