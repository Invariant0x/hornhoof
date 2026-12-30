//! What is asked of Slack beyond messages goes through the core's `channel.manage`; the ship has no client of its
//! own.

use super::engine::Engine;
use app_platform::ports::channel::revision;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SlackError {
    /// Slack's `error` string (`invalid_auth`, `channel_not_found`, ...), what the adapter said without one, or
    /// `None` when there was no answer.
    pub error: Option<String>,
    /// Seconds to wait before the same is asked again.
    pub retry_after: Option<u64>,
}

impl SlackError {
    pub fn unreachable() -> Self {
        Self {
            error: None,
            retry_after: None,
        }
    }

    pub fn is(&self, names: &[&str]) -> bool {
        self.error.as_deref().is_some_and(|e| names.contains(&e))
    }

    /// The app itself is refused: the token was revoked, replaced or never valid. Nothing is closed for it.
    pub fn app_refused(&self) -> bool {
        self.is(&[
            "invalid_auth",
            "not_authed",
            "token_revoked",
            "account_inactive",
            "token_expired",
        ])
    }

    pub fn rate_limited(&self) -> bool {
        self.retry_after.is_some() || self.is(&["ratelimited", "rate_limited"])
    }

    /// The channel is gone or the bot may not post there any more: nothing more goes there.
    pub fn channel_gone(&self) -> bool {
        self.is(&[
            "channel_not_found",
            "is_archived",
            "not_in_channel",
            "user_not_found",
        ])
    }

    /// A refusal the same request will always get. Rate limits, a missing answer and a refused app are worth
    /// waiting for.
    pub fn permanent(&self) -> bool {
        self.error.is_some()
            && !self.app_refused()
            && !self.rate_limited()
            && !self.is(&["service_unavailable", "internal_error", "fatal_error", "request_timeout"])
    }
}

/// The receipt of the adapter as a result of Slack or its refusal.
fn said(receipt: &Value) -> Result<Value, SlackError> {
    let status = receipt["status"].as_str().unwrap_or_default();
    if status == "ok" {
        return Ok(receipt["result"].clone());
    }
    let named = receipt["slack_error"].as_str().or(match status {
        "auth_required" => Some("invalid_auth"),
        "rejected" | "unsupported" | "forbidden" => Some(status),
        _ => None,
    });
    let limited = receipt["reason"] == "rate_limited";
    let wait = receipt["retry_after_ms"].as_u64().map(|ms| ms.div_ceil(1000));
    Err(SlackError {
        error: named.map(str::to_owned),
        retry_after: limited.then(|| wait.unwrap_or(60)),
    })
}

impl Engine {
    /// One action of the adapter on a connection of this revision.
    pub(super) async fn manage(
        &self,
        connection: &str,
        revision: u64,
        action: &str,
        args: Value,
    ) -> Result<Value, SlackError> {
        // A new question has a new id, else the core gives the former answer.
        let number = self.asked.fetch_add(1, Ordering::Relaxed);
        let request = json!({
            "connection_id": connection,
            "revision": revision,
            "request_id": format!("{action}-{}-{number}", self.now()),
            "action": action,
            "args": args,
        });
        let receipt = self.core("channel.manage", request).await;
        said(&receipt.map_err(|_| SlackError::unreachable())?)
    }

    /// One action of the adapter in the connected workspace.
    pub(super) async fn slack(&self, action: &str, args: Value) -> Result<Value, SlackError> {
        let connection = self.connection().ok_or_else(SlackError::unreachable)?;
        let next = revision(self.doors(), &connection).await;
        let revision = next.map_err(|_| SlackError::unreachable())? - 1;
        self.manage(&connection, revision, action, args).await
    }
}

/// A bot token as Slack gives it: `xoxb-`, then digits and letters joined by dashes.
pub(crate) fn token_shape(token: &str) -> bool {
    token.strip_prefix("xoxb-").is_some_and(|rest| {
        (15..=200).contains(&rest.len())
            && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}
