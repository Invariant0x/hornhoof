use axum::{Json, Router, routing::get};
use serde_json::{Value, json};

pub(super) fn router() -> Router {
    Router::new().route("/", get(capabilities))
}

async fn capabilities() -> Json<Value> {
    Json(json!({
        "views": ["board", "list", "people", "goals"],
        "filters": ["status", "owner", "subscription"],
        "statuses": ["pending", "active", "blocked", "done", "cancelled", "handed-off"],
        "guided": { "create": false, "manualStatus": false }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn guided_steps_exclude_manual_completion_and_creation() {
        let Json(meta) = capabilities().await;
        assert_eq!(meta["views"], json!(["board", "list", "people", "goals"]));
        assert_eq!(meta["guided"], json!({"create":false,"manualStatus":false}));
    }
}
