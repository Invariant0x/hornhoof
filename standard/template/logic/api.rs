use axum::{Json, Router, routing::get};
use serde::Serialize;

#[derive(Serialize)]
struct Response {
    ready: bool,
}

pub(super) fn router() -> Router {
    Router::new().route("/", get(|| async { Json(Response { ready: true }) }))
}

#[cfg(test)]
#[path = "../tests/api.rs"]
mod tests;
