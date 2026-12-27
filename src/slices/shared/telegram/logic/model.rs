//! Rules of shared/telegram with no I/O: nicks, links, groups bound to one conversation, the
//! incoming and outgoing queues and who may read what. Every function takes `now` (ms) so tests drive time.

use app_core::relay;
pub(crate) use app_core::relay::Person;
use app_platform::ports::incoming::{File, MAX_EXCERPT, reaction};
use app_platform::ports::linking::{self, hex};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// Limits for strangers (not linked): what goes over is dropped (K4, K12).
pub(crate) const MAX_STRANGER_INCOMING: usize = 1000;
pub(crate) const MAX_STRANGER_PER_SENDER: usize = 20;
/// Hints and refusals waiting to go out, for everyone together; over it a hint is dropped.
pub(crate) const MAX_NOTICES: usize = 200;
/// A linked person's own queue. Over it the message is not kept: the person is told to wait and it is
/// counted (K12). Answers of agents to them are never dropped.
pub(crate) const MAX_OWN_PER_SENDER: usize = 200;
/// Lines of one group waiting to go out; over it the group history is not read further (its cursor stays).
pub(crate) const MAX_GROUP_HELD: usize = 100;
/// Accounts still to be told their queue is full; each appears once, and the list is bounded (K14).
pub(crate) const MAX_OVERFLOW: usize = 200;
/// Telegram takes at most this many UTF-16 units a message.
pub(crate) const MAX_TEXT: usize = 4096;
const MAX_REPLY_ROUTES: usize = 500;

/// The bot as Telegram named it. Its token lives in a separate private file, never here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Bot {
    pub id: i64,
    pub username: String,
    pub offset: i64,
}

/// The Telegram nick written in a person's card: the bot knows them by it until their first message binds
/// the numeric id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Nick {
    /// Lower case, no `@`.
    pub nick: String,
    pub name: String,
    pub owner: bool,
}

