//! The captain's commands: hold, muster, an order to one person, putting a rearrangement back.

use std::{collections::BTreeSet, sync::Arc};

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
    DECOR, Failure, authorize, body, fail, failure, lock,
    model::{decision, steps},
    service::Shared,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HoldBody {
    id: String,
    hold: bool,
}

pub(super) async fn hold(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    raw: Result<Json<HoldBody>, JsonRejection>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        authorize(&headers, access, true)?;
        let req = body(raw, "Expected JSON like {id, hold}")?;
        let mut guard = lock(&shared)?;
        let Some(p) = guard.state.people.iter_mut().find(|p| p.id == req.id) else {
            return Err(failure(
                StatusCode::NOT_FOUND,
                "There is no such crew member",
            ));
        };
        p.hold = req.hold;
        guard.state.revision += 1;
        guard.save();
        Ok(guard.snapshot())
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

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
        let order = decision::read(&json!({ "steps": req.steps }).to_string())
            .filter(|d| !d.steps.is_empty());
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RevertBody {
    id: u64,
}

/// "Put back" under a rearrangement among the events.
pub(super) async fn revert(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    raw: Result<Json<RevertBody>, JsonRejection>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        let owner = authorize(&headers, access, true)?;
        let req = body(raw, "Expected JSON like {id}")?;
        let (undo, calls) = {
            let guard = lock(&shared)?;
            let undo = guard
                .state
                .events
                .iter()
                .find_map(|e| e.undo.clone().filter(|u| u.id == req.id));
            let Some(undo) = undo else {
                return Err(failure(
                    StatusCode::NOT_FOUND,
                    "There is nothing to put back",
                ));
            };
            (undo, Arc::clone(&guard.calls))
        };
        // The lock is not held while the decor record is written.
        let input = json!({ "code": undo.to.code, "from": undo.from, "to": undo.to });
        let answer = calls(DECOR, &owner, "revert", input)?;
        match answer["outcome"].as_str() {
            Some("written" | "unchanged") => {}
            Some("mismatch") => {
                return Err(failure(
                    StatusCode::CONFLICT,
                    "The furniture was moved again after the crew rearranged it",
                ));
            }
            _ => {
                let why = answer["message"].as_str();
                return Err(failure(
                    StatusCode::CONFLICT,
                    why.unwrap_or("It cannot be put back"),
                ));
            }
        }
        let mut guard = lock(&shared)?;
        for event in &mut guard.state.events {
            if event.undo.as_ref().is_some_and(|u| u.id == req.id) {
                event.undo = None;
            }
        }
        let code = undo.to.code.into();
        guard
            .state
            .event("captain", "reverted", &[("code", code)], None);
        guard.state.revision += 1;
        guard.save();
        Ok(guard.snapshot())
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MusterBody {
    rooms: Vec<u8>,
    safe: Option<u8>,
}

/// The captain's general muster: everybody leaves `rooms` for `safe` (or the nearest other room).
pub(super) async fn muster(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    raw: Result<Json<MusterBody>, JsonRejection>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        let owner = authorize(&headers, access, true)?;
        let req = body(raw, "Expected JSON like {rooms, safe?}")?;
        let mut guard = lock(&shared)?;
        if guard.paused || app_core::pause::is_paused() {
            return Err(failure(
                StatusCode::CONFLICT,
                "The game is paused: a general muster cannot be called",
            ));
        }
        let rooms: BTreeSet<u8> = req.rooms.iter().copied().collect();
        let known = |r: u8| guard.ctx.built(r);
        if rooms.is_empty()
            || !rooms.iter().all(|r| known(*r))
            || req.safe.is_some_and(|s| !known(s) || rooms.contains(&s))
        {
            return Err(failure(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Give existing rooms; the safe one cannot be on the evacuation list",
            ));
        }
        // Somebody has to be able to go somewhere: a built room that is not being evacuated (the safe one, if named).
        let somewhere = std::iter::once(1u8)
            .chain(guard.ctx.modules.iter().copied())
            .any(|r| !rooms.contains(&r) && req.safe.is_none_or(|s| s == r));
        if !somewhere {
            return Err(failure(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Nowhere to gather: there is no other room",
            ));
        }
        let by = owner.name.clone();
        let Some(id) = app_core::alarm::raise(rooms.clone(), req.safe, "muster", &by) else {
            return Err(failure(
                StatusCode::UNPROCESSABLE_ENTITY,
                "The general muster is not accepted",
            ));
        };
        guard.state.revision += 1;
        // The answer shows the muster that was called (the crew walks on the next tick).
        let mut snapshot = guard.snapshot();
        snapshot["alarm"] = json!({
            "id": id, "rooms": rooms, "safe": req.safe, "reason": "muster", "by": by,
        });
        if req.safe.is_none() {
            snapshot["alarm"].as_object_mut().map(|o| o.remove("safe"));
        }
        Ok(snapshot)
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

pub(super) async fn muster_clear(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        authorize(&headers, access, true)?;
        let mut guard = lock(&shared)?;
        if guard.paused || app_core::pause::is_paused() {
            return Err(failure(
                StatusCode::CONFLICT,
                "The game is paused: the all-clear cannot be given",
            ));
        }
        let Some(current) = app_core::alarm::current() else {
            return Err(failure(StatusCode::CONFLICT, "There is no alarm"));
        };
        app_core::alarm::clear(current.id);
        guard.state.revision += 1;
        Ok(guard.snapshot())
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}
