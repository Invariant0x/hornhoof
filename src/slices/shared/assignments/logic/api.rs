use axum::{Router, http::StatusCode, routing::get};

pub(super) fn router() -> Router {
    // A slice with a screen answers at its root.
    Router::new().route("/", get(async || StatusCode::NO_CONTENT))
}
