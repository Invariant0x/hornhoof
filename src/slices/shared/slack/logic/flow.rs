//! Reading Slack: the direct channels of the bot, the bound channels and the threads in both.

use super::content;
use super::engine::Engine;
use super::model::Incoming;
use super::queue::{ts_after, ts_key};
use super::structure::{Connection, Seen, admit, connection, keep_up, seen};
use super::web::{WebApi, WebError};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

/// Replies asked of one thread at once.
const REPLIES_LIMIT: u32 = 100;
const HISTORY_PAGES: usize = 50;
/// The most Slack advises to ask at once.
const DIALOG_LIMIT: u32 = 200;
const DAY_SECONDS: u64 = 86_400;

fn seconds(ms: u64) -> String {
    format!("{}.000000", ms / 1000)
}

/// One round of looks: by which connection, whose lines are the bot's own, when the app was connected, how many threads were
/// asked, and which of those whose root is out of the look wait.
struct Look<'a> {
    started: &'a Connection,
    bot: &'a str,
    since: String,
    asked: usize,
    old: Vec<(String, String)>,
}

pub(super) fn next_page(answer: &Value) -> Option<String> {
    answer["response_metadata"]["next_cursor"]
        .as_str()
        .filter(|c| !c.is_empty() && answer["has_more"] == true)
        .map(str::to_owned)
}

impl Engine {
    // ----- reading -----

    /// One round of reading Slack: the direct channels of the bot, the channels that are bound and the
    /// threads in them. Whatever arrives is kept together with the new cursors.
    pub async fn poll_once(&self) -> Result<usize, WebError> {
        // What this round reads is kept for this connection alone.
        let Ok((app, started)) = self.read(|s| (s.app.clone(), connection(s))) else {
            return Err(WebError::unreachable());
        };
        let Some((app, api)) = app.zip(self.api()) else {
            self.set_status("idle");
            return Ok(0);
        };
        keep_up(self, api.as_ref()).await;
        let found = self
            .read_all(api.as_ref(), &started, &app.bot_user_id)
            .await;
        if self.still_connected(&app) {
            self.set_status(match &found {
                Ok(_) => "running",
                Err(e) if e.app_refused() => "token_revoked",
                Err(_) => "slack_unreachable",
            });
        }
        found
    }

    async fn read_all(
        &self,
        api: &dyn WebApi,
        started: &Connection,
        bot: &str,
    ) -> Result<usize, WebError> {
        let mut total = 0;
        let list = self.dialogs(api, started).await?;
        self.follow_dialogs(started, &list)?;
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
        let bound: Vec<(String, String)> = self
            .read(|s| {
                s.channels
                    .iter()
                    .filter(|(_, c)| c.blocked.is_none())
                    .filter_map(|(id, c)| Some((id.clone(), c.conversation.clone()?)))
                    .collect()
            })
            .map_err(|_| WebError::unreachable())?;
        // One look per channel, and one request per thread it says to ask: the pause follows the larger.
        self.places
            .store(dialogs.len() + bound.len(), Ordering::Relaxed);
        let mut look = Look {
            started,
            bot,
            since: seconds(started.as_ref().map_or(0, |(_, at)| *at)),
            asked: 0,
            old: Vec::new(),
        };
        for dm in &dialogs {
            let Some(place) = due() else { continue };
            let roots = links.values().filter(|l| &l.dm == dm);
            let roots: Vec<&String> = roots.flat_map(|l| l.threads.values()).collect();
            let read = self.read_channel(api, dm, None, &roots, &mut look).await;
            total += self
                .settled(started, None, read)
                .inspect_err(|_| self.cut_at(place))?;
        }
        // Of the threads of agents that are out of the look and quiet for a day, one a round.
        if !look.old.is_empty() {
            let next = self.old.fetch_add(1, Ordering::Relaxed) % look.old.len();
            let (dm, root) = look.old[next].clone();
            let oldest = self.read_to(&format!("{dm}/{root}"));
            let oldest = oldest.unwrap_or_else(|| root.clone());
            total += self
                .thread(api, &dm, (&root, &oldest), true, &mut look)
                .await
                .inspect_err(|_| self.cut_at(dialogs.len()))?;
        }
        let seen = seen(self).await?;
        for (id, conversation) in bound {
            let Some(place) = due() else { continue };
            let department = Some((conversation.as_str(), &seen));
            let read = self
                .read_channel(api, &id, department, &[], &mut look)
                .await;
            total += self
                .settled(started, Some(&id), read)
                .inspect_err(|_| self.cut_at(place))?;
        }
        self.cut_at(0);
        total += self.reactions(api, started, bot).await?;
        Ok(total)
    }