/// What was typed or pasted as a nick: `@Name`, `name` or a t.me link. `Some("")` empties the field.
pub(crate) fn nick_of(typed: &str) -> Option<String> {
    let typed = typed.trim().to_lowercase();
    let rest = typed.strip_prefix("https://").unwrap_or(&typed);
    let rest = rest.strip_prefix("t.me/").unwrap_or(rest);
    let nick = rest.trim_start_matches('@').trim_end_matches('/');
    (nick.len() <= 32 && nick.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then(|| nick.to_owned())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Link {
    pub telegram_id: i64,
    pub name: String,
    pub owner: bool,
    pub linked_at: u64,
    /// The Telegram name of the account, as it was at linking; a link made before this has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub account: String,
    /// The language their Telegram named last.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
    /// Topics of the private chat, one per agent, when the bot has topics in private chats.
    #[serde(default)]
    pub topics: BTreeMap<String, i64>,
    /// The turns of the person's own dialogue in the app already seen, per agent.
    #[serde(default)]
    pub heard: BTreeMap<String, BTreeSet<String>>,
    /// Taken out of the common group after they left the project: once, so a later invitation stands.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub out: bool,
}

/// The topic of the supergroup that carries one department conversation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Topic {
    #[serde(default)]
    pub thread_id: Option<i64>,
    /// The last line of the group conversation already carried to Telegram.
    #[serde(default)]
    pub after: Option<String>,
    /// Lines written before the topic was made stay where they are; only new lines are carried.
    #[serde(default)]
    pub feed_started: bool,
}

/// A supergroup the bot was added to. The one the owner repeats the chats into has a topic per department.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Group {
    pub title: String,
    /// Topics by conversation key.
    #[serde(default)]
    pub topics: BTreeMap<String, Topic>,
    /// Why nothing goes to the group right now (a machine code), shown to the owner.
    #[serde(default)]
    pub blocked: Option<String>,
    /// The Telegram id of who put the bot into the group.
    #[serde(default)]
    pub added_by: Option<i64>,
    /// The Telegram id of the captain who has been asked whether this group is theirs.
    #[serde(default)]
    pub asked: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Incoming {
    pub update_id: i64,
    pub chat_id: i64,
    pub private: bool,
    #[serde(default)]
    pub thread_id: Option<i64>,
    pub from_id: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
    #[serde(default)]
    pub lang: String,
    pub text: String,
    #[serde(default)]
    pub message_id: i64,
    #[serde(default)]
    pub reply_to: Option<i64>,
    /// What the message held besides words and envelope.
    #[serde(default)]
    pub rest: serde_json::Value,
    #[serde(default)]
    pub files: Vec<File>,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub next_at: u64,
}

/// A letter delivered to the conversation whose answer still has to go back to Telegram.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Awaiting {
    pub request_id: String,
    pub agent_id: String,
    pub member_id: String,
    pub conversation: String,
    pub chat_id: i64,
    #[serde(default)]
    pub thread_id: Option<i64>,
    /// The person was told that the answer waits at a limit.
    #[serde(default)]
    pub told: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Outgoing {
    pub id: String,
    /// The person a private message goes to; `None` for a group conversation.
    #[serde(default)]
    pub member_id: Option<String>,
    #[serde(default)]
    pub agent_id: Option<String>,
    pub conversation: String,
    pub chat_id: i64,
    #[serde(default)]
    pub thread_id: Option<i64>,
    pub text: String,
    /// How many UTF-16 units at the start are the author's name, shown in bold; the first line is then who
    /// writes.
    #[serde(default)]
    pub bold: usize,
    /// The id of the conversation's file this item is; the text is then its caption.
    #[serde(default)]
    pub file: Option<String>,
    /// The button under the text, as Telegram takes it (`reply_markup`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markup: Option<serde_json::Value>,
    /// Pieces of a long text already sent, so a retry goes on where it stopped.
    #[serde(default)]
    pub sent_parts: usize,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub next_at: u64,
}

impl Outgoing {
    /// The messages the text goes in, each beginning with who writes when the text has an author (F89).
    pub fn pieces(&self) -> Vec<String> {
        if self.bold > 0
            && let Some((head, body)) = self.text.split_once('\n')
        {
            let head = format!("{head}\n");
            let room = MAX_TEXT.saturating_sub(head.encode_utf16().count());
            let pieces = relay::split(body, room, char::len_utf16);
            if !pieces.is_empty() {
                return pieces.iter().map(|p| format!("{head}{p}")).collect();
            }
        }
        relay::split(&self.text, MAX_TEXT, char::len_utf16)
    }
}

/// Lines remembered per group as already carried: far more than one portion of the history (200).
const MAX_CARRIED: usize = 1024;

/// A message seen in a chat: where a reply or a reaction to it goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReplyRoute {
    pub chat_id: i64,
    pub message_id: i64,
    /// Empty when the message is no agent's.
    pub agent_id: String,
    #[serde(default)]
    pub thread_id: Option<i64>,
    #[serde(default)]
    pub text: String,
    /// The first line of `text` names who says it.
    #[serde(default)]
    pub signed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    #[serde(default)]
    pub bot: Option<Bot>,
    /// Nicks written in the cards, by member.
    #[serde(default)]
    pub nicks: BTreeMap<String, Nick>,
    #[serde(default)]
    pub links: BTreeMap<String, Link>,
    #[serde(default)]
    pub groups: BTreeMap<String, Group>,
    #[serde(default)]
    pub incoming: Vec<Incoming>,
    #[serde(default)]
    pub awaiting: Vec<Awaiting>,
    #[serde(default)]
    pub outgoing: Vec<Outgoing>,
    #[serde(default)]
    pub replies: Vec<ReplyRoute>,
    /// When each account last got a refusal or hint (K4).
    #[serde(default)]
    pub noticed: BTreeMap<String, u64>,
    /// Linked accounts whose message was refused for a full queue and who still have to be told so.
    #[serde(default)]
    pub overflow: Vec<i64>,
    /// Parts handed to Telegram whose success is not kept yet: outgoing id → (chat, part). Telegram keeps no
    /// history to ask, so a mark left after a restart or a failed save is never sent again.
    #[serde(default)]
    pub inflight: BTreeMap<String, (i64, usize)>,
    /// The lines of each conversation's history already queued for Telegram, by chat and conversation, the newest last (at most
    /// MAX_CARRIED): the key of one message per line is (chat, line id).
    #[serde(default)]
    pub carried: BTreeMap<String, Vec<String>>,
}

