//! Rules of shared/telegram with no I/O: nicks, links and the groups the bot is in.

pub(crate) use app_core::relay::Person;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The bot as Telegram named it. Its token is the core's, never here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Bot {
    pub id: i64,
    pub username: String,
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
    /// The place in the chat up to which its letters were carried to them; none: since the binding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// The language their Telegram named last.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
    /// Topics of the private chat, one per agent and one per group (`group:<id>`), when the bot has topics in private chats.
    #[serde(default)]
    pub topics: BTreeMap<String, i64>,
    /// Groups whose new topic has yet to get their last lines.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unfilled: BTreeSet<String>,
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
    /// The place in the chat up to which the conversation was carried into the topic; none: not looked at yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

/// A supergroup the bot was added to. The one the owner repeats the chats into has a topic per department.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Group {
    pub title: String,
    /// Topics by conversation key.
    #[serde(default)]
    pub topics: BTreeMap<String, Topic>,
    /// The Telegram id of who put the bot into the group.
    #[serde(default)]
    pub added_by: Option<i64>,
    /// The captain who was already asked whether the talks move here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<i64>,
}

/// A line handed to the core for a chat: what a reaction on it is about.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Sent {
    /// The send at the core.
    pub key: String,
    /// The agent or group the line came from.
    pub to: String,
    pub excerpt: String,
    /// The numbers of its messages, once the core has told them.
    #[serde(default)]
    pub ids: Vec<i64>,
    /// The topic it went into and its letter's place in the chat: what to say again if the topic is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<(i64, u64)>,
}

/// A letter a person wrote in Telegram, and where it stands there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Heard {
    pub letter: String,
    pub id: i64,
    /// The topic; none: General, or a chat without topics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<i64>,
}

/// A reaction handed to the core, and the line that goes if Telegram refuses it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Sign {
    pub key: String,
    pub chat: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<i64>,
    /// The agent or group the line came from.
    pub to: String,
    pub message: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    #[serde(default)]
    pub bot: Option<Bot>,
    /// Whether the core holds a connection of this bot.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub connected: bool,
    /// Nicks written in the cards, by member.
    #[serde(default)]
    pub nicks: BTreeMap<String, Nick>,
    #[serde(default)]
    pub links: BTreeMap<String, Link>,
    #[serde(default)]
    pub groups: BTreeMap<String, Group>,
    /// The latest lines of each chat.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sent: BTreeMap<String, Vec<Sent>>,
    /// The latest letters of people in each chat: what an answer or a reaction is tied to.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub heard: BTreeMap<String, Vec<Heard>>,
    /// Reactions not yet known to have been taken.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signs: Vec<Sign>,
}

impl State {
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

    /// The first word from a nick written in a card binds its numeric id; from then on the id counts.
    pub fn bind(&mut self, username: &str, telegram_id: i64, now: u64) {
        let username = username.to_lowercase();
        if username.is_empty() || self.member_by_telegram(telegram_id).is_some() {
            return;
        }
        let Some((member, nick)) = self
            .nicks
            .iter()
            .find(|(m, n)| n.nick == username && !self.links.contains_key(*m))
        else {
            return;
        };
        let link = Link {
            telegram_id,
            name: nick.name.clone(),
            owner: nick.owner,
            linked_at: now,
            after: None,
            lang: String::new(),
            topics: BTreeMap::new(),
            unfilled: BTreeSet::new(),
            out: false,
        };
        self.links.insert(member.clone(), link);
    }

    /// Unlinking or revoking is immediate (A4).
    pub fn unlink(&mut self, member: &str) {
        self.links.remove(member);
    }

    pub fn member_by_telegram(&self, telegram_id: i64) -> Option<(&String, &Link)> {
        self.links
            .iter()
            .find(|(_, l)| l.telegram_id == telegram_id)
    }

    pub fn is_bot(&self, id: i64) -> bool {
        self.bot.as_ref().is_some_and(|b| b.id == id)
    }

    /// Another bot means other chats: links stay (they are people), its groups and the topics of the private
    /// chats go (E1, R7). Returns `true` when the bot changed.
    pub fn set_bot(&mut self, id: i64, username: &str) -> bool {
        let same_bot = self.bot.as_ref().is_some_and(|b| b.id == id);
        if !same_bot {
            self.groups.clear();
            self.sent.clear();
            for link in self.links.values_mut() {
                link.topics.clear();
                link.unfilled.clear();
            }
        }
        self.bot = Some(Bot {
            id,
            username: username.to_owned(),
        });
        !same_bot
    }

    /// A group the bot is in, or has left. `added_by` is who put it there, not who promoted it afterwards.
    pub fn seen_group(&mut self, chat_id: i64, title: String, present: bool, added_by: Option<i64>) {
        let key = chat_id.to_string();
        if !present {
            self.groups.remove(&key);
            return;
        }
        let group = self.groups.entry(key).or_default();
        group.title = title.chars().take(128).collect();
        group.added_by = added_by.or(group.added_by);
    }
}
