use app_core::access::Access;
use app_platform::access::OwnerOnly;
use axum::{
    Extension, Json, Router,
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use serde_json::json;

const OWNER_ONLY: OwnerOnly<'static> = OwnerOnly {
    sign_in: "Требуется локальный вход",
    local_only: "Задачи запускаются только в локальном интерфейсе",
    no_user: "Войдите в проект",
    owner_only: "Запускать задачи может только капитан (владелец)",
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Run {
    agent_id: String,
    remark: Option<String>,
}

pub(super) fn router() -> Router {
    Router::new().route("/{task}/run", post(run))
}

/// F54: puts the letter of the task; the turn and its result are the server's.
async fn run(
    Path(task): Path<String>,
    access: Option<Extension<Access>>,
    Json(input): Json<Run>,
) -> Response {
    let refuse =
        |status: StatusCode, error: &str| (status, Json(json!({ "error": error }))).into_response();
    if let Err((status, error)) = OWNER_ONLY.check(access) {
        return refuse(status, error);
    }
    let asked = json!({ "taskId": task, "agentId": input.agent_id, "remark": input.remark });
    let paused = app_core::pause::is_paused();
    match super::boot::run_now(&super::boot::Live, paused, asked) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => refuse(StatusCode::CONFLICT, error),
    }
}
