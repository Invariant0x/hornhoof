//! Sending to Slack: what is ready goes out, one line per channel in order, and only with the owner's
//! decision. Rights are checked again before each send. Notices (a hint or a refusal) go the same way.

use super::engine::Engine;
use super::model::{Inflight, Outgoing, State};
use super::structure::admit;
use super::web::{WebApi, WebError};
use app_core::relay;
use app_platform::ports::{incoming, linking};
use serde_json::{Value, json};

/// Slack shows about 4000 characters of a message well: the text goes in pieces of at most this many.
const MAX_TEXT: usize = 3900;
/// The mark every part of ours carries as metadata, with its id and number.
const OUT_EVENT: &str = "hornhoof_out";
/// The code the owner sees for a part that Slack could not say anything about.
pub(super) const UNKNOWN: &str = "delivery_unknown";
/// How many pages of history are read to find a part.
const LOOKUP_PAGES: usize = 5;

/// Slack reads `<…>` as its own markup and `&` as the start of an entity: the three are sent as entities.
pub(super) fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn is_ours(m: &Value, bot: &str, id: &str, part: usize) -> bool {
    let mark = &m["metadata"];
    m["user"] == bot
        && mark["event_type"] == OUT_EVENT
        && mark["event_payload"]["id"] == id
        && mark["event_payload"]["part"] == part
}

impl Engine {
    /// A refusal or hint to one account, at most one per window; the answer to a valid code always goes.
    /// It goes to the direct channel it came in, or to the person themselves when it came from a channel.
    pub(super) fn notice(&self, s: &mut State, user: &str, channel: &str, key: &str) {
        if key != "link_requested" && !s.may_notice(user, self.now()) {
            return;
        }
        let text = linking::notice_text(key, &s.language, "Slack");
        self.hint(s, user, channel, &text);
    }

    /// Queues one line of the bot itself to an account.
    pub(super) fn hint(&self, s: &mut State, user: &str, channel: &str, text: &str) {
        let now = self.now();
        let to = if channel.starts_with('D') {
            channel
        } else {
            user
        };
        let base = format!("n-{user}-{now}");
        let mut id = base.clone();
        let mut n = 0;
        while s.outgoing.iter().any(|o| o.id == id) {
            n += 1;
            id = format!("{base}-{n}");
        }
        s.push_notice(Outgoing {
            id,
            channel: to.to_owned(),
            text: text.to_owned(),
            kind: "notice".into(),
            ..Default::default()
        });
    }

    /// Sends what is ready, the first item of each channel. Without the owner's `send` decision nothing
    /// leaves and the queue waits.
    pub async fn send_ready(&self) {
        // A revoked token holds every send until the owner connects the app again.
        if (self.paused)()
            || self.status() == "token_revoked"
            || !self.read(|s| s.consent.send).unwrap_or(false)
        {
            return;
        }
        let Some(api) = self.api() else { return };
        let now = self.now();
        let Ok(items) = self.read(|s| s.outgoing.clone()) else {
            return;
        };
        relay::send_heads(
            &items,
            |o| o.channel.clone(),
            |o| o.next_at,
            now,
            || (self.paused)(),
            |o| self.send_one(api.as_ref(), o),
        )
        .await;
    }

    /// Whether this item may still go out, asked right before each send: the person is still linked and
    /// membership still lets them in, the channel still bound. `None` is no answer from membership: the item
    /// waits, it is neither sent nor dropped.
    fn still_wanted(&self, item: &Outgoing) -> Option<bool> {
        match (&item.member_id, item.kind.as_str()) {
            (Some(member), _) => {
                let link = self.read(|s| s.links.get(member).cloned()).ok().flatten();
                let Some(link) = link else { return Some(false) };
                Some(self.person(member, &link)?.active)
            }
            (None, "line") => Some(
                self.read(|s| {
                    s.channels
                        .get(&item.channel)
                        .is_some_and(|c| c.conversation.is_some())
                })
                .unwrap_or(false),
            ),
            _ => Some(true),
        }
    }

