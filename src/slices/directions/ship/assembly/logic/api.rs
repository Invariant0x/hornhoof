use axum::{Json, Router, routing::get};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Capabilities {
    preview: bool,
    reduced_motion: bool,
    progress_source: &'static str,
}

async fn capabilities() -> Json<Capabilities> {
    Json(Capabilities {
        preview: true,
        reduced_motion: true,
        progress_source: "flight",
    })
}

pub(super) fn router() -> Router {
    Router::new().route("/", get(capabilities))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn describes_playback_without_creating_an_order() {
        let Json(features) = capabilities().await;
        assert_eq!(
            serde_json::to_value(features).unwrap(),
            serde_json::json!({
                "preview": true, "reducedMotion": true, "progressSource": "flight"
            })
        );
    }
}
