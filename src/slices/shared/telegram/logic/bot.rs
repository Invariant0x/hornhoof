//! What is asked of Telegram beyond messages goes through the core's `channel.manage`; the ship has no client of its
//! own.

use super::engine::Engine;
use app_platform::ports::channel::manage;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BotError {
    /// Telegram's error code as far as the core tells it, or `None` when Telegram did not answer.
    pub code: Option<u16>,
}

impl BotError {
    /// A refusal that the same request will always get. Only 429, no answer and a refused bot are worth waiting
    /// for.
    pub fn permanent(&self) -> bool {
        matches!(self.code, Some(c) if (400..500).contains(&c) && !matches!(c, 401 | 404 | 429))
    }
}

/// The receipt of the adapter as a result of Telegram or its refusal.
fn said(receipt: &Value) -> Result<Value, BotError> {
    let code = match receipt["status"].as_str() {
        Some("ok") => return Ok(receipt["result"].clone()),
        Some("rejected" | "unsupported" | "forbidden") => Some(400),
        Some("auth_required") => Some(401),
        _ if receipt["reason"] == "rate_limited" => Some(429),
        _ => None,
    };
    Err(BotError { code })
}

impl Engine {
    /// One action of the adapter on the connected bot.
    pub(super) async fn bot(&self, action: &str, args: Value) -> Result<Value, BotError> {
        let none = BotError { code: None };
        let Some(connection) = self.connection() else {
            return Err(none);
        };
        let asked = json!({ "connection_id": connection });
        let Ok(state) = self.core("channel.status", asked).await else {
            return Err(none);
        };
        self.ask(&connection, &state["revision"], action, args).await
    }

    /// One action of the adapter on a connection of this revision.
    pub(super) async fn ask(
        &self,
        connection: &str,
        revision: &Value,
        action: &str,
        args: Value,
    ) -> Result<Value, BotError> {
        // A new question has a new id, else the core gives the former answer.
        let number = self.asked.fetch_add(1, Ordering::Relaxed);
        let request = format!("{action}-{}-{number}", self.now());
        match manage(self.doors(), connection, revision, &request, action, args).await {
            Ok(receipt) => said(&receipt),
            Err(_) => Err(BotError { code: None }),
        }
    }
}

/// The bot's number in a token as @BotFather gives it: the number, a colon and the secret part.
pub(crate) fn token_id(token: &str) -> Option<i64> {
    let (id, secret) = token.split_once(':')?;
    let shaped = (1..=18).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit())
        && (20..=200).contains(&secret.len())
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    shaped.then(|| id.parse().ok())?
}
