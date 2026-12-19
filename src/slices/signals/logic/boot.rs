//! Optional server startup hook for `worlds/ship/signals` (F58).
//!
//! Spawns the single in-process live comms watch loop once during real server
//! startup (never in unit tests). Strictly in-world: zero automatic inbox writes,
//! zero paid LLM activations, and zero external emails or messages.

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    super::api::start_live();
}
