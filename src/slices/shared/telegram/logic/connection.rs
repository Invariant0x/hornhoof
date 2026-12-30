//! The bot's connection at the core, which keeps its token, asks Telegram for what comes and sends what goes.

use super::engine::Engine;
use app_platform::ports::channel::{disconnect, revision, standing};
use serde_json::{Value, json};

/// The adapter of the core that speaks to Telegram.
const ADAPTER: &str = "channel-telegram";

/// The connection of a bot at the core: another bot is another connection.
pub(super) fn connection_of(bot: i64) -> String {
    format!("telegram-{bot}")
}

/// Why a bot was not connected, as the page tells it.
#[derive(Debug, PartialEq)]
pub(super) enum Unconnected {
    TokenInvalid,
    Unreachable,
    Unsaved,
}

impl Engine {
    /// One question of the adapter about a connected bot; `Ok`: its receipt.
    async fn manage(
        &self,
        connection: &str,
        revision: u64,
        action: &str,
    ) -> Result<Value, Unconnected> {
        let asked = json!({
            "connection_id": connection,
            "revision": revision,
            "request_id": format!("{action}-{revision}"),
            "action": action,
            "args": {},
        });
        let said = self.core("channel.manage", asked).await;
        said.map_err(|_| Unconnected::Unreachable)
    }

    /// Gives the core the token and keeps the bot Telegram names by it. The token stays at the core alone.
    pub(super) async fn connect(&self, id: i64, token: &str) -> Result<String, Unconnected> {
        let connection = connection_of(id);
        let revision = revision(self.doors(), &connection).await;
        let revision = revision.map_err(|_| Unconnected::Unreachable)?;
        let asked = json!({
            "connection_id": connection,
            "adapter": ADAPTER,
            "config_ref": connection,
            "revision": revision,
            "config": { "bot_token": token },
        });
        let connected = self.core("channel.connect", asked).await;
        connected.map_err(|_| Unconnected::Unreachable)?;
        match self.settle(&connection, revision).await {
            Ok((bot, username)) => self.keep_bot(bot, &username).await.map(|()| username),
            Err(why) => {
                // The core has given the former token of this bot up, so it is connected no more.
                let _ = disconnect(self.doors(), &connection).await;
                let _ = self.change(|s| s.connected &= !s.is_bot(id));
                Err(why)
            }
        }
    }

    /// Asks Telegram who the bot is and lets go of a webhook, which would keep updates from the core.
    async fn settle(&self, connection: &str, revision: u64) -> Result<(i64, String), Unconnected> {
        let me = self.manage(connection, revision, "get_me").await?;
        match me["status"].as_str() {
            Some("ok") => {}
            Some("auth_required") => return Err(Unconnected::TokenInvalid),
            _ => return Err(Unconnected::Unreachable),
        }
        let me = &me["result"];
        let (Some(id), Some(username)) = (me["id"].as_i64(), me["username"].as_str()) else {
            return Err(Unconnected::TokenInvalid);
        };
        let webhook = self.manage(connection, revision, "delete_webhook").await?;
        if webhook["status"] != "ok" {
            return Err(Unconnected::Unreachable);
        }
        Ok((id, username.to_owned()))
    }

    async fn keep_bot(&self, id: i64, username: &str) -> Result<(), Unconnected> {
        let former = self.connected_bot().filter(|former| *former != id);
        let now = self.now();
        let kept = self.change(|s| {
            // What was written while no bot was connected is not raised.
            if !s.connected {
                for link in s.links.values_mut() {
                    link.after = Some(now);
                }
            }
            s.connected = true;
            s.set_bot(id, username)
        });
        if kept.is_err() {
            let _ = disconnect(self.doors(), &connection_of(id)).await;
            return Err(Unconnected::Unsaved);
        };
        if let Some(former) = former {
            let _ = disconnect(self.doors(), &connection_of(former)).await;
        }
        self.reset_runtime();
        Ok(())
    }

    /// The bot, its groups and the topics stay: Telegram does not say them again when the same bot comes back.
    pub(super) async fn disconnect(&self) -> Result<(), Unconnected> {
        if let Some(bot) = self.connected_bot() {
            let dropped = disconnect(self.doors(), &connection_of(bot)).await;
            dropped.map_err(|_| Unconnected::Unreachable)?;
            let kept = self.change(|s| s.connected = false);
            kept.map_err(|_| Unconnected::Unsaved)?;
        }
        self.reset_runtime();
        Ok(())
    }

    /// The word of the page for how the connected bot stands, by what the core last heard of Telegram.
    pub(super) async fn status(&self) -> &'static str {
        let Some(connection) = self.connection() else {
            return "idle";
        };
        let Some(state) = standing(self.doors(), &connection).await else {
            return "telegram_unreachable";
        };
        match (state["status"].as_str(), state["reason"].as_str()) {
            (Some("auth_required"), _) => "token_revoked",
            (_, Some("bot_taken")) => "bot_taken",
            (_, Some("telegram_unreachable")) => "telegram_unreachable",
            _ => "running",
        }
    }
}