impl State {
    pub fn may_notice(&mut self, chat_id: i64, now: u64) -> bool {
        linking::may_notice(&mut self.noticed, &chat_id.to_string(), now)
    }

    /// Queues a hint or refusal; a full hint queue drops it and counts the loss (K4). Answers and group lines
    /// are pushed straight to `outgoing` and never dropped (K12).
    pub fn push_notice(&mut self, item: Outgoing) -> bool {
        if self
            .outgoing
            .iter()
            .filter(|o| o.conversation == "notice")
            .count()
            >= MAX_NOTICES
        {
            return false;
        }
        self.outgoing.push(item);
        true
    }

    /// How many lines of this group still wait to go out.
    pub fn group_held(&self, chat_id: i64) -> usize {
        self.outgoing
            .iter()
            .filter(|o| o.chat_id == chat_id && o.member_id.is_none())
            .count()
    }

    /// Writes the nick of a member's card. Another nick drops the binding at once; an empty one only drops.
    pub fn set_nick(&mut self, member: &str, nick: Nick) {
        let same = self.nicks.get(member).is_some_and(|n| n.nick == nick.nick);
        if same && self.links.contains_key(member) {
            if let Some(n) = self.nicks.get_mut(member) {
                n.name = nick.name.clone();
                n.owner = nick.owner;
            }
            if let Some(l) = self.links.get_mut(member) {
                l.name = nick.name;
                l.owner = nick.owner;
            }
            return;
        }
        self.unlink(member);
        self.nicks.remove(member);
        if nick.nick.is_empty() {
            return;
        }
        self.nicks.insert(member.to_owned(), nick);
    }

    /// The first word from a nick written in a card binds its numeric id; from then on the id counts. `true`
    /// when a binding was made.
    pub fn bind(&mut self, username: &str, telegram_id: i64, now: u64) -> bool {
        let username = username.to_lowercase();
        if username.is_empty() || self.member_by_telegram(telegram_id).is_some() {
            return false;
        }
        let Some((member, nick)) = self
            .nicks
            .iter()
            .find(|(m, n)| n.nick == username && !self.links.contains_key(*m))
        else {
            return false;
        };
        let link = Link {
            telegram_id,
            name: nick.name.clone(),
            owner: nick.owner,
            linked_at: now,
            account: username,
            lang: String::new(),
            topics: BTreeMap::new(),
            heard: Default::default(),
            out: false,
        };
        self.links.insert(member.clone(), link);
        true
    }

    /// Unlinking or revoking is immediate: what still waits for this person is dropped (A4).
    pub fn unlink(&mut self, member: &str) -> bool {
        let gone = self.links.remove(member).is_some();
        self.outgoing
            .retain(|o| o.member_id.as_deref() != Some(member));
        self.awaiting.retain(|a| a.member_id != member);
        gone
    }

    pub fn member_by_telegram(&self, telegram_id: i64) -> Option<(&String, &Link)> {
        self.links
            .iter()
            .find(|(_, l)| l.telegram_id == telegram_id)
    }

    pub fn is_bot(&self, id: i64) -> bool {
        self.bot.as_ref().is_some_and(|b| b.id == id)
    }

