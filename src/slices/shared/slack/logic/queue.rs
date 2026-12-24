//! The queues of shared/slack: what is taken from Slack once, in order, what waits to go out and for how long.

use super::model::{App, Consent, Failed, Incoming, State, hex};
use sha2::{Digest, Sha256};

pub(crate) const MAX_INCOMING: usize = 1000;
pub(crate) const MAX_PER_SENDER: usize = 200;
/// How many message keys are remembered to recognise a repeat.
const MAX_SEEN: usize = 2000;
const MAX_FAILED: usize = 50;

/// The key a message is known by: the same Slack event always gives the same key.
pub(crate) fn message_key(team: &str, channel: &str, ts: &str) -> String {
    format!("{team}:{channel}:{ts}")
}

/// Id of the letter in inbox: `slack-` and the first 32 hex digits of sha256("slack\0<key>"), so a repeat of
/// the event or a restart delivers once.
pub(crate) fn request_id(team: &str, channel: &str, ts: &str) -> String {
    let hash = Sha256::digest(format!("slack\0{}", message_key(team, channel, ts)).as_bytes());
    format!("slack-{}", &hex(&hash)[..32])
}

/// Slack timestamps are `seconds.microseconds` strings; they order as numbers, not as text.
pub(crate) fn ts_after(a: &str, b: &str) -> bool {
    ts_key(a) > ts_key(b)
}

/// A letter for a reaction is ordered by when it was noticed: its `ts` ends in a mark no `ts` of Slack has.
pub(crate) fn ts_key(ts: &str) -> (u64, u64) {
    let (s, u) = ts.split_once('.').unwrap_or((ts, "0"));
    let u = u.split('r').next().unwrap_or_default();
    (s.parse().unwrap_or(0), u.parse().unwrap_or(0))
}

impl State {
    /// Another workspace means other channels: links stay (they are people), the rest of the old one is dropped.
    pub fn set_app(&mut self, mut app: App, now: u64) -> bool {
        let same_team = self.app.as_ref().is_some_and(|a| a.team_id == app.team_id);
        app.connections = self
            .app
            .as_ref()
            .map_or(1, |a| a.connections.saturating_add(1));
        app.connected_at = self
            .app
            .as_ref()
            .filter(|_| same_team)
            .map_or(now, |a| a.connected_at);
        if !same_team {
            self.forget_workspace();
        }
        self.app = Some(app);
        !same_team
    }

    /// What belongs to the workspace left behind, the owner's consent to send there too. Links stay.
    pub fn forget_workspace(&mut self) {
        self.consent = Consent::default();
        self.codes.clear();
        self.pending.clear();
        self.channels.clear();
        self.cursors.clear();
        self.seen.clear();
        self.incoming.clear();
        self.awaiting.clear();
        self.outgoing.clear();
        self.failed.clear();
        for link in self.links.values_mut() {
            link.threads.clear();
            link.heard.clear();
            link.reactions = None;
        }
    }

    /// Takes one message or reaction read from Slack. A repeat of the same `(channel, ts)` is ignored, and the
    /// cursor of the channel (or thread) a message was read by moves only forward. `Ok(true)` when it was taken
    /// into the queue, `Err` when the queue is full and it was not.
    pub fn keep(&mut self, cursor: Option<&str>, message: Incoming) -> Result<bool, ()> {
        let Some(team) = self.app.as_ref().map(|a| a.team_id.clone()) else {
            return Ok(false);
        };
        if let Some(cursor) = cursor {
            self.advance(cursor, &message.ts);
        }
        let key = message_key(&team, &message.channel, &message.ts);
        if self.seen.contains(&key) {
            return Ok(false);
        }
        self.seen.push(key);
        let extra = self.seen.len().saturating_sub(MAX_SEEN);
        self.seen.drain(..extra);
        let bound = self
            .channels
            .get(&message.channel)
            .is_some_and(|c| c.conversation.is_some());
        if !message.direct && !bound {
            return Ok(false);
        }
        if self.incoming.len() >= MAX_INCOMING
            || self
                .incoming
                .iter()
                .filter(|i| i.user == message.user)
                .count()
                >= MAX_PER_SENDER
        {
            return Err(());
        }
        self.incoming.push(message);
        Ok(true)
    }

    /// The cursor of a channel or thread moves only forward.
    pub fn advance(&mut self, cursor: &str, ts: &str) {
        if self.cursors.get(cursor).is_none_or(|c| ts_after(ts, c)) {
            self.cursors.insert(cursor.to_owned(), ts.to_owned());
        }
    }

    /// The next incoming message whose earlier messages of the same channel and thread are done.
    pub fn next_incoming(&self, now: u64) -> Option<usize> {
        self.incoming.iter().enumerate().find_map(|(at, item)| {
            let first = self
                .incoming
                .iter()
                .filter(|o| o.channel == item.channel && o.thread_ts == item.thread_ts)
                .all(|o| !ts_after(&item.ts, &o.ts));
            (first && item.next_at <= now).then_some(at)
        })
    }

    pub fn record_failure(&mut self, id: &str, channel: &str, code: &str, now: u64) {
        self.failed.push(Failed {
            id: id.to_owned(),
            channel: channel.to_owned(),
            code: code.to_owned(),
            at: now,
        });
        let extra = self.failed.len().saturating_sub(MAX_FAILED);
        self.failed.drain(..extra);
    }
}
