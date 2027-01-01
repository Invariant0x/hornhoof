//! The worker of shared/telegram: brings Telegram up to what the company holds now. State changes are made on
//! a copy, saved, and only then kept in memory, so a failed save changes nothing.

use super::connection::connection_of;
use super::model::{Link, Person, State};
use app_core::relay;
use app_platform::aicore::{Refused, handed};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
};

pub(crate) use app_platform::ports::company::{Agent, Company, Directory};
pub(crate) use app_platform::ports::company::Fut;
pub(crate) use app_platform::ports::incoming::{Carry, Receive};
#[cfg(test)]
pub(crate) use app_platform::ports::company::Reach;

/// Where the state is kept. The token is the core's and is never here.
pub(crate) trait Keep: Send + Sync {
    fn load(&self) -> Result<State, ()>;
    fn save(&self, state: &State) -> Result<(), ()>;
}

pub(crate) use app_platform::ports::channel::Core;

pub(crate) struct Engine {
    keep: Arc<dyn Keep>,
    state: relay::Journal<State>,
    core: Core,
    pub(super) directory: Arc<dyn Directory>,
    pub(super) receive: Receive,
    pub(super) carry: Carry,
    company: OnceLock<Arc<dyn Company>>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    pub(super) paused: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Held through bot connect/disconnect so two changes never interleave.
    pub bot_change: tokio::sync::Mutex<()>,
    /// The number of the next question to the adapter.
    pub asked: AtomicU64,
    /// Who was told a refusal or a hint, and when.
    pub noticed: Mutex<BTreeMap<String, u64>>,
    /// Held through a walk that brings Telegram up to date, so two never make the same topic.
    pub walk: tokio::sync::Mutex<()>,
    /// Rung when something of this service's own changed: the loop looks at once.
    pub stirred: tokio::sync::Notify,
    /// When «typing…» was last shown.
    pub typed: AtomicU64,
    /// When the structure was last brought to Telegram.
    pub brought: AtomicU64,
    /// What the move still lacks (a machine code), shown to the owner.
    pub lacking: Mutex<Option<&'static str>>,
    /// Who left the project and could not be taken out of the group, by name.
    pub still_in: Mutex<Vec<String>>,
}

/// Under whose name the ship sends, whoever wrote the words: the core takes nothing in the name of a removed agent.
pub(super) const SENDER: &str = "telegram";

/// One message on its way to a chat: the same `key` is one send.
pub(super) struct Out<'a> {
    pub connection: &'a str,
    pub key: String,
    pub chat: i64,
    pub thread: Option<i64>,
    /// The message this one answers or puts its reaction on.
    pub on: Option<i64>,
    pub message: Value,
}

pub(crate) struct Parts {
    pub keep: Arc<dyn Keep>,
    pub core: Core,
    pub directory: Arc<dyn Directory>,
    /// Operations `receive` and `carry` of shared/message-media.
    pub receive: Receive,
    pub carry: Carry,
    pub clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    pub paused: Arc<dyn Fn() -> bool + Send + Sync>,
}

pub(super) const INBOX: &str = "shared/inbox";

/// The thread a talk goes to the core under: a group's address as it is, an agent's after `direct:`.
pub(super) fn thread_of(talk: String) -> String {
    match talk.starts_with("group:") {
        true => talk,
        false => format!("direct:{talk}"),
    }
}
/// The id of General, the topic of the ship's lounge, which every forum has. Telegram marks a message there with no topic and refuses a message
/// sent with this id.
pub(super) const GENERAL: i64 = 1;

impl Engine {
    pub fn new(parts: Parts) -> Result<Arc<Self>, ()> {
        let state = parts.keep.load()?;
        Ok(Arc::new(Self {
            keep: parts.keep,
            state: relay::Journal::new(state),
            core: parts.core,
            directory: parts.directory,
            receive: parts.receive,
            carry: parts.carry,
            company: OnceLock::new(),
            clock: parts.clock,
            paused: parts.paused,
            bot_change: tokio::sync::Mutex::new(()),
            asked: AtomicU64::new(0),
            noticed: Mutex::default(),
            walk: tokio::sync::Mutex::new(()),
            stirred: Default::default(),
            typed: AtomicU64::new(0),
            brought: AtomicU64::new(0),
            lacking: Mutex::default(),
            still_in: Mutex::default(),
        }))
    }

