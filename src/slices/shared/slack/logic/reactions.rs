//! A reaction names only the `ts` of the message it is on, which the core knows once it has sent it: what was
//! handed to the core is remembered by its key and asked about when a reaction comes.

use super::engine::{Engine, SENDER};
use super::model::Sent;
use app_platform::ports::{
    channel::receipt,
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
        };
        self.keep_line(channel, sent);
    }

    /// Keeps what a person wrote in Slack, which stands at `ts`: a reaction to it quotes it.
    pub(super) fn remember_written(&self, channel: &str, ts: &str, to: &str, text: &str) {
        let sent = Sent {
            key: format!("in-{ts}"),
            to: to.to_owned(),
            excerpt: named(text).chars().take(MAX_EXCERPT).collect(),
            places: vec![ts.to_owned()],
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
