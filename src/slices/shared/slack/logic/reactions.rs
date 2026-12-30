//! A reaction names only the `ts` of the message it is on, which the core knows once it has sent it: what was
//! handed to the core is remembered by its key and asked about when a reaction comes.

use super::engine::{Engine, SENDER};
use super::manage::SlackError;
use super::model::{Sent, Sign};
use app_platform::ports::{
    channel::{keep_latest, outcome, receipt, turned_down},
    incoming::{MAX_EXCERPT, named},
};
use serde_json::Value;
use std::sync::atomic::Ordering;

/// The `ts` of each message a sent text stands in. A file has no place of its own in the receipt, and Slack splits a
/// long text: then every part is told.
fn places(receipt: &Value) -> Vec<String> {
    let parts = receipt["timestamps"].as_array();
    let parts = parts.map_or_else(|| vec![&receipt["ts"]], |all| all.iter().collect());
    let told = parts.iter().filter_map(|p| p.as_str().map(str::to_owned));
    told.collect()
}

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
                keep_latest(lines, sent);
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
        let _ = self.change(|s| keep_latest(&mut s.signs, sign));
        Some(())
    }

    pub(super) async fn refused_signs(&self, connection: &str) -> Option<()> {
        for sign in self.read(|s| s.signs.clone()).ok()? {
            let said = outcome(self.doors(), connection, SENDER, &sign.key).await?;
            match said.as_ref() {
                Some(said) if turned_down(said) => {
                    let key = format!("{}-line", sign.key);
                    let place = (sign.channel.as_str(), sign.thread.as_deref());
                    self.deliver(&key, place, &sign.conversation, &sign.text)
                        .await?;
                }
                // Also `unknown`, which the core says while it sends.
                Some(said) if said["status"] != "sent" => continue,
                _ => {}
            }
            self.change(|s| s.signs.retain(|kept| kept.key != sign.key))
                .ok()?;
        }
        Some(())
    }

    fn keep_places(&self, channel: &str, key: &str, places: &[String]) -> Result<(), ()> {
        self.change(|s| {
            let lines = s.sent.entry(channel.to_owned()).or_default();
            if let Some(kept) = lines.iter_mut().find(|l| l.key == key) {
                kept.places = places.to_vec();
            }
        })
    }

    /// Asks what became of the newest line of each group's channel that has no place yet. A channel that is gone
    /// refuses it: nothing more goes there, and the next look makes another, which gets the last lines.
    pub(super) async fn lost_channels(&self, connection: &str) -> Option<()> {
        let newest = self.read(|s| {
            let bound = s.channels.iter();
            let bound = bound.filter(|(_, c)| c.blocked.is_none() && c.conversation.is_some());
            let newest = bound.filter_map(|(id, _)| {
                let mut lines = s.sent.get(id)?.iter().rev();
                let line = lines.find(|l| l.letter.is_none() && l.places.is_empty())?;
                Some((id.clone(), line.key.clone()))
            });
            newest.collect::<Vec<_>>()
        });
        for (channel, key) in newest.ok()? {
            let asked = outcome(self.doors(), connection, SENDER, &key).await;
            let Some(Some(said)) = asked else {
                continue;
            };
            if said["status"] == "sent" {
                self.keep_places(&channel, &key, &places(&said["receipt"]))
                    .ok()?;
            } else if turned_down(&said) {
                let refused = SlackError {
                    error: said["reason"].as_str().map(str::to_owned),
                    retry_after: None,
                };
                let gone = refused.error.as_deref().filter(|_| refused.channel_gone());
                self.change(|s| {
                    if let Some(lines) = s.sent.get_mut(&channel) {
                        lines.retain(|l| l.key != key);
                    }
                    if let Some(code) = gone {
                        s.block(&channel, code);
                    }
                })
                .ok()?;
                if gone.is_some() {
                    self.brought.store(0, Ordering::Relaxed);
                }
            }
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
                line.places = places(&receipt);
                if line.places.is_empty() {
                    continue;
                }
                self.keep_places(channel, &line.key, &line.places).ok()?;
            }
            if line.places.iter().any(|place| place == ts) {
                return Some(Some(line));
            }
        }
        Some(None)
    }
}
