use axum::{Json, Router, routing::get};
use serde_json::{Value, json};

// The preview is driven by the simulation's local clock. This endpoint
// declares its capabilities without persisting demo roster state.
async fn capabilities() -> Json<Value> {
    Json(json!({
        "clock": "simulation",
        "modes": ["work", "idle", "offline"],
        "commands": ["move", "sit", "post", "rest", "resume", "airlock"],
        "positions": "local",
        "rest": { "quarters": 10, "fallback": "mat" }
    }))
}

pub(super) fn router() -> Router {
    Router::new().route("/", get(capabilities))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rooms_without_bunks_still_allow_rest() {
        let Json(caps) = capabilities().await;
        assert_eq!(caps["rest"]["fallback"], "mat");
        assert_eq!(caps["clock"], "simulation");
        assert_eq!(caps["modes"], json!(["work", "idle", "offline"]));
    }
}
