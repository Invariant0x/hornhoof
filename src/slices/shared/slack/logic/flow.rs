//! Reading Slack: the direct channels of the bot, the threads of linked people and the bound channels.

use super::engine::Engine;
use super::model::Incoming;
use super::queue::{ts_after, ts_key};
use super::structure::{Seen, admit, keep_up, seen};
use super::web::{WebApi, WebError};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

const HISTORY_LIMIT: u32 = 100;
const HISTORY_PAGES: usize = 50;
/// The most Slack advises to ask at once.
const DIALOG_LIMIT: u32 = 200;
const DAY_SECONDS: u64 = 86_400;

fn seconds(ms: u64) -> String {
    format!("{}.000000", ms / 1000)
}

/// What a round learnt of threads whose root is out of the look: how many were asked, and which wait.
#[derive(Default)]
struct Look {
    asked: usize,
    old: Vec<(String, String)>,
}

fn next_page(answer: &Value) -> Option<String> {
    answer["response_metadata"]["next_cursor"]
        .as_str()
        .filter(|c| !c.is_empty() && answer["has_more"] == true)
        .map(str::to_owned)
}

/// The text as the person typed it: Slack gives `&`, `<` and `>` as entities.
fn typed(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// A message a person wrote, not one of Slack's or a bot's. A reply also sent to the channel is one.
fn plain(m: &Value, bot: &str) -> Option<(String, String, String, Option<String>)> {
    let other = |s: &Value| !s.is_null() && s != "thread_broadcast";
    if m.get("bot_id").is_some() || m.get("subtype").is_some_and(other) {
        return None;
    }
    let (ts, user, text) = (m["ts"].as_str()?, m["user"].as_str()?, m["text"].as_str()?);
    (user != bot && !text.trim().is_empty()).then(|| {
        (
            ts.to_owned(),
            user.to_owned(),
            typed(text),
            m["thread_ts"].as_str().map(str::to_owned),
        )
    })
}

impl Engine {
    // ----- reading -----

    /// One round of reading Slack: the direct channels of the bot, the threads of linked people and the
    /// channels that are bound. Whatever arrives is kept together with the new cursors.
    pub async fn poll_once(&self) -> Result<usize, WebError> {
        let Some(api) = self.api() else {
            self.set_status("idle");
            return Ok(0);
        };
        let Some(app) = self.app() else { return Ok(0) };
        keep_up(self, api.as_ref()).await;
        let found = self
            .read_all(api.as_ref(), &app.bot_user_id, app.connected_at)
            .await
            .inspect_err(|e| {
                self.set_status(if e.app_refused() {
                    "token_revoked"
                } else {
                    "slack_unreachable"
                });
            })?;
        self.set_status("running");
        Ok(found)
    }

    async fn read_all(&self, api: &dyn WebApi, bot: &str, since: u64) -> Result<usize, WebError> {
        let mut total = 0;
        let list = self.dialogs(api).await?;
        self.follow_dialogs(&list)?;
        let links = self
            .read(|s| s.links.clone())
            .map_err(|_| WebError::unreachable())?;
        // One place in the order per request; the ones before the cut were read by the last round.
        let from = self.cut.load(Ordering::Relaxed);
        let mut at = 0usize;
        let mut due = || {
            at += 1;
            (at > from).then_some(at - 1)
        };
        let mut dialogs: BTreeSet<String> = links.values().map(|l| l.dm.clone()).collect();
        for channel in list["channels"].as_array().into_iter().flatten() {
            if let (Some(id), Some(user)) = (channel["id"].as_str(), channel["user"].as_str())
                && user != bot
            {
                dialogs.insert(id.to_owned());
            }
        }
        // Threads whose root is out of the look: the live ones are asked each round, of the others one a round.
        let mut look = Look::default();
        for dm in &dialogs {
            let Some(place) = due() else { continue };
            let roots = links.values().filter(|l| &l.dm == dm);
            let roots: Vec<&String> = roots.flat_map(|l| l.threads.values()).collect();
            let read = self
                .read_dialog(api, dm, &roots, bot, since, &mut look)
                .await;
            total += self
                .settled(None, read)
                .inspect_err(|_| self.cut_at(place))?;
        }
        if !look.old.is_empty() {
            let next = self.old.fetch_add(1, Ordering::Relaxed) % look.old.len();
            let (dm, root) = &look.old[next];
            let read = self.read_replies(api, dm, root, bot).await;
            total += self.settled(None, read)?;
            look.asked += 1;
        }
        let bound: Vec<(String, String)> = self
            .read(|s| {
                s.channels
                    .iter()
                    .filter(|(_, c)| c.blocked.is_none())
                    .filter_map(|(id, c)| Some((id.clone(), c.conversation.clone()?)))
                    .collect()
            })
            .map_err(|_| WebError::unreachable())?;
        self.places.store(
            (dialogs.len() + bound.len()).max(look.asked),
            Ordering::Relaxed,
        );
        let seen = seen(self).await?;
        for (id, conversation) in bound {
            let Some(place) = due() else { continue };
            let read = self
                .read_bound(api, &id, &conversation, &seen, bot, since)
                .await;
            total += self
                .settled(Some(&id), read)
                .inspect_err(|_| self.cut_at(place))?;
        }
        self.cut_at(0);
        Ok(total)
    }

    /// Another app has another direct channel with the same person: the link follows the one Slack lists, and
    /// the roots posted in the earlier one are made anew.
    fn follow_dialogs(&self, list: &Value) -> Result<(), WebError> {
        self.change(|s| {
            for channel in list["channels"].as_array().into_iter().flatten() {
                let (Some(id), Some(user)) = (channel["id"].as_str(), channel["user"].as_str())
                else {
                    continue;
                };
                for link in s.links.values_mut() {
                    if link.slack_id == user && link.dm != id {
                        link.dm = id.to_owned();
                        link.threads.clear();
                    }
                }
            }
        })
        .map_err(|_| WebError::unreachable())
    }

    fn cut_at(&self, place: usize) {
        self.cut.store(place, Ordering::Relaxed);
    }

    /// What one channel or thread gave. A refused app and a rate limit stop the round; a channel that is gone
    /// is blocked with its code (a bound one, so it is not asked again); anything else skips it for now.
    fn settled(
        &self,
        bound: Option<&str>,
        read: Result<usize, WebError>,
    ) -> Result<usize, WebError> {
        let Err(e) = read else { return read };
        if e.app_refused() || e.rate_limited() {
            return Err(e);
        }
        if let (Some(id), Some(code)) = (
            bound,
            e.error
                .as_ref()
                .filter(|_| e.channel_gone() || e.permanent()),
        ) {
            let _ = self.change(|s| {
                if let Some(c) = s.channels.get_mut(id) {
                    c.blocked = Some(code.clone());
                }
            });
        }
        Ok(0)
    }

    /// The direct channels change only when somebody new writes to the bot, and Slack lists them about 20
    /// times a minute: they are asked once a minute.
    async fn dialogs(&self, api: &dyn WebApi) -> Result<Value, WebError> {
        let now = self.now();
        if let Ok(kept) = self.dialogs.lock()
            && let Some((at, list)) = kept.as_ref()
            && now.saturating_sub(*at) < 60_000
        {
            return Ok(list.clone());
        }
        let list = api
            .call("conversations.list", json!({ "types": "im", "limit": 200 }))
            .await?;
        if let Ok(mut kept) = self.dialogs.lock() {
            *kept = Some((now, list.clone()));
        }
        Ok(list)
    }

    /// A department channel. People write to each other in Slack too: before a line is taken in, and as soon as
    /// the rights on the ship changed, who may not read leaves. A quiet channel asks Slack for nothing else.
    async fn read_bound(
        &self,
        api: &dyn WebApi,
        channel: &str,
        conversation: &str,
        seen: &Seen,
        bot: &str,
        since: u64,
    ) -> Result<usize, WebError> {
        let messages = self.history(api, channel, since).await?;
        let lines = messages
            .as_array()
            .is_some_and(|m| m.iter().any(|m| plain(m, bot).is_some()));
        if lines || !self.holds(channel, &seen.allowed(conversation)) {
            admit(self, api, channel, conversation).await?;
        }
        self.take(channel, channel, false, None, bot, &messages)
    }

    /// A private dialog: one look at its history gives the new lines and says which threads have something
    /// newer than what was read, so a quiet dialog costs one request whatever the number of agents. A root that
    /// more than a page of later messages pushed out of the look is asked itself: at once if somebody wrote in
    /// it during the last day, otherwise it goes to `old` and waits for its turn.
    async fn read_dialog(
        &self,
        api: &dyn WebApi,
        dm: &str,
        roots: &[&String],
        bot: &str,
        since: u64,
        look: &mut Look,
    ) -> Result<usize, WebError> {
        let read_to = self.read_to(dm).unwrap_or_else(|| seconds(since));
        let mut page = Vec::new();
        let mut next: Option<String> = None;
        for _ in 0..HISTORY_PAGES {
            let mut params = json!({ "channel": dm, "limit": DIALOG_LIMIT });
            if let Some(cursor) = &next {
                params["cursor"] = json!(cursor);
            }
            let answer = api.call("conversations.history", params).await?;
            page.extend(answer["messages"].as_array().cloned().unwrap_or_default());
            // The newest come first: once the page reaches what was read, nothing new is further back.
            let reached = page
                .iter()
                .any(|m| m["ts"].as_str().is_some_and(|t| !ts_after(t, &read_to)));
            next = next_page(&answer).filter(|_| !reached);
            if next.is_none() {
                break;
            }
        }
        if next.is_some() {
            return Err(WebError::unreachable());
        }
        let new = page
            .iter()
            .filter(|m| m["ts"].as_str().is_some_and(|t| ts_after(t, &read_to)))
            .cloned()
            .collect();
        let mut total = self.take(dm, dm, true, None, bot, &Value::Array(new))?;
        for root in roots {
            let parent = page
                .iter()
                .find(|m| m["ts"].as_str() == Some(root.as_str()));
            let read = self.read_to(&format!("{dm}/{root}"));
            if let Some(parent) = parent {
                let latest = parent["latest_reply"].as_str();
                if latest.is_none_or(|t| !ts_after(t, read.as_deref().unwrap_or(root))) {
                    continue;
                }
            } else {
                let last = read.as_deref().unwrap_or(root);
                if !ts_after(
                    last,
                    &seconds(self.now().saturating_sub(DAY_SECONDS * 1000)),
                ) {
                    look.old.push((dm.to_owned(), (*root).clone()));
                    continue;
                }
            }
            // One thread that Slack refuses (its root deleted) holds up none of the others.
            let read = self.read_replies(api, dm, root, bot).await;
            total += self.settled(None, read)?;
            look.asked += 1;
        }
        Ok(total)
    }

    fn read_to(&self, cursor: &str) -> Option<String> {
        let read = self.read(|s| s.cursors.get(cursor).cloned());
        read.ok().flatten()
    }

    /// The new messages of one channel.
    async fn history(
        &self,
        api: &dyn WebApi,
        channel: &str,
        since: u64,
    ) -> Result<Value, WebError> {
        let oldest = self.read_to(channel).unwrap_or_else(|| seconds(since));
        // Slack gives the newest first: the run is read to its end before the cursor moves.
        let mut messages = Vec::new();
        let mut next: Option<String> = None;
        for _ in 0..HISTORY_PAGES {
            let mut params =
                json!({ "channel": channel, "oldest": oldest, "limit": HISTORY_LIMIT });
            if let Some(cursor) = &next {
                params["cursor"] = json!(cursor);
            }
            let page = api.call("conversations.history", params).await?;
            messages.extend(page["messages"].as_array().cloned().unwrap_or_default());
            next = next_page(&page);
            if next.is_none() {
                return Ok(Value::Array(messages));
            }
        }
        // Not read to its end: nothing is kept, and the next round asks again from the same cursor.
        Err(WebError::unreachable())
    }

    async fn read_replies(
        &self,
        api: &dyn WebApi,
        dm: &str,
        root: &str,
        bot: &str,
    ) -> Result<usize, WebError> {
        let key = format!("{dm}/{root}");
        let oldest = self.read_to(&key).unwrap_or_else(|| root.to_owned());
        let page = api
            .call(
                "conversations.replies",
                json!({ "channel": dm, "ts": root, "oldest": oldest, "limit": HISTORY_LIMIT }),
            )
            .await?;
        self.take(&key, dm, true, Some(root), bot, &page["messages"])
    }

    /// Keeps the new messages of one channel or thread, oldest first, with the new cursor.
    fn take(
        &self,
        cursor: &str,
        channel: &str,
        direct: bool,
        root: Option<&str>,
        bot: &str,
        messages: &Value,
    ) -> Result<usize, WebError> {
        let mut found: Vec<Incoming> = messages
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| plain(m, bot))
            .filter(|(ts, ..)| root != Some(ts.as_str()))
            .map(|(ts, user, mut text, thread)| {
                // What a stranger says is not kept at all: only that there was somebody to answer. A link
                // code is how one stops being a stranger.
                let known = self.read(|s| s.member_by_slack(&user).is_some());
                let code = text.trim_start().get(..5);
                if !known.unwrap_or(false) && !code.is_some_and(|c| c.eq_ignore_ascii_case("link "))
                {
                    text.clear();
                }
                Incoming {
                    channel: channel.to_owned(),
                    thread_ts: root.map(str::to_owned).or(thread).filter(|t| *t != ts),
                    ts,
                    user,
                    text,
                    direct,
                    attempts: 0,
                    next_at: 0,
                }
            })
            .collect();
        found.sort_by_key(|m| ts_key(&m.ts));
        // The cursor passes the bot's own messages too, so an answered thread is quiet again.
        let newest = messages.as_array().into_iter().flatten();
        let newest = newest
            .filter_map(|m| m["ts"].as_str())
            .filter(|ts| root != Some(*ts))
            .max_by_key(|ts| ts_key(ts));
        let mut kept = 0;
        self.change(|s| {
            for m in found {
                kept += usize::from(s.keep(cursor, m));
            }
            if let Some(ts) = newest {
                s.advance(cursor, ts);
            }
        })
        .map_err(|_| WebError::unreachable())?;
        Ok(kept)
    }
}
