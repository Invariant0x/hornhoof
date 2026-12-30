use axum::Router;

/// The arrangement is read and written through the document resource; the slice adds no route of its own.
pub(super) fn router() -> Router {
    Router::new()
}