    async fn send_one(&self, api: &dyn WebApi, item: Outgoing) {
        let id = item.id.clone();
        let now = self.now();
        // A line goes out only into a channel that holds those who may read it, checked right now.
        if item.kind == "line" {
            let bound = self.read(|s| {
                let channel = s.channels.get(&item.channel);
                channel.and_then(|c| c.conversation.clone())
            });
            if let Ok(Some(conversation)) = bound
                && let Err(error) = admit(self, api, &item.channel, &conversation).await
            {
                if error.permanent() && !error.rate_limited() {
                    return self.send_failed(&item, &error, now);
                }
                let _ = self.change(|s| {
                    if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                        relay::postpone(&mut o.attempts, &mut o.next_at, now, error.retry_after);
                    }
                });
                return;
            }
        }
        // A file does not go to Slack yet: its line becomes its name.
        let parts = relay::split(&incoming::named(&item.text), MAX_TEXT, |_| 1);
        for (n, part) in parts.iter().enumerate().skip(item.sent_parts) {
            // The right is asked again before every part: a person turned away between two parts gets no more.
            match self.still_wanted(&item) {
                None => return,
                Some(false) => {
                    let _ = self.change(|s| s.outgoing.retain(|o| o.id != id));
                    return;
                }
                Some(true) => {}
            }
            // A part that was handed to Slack and not marked as sent may be there already: look first.
            if let Some(mark) = item.inflight.filter(|m| m.part == n) {
                match self.find_sent(api, &item, n, mark.at).await {
                    Ok(true) => {
                        self.mark_sent(&id, n);
                        continue;
                    }
                    Ok(false) => {}
                    Err(e) => return self.delivery_unknown(&item, now, e.retry_after),
                }
            }
            // The mark is kept before the call. A mark that could not be kept means no call.
            let kept = self.change(|s| {
                if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                    o.inflight = Some(Inflight { part: n, at: now });
                }
            });
            if kept.is_err() {
                return;
            }
            let mut params = json!({
                "channel": item.channel,
                "text": escaped(part),
                "metadata": { "event_type": OUT_EVENT, "event_payload": { "id": id, "part": n } },
            });
            if let Some(thread) = &item.thread_ts {
                params["thread_ts"] = json!(thread);
            }
            match api.call("chat.postMessage", params).await {
                Ok(_) => self.mark_sent(&id, n),
                Err(e) => return self.send_failed(&item, &e, now),
            }
        }
        let _ = self.change(|s| {
            s.outgoing.retain(|o| o.id != id);
            s.failed.retain(|f| !(f.id == id && f.code == UNKNOWN));
        });
    }

    /// The part is sent: counted, and its mark is taken off.
    fn mark_sent(&self, id: &str, part: usize) {
        let _ = self.change(|s| {
            if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                o.sent_parts = part + 1;
                o.attempts = 0;
                o.inflight = None;
            }
        });
    }

    /// Whether the bot's own message with the mark of this part is in the channel (or thread) since the mark
    /// was kept. An answer of Slack that does not tell is an error: then nothing is sent blindly.
    async fn find_sent(
        &self,
        api: &dyn WebApi,
        item: &Outgoing,
        part: usize,
        at: u64,
    ) -> Result<bool, WebError> {
        let bot = self.app().map(|a| a.bot_user_id).unwrap_or_default();
        let oldest = format!("{}.000000", at.saturating_sub(60_000) / 1000);
        let method = if item.thread_ts.is_some() {
            "conversations.replies"
        } else {
            "conversations.history"
        };
        let mut cursor: Option<String> = None;
        for _ in 0..LOOKUP_PAGES {
            let mut params = json!({
                "channel": item.channel,
                "oldest": oldest,
                "limit": 200,
                "include_all_metadata": true,
            });
            if let Some(thread) = &item.thread_ts {
                params["ts"] = json!(thread);
            }
            if let Some(next) = &cursor {
                params["cursor"] = json!(next);
            }
            let page = api.call(method, params).await?;
            let messages = page["messages"].as_array();
            if messages.is_some_and(|m| m.iter().any(|m| is_ours(m, &bot, &item.id, part))) {
                return Ok(true);
            }
            cursor = page["response_metadata"]["next_cursor"]
                .as_str()
                .filter(|c| !c.is_empty() && page["has_more"] == true)
                .map(str::to_owned);
            if cursor.is_none() {
                return Ok(false);
            }
        }
        Err(WebError::unreachable())
    }

    /// Slack could not say whether the part is there: it is kept, not sent, and the owner sees why.
    fn delivery_unknown(&self, item: &Outgoing, now: u64, retry_after: Option<u64>) {
        let _ = self.change(|s| {
            if !s
                .failed
                .iter()
                .any(|f| f.id == item.id && f.code == UNKNOWN)
            {
                s.record_failure(&item.id, &item.channel, UNKNOWN, now);
            }
            if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == item.id) {
                relay::postpone(&mut o.attempts, &mut o.next_at, now, retry_after);
            }
        });
    }

    fn send_failed(&self, item: &Outgoing, error: &WebError, now: u64) {
        let id = item.id.clone();
        if error.app_refused() {
            self.set_status("token_revoked");
            return;
        }
        let code = error
            .error
            .clone()
            .unwrap_or_else(|| "slack_unreachable".into());
        let _ = self.change(|s| {
            if error.channel_gone() || (error.permanent() && !error.rate_limited()) {
                s.outgoing.retain(|o| o.id != id);
                s.record_failure(&id, &item.channel, &code, now);
                if let Some(c) = s.channels.get_mut(&item.channel) {
                    c.blocked = Some(code.clone());
                }
                return;
            }
            if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                relay::postpone(&mut o.attempts, &mut o.next_at, now, error.retry_after);
                // Slack said no in so many words: the part is not there, so its mark goes and the retry posts it.
                // No answer, or a 5xx, leaves the mark: the history is looked at before anything is sent again.
                if refused_outright(error) {
                    o.inflight = None;
                }
            }
        });
    }
}

/// An answer of Slack that refuses the call (`ok: false` with its error), as opposed to no answer or a 5xx,
/// after which the message may be there all the same.
fn refused_outright(error: &WebError) -> bool {
    error
        .error
        .as_deref()
        .is_some_and(|e| !e.starts_with("http_5"))
}
