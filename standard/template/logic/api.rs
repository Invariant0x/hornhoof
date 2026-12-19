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
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn returns_expected_contract() {
        let request = Request::get("/").body(Body::empty()).unwrap();
        let response = router().oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            serde_json::json!({ "ready": true })
        );
    }
}
