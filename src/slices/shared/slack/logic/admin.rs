//! The owner's side of shared/slack: the app and its token, other people's links and the decisions.
//! Everything here is on the local address and the owner's.

use super::engine::Engine;
use super::model;
use super::structure::admit_all;
use super::manage::token_shape;
use super::{Answer, Failure, slack_failure, storage};
use app_core::{access::Access, relay::with_token};
use app_platform::{
    access::captain,
    errors::{body, coded},
};
use axum::{
    Extension, Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    sync::Arc,
};

pub(super) fn panel(engine: &Engine) -> Result<Value, ()> {
    let refused: Vec<Value> = engine
        .refused
        .lock()
        .map_err(|_| ())?
        .iter()
        .map(|r| json!({ "name": r.name, "reason": r.reason }))
        .collect();
    // Who was excluded from the ship is not among the connected.
    let linked = engine.read(|s| s.links.keys().cloned().collect::<Vec<_>>())?;
    let mut gone = BTreeSet::new();
    for member in linked {
        if engine.person(&member).is_some_and(|p| !p.active) {
            gone.insert(member);
        }
    }
    engine.read(|s| {
        let links = s.links.iter().filter(|(m, _)| !gone.contains(*m));
        json!({
            // The queue is the core's: nothing waits or is unknown here.
            "noFiles": s.app.as_ref().is_some_and(|a| a.no_files),
            "privateStorage": engine.keep().can_hold_secret(),
            "links": links.map(|(m, l)| json!({ "memberId": m, "name": l.name })).collect::<Vec<_>>(),
            // Only the channels nothing goes to right now.
            "channels": s.channels.iter().filter_map(|(id, c)| {
                let reason = c.blocked.as_ref()?;
                Some(json!({ "channelId": id, "name": c.name, "reason": reason }))
            }).collect::<Vec<_>>(),
            "stuck": { "incoming": 0, "outgoing": 0 },
            "unknown": [],
            "refused": refused,
        })
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Connect {
    token: String,
}

/// Connects the app: the token is checked with Slack (`auth.test`), stored in the private place and never
/// in the state. Without a private place nothing is asked of Slack and nothing is written.
pub(super) async fn connect(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
    input: Result<Json<Connect>, JsonRejection>,
) -> Answer {
    captain(access)?;
    let token = body(input)?.token.trim().to_owned();
    if !token_shape(&token) {
        return Err(coded(StatusCode::BAD_REQUEST, "token_invalid"));
    }
    if !engine.keep().can_hold_secret() {
        return Err(coded(
            StatusCode::SERVICE_UNAVAILABLE,
            "slack_private_storage_missing",
        ));
    }
    let app = engine
        .identify(&token)
        .await
        .map_err(|e| slack_failure(&e))?;
    let now = engine.now();
    let refused = coded(
        StatusCode::SERVICE_UNAVAILABLE,
        "slack_private_storage_missing",
    );
    let former = engine.connection();
    let replaced = token_with_state(&engine, Some(&token), refused, |s| s.set_app(app, now))?;
    if let Some(former) = former.filter(|former| engine.connection().as_ref() != Some(former)) {
        let _ = engine.drop_connection(&former).await;
    }
    if replaced {
        engine.reset_runtime();
    } else {
        engine.set_status("idle");
    }
    Ok(Json(json!({})))
}

/// [`with_token`] on this slice's keeper and state.
/// Without a private place there is no token to keep, so its refusal stops nothing.
fn token_with_state<T>(
    engine: &Engine,
    token: Option<&str>,
    refused: Failure,
    f: impl FnOnce(&mut model::State) -> T,
) -> Result<T, Failure> {
    let keep = engine.keep();
    let set = |token: Option<&str>| match keep.set_token(token) {
        Err(()) if keep.can_hold_secret() => Err(()),
        _ => Ok(()),
    };
    let change = || engine.change(f).map_err(|_| storage());
    with_token(keep.token(), token, set, refused, change)
}

pub(super) async fn disconnect(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
) -> Answer {
    captain(access)?;
    // Held to the end, so the loop cannot give the token to the core again.
    let mut given = engine.given.lock().await;
    if let Some(connection) = engine.connection() {
        let dropped = engine.drop_connection(&connection).await;
        dropped.map_err(|e| slack_failure(&e))?;
        *given = None;
    }
    let now = engine.now();
    token_with_state(&engine, None, storage(), |s| {
        s.app = None;
        s.forget_workspace(now);
    })?;
    engine.reset_runtime();
    Ok(Json(json!({})))
}

pub(super) async fn revoke(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
    Path(member): Path<String>,
) -> Answer {
    captain(access)?;
    if !engine
        .change(|s| s.unlink(&member))
        .map_err(|_| storage())?
    {
        return Err(coded(StatusCode::NOT_FOUND, "not_found"));
    }
    admit_all(&engine).await;
    Ok(Json(json!({})))
}
