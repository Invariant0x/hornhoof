use axum::{Json, Router, routing::get};
use serde_json::Value;
use std::sync::LazyLock;

pub(super) static SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../contract/schema.json")).expect("built-in board contract")
});

pub(super) fn router() -> Router {
    Router::new().route("/", get(capabilities))
}

async fn capabilities() -> Json<Value> {
    let mut schema = SCHEMA.clone();
    schema["requiresAcceptance"] = Value::Bool(true);
    Json(schema)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn only_runtime_sources_can_be_proposed() {
        let Json(spec) = capabilities().await;
        assert_eq!(spec["version"], 2);
        assert_eq!(spec["requiresAcceptance"], true);
        assert!(spec.get("blocks").is_none());
        assert_eq!(spec["sources"]["status"], serde_json::json!(["group"]));
    }
}