    /// Another bot means other chats: links stay (they are people), the rest of the old bot is dropped, the
    /// topics of the private chats with it (E1, R7). Returns `true` when the bot changed.
    pub fn set_bot(&mut self, id: i64, username: &str) -> bool {
        let same_bot = self.bot.as_ref().is_some_and(|b| b.id == id);
        if !same_bot {
            self.groups.clear();
            self.incoming.clear();
            self.awaiting.clear();
            self.outgoing.clear();
            self.replies.clear();
            self.inflight.clear();
            self.overflow.clear();
            self.carried.clear();
            for link in self.links.values_mut() {
                link.topics.clear();
                link.heard.clear();
            }
        }
        let offset = self
            .bot
            .as_ref()
            .filter(|_| same_bot)
            .map_or(0, |b| b.offset);
        self.bot = Some(Bot {
            id,
            username: username.to_owned(),
            offset,
        });
        !same_bot
    }

    /// Updates are kept together with the new offset, so the offset never runs past an unkept update (D-1).
    /// An update below the offset was kept already and is ignored.
    pub fn keep(&mut self, update: Kept, now: u64) {
        let Some(bot) = self.bot.as_mut() else { return };
        if update.update_id < bot.offset {
            return;
        }
        bot.offset = update.update_id + 1;
        for what in update.what {
            self.keep_one(what, now);
        }
    }

    fn keep_one(&mut self, what: KeptWhat, now: u64) {
        match what {
            // A reaction has no topic of its own: it is where the message it is put on is.
            KeptWhat::Reaction(mut m) => {
                // Only what was put: a reaction taken away says nothing.
                let signs = added_signs(&m.rest);
                if signs.is_empty() {
                    return;
                }
                let on = m.reply_to.and_then(|id| self.route_of(m.chat_id, id));
                let mut words = String::new();
                if let Some(route) = on {
                    m.thread_id = route.thread_id;
                    words = match route.signed {
                        true => route.text.split_once('\n').map_or("", |(_, said)| said),
                        false => &route.text,
                    }
                    .to_owned();
                }
                m.text = reaction(&signs, &words);
                m.rest = Default::default();
                self.keep_one(KeptWhat::Message(m), now);
            }
            KeptWhat::Message(mut m) => {
                self.bind(&m.username, m.from_id, now);
                let mut links = self.links.values_mut();
                if let Some(link) = links.find(|l| l.telegram_id == m.from_id && !m.lang.is_empty())
                {
                    link.lang.clone_from(&m.lang);
                }
                let bound = self
                    .groups
                    .get(&m.chat_id.to_string())
                    .is_some_and(|g| !g.topics.is_empty());
                if !m.private && !bound {
                    return;
                }
                if self.incoming.iter().any(|i| i.update_id == m.update_id) {
                    return;
                }
                let own = self.member_by_telegram(m.from_id).is_some();
                // What a stranger says is not kept at all: only that there was somebody to answer.
                if !own {
                    m.rest = Default::default();
                    m.files.clear();
                    m.text.clear();
                    m.reply_to = None;
                }
                let from_sender = self
                    .incoming
                    .iter()
                    .filter(|i| i.from_id == m.from_id)
                    .count();
                if own {
                    if from_sender >= MAX_OWN_PER_SENDER {
                        // Not silent: the person is told to wait (K12).
                        if !self.overflow.contains(&m.from_id) && self.overflow.len() < MAX_OVERFLOW
                        {
                            self.overflow.push(m.from_id);
                        }
                        return;
                    }
                } else {
                    let strangers = self
                        .incoming
                        .iter()
                        .filter(|i| self.member_by_telegram(i.from_id).is_none())
                        .count();
                    if strangers >= MAX_STRANGER_INCOMING || from_sender >= MAX_STRANGER_PER_SENDER
                    {
                        return;
                    }
                }
                self.incoming.push(m);
            }
            KeptWhat::Group {
                chat_id,
                title,
                present,
                added_by,
            } => self.seen_group(chat_id, title, present, added_by),
        }
    }

    fn seen_group(&mut self, chat_id: i64, title: String, present: bool, added_by: Option<i64>) {
        let key = chat_id.to_string();
        if !present {
            self.close_group(&key);
            self.groups.remove(&key);
            return;
        }
        let group = self.groups.entry(key).or_default();
        group.title = title.chars().take(128).collect();
        group.added_by = added_by.or(group.added_by);
    }

