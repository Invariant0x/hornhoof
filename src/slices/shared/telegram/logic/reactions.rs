//! A reaction put on a line of the bot is a letter to whom that line came from. Telegram names only the number of the
//! message, which the core knows once it has sent it, so what was handed to the core is remembered by its key and
//! asked about when a reaction comes.

use super::engine::{Engine, GENERAL, Out, SENDER};
use super::model::{Heard, Sent, Sign, State};
use app_platform::ports::{
    channel::{outcome, receipt},
    incoming::{MAX_EXCERPT, reaction, removed},
};
use serde_json::Value;
use std::sync::atomic::Ordering;

/// How many of the latest lines of a chat can still be reacted to.
const KEPT: usize = 100;

/// The signs put on the message and those taken off it, as the letter says them; none: nothing changed.
pub(super) fn changed(telegram: &Value) -> Option<String> {
    let signs = |key: &str| {
        let list = telegram[key].as_array().into_iter().flatten();
        list.filter_map(|r| r["emoji"].as_str()).collect::<Vec<_>>()
    };
    let (old, new) = (signs("old_reaction"), signs("new_reaction"));
    let without = |all: &[&str], those: &[&str]| {
        let left = all.iter().filter(|sign| !those.contains(sign));
        left.copied().collect::<String>()
    };
    let (put, taken) = (without(&new, &old), without(&old, &new));
    match (put.is_empty(), taken.is_empty()) {
        (true, true) => None,
        (false, true) => Some(put),
        (true, false) => Some(removed(&taken)),
        (false, false) => Some(format!("{put}, {}", removed(&taken))),
    }
}

fn numbers(receipt: &Value) -> Vec<i64> {
    match receipt["message_ids"].as_array() {
        Some(all) => all.iter().filter_map(Value::as_i64).collect(),
        None => receipt["message_id"].as_i64().into_iter().collect(),
    }
}

fn number(state: &mut State, chat: &str, key: &str, ids: &[i64]) {
    let lines = state.sent.entry(chat.to_owned()).or_default();
    if let Some(line) = lines.iter_mut().find(|l| l.key == key) {
        line.ids = ids.to_vec();
    }
}

/// Drops the topic `thread` of a chat and puts the place of what it carried before the letter at `at`.
fn forget(state: &mut State, chat: &str, thread: i64, at: u64) {
    let before = |after: Option<u64>| Some(after.map_or(at - 1, |a| a.min(at - 1)));
    let links = state.links.values_mut();
    for link in links.filter(|l| l.telegram_id.to_string() == chat) {
        let held = link.topics.len();
        link.topics.retain(|_, id| *id != thread);
        if link.topics.len() < held {
            link.after = before(link.after);
        }
    }
    let group = state.groups.get_mut(chat).into_iter();
    for topic in group.flat_map(|g| g.topics.values_mut()) {
        if topic.thread_id == Some(thread) {
            topic.thread_id = None;
            topic.after = before(topic.after);
        }
    }
}

impl Engine {
    /// Keeps what was handed to the core for a chat under `key`.
    pub(super) fn remember(
        &self,
        chat: i64,
        to: &str,
        message: &Value,
        out: (&str, Option<(i64, u64)>),
    ) {
        let (key, topic) = out;
        let text = message["text"]
            .as_str()
            .or_else(|| message["files"][0]["name"].as_str());
        let sent = Sent {
            key: key.to_owned(),
            to: to.to_owned(),
            excerpt: text.unwrap_or_default().chars().take(MAX_EXCERPT).collect(),
            ids: Vec::new(),
            topic,
        };
        // Unsaved, a reaction to this line says nothing; the line itself is with the core.
        let _ = self.change(|s| {
            let lines = s.sent.entry(chat.to_string()).or_default();
            if !lines.iter().any(|l| l.key == sent.key) {
                lines.push(sent);
                lines.drain(..lines.len().saturating_sub(KEPT));
            }
        });
    }

    /// Keeps where a person's letter stands.
    pub(super) fn keep_heard(&self, chat: i64, heard: Heard) {
        // Unsaved, an answer to this letter goes untied; the letter itself is in the chat.
        let _ = self.change(|s| {
            let letters = s.heard.entry(chat.to_string()).or_default();
            letters.push(heard);
            letters.drain(..letters.len().saturating_sub(KEPT));
        });
    }