    /// Another app has another direct channel with the same person: the link follows the one Slack lists, and
    /// the roots posted in the earlier one are made anew.
    fn follow_dialogs(&self, started: &Connection, list: &Value) -> Result<(), WebError> {
        self.change_on(started, |s| {
            for channel in list["channels"].as_array().into_iter().flatten() {
                let (Some(id), Some(user)) = (channel["id"].as_str(), channel["user"].as_str())
                else {
                    continue;
                };
                let mut moved = Vec::new();
                for (member, link) in &mut s.links {
                    if link.slack_id == user && link.dm != id {
                        moved.push((
                            member.clone(),
                            std::mem::replace(&mut link.dm, id.to_owned()),
                        ));
                        link.threads.clear();
                    }
                }
                for (member, old_dm) in moved {
                    for awaiting in &mut s.awaiting {
                        if awaiting.member_id == member && awaiting.channel == old_dm {
                            awaiting.channel = id.to_owned();
                            awaiting.thread_ts = None;
                        }
                    }
                    for outgoing in &mut s.outgoing {
                        if outgoing.member_id.as_deref() == Some(member.as_str())
                            && outgoing.channel == old_dm
                        {
                            outgoing.channel = id.to_owned();
                            outgoing.thread_ts = None;
                        }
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
        started: &Connection,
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
            let _ = self.change_on(started, |s| s.block(id, code));
        }
        Ok(0)
    }

    /// The direct channels change only when somebody new writes to the bot, and Slack lists them about 20
    /// times a minute: they are asked once a minute.
    async fn dialogs(&self, api: &dyn WebApi, started: &Connection) -> Result<Value, WebError> {
        let now = self.now();
        if let Ok(kept) = self.dialogs.lock()
            && let Some((at, by, list)) = kept.as_ref()
            && by == started
            && now.saturating_sub(*at) < 60_000
        {
            return Ok(list.clone());
        }
        let list = api
            .call("conversations.list", json!({ "types": "im", "limit": 200 }))
            .await?;
        if let Ok(mut kept) = self.dialogs.lock() {
            *kept = Some((now, started.clone(), list.clone()));
        }
        Ok(list)
    }

    /// A direct channel or a department one: one look at its history gives the new lines and says which
    /// threads have something newer than what was read, so a quiet channel costs one request. A thread
    /// started by somebody else than an agent is read from where the channel was read to; once its root left the look it
    /// is not asked any more (a known limit). A root of an agent that more than a page of later messages
    /// pushed out is asked itself: at once if somebody wrote in it during the last day, otherwise it goes to
    /// `old` and waits for its turn.
    ///
    /// `department`: the conversation of a department channel. People write to each other in Slack too: before
    /// a line or a reply is taken in, and as soon as the rights on the ship changed, who may not read leaves.
    async fn read_channel(
        &self,
        api: &dyn WebApi,
        channel: &str,
        department: Option<(&str, &Seen)>,
        roots: &[&String],
        look: &mut Look<'_>,
    ) -> Result<usize, WebError> {
        let read_to = self.read_to(channel);
        let read_to = read_to.unwrap_or_else(|| look.since.clone());
        let page = self.history(api, channel, &read_to).await?;
        let new: Vec<Value> = page
            .iter()
            .filter(|m| m["ts"].as_str().is_some_and(|t| ts_after(t, &read_to)))
            .cloned()
            .collect();
        // The threads to ask, each with where it was read to.
        let mut threads: Vec<(String, String)> = Vec::new();
        for parent in &page {
            let (Some(root), Some(latest)) =
                (parent["ts"].as_str(), parent["latest_reply"].as_str())
            else {
                continue;
            };
            let oldest = self.read_to(&format!("{channel}/{root}"));
            let oldest = oldest.unwrap_or_else(|| {
                let agents = roots.iter().any(|r| *r == root);
                let later = !agents && ts_after(&read_to, root);
                if later { &read_to } else { root }.to_owned()
            });
            if ts_after(latest, &oldest) {
                threads.push((root.to_owned(), oldest));
            }
        }
        let day_ago = seconds(self.now().saturating_sub(DAY_SECONDS * 1000));
        for root in roots {
            if page.iter().any(|m| m["ts"].as_str() == Some(root.as_str())) {
                continue;
            }
            let oldest = self.read_to(&format!("{channel}/{root}"));
            let oldest = oldest.unwrap_or_else(|| (*root).clone());
            if ts_after(&oldest, &day_ago) {
                threads.push(((*root).clone(), oldest));
            } else {
                look.old.push((channel.to_owned(), (*root).clone()));
            }
        }
        if let Some((conversation, seen)) = department {
            let lines =
                !threads.is_empty() || new.iter().any(|m| content::read(m, look.bot).is_some());
            if lines || !self.holds(channel, &seen.allowed(conversation)) {
                admit(self, api, look.started, channel, conversation).await?;
            }
        }
        // Kept before the cursor of the channel moves: a thread that cannot be read now is asked again from here.
        if !threads.is_empty() {
            self.change_on(look.started, |s| {
                for (root, oldest) in &threads {
                    s.advance(&format!("{channel}/{root}"), oldest);
                }
            })
            .map_err(|_| WebError::unreachable())?;
        }
        let direct = department.is_none();
        let new = Value::Array(new);
        let mut total = self.take(channel, channel, direct, None, look, &new)?;
        for (root, oldest) in &threads {
            total += self
                .thread(api, channel, (root, oldest), direct, look)
                .await?;
        }
        Ok(total)
    }

    /// The history of a channel, newest first, back to what was read.
    async fn history(
        &self,
        api: &dyn WebApi,
        channel: &str,
        read_to: &str,
    ) -> Result<Vec<Value>, WebError> {
        let mut page = Vec::new();
        let mut next: Option<String> = None;
        for _ in 0..HISTORY_PAGES {
            let mut params = json!({ "channel": channel, "limit": DIALOG_LIMIT });
            if let Some(cursor) = &next {
                params["cursor"] = json!(cursor);
            }
            let answer = api.call("conversations.history", params).await?;
            page.extend(answer["messages"].as_array().cloned().unwrap_or_default());
            // The newest come first: once the page reaches what was read, nothing new is further back.
            let reached = page
                .iter()
                .any(|m| m["ts"].as_str().is_some_and(|t| !ts_after(t, read_to)));
            next = next_page(&answer).filter(|_| !reached);
            if next.is_none() {
                return Ok(page);
            }
        }
        // Not read to its end: nothing is kept, and the next round asks again from the same cursor.
        Err(WebError::unreachable())
    }

    fn read_to(&self, cursor: &str) -> Option<String> {
        let read = self.read(|s| s.cursors.get(cursor).cloned());
        read.ok().flatten()
    }

    /// What is new in the thread `(root, read to)`. One thread that Slack refuses (its root deleted) holds
    /// up none of the others.
    async fn thread(
        &self,
        api: &dyn WebApi,
        channel: &str,
        (root, oldest): (&str, &str),
        direct: bool,
        look: &mut Look<'_>,
    ) -> Result<usize, WebError> {
        look.asked += 1;
        self.places.fetch_max(look.asked, Ordering::Relaxed);
        let params =
            json!({ "channel": channel, "ts": root, "oldest": oldest, "limit": REPLIES_LIMIT });
        let read = match api.call("conversations.replies", params).await {
            Ok(page) => self.take(
                &format!("{channel}/{root}"),
                channel,
                direct,
                Some(root),
                look,
                &page["messages"],
            ),
            Err(e) => Err(e),
        };
        self.settled(look.started, None, read)
    }

    /// Keeps the new messages of one channel or thread, oldest first, with the new cursor.
    fn take(
        &self,
        cursor: &str,
        channel: &str,
        direct: bool,
        root: Option<&str>,
        look: &Look<'_>,
        messages: &Value,
    ) -> Result<usize, WebError> {
        let mut found: Vec<Incoming> = messages
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| content::read(m, look.bot))
            .filter(|m| root != Some(m.ts.as_str()))
            .map(|mut m| {
                // What a stranger says is not kept at all: only that there was somebody to answer. A link
                // code is how one stops being a stranger.
                let known = self.read(|s| s.member_by_slack(&m.user).is_some());
                if !known.unwrap_or(false) {
                    let code = m.words.trim_start().get(..5);
                    if !code.is_some_and(|c| c.eq_ignore_ascii_case("link ")) {
                        m.words.clear();
                    }
                    m.rest = Value::Null;
                    m.files.clear();
                }
                Incoming {
                    channel: channel.to_owned(),
                    thread_ts: root
                        .map(str::to_owned)
                        .or(m.thread_ts)
                        .filter(|t| *t != m.ts),
                    ts: m.ts,
                    user: m.user,
                    text: m.words,
                    rest: m.rest,
                    files: m.files,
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
        self.change_on(look.started, |s| {
            for m in found {
                let (user, channel) = (m.user.clone(), m.channel.clone());
                match s.keep(Some(cursor), m) {
                    Ok(taken) => kept += usize::from(taken),
                    // A linked person is told to wait, at most once a window; a stranger is not.
                    Err(()) if s.member_by_slack(&user).is_some() => {
                        self.notice(s, &user, &channel, "too_many_messages");
                    }
                    Err(()) => {}
                }
            }
            if let Some(ts) = newest {
                s.advance(cursor, ts);
            }
        })
        .map_err(|_| WebError::unreachable())?;
        Ok(kept)
    }
}