    /// A group the bot left takes and sends nothing more (R8).
    pub fn close_group(&mut self, key: &str) {
        let Ok(chat_id) = key.parse::<i64>() else {
            return;
        };
        self.incoming.retain(|i| i.chat_id != chat_id);
        self.outgoing.retain(|o| o.chat_id != chat_id);
        self.awaiting.retain(|a| a.chat_id != chat_id);
    }

    /// The next incoming message whose earlier messages of the same chat and topic are done (D-2).
    pub fn next_incoming(&self, now: u64) -> Option<usize> {
        self.incoming.iter().enumerate().find_map(|(at, item)| {
            let first = self
                .incoming
                .iter()
                .filter(|o| o.chat_id == item.chat_id && o.thread_id == item.thread_id)
                .all(|o| o.update_id >= item.update_id);
            (first && item.next_at <= now).then_some(at)
        })
    }

    /// Remembers that this line of the group's history was queued for Telegram; `false` when it already was.
    pub fn carry_line(&mut self, chat: &str, line: &str) -> bool {
        let seen = self.carried.entry(chat.to_owned()).or_default();
        if seen.iter().any(|l| l == line) {
            return false;
        }
        seen.push(line.to_owned());
        let extra = seen.len().saturating_sub(MAX_CARRIED);
        seen.drain(..extra);
        true
    }

    pub fn remember(
        &mut self,
        chat_id: i64,
        message_id: i64,
        agent_id: &str,
        thread_id: Option<i64>,
        text: &str,
    ) {
        self.replies.push(ReplyRoute {
            chat_id,
            message_id,
            agent_id: agent_id.to_owned(),
            thread_id,
            text: text.chars().take(MAX_EXCERPT).collect(),
            signed: false,
        });
        // The bound is per chat: the lines of a busy group push out nothing of anybody's direct chat.
        let mut of_chat = self.replies.iter().filter(|r| r.chat_id == chat_id).count();
        self.replies.retain(|r| {
            let old = r.chat_id == chat_id && of_chat > MAX_REPLY_ROUTES;
            of_chat -= usize::from(old);
            !old
        });
    }

    fn route_of(&self, chat_id: i64, message_id: i64) -> Option<&ReplyRoute> {
        self.replies
            .iter()
            .rev()
            .find(|r| r.chat_id == chat_id && r.message_id == message_id)
    }

    pub fn reply_agent(&self, chat_id: i64, message_id: i64) -> Option<&str> {
        self.route_of(chat_id, message_id)
            .map(|r| r.agent_id.as_str())
            .filter(|agent| !agent.is_empty())
    }
}

/// The signs that are in `new_reaction` and were not in `old_reaction`. A custom emoji of a chat has no sign here.
fn added_signs(change: &serde_json::Value) -> String {
    let list = |key: &str| change[key].as_array().into_iter().flatten();
    list("new_reaction")
        .filter(|new| !list("old_reaction").any(|old| old == *new))
        .filter_map(|new| match new["type"].as_str()? {
            "emoji" => new["emoji"].as_str(),
            "paid" => Some("⭐"),
            _ => None,
        })
        .collect()
}

pub(crate) struct Kept {
    pub update_id: i64,
    pub what: Vec<KeptWhat>,
}

pub(crate) enum KeptWhat {
    Message(Incoming),
    Reaction(Incoming),
    Group {
        chat_id: i64,
        title: String,
        present: bool,
        added_by: Option<i64>,
    },
}

/// Request id of a letter: one per bot, chat and update, so a repeat or a restart delivers once.
pub(crate) fn request_id(bot_id: i64, chat_id: i64, update_id: i64) -> String {
    let hash = Sha256::digest(format!("telegram:{bot_id}:{chat_id}:{update_id}").as_bytes());
    format!("tg-{}", &hex(&hash)[..32])
}
