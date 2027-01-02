//! One look of the loop: what appeared in the Centre goes to Slack, who may no longer read a group leaves its
//! channel, and whether Slack still takes the app.

use super::engine::Engine;
use super::manage::SlackError;
use super::structure::{Connection, admit, connection, keep_up, seen};
use app_core::relay;
use std::{sync::Arc, time::Duration};

/// What could not go is tried again after this.
const PAUSE: Duration = Duration::from_secs(3);
/// With no news and nothing to do again, how soon the worker looks at Slack and the structure all the same.
const QUIET: Duration = Duration::from_secs(20);

impl Engine {
    /// The worker: looks, then waits for the chat's news (the very wait of the page's summary), for a change of
    /// this service's own, or until something is to be done again. Slack's refusal is waited out with no news.
    pub(super) async fn follow(self: Arc<Self>) {
        let (mut failures, mut seen) = (0u32, None);
        loop {
            match self.look_once().await {
                Ok(left) => {
                    failures = 0;
                    tokio::select! {
                        () = self.chat().news(self.people(), &mut seen) => {}
                        () = self.stirred.notified() => {}
                        () = tokio::time::sleep(if left { PAUSE } else { QUIET }) => {}
                    }
                }
                Err(error) => {
                    failures = failures.saturating_add(1);
                    let ms = relay::retry_at(0, failures, error.retry_after);
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                }
            }
        }
    }

    /// `true`: something is to be done again.
    pub async fn look_once(&self) -> Result<bool, SlackError> {
        // What this look is answered is kept for this connection alone.
        let Ok((app, started)) = self.read(|s| (s.app.clone(), connection(s))) else {
            return Err(SlackError::unreachable());
        };
        let Some(app) = app.filter(|_| self.connection().is_some()) else {
            self.set_status("idle");
            return Ok(false);
        };
        self.configure().await?;
        let status = self.heard().await;
        let mut left = status != "running";
        if status == "running" {
            keep_up(self).await;
            // What the look made is listened to at once.
            self.configure().await?;
            self.hold_rights(&started).await?;
            left = self.carry().await;
        }
        if self.still_connected(&app) {
            self.set_status(status);
        }
        Ok(left)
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
