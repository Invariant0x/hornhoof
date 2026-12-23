use app_core::access::Access;
use app_platform::access::OwnerOnly;
use axum::{
    Extension, Json, Router,
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

const OWNER_ONLY: OwnerOnly<'static> = OwnerOnly {
    sign_in: "Требуется локальный вход",
    local_only: "Решение по результату принимается только в локальном интерфейсе",
    no_user: "Войдите в проект",
    owner_only: "Решает о слиянии только капитан (владелец)",
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decide {
    value: String,
    head: String,
}

pub(super) fn router() -> Router {
    Router::new()
        .route("/", get(capabilities))
        .route("/{task}/decide", post(decide))
}

/// F54: a person who decides about a reviewed result answers on the task's card.
async fn decide(
    Path(task): Path<String>,
    access: Option<Extension<Access>>,
    Json(input): Json<Decide>,
) -> Response {
    let refuse =
        |status: StatusCode, error: &str| (status, Json(json!({ "error": error }))).into_response();
    if let Err((status, error)) = OWNER_ONLY.check(access) {
        return refuse(status, error);
    }
    if !matches!(input.value.as_str(), "merge" | "keep") {
        return refuse(StatusCode::BAD_REQUEST, "Слить или оставить веткой");
    }
    match super::operations::decide(&task, &input.value, &input.head)["outcome"].as_str() {
        Some("written") => StatusCode::NO_CONTENT.into_response(),
        _ => refuse(
            StatusCode::CONFLICT,
            "Результат изменился: посмотрите карточку ещё раз",
        ),
    }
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
