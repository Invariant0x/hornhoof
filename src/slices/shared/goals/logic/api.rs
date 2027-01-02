use axum::Router;

/// The goal is read and written as a record (`document.rs`): there are no routes of its own.
pub(super) fn router() -> Router {
    Router::new()
}
