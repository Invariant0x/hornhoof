//! What the bot says on its own: refusals and the word that a code was taken. The words are the table both
//! messengers share (`ports/linking.rs`). Without the owner's decision to send, nothing is said.

use super::engine::Engine;
use app_platform::ports::linking::{may_notice, notice_text};
use serde_json::json;

/// Who a word of the bot is for.
pub(super) enum To<'a> {
    /// Their direct channel.
    Direct(&'a str),
    /// One person in a channel, where nobody else sees it.
    Alone { channel: &'a str, user: &'a str },
}

impl Engine {
    /// The answer to the event `key`: the same event is answered once. `None`: the core cannot take it now.
    pub(super) async fn say(&self, to: To<'_>, key: &str, notice: &str) -> Option<()> {
        if !self.read(|s| s.consent.send).ok()? {
            return Some(());
        }
        let language = self.read(|s| s.language.clone()).ok()?;
        let text = notice_text(notice, &language, "Slack");
        match to {
            To::Direct(channel) => {
                let message = json!({ "text": text });
                // The core takes no colon in the id of a send, and the adapter's event ids have one.
                let key = format!("word-{key}").replace(':', "-");
                self.send_out(key, channel, None, message).await
            }
            // A word that is seen by one person and then gone is not worth another try.
            To::Alone { channel, user } => {
                let args = json!({ "channel": channel, "user": user, "text": text });
                let _ = self.slack("post_ephemeral", args).await;
                Some(())
            }
        }
    }

    /// A refusal or a hint, at most one to an account in the window of `may_notice`.
    pub(super) async fn hint(
        &self,
        user: &str,
        to: To<'_>,
        key: &str,
        notice: &str,
    ) -> Option<()> {
        let now = self.now();
        let mut noticed = self.noticed.lock().ok()?.clone();
        if !may_notice(&mut noticed, user, now) {
            return Some(());
        }
        self.say(to, key, notice).await?;
        may_notice(&mut *self.noticed.lock().ok()?, user, now);
        Some(())
    }
}
