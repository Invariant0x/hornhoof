//! The captain's order to one person.

use app_core::access::Access;
use axum::{
    Extension, Json,
    extract::{State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    Failure, authorize, body, fail, failure, lock,
    model::{decision, steps},
    service::Shared,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OrderBody {
    id: String,
    steps: Vec<Value>,
}

/// The captain's click: the steps of a decision, carried out at once.
pub(super) async fn order(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    raw: Result<Json<OrderBody>, JsonRejection>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        authorize(&headers, access, true)?;
        let req = body(raw, "Expected JSON like {id, steps}")?;
        let order = decision::read(&json!({ "steps": req.steps })).filter(|d| !d.steps.is_empty());
        let Some(order) = order else {
            return Err(failure(StatusCode::UNPROCESSABLE_ENTITY, "Give the steps"));
        };
        let mut guard = lock(&shared)?;
        if guard.paused || app_core::pause::is_paused() {
            return Err(failure(
                StatusCode::CONFLICT,
                "The game is paused: nobody can be sent anywhere",
            ));
        }
        if !steps::order(&mut guard.state, &req.id, order) {
            return Err(failure(
                StatusCode::NOT_FOUND,
                "There is no such crew member",
            ));
        }
        guard.save();
        guard.watch.wake.notify_one();
        Ok(guard.snapshot())
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}
