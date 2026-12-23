use axum::{Json, Router, routing::get};
use serde_json::{Value, json};

pub(super) fn router() -> Router {
    Router::new().route("/", get(capabilities))
}

async fn capabilities() -> Json<Value> {
    Json(json!({
        "ownerOnly": true,
        "crewLayer": true,
        "cellPitch": super::document::CELL_PITCH,
        "doorClearance": super::document::DOOR_CLEARANCE,
        "items": super::document::item_count()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn capabilities_route_returns_metadata() {
        let req = Request::get("/").body(Body::empty()).unwrap();
        let res = router().oneshot(req).await.unwrap();
        assert_eq!(res.status(), 200);
        let bytes = to_bytes(res.into_body(), 4096).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["ownerOnly"], true);
        assert_eq!(body["items"], 14);
    }
}
