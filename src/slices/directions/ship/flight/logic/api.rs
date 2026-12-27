use axum::{Json, Router, routing::get};
use serde_json::json;

pub(super) fn router() -> Router {
    Router::new().route(
        "/",
        get(|| async {
            Json(json!({
                "hull":"keel",
                "module":"pilot",
                "stations":[{"id":"helm","person":"mira"},{"id":"maintenance","person":"lev"}]
            }))
        }),
    )
}
