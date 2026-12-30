//! A reaction names only the `ts` of the message it is on, which the core knows once it has sent it: what was
//! handed to the core is remembered by its key and asked about when a reaction comes.

use super::engine::{Engine, SENDER};
use super::model::{Sent, Sign};
use app_platform::ports::{
    channel::{outcome, receipt},
    incoming::{MAX_EXCERPT, named},
};
use serde_json::Value;

/// How many of the latest lines of a conversation can still be quoted, the ship's and the people's.
const KEPT: usize = 100;

impl Engine {
    /// Keeps what was handed to the core for a conversation of Slack under `key`.
    pub(super) fn remember(&self, channel: &str, key: &str, to: &str, message: &Value) {
        let text = message["text"]
            .as_str()
            .or_else(|| message["files"][0]["name"].as_str());
        let sent = Sent {
            key: key.to_owned(),
            to: to.to_owned(),
            excerpt: text.unwrap_or_default().chars().take(MAX_EXCERPT).collect(),
            places: Vec::new(),
            letter: None,
        };
        self.keep_line(channel, sent);
    }

    /// Keeps what a person wrote in Slack, which stands at `ts`: a reaction to it quotes it.
    pub(super) fn remember_written(
        &self,
        channel: &str,
        ts: &str,
        to: &str,
        (letter, text): (&str, &str),
    ) {
        let sent = Sent {
            key: format!("in-{letter}"),
            to: to.to_owned(),
            excerpt: named(text).chars().take(MAX_EXCERPT).collect(),
            places: vec![ts.to_owned()],
            letter: Some(letter.to_owned()),
        };
        self.keep_line(channel, sent);
    }

    fn keep_line(&self, channel: &str, sent: Sent) {
        // Unsaved, a reaction to this line quotes nothing; the line itself is with the core.
        let _ = self.change(|s| {
            let lines = s.sent.entry(channel.to_owned()).or_default();
            if !lines.iter().any(|l| l.key == sent.key) {
                lines.push(sent);
                lines.drain(..lines.len().saturating_sub(KEPT));
            }
        });
    }

    /// Where the letter of a person stands in this conversation.
    pub(super) fn written_at(&self, channel: &str, letter: &str) -> Option<String> {
        let found = self.read(|s| {
            let lines = s.sent.get(channel)?;
            let same = lines.iter().find(|l| l.letter.as_deref() == Some(letter))?;
            same.places.first().cloned()
        });
        found.ok().flatten()
    }

    /// A reaction on the message at `ts`, which is said as a line if Slack refuses it.
    pub(super) async fn put_on(&self, sign: Sign, ts: &str, emoji: &str) -> Option<()> {
        self.send_sign(sign.key.clone(), &sign.channel, ts, emoji)
            .await?;
        // Unsaved, a refused reaction is not said as a line.
        let _ = self.change(|s| {
            s.signs.push(sign);
            s.signs.drain(..s.signs.len().saturating_sub(KEPT));
        });
        Some(())
    }

    pub(super) async fn refused_signs(&self, connection: &str) -> Option<()> {
        for sign in self.read(|s| s.signs.clone()).ok()? {
            let said = outcome(self.doors(), connection, SENDER, &sign.key).await?;
            match said.as_ref().map(|said| said["status"].as_str()) {
                Some(Some("rejected" | "unsupported")) => {
                    let key = format!("{}-line", sign.key);
                    let place = (sign.channel.as_str(), sign.thread.as_deref());
                    self.deliver(&key, place, &sign.conversation, &sign.text)
                        .await?;
                }
                None | Some(Some("sent")) => {}
                // Also `unknown`, which the core says while it sends.
                Some(_) => continue,
            }
            self.change(|s| s.signs.retain(|kept| kept.key != sign.key))
                .ok()?;
        }
        Some(())
    }

    /// The line of the ship that stands at `ts`, asking the core for the places not known yet.
    pub(super) async fn standing(&self, channel: &str, ts: &str) -> Option<Option<Sent>> {
        let connection = self.connection()?;
        let lines = self.read(|s| s.sent.get(channel).cloned().unwrap_or_default());
        for mut line in lines.ok()?.into_iter().rev() {
            if line.places.is_empty() {
                let asked = receipt(self.doors(), &connection, SENDER, &line.key).await?;
                let Some(receipt) = asked else {
                    continue;
                };
                // A file has no place of its own in the receipt.
                // Slack splits a long text, and then every part is told.
                let parts = receipt["timestamps"].as_array();
                let parts = parts.map_or_else(|| vec![&receipt["ts"]], |all| all.iter().collect());
                line.places = parts
                    .iter()
                    .filter_map(|p| p.as_str().map(str::to_owned))
                    .collect();
                if line.places.is_empty() {
                    continue;
                }
                self.change(|s| {
                    let lines = s.sent.entry(channel.to_owned()).or_default();
                    if let Some(kept) = lines.iter_mut().find(|l| l.key == line.key) {
                        kept.places.clone_from(&line.places);
                    }
                })
                .ok()?;
            }
            if line.places.iter().any(|place| place == ts) {
                return Some(Some(line));
            }
        }
        Some(None)
    }
}
