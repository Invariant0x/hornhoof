use axum::Router;

/// The radio plays in the browser; the slice adds no route of its own.
pub(super) fn router() -> Router {
    Router::new()
}
