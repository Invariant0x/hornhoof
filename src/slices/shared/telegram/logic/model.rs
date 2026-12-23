//! Rules of shared/telegram with no I/O: link codes, links, groups bound to one conversation, the
//! incoming and outgoing queues and who may read what. Every function takes `now` (ms) so tests drive time.

use app_core::relay;
use app_platform::ports::incoming::{File, MAX_EXCERPT};
use app_platform::ports::linking::{self, Code, Expires, Linking, PENDING_TTL_MS, hex};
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

/// A Telegram account that sent `/start <code>`: the person still confirms it in the app (R3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pending {
    pub telegram_id: i64,
    pub telegram_name: String,
    /// The @username without the sign, when the account has one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub telegram_username: String,
    pub owner: bool,
    pub name: String,
    pub expires_at: u64,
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
    /// Topics of the private chat, one per agent, when the bot has topics in private chats.
    #[serde(default)]
    pub topics: BTreeMap<String, i64>,
    /// Set before `createForumTopic` in the private chat, cleared when its answer is kept.
    #[serde(default)]
    pub pending_topics: BTreeMap<String, u64>,
    /// The turns of the person's own dialogue in the app already seen, per agent.
    #[serde(default)]
    pub heard: BTreeMap<String, BTreeSet<String>>,
}

/// The topic of the supergroup that carries one department conversation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Topic {
    #[serde(default)]
    pub thread_id: Option<i64>,
    /// Set before `createForumTopic`, cleared when its answer is kept (C1).
    #[serde(default)]
    pub pending_since: Option<u64>,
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
    pub from_name: String,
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
    /// How many UTF-16 units at the start are the author's name, shown in bold.
    #[serde(default)]
    pub bold: usize,
    /// Pieces of a long text already sent, so a retry goes on where it stopped.
    #[serde(default)]
    pub sent_parts: usize,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub next_at: u64,
}

impl Outgoing {
    /// The messages the text goes in, each beginning with the author's name when it has one (F89). Such a
    /// text is built as the name, `bold` UTF-16 units long, then `": "` and the words.
    pub fn pieces(&self) -> Vec<String> {
        if self.bold > 0 {
            let head_units = self.bold + 2;
            let mut units = 0;
            let body_at = self.text.char_indices().find(|(_, c)| {
                units += c.len_utf16();
                units > head_units
            });
            let (head, body) = self
                .text
                .split_at(body_at.map_or(self.text.len(), |(at, _)| at));
            let room = MAX_TEXT.saturating_sub(head_units);
            let pieces = relay::split(body, room, char::len_utf16);
            if !pieces.is_empty() {
                return pieces.iter().map(|p| format!("{head}{p}")).collect();
            }
        }
        split(&self.text)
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
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    #[serde(default)]
    pub bot: Option<Bot>,
    /// The owner has pressed «Move to Telegram»: that press is the consent, and what appears later follows.
    #[serde(default)]
    pub moved: bool,
    #[serde(default)]
    pub codes: Vec<Code>,
    #[serde(default)]
    pub pending: BTreeMap<String, Pending>,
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
    /// Times (ms) of refused `/start` attempts, by Telegram id and in all (R4).
    #[serde(default)]
    pub bad_starts: BTreeMap<String, Vec<u64>>,
    /// When each account last got a refusal or hint (K4).
    #[serde(default)]
    pub noticed: BTreeMap<String, u64>,
    /// Linked accounts whose message was refused for a full queue and who still have to be told so.
    #[serde(default)]
    pub overflow: Vec<i64>,
    /// Parts handed to Telegram whose success is not kept yet: outgoing id → (chat, part). Telegram keeps no
    /// history to ask, so a mark left after a restart or a failed save is never sent again (delivery_unknown).
    #[serde(default)]
    pub inflight: BTreeMap<String, (i64, usize)>,
    /// The lines of each conversation's history already queued for Telegram, by chat and conversation, the newest last (at most
    /// MAX_CARRIED): the key of one message per line is (chat, line id).
    #[serde(default)]
    pub carried: BTreeMap<String, Vec<String>>,
}

/// What one person is by the server's records of this company (M1): the shared `relay::Person`.
pub(crate) use relay::Person;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Agent {
    pub id: String,
    pub name: String,
    pub binding: serde_json::Value,
}

/// What membership `reachable` answers: the agents the person may write to, in crew order, and the
/// orchestrator, the one who takes a message addressed to nobody.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Reach {
    pub agents: Vec<String>,
    pub orchestrator: Option<String>,
}

/// The company as the server has it right now. Every right is what membership answers (`person`,
/// `may_reach`, `reachable`, R6): Telegram keeps no copy of the rule. `None` is no answer,
/// and the step waits.
pub(crate) trait Directory: Send + Sync {
    fn agents(&self) -> Option<Vec<Agent>>;
    fn person(&self, member_id: &str, link: &Link) -> Option<Person>;
    fn may_reach(&self, member_id: &str, link: &Link, agent_id: &str) -> Option<bool>;
    fn reachable(&self, member_id: &str, link: &Link) -> Option<Reach>;
}

impl Expires for Pending {
    fn expires_at(&self) -> u64 {
        self.expires_at
    }
}