    pub fn core(&self, op: &'static str, body: Value) -> Fut<'static, Result<Value, Refused>> {
        (self.core)(op, body)
    }

    /// The core itself, for what both messengers ask it alike.
    pub(super) fn doors(&self) -> &Core {
        &self.core
    }

    pub fn now(&self) -> u64 {
        (self.clock)()
    }

    /// The port to the other slices, given once at start; `false` when it was given already.
    pub fn attach(&self, company: Arc<dyn Company>) -> bool {
        self.company.set(company).is_ok()
    }

    pub(super) fn company(&self) -> Option<Arc<dyn Company>> {
        self.company.get().cloned()
    }

    /// The bot that is connected now.
    pub(super) fn connected_bot(&self) -> Option<i64> {
        let bot = self.read(|s| s.bot.as_ref().filter(|_| s.connected).map(|b| b.id));
        bot.ok().flatten()
    }

    /// The connection of the bot that is connected now.
    pub(super) fn connection(&self) -> Option<String> {
        self.connected_bot().map(connection_of)
    }

    /// The linked person who is the captain, by the records of now.
    pub(super) fn captain<'a>(
        &self,
        links: &'a BTreeMap<String, Link>,
    ) -> Option<(&'a String, &'a Link)> {
        links.iter().find(|(member, link)| {
            self.person(member)
                .map_or(link.owner, |p| p.active && p.owner)
        })
    }

    /// Puts one message for a chat into the core's queue; `None`: not now.
    pub(super) async fn send_out(&self, out: Out<'_>) -> Option<()> {
        let mut address = json!({ "chat_id": out.chat });
        // General is marked by no topic, and Telegram refuses a message sent with its number.
        if let Some(thread) = out.thread.filter(|thread| *thread != GENERAL) {
            address["message_thread_id"] = json!(thread);
        }
        if let Some(id) = out.on {
            address["message_id"] = json!(id);
        }
        let mut outgoing = json!({
            "connection_id": out.connection,
            "agent_id": SENDER,
            "outgoing_id": out.key,
            "address": address,
            "message": out.message,
        });
        // «typing…» is tried once: the core keeps nothing of it.
        if outgoing["message"]["telegram"]["typing"] == true {
            outgoing["passing"] = json!(true);
        }
        handed(self.core("channel.send", outgoing).await)
    }

    /// Something of this service's own changed: the walk is due, and the worker looks at once.
    pub(super) fn stir(&self) {
        self.brought.store(0, Ordering::Relaxed);
        self.stirred.notify_one();
    }

    pub(super) fn reset_runtime(&self) {
        self.stir();
        if let Ok(mut lacking) = self.lacking.lock() {
            *lacking = None;
        }
        if let Ok(mut still_in) = self.still_in.lock() {
            still_in.clear();
        }
    }

    pub fn read<T>(&self, f: impl FnOnce(&State) -> T) -> Result<T, ()> {
        self.state.read(f).map_err(|_| ())
    }

    /// Applies `f` to a copy, saves it, and keeps it only when the save succeeded (`relay::Journal`).
    pub fn change<T>(&self, f: impl FnOnce(&mut State) -> T) -> Result<T, ()> {
        self.state
            .change(|next| self.keep.save(next).is_ok(), f)
            .map_err(|_| ())
    }

    /// Whether the walk that brings Telegram up to date may start anything more: the company is not paused
    /// and the bot it began with is still connected.
    pub(super) fn goes_on(&self, bot_id: i64) -> bool {
        !(self.paused)()
            && self.read(|s| s.connected && s.is_bot(bot_id)) == Ok(true)
    }

    pub fn account(&self, member: &str) -> Option<Option<(String, bool)>> {
        self.directory.account(member)
    }

    /// The person behind a link, by the server's records right now (M1).
    pub fn person(&self, member: &str) -> Option<Person> {
        self.directory.person(member)
    }

    /// The language of the bot's own words about the ship: the one somebody chose for it, else the one the
    /// captain's Telegram names, else English.
    pub(super) fn tongue(&self) -> String {
        let captains = || {
            let links = self.read(|s| s.links.clone()).ok()?;
            self.captain(&links).map(|(_, link)| link.lang.clone())
        };
        self.directory
            .locale()
            .or_else(captains)
            .unwrap_or_default()
    }

    /// Everyone the person may write to by the mailbox's `reach`, in crew order, for topics of the private
    /// chat. `None` when there is no answer.
    pub fn reachable(&self, member: &str) -> Option<Vec<Agent>> {
        let reach = self.directory.reachable(member)?;
        let agents = self.directory.agents()?.into_iter();
        Some(
            agents
                .filter(|a| reach.agents.iter().any(|(id, _)| *id == a.id))
                .collect(),
        )
    }
}

pub(crate) fn in_chat(member: &Value) -> bool {
    match member["status"].as_str() {
        Some("creator" | "administrator" | "member") => true,
        Some("restricted") => member["is_member"].as_bool().unwrap_or(false),
        _ => false,
    }
}
