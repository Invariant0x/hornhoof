use axum::Router;

/// The assembly is drawn in the browser; the slice adds no route of its own.
pub(super) fn router() -> Router {
    Router::new()
}