impl State {
    fn linking(&mut self) -> Linking<'_, Pending> {
        Linking {
            codes: &mut self.codes,
            pending: &mut self.pending,
            wrong: &mut self.bad_starts,
        }
    }

    pub fn issue_code(
        &mut self,
        member: &str,
        name: &str,
        owner: bool,
        now: u64,
        random: [u8; 16],
    ) -> (String, u64) {
        self.linking().issue(member, name, owner, now, random)
    }

    pub fn quiet_starts(&self) -> bool {
        linking::quiet(&self.bad_starts)
    }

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

    /// `/start <code>` in a private chat: a request the person confirms in the app (R3). One Telegram id
    /// belongs to one profile at most (A3).
    pub fn request_link(
        &mut self,
        code: &str,
        telegram_id: i64,
        telegram_name: &str,
        now: u64,
    ) -> Result<String, &'static str> {
        let sender = telegram_id.to_string();
        let found = self.linking().redeem(&sender, code, now)?;
        if self
            .links
            .iter()
            .any(|(m, l)| l.telegram_id == telegram_id && *m != found.member_id)
        {
            return Err("telegram_taken");
        }
        self.pending.insert(
            found.member_id.clone(),
            Pending {
                telegram_id,
                telegram_name: telegram_name.chars().take(64).collect(),
                telegram_username: String::new(),
                owner: found.owner,
                name: found.name,
                expires_at: now + PENDING_TTL_MS,
            },
        );
        Ok(found.member_id)
    }

    /// A code seen anywhere but in a private chat is spent and links nobody (R5).
    pub fn burn_code(&mut self, code: &str, now: u64) {
        self.linking().burn(code, now);
    }

    /// The person confirms in the app the Telegram account that asked. The id must still be free (A3).
    pub fn confirm_link(
        &mut self,
        member: &str,
        telegram_id: i64,
        now: u64,
    ) -> Result<(), &'static str> {
        self.linking().prune(now);
        let pending = self
            .pending
            .get(member)
            .filter(|p| p.telegram_id == telegram_id)
            .ok_or("no_request")?;
        if self
            .links
            .iter()
            .any(|(m, l)| l.telegram_id == telegram_id && m != member)
        {
            self.pending.remove(member);
            return Err("telegram_taken");
        }
        let link = Link {
            telegram_id,
            name: pending.name.clone(),
            owner: pending.owner,
            linked_at: now,
            account: pending.telegram_name.clone(),
            topics: BTreeMap::new(),
            pending_topics: BTreeMap::new(),
            heard: Default::default(),
        };
        self.pending.remove(member);
        self.unlink(member);
        self.links.insert(member.to_owned(), link);
        Ok(())
    }

    /// Unlinking or revoking is immediate: what still waits for this person is dropped (A4).
    pub fn unlink(&mut self, member: &str) -> bool {
        let gone = self.links.remove(member).is_some();
        self.pending.remove(member);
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

    /// Another bot means other chats: links stay (they are people), the rest of the old bot is dropped, the
    /// topics of the private chats with it (E1, R7).
    pub fn set_bot(&mut self, id: i64, username: &str) -> bool {
        let same_bot = self.bot.as_ref().is_some_and(|b| b.id == id);
        if !same_bot {
            self.groups.clear();
            self.incoming.clear();
            self.awaiting.clear();
            self.outgoing.clear();
            self.replies.clear();
            for link in self.links.values_mut() {
                link.topics.clear();
                link.pending_topics.clear();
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
    pub fn keep(&mut self, update: Kept) {
        let Some(bot) = self.bot.as_mut() else { return };
        if update.update_id < bot.offset {
            return;
        }
        bot.offset = update.update_id + 1;
        for what in update.what {
            self.keep_one(what);
        }
    }

    fn keep_one(&mut self, what: KeptWhat) {
        match what {
            // A reaction has no topic of its own: it is where the message it is put on is.
            KeptWhat::Reaction(mut m) => {
                let on = m.reply_to.and_then(|id| self.route_of(m.chat_id, id));
                if let Some((thread_id, text)) = on.map(|r| (r.thread_id, r.text.clone())) {
                    m.thread_id = thread_id;
                    if !text.is_empty() {
                        m.rest["message"] = text.into();
                    }
                }
                self.keep_one(KeptWhat::Message(m));
            }
            KeptWhat::Message(mut m) => {
                let bound = self
                    .groups
                    .get(&m.chat_id.to_string())
                    .is_some_and(|g| !g.topics.is_empty());
                if !m.private && !bound && !m.text.trim_start().starts_with("/start") {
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
                    if !m.text.trim_start().starts_with("/start") {
                        m.text.clear();
                        m.reply_to = None;
                    }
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

/// Telegram takes at most 4096 UTF-16 units a message. The text goes in pieces by the shared rule
/// (`app_core::relay::split`): at most that many units, a surrogate pair never split, after a line end when one
/// falls in the second half of a piece. Nothing is dropped except a text that is only whitespace.
pub(crate) fn split(text: &str) -> Vec<String> {
    relay::split(text, MAX_TEXT, char::len_utf16)
}

/// Request id of a letter: one per bot, chat and update, so a repeat or a restart delivers once.
pub(crate) fn request_id(bot_id: i64, chat_id: i64, update_id: i64) -> String {
    let hash = Sha256::digest(format!("telegram:{bot_id}:{chat_id}:{update_id}").as_bytes());
    format!("tg-{}", &hex(&hash)[..32])
}
