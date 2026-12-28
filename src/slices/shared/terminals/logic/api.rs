use axum::{Json, Router, routing::get};
use serde::Serialize;

#[derive(Serialize)]
struct Capabilities {
    mode: &'static str,
    /// The console is the agent's own terminal, mirrored by the providers slice; this slice has no shell.
    transport: &'static str,
}

async fn capabilities() -> Json<Capabilities> {
    Json(Capabilities {
        mode: "bound-agent",
        transport: "mirror",
    })
}

pub(super) fn router() -> Router {
    Router::new().route("/", get(capabilities))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn terminal_endpoint_only_describes_the_host_contract() {
        let request = Request::post("/").body(Body::empty()).unwrap();
        assert_eq!(router().oneshot(request).await.unwrap().status(), 405);
        assert_eq!(capabilities().await.0.mode, "bound-agent");
        assert_eq!(capabilities().await.0.transport, "mirror");
    }
}
