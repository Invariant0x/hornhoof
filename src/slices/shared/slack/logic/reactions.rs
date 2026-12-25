//! The reactions of linked people (F90). The history is read from a cursor and never shows a reaction on an
//! older message, so Slack is asked what each person has reacted to, one person at a time, and what changed
//! since the last look becomes a letter like any other.

use super::content::typed;
use super::engine::Engine;
use super::model::{Incoming, Reaction, State};
use super::structure::Connection;
use super::web::{WebApi, WebError};
use app_platform::ports::incoming::{MAX_EXCERPT, reaction};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::atomic::Ordering};

/// `reactions.list` takes 20 a minute and more: one request in this time, for the whole app.
const EVERY: u64 = 5_000;
/// How long to leave an app without `reactions:read` alone.
const NO_SCOPE: u64 = 3_600_000;
const MAX_KEPT: usize = 500;

impl Engine {
    /// Asks for the next person's reactions when it is time. A refused app and a rate limit stop the round as
    /// anywhere else in the reading; any other refusal waits for the next turn.
    pub(super) async fn reactions(
        &self,
        api: &dyn WebApi,
        started: &Connection,
        bot: &str,
    ) -> Result<usize, WebError> {
        let now = self.now();
        if now < self.react_after.load(Ordering::Relaxed) {
            return Ok(0);
        }
        let people = self
            .read(|s| {
                let ids = s.links.values().map(|l| l.slack_id.clone());
                ids.collect::<Vec<_>>()
            })
            .map_err(|_| WebError::unreachable())?;
        if people.is_empty() {
            return Ok(0);
        }
        let turn = self.react_turn.fetch_add(1, Ordering::Relaxed) % people.len();
        let user = &people[turn];
        self.react_after.store(now + EVERY, Ordering::Relaxed);
        // `full`: without it a long list of who reacted may leave the person out.
        let params = json!({ "user": user, "limit": 100, "full": true });
        match api.call("reactions.list", params).await {
            Ok(answer) => self
                .change_on(started, |s| {
                    let (kept, full) = take(s, user, bot, &answer, now);
                    if let Some(channel) = full {
                        self.notice(s, user, &channel, "too_many_messages");
                    }
                    kept
                })
                .map_err(|_| WebError::unreachable()),
            Err(e) if e.app_refused() || e.rate_limited() => Err(e),
            Err(e) => {
                if e.error.as_deref() == Some("missing_scope") {
                    self.react_after.store(now + NO_SCOPE, Ordering::Relaxed);
                }
                Ok(0)
            }
        }
    }
}

/// Slack names a reaction by a word, a skin tone after `::`; the common ones are shown as their sign.
fn sign(name: &str) -> String {
    let sign = match name.split("::").next().unwrap_or(name) {
        "+1" | "thumbsup" => "👍",
        "-1" | "thumbsdown" => "👎",
        "heart" => "❤️",
        "fire" => "🔥",
        "eyes" => "👀",
        "joy" => "😂",
        "tada" => "🎉",
        "pray" => "🙏",
        "clap" => "👏",
        "rocket" => "🚀",
        "100" => "💯",
        "white_check_mark" => "✅",
        _ => return format!(":{name}:"),
    };
    sign.to_owned()
}

/// Keeps what the person's reactions are now, and the letters for what changed, in one step. Gives how many
/// letters were taken and the channel of one the full queue did not take.
fn take(s: &mut State, user: &str, bot: &str, answer: &Value, now: u64) -> (usize, Option<String>) {
    let Some((member, link)) = s.member_by_slack(user) else {
        return (0, None);
    };
    let (member, dm, known) = (member.clone(), link.dm.clone(), link.reactions.clone());
    let mut messages: Vec<(&str, &Value)> = Vec::new();
    let mut current = BTreeSet::new();
    for item in answer["items"].as_array().into_iter().flatten() {
        let message = &item["message"];
        let (Some(channel), Some(ts)) = (item["channel"].as_str(), message["ts"].as_str()) else {
            continue;
        };
        if item["type"] != "message" {
            continue;
        }
        messages.push((channel, message));
        for reaction in message["reactions"].as_array().into_iter().flatten() {
            let mut users = reaction["users"].as_array().into_iter().flatten();
            if let Some(name) = reaction["name"].as_str()
                && users.any(|u| u == user)
            {
                current.insert((ts.to_owned(), channel.to_owned(), name.to_owned()));
            }
        }
    }
    let message = |key: &Reaction| {
        let same = |(channel, m): &&(&str, &Value)| *channel == key.1 && m["ts"] == key.0.as_str();
        messages.iter().find(same).map(|(_, m)| *m)
    };
    // The whole list: what is not in it is gone, not pushed beyond its limit.
    let whole = answer["response_metadata"]["next_cursor"]
        .as_str()
        .is_none_or(str::is_empty)
        && answer["paging"]["pages"].as_u64().is_none_or(|p| p <= 1);
    let first = known.is_none();
    let known = known.unwrap_or_default();
    // Only what was put: a reaction taken away says nothing.
    let added: Vec<&Reaction> = current.difference(&known).filter(|_| !first).collect();
    let mut kept = 0;
    let mut full = None;
    for (n, key) in added.into_iter().enumerate() {
        let (ts, channel, name) = key;
        let Some(message) = message(key) else {
            continue;
        };
        let direct = *channel == dm;
        let words = typed(message["text"].as_str().unwrap_or_default());
        let words: String = words.chars().take(MAX_EXCERPT).collect();
        // The thread of the message; a message of the bot that starts an agent's thread is its own.
        let root = s.links.get(&member).is_some_and(|l| {
            direct && message["user"] == bot && l.threads.values().any(|t| t == ts)
        });
        let thread_ts = message["thread_ts"]
            .as_str()
            .or(root.then_some(ts.as_str()))
            .map(str::to_owned);
        let letter = Incoming {
            channel: channel.clone(),
            // Not the `ts` of the message: the same reaction put again later is another letter.
            ts: format!("{}.{:03}000r{n}", now / 1000, now % 1000),
            thread_ts,
            user: user.to_owned(),
            text: reaction(&sign(name), &words),
            rest: Value::Null,
            files: Vec::new(),
            direct,
            attempts: 0,
            next_at: 0,
        };
        match s.keep(None, letter) {
            Ok(taken) => kept += usize::from(taken),
            Err(()) => full = Some(channel.clone()),
        }
    }
    // What was only pushed beyond the list stays known, so it is not new when it shows again.
    let mut all: BTreeSet<Reaction> = known
        .into_iter()
        .filter(|key| !whole && message(key).is_none())
        .collect();
    all.extend(current.iter().cloned());
    while all.len() > MAX_KEPT {
        let Some(oldest) = all.iter().find(|key| !current.contains(*key)).cloned() else {
            break;
        };
        all.remove(&oldest);
    }
    if let Some(link) = s.links.get_mut(&member) {
        link.reactions = Some(all);
    }
    (kept, full)
}