    /// The message of a person's letter, if it stands in this topic of the chat: Telegram ties nothing across
    /// topics.
    pub(super) fn heard(&self, chat: i64, thread: Option<i64>, letter: &str) -> Option<i64> {
        let thread = thread.filter(|thread| *thread != GENERAL);
        let found = self.read(|s| {
            let letters = s.heard.get(&chat.to_string())?;
            let same = |h: &&Heard| h.letter == letter && h.thread == thread;
            letters.iter().rev().find(same).map(|h| h.id)
        });
        found.ok().flatten()
    }

    /// The line of the chat that stands as message `id`, asking the core for the numbers not known yet.
    pub(super) async fn standing(&self, connection: &str, chat: i64, id: i64) -> Option<Option<Sent>> {
        let key = chat.to_string();
        let lines = self.read(|s| s.sent.get(&key).cloned().unwrap_or_default());
        for mut line in lines.ok()?.into_iter().rev() {
            if line.ids.is_empty() {
                let asked = receipt(self.doors(), connection, SENDER, &line.key).await?;
                let Some(receipt) = asked else {
                    continue;
                };
                line.ids = numbers(&receipt);
                self.change(|s| number(s, &key, &line.key, &line.ids))
                    .ok()?;
            }
            if line.ids.contains(&id) {
                return Some(Some(line));
            }
        }
        Some(None)
    }

    /// Asks what became of the lines sent into topics. A person may have deleted one: it is forgotten, so that it
    /// is made again, and the chat is carried again from before the first line that was lost in it. The new topic
    /// makes another send of the same words; what reached another place is the same send and does not go twice.
    /// `true`: a topic was forgotten.
    pub(super) async fn lost_topics(&self, connection: &str) -> bool {
        let Ok(sent) = self.read(|s| s.sent.clone()) else {
            return false;
        };
        let mut lost = false;
        for (chat, lines) in &sent {
            for line in lines.iter().filter(|l| l.ids.is_empty()) {
                let Some((thread, at)) = line.topic else {
                    continue;
                };
                let asked = outcome(self.doors(), connection, SENDER, &line.key).await;
                let Some(Some(said)) = asked else {
                    continue;
                };
                let gone = said["reason"] == "topic_gone";
                let _ = self.change(|s| match said["status"].as_str() {
                    Some("sent") => number(s, chat, &line.key, &numbers(&said["receipt"])),
                    Some("rejected" | "unsupported") => {
                        if gone {
                            forget(s, chat, thread, at);
                        }
                        let lines = s.sent.entry(chat.clone()).or_default();
                        lines.retain(|l| l.key != line.key);
                    }
                    _ => {}
                });
                lost |= gone;
            }
        }
        if lost {
            self.brought.store(0, Ordering::Relaxed);
        }
        lost
    }

    pub(super) fn keep_sign(&self, sign: Sign) {
        // Unsaved, a refused reaction is not said as a line.
        let _ = self.change(|s| {
            s.signs.push(sign);
            s.signs.drain(..s.signs.len().saturating_sub(KEPT));
        });
    }

    /// A reaction Telegram would not take goes as an ordinary line.
    pub(super) async fn refused_signs(&self, connection: &str) -> Option<()> {
        for sign in self.read(|s| s.signs.clone()).ok()? {
            let said = outcome(self.doors(), connection, SENDER, &sign.key).await?;
            match said.as_ref().map(|said| said["status"].as_str()) {
                Some(Some("rejected" | "unsupported")) => {
                    let key = format!("{}-line", sign.key);
                    self.remember(sign.chat, &sign.to, &sign.message, (&key, None));
                    self.send_out(Out {
                        connection,
                        key,
                        chat: sign.chat,
                        thread: sign.thread,
                        on: None,
                        message: sign.message,
                    })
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

    /// The line reacted to and the words of the letter; `Some(None)`: there is nothing to tell.
    pub(super) async fn reacted(
        &self,
        connection: &str,
        chat: i64,
        id: i64,
        telegram: &Value,
    ) -> Option<Option<(Sent, String)>> {
        let Some(signs) = changed(telegram) else {
            return Some(None);
        };
        let found = self.standing(connection, chat, id).await?;
        Some(found.map(|line| {
            let text = reaction(&signs, &line.excerpt);
            (line, text)
        }))
    }
}
