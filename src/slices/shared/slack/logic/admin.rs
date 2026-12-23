//! The owner's side of shared/slack: the app and its token, other people's links and the decisions.
//! Everything here is on the local address and the owner's.

use super::engine::Engine;
use super::model::Consent;
use super::structure::admit_all;
use super::web::token_shape;
use super::{Answer, body, fail, ok, owner, slack_failure, storage};
use app_core::access::Access;
use axum::{
    Extension, Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) fn panel(engine: &Engine, token: bool) -> Result<Value, ()> {
    let refused: Vec<Value> = engine
        .refused
        .lock()
        .map_err(|_| ())?
        .iter()
        .map(|r| json!({ "name": r.name, "reason": r.reason }))
        .collect();
    engine.read(|s| {
        json!({
            "tokenStored": token,
            "privateStorage": engine.keep().can_hold_secret(),
            "links": s.links.iter().map(|(m, l)| json!({
                "memberId": m, "name": l.name, "slackId": l.slack_id, "linkedAt": l.linked_at,
            })).collect::<Vec<_>>(),
            "channels": s.channels.iter().map(|(id, c)| json!({
                "channelId": id, "name": c.name, "reason": c.blocked.as_deref().unwrap_or("working"),
            })).collect::<Vec<_>>(),
            // Letters that already failed once: a fresh one is only on its way.
            "stuck": {
                "incoming": s.incoming.iter().filter(|i| i.attempts > 0).count(),
                "outgoing": s.outgoing.iter().filter(|o| o.attempts > 0).count(),
            },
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
    owner(access)?;
    let token = body(input)?.token.trim().to_owned();
    if !token_shape(&token) {
        return Err(fail(StatusCode::BAD_REQUEST, "token_invalid"));
    }
    if !engine.keep().can_hold_secret() {
        return Err(fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "slack_private_storage_missing",
        ));
    }
    let app = engine
        .identify(&token)
        .await
        .map_err(|e| slack_failure(&e))?;
    let before = engine.keep().token();
    engine.keep().set_token(Some(&token)).map_err(|_| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "slack_private_storage_missing",
        )
    })?;
    let shown = json!({ "team": app.team, "botName": app.bot_name });
    let now = engine.now();
    let replaced = match engine.change(|s| s.set_app(app, now)) {
        Ok(replaced) => replaced,
        Err(()) => {
            let _ = engine.keep().set_token(before.as_deref());
            return Err(storage());
        }
    };
    engine.set_status("idle");
    ok(json!({ "app": shown, "replaced": replaced }))
}

pub(super) async fn disconnect(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
) -> Answer {
    owner(access)?;
    let _ = engine.keep().set_token(None);
    engine
        .change(|s| {
            s.app = None;
            s.consent = Consent::default();
            s.codes.clear();
            s.pending.clear();
            s.channels.clear();
            s.cursors.clear();
            s.seen.clear();
            s.incoming.clear();
            s.awaiting.clear();
            s.outgoing.clear();
            for link in s.links.values_mut() {
                link.threads.clear();
                link.heard.clear();
            }
        })
        .map_err(|_| storage())?;
    ok(json!({ "app": null }))
}

pub(super) async fn revoke(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
    Path(member): Path<String>,
) -> Answer {
    owner(access)?;
    if !engine
        .change(|s| s.unlink(&member))
        .map_err(|_| storage())?
    {
        return Err(fail(StatusCode::NOT_FOUND, "not_found"));
    }
    admit_all(&engine).await;
    ok(json!({ "state": "none" }))
}
