//! One look of the loop: what appeared in the Centre goes to Slack, who may no longer read a group leaves its
//! channel, and whether Slack still takes the app.

use super::engine::Engine;
use super::manage::SlackError;
use super::structure::{Connection, admit, connection, keep_up, seen};

impl Engine {
    pub async fn look_once(&self) -> Result<(), SlackError> {
        // What this look is answered is kept for this connection alone.
        let Ok((app, started)) = self.read(|s| (s.app.clone(), connection(s))) else {
            return Err(SlackError::unreachable());
        };
        let Some(app) = app.filter(|_| self.connection().is_some()) else {
            self.set_status("idle");
            return Ok(());
        };
        self.configure().await?;
        let status = self.heard().await;
        if status == "running" {
            keep_up(self).await;
            // What the look made is listened to at once.
            self.configure().await?;
            self.hold_rights(&started).await?;
            self.carry().await;
        }
        if self.still_connected(&app) {
            self.set_status(status);
        }
        Ok(())
    }

    /// As soon as the rights on the ship change, who may not read a group leaves its channel, in a pause too.
    /// A refused app and a rate limit stop the look; a channel Slack will always refuse is blocked with its
    /// code; anything else waits for the next look.
    async fn hold_rights(&self, started: &Connection) -> Result<(), SlackError> {
        let bound: Vec<(String, String)> = self
            .read(|s| {
                s.channels
                    .iter()
                    .filter(|(_, c)| c.blocked.is_none())
                    .filter_map(|(id, c)| Some((id.clone(), c.conversation.clone()?)))
                    .collect()
            })
            .map_err(|_| SlackError::unreachable())?;
        if bound.is_empty() {
            return Ok(());
        }
        let seen = seen(self).await?;
        for (id, conversation) in bound {
            if self.holds(&id, &seen.allowed(&conversation)) {
                continue;
            }
            let Err(e) = admit(self, started, &id, &conversation).await else {
                continue;
            };
            if e.app_refused() || e.rate_limited() {
                return Err(e);
            }
            self.block_refused(started, &id, &e);
        }
        Ok(())
    }

    /// Blocks a channel that Slack will always refuse, with its code.
    pub(super) fn block_refused(&self, started: &Connection, id: &str, e: &SlackError) {
        if let Some(code) = e.error.as_ref().filter(|_| e.permanent()) {
            let _ = self.change_on(started, |s| s.block(id, code));
        }
    }
}
