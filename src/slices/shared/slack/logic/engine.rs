//! The worker of shared/slack: the state, where it is kept, and the doors to the core and to the rest of the
//! company. State changes are made on a copy, saved, and only then kept in memory, so a failed save changes
//! nothing. The loop is in `look.rs`.

use super::model::{App, Link, Person, State};
use app_core::relay::{self, Gate, Journal};
use app_platform::aicore::{Refused, handed};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};

pub(crate) use app_platform::ports::company::{Company, Directory, Fut};
#[cfg(test)]
pub(crate) use app_platform::ports::company::{Agent, Reach};
pub(crate) use app_platform::ports::incoming::{Carry, Receive};

pub(crate) use app_platform::ports::channel::Core;

/// Under whose name the ship sends, whoever wrote the words.
pub(super) const SENDER: &str = "slack";

/// Where the state and the token are kept. The token is never in the state.
pub(crate) trait Keep: Send + Sync {
    fn load(&self) -> Result<State, ()>;
    fn save(&self, state: &State) -> Result<(), ()>;
    /// Whether this installation has a private place for the token at all.
    fn can_hold_secret(&self) -> bool;
    fn token(&self) -> Option<String>;
    fn set_token(&self, token: Option<&str>) -> Result<(), ()>;
}

pub(crate) struct Engine {
    keep: Arc<dyn Keep>,
    state: Journal<State>,
    core: Core,
    pub(super) receive: Receive,
    pub(super) carry: Carry,
    /// What the core was last given to listen to.
    pub(super) given: tokio::sync::Mutex<Option<Value>>,
    /// The number of the next question to the adapter.
    pub(super) asked: AtomicU64,
    /// Who was told a refusal or a hint, and when.
    pub(super) noticed: Mutex<BTreeMap<String, u64>>,
    pub(super) directory: Arc<dyn Directory>,
    company: RwLock<Option<Arc<dyn Company>>>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    random: Arc<dyn Fn() -> [u8; 16] + Send + Sync>,
    pub(super) paused: Arc<dyn Fn() -> bool + Send + Sync>,
    status: Mutex<&'static str>,
    /// Held through a whole structure transfer or binding, Slack calls included, so two never interleave.
    pub setup: tokio::sync::Mutex<()>,
    /// Whom each department channel was last made to hold: a change of rights on the ship shows against it.
    holds: Mutex<BTreeMap<String, BTreeSet<String>>>,
    /// When Slack was last brought to what the Centre holds.
    pub brought: AtomicU64,
    /// What Slack refused then: tried again the next time, and shown to the owner until it passes.
    pub refused: Mutex<Vec<Refusal>>,
}

/// What did not reach Slack: a group or a person by name, and Slack's code.
#[derive(Clone)]
pub(crate) struct Refusal {
    pub name: String,
    pub reason: String,
    /// The channel whose invitation was refused: it is invited again.
    pub channel: Option<String>,
}

pub(crate) struct Parts {
    pub keep: Arc<dyn Keep>,
    pub core: Core,
    pub directory: Arc<dyn Directory>,
    /// Operations `receive` and `carry` of shared/message-media.
    pub receive: Receive,
    pub carry: Carry,
    pub clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    pub random: Arc<dyn Fn() -> [u8; 16] + Send + Sync>,
    pub paused: Arc<dyn Fn() -> bool + Send + Sync>,
}

pub(crate) const INBOX: &str = "shared/inbox";

impl Engine {
    pub fn new(parts: Parts) -> Result<Arc<Self>, ()> {
        let state = parts.keep.load()?;
        Ok(Arc::new(Self {
            keep: parts.keep,
            state: Journal::new(state),
            core: parts.core,
            receive: parts.receive,
            carry: parts.carry,
            given: tokio::sync::Mutex::new(None),
            asked: AtomicU64::new(0),
            noticed: Mutex::default(),
            directory: parts.directory,
            company: RwLock::new(None),
            clock: parts.clock,
            random: parts.random,
            paused: parts.paused,
            status: Mutex::new("idle"),
            setup: tokio::sync::Mutex::new(()),
            holds: Mutex::default(),
            brought: AtomicU64::new(0),
            refused: Mutex::default(),
        }))
    }

    /// Whom the channel was last made to hold.
    pub(super) fn held(&self, channel: &str) -> BTreeSet<String> {
        let holds = self.holds.lock().ok();
        holds.and_then(|h| h.get(channel).cloned()).unwrap_or_default()
    }

    pub(super) fn holds(&self, channel: &str, allowed: &BTreeSet<String>) -> bool {
        let holds = self.holds.lock();
        holds.is_ok_and(|h| h.get(channel) == Some(allowed))
    }

    pub(super) fn admitted(&self, channel: &str, allowed: BTreeSet<String>) {
        if let Ok(mut holds) = self.holds.lock() {
            holds.insert(channel.to_owned(), allowed);
        }
    }

    pub fn now(&self) -> u64 {
        (self.clock)()
    }

    pub fn random(&self) -> [u8; 16] {
        (self.random)()
    }

    /// The port to the other slices, given once at start; `false` when it was given already.
    pub fn attach(&self, company: Arc<dyn Company>) -> bool {
        match self.company.write() {
            Ok(mut slot) if slot.is_none() => {
                *slot = Some(company);
                true
            }
            _ => false,
        }
    }

    pub(super) fn company(&self) -> Option<Arc<dyn Company>> {
        self.company.read().ok().and_then(|c| c.clone())
    }

    pub fn ready(&self) -> bool {
        self.company().is_some()
    }

    pub fn status(&self) -> &'static str {
        self.status.lock().map(|s| *s).unwrap_or("idle")
    }

    pub fn set_status(&self, value: &'static str) {
        if let Ok(mut s) = self.status.lock() {
            *s = value;
        }
    }

    pub fn read<T>(&self, f: impl FnOnce(&State) -> T) -> Result<T, ()> {
        self.state.read(f).map_err(|_| ())
    }

    /// Applies `f` to a copy, saves it, and keeps it only when the save succeeded.
    pub fn change<T>(&self, f: impl FnOnce(&mut State) -> T) -> Result<T, ()> {
        self.state
            .change(|next| self.keep.save(next).is_ok(), f)
            .map_err(|_| ())
    }

    /// Resets in-memory runtime state tied to the workspace connection.
    pub(super) fn reset_runtime(&self) {
        self.set_status("idle");
        self.brought.store(0, Ordering::Relaxed);
        if let Ok(mut holds) = self.holds.lock() {
            holds.clear();
        }
        if let Ok(mut refused) = self.refused.lock() {
            refused.clear();
        }
    }

    pub fn keep(&self) -> &dyn Keep {
        self.keep.as_ref()
    }

    pub fn core(&self, op: &'static str, body: Value) -> Fut<'static, Result<Value, Refused>> {
        (self.core)(op, body)
    }

    /// The core itself, for what both messengers ask it alike.
    pub(super) fn doors(&self) -> &Core {
        &self.core
    }

    /// Puts one message for a conversation of Slack into the core's queue; `None`: not now.
    pub(super) async fn send_out(
        &self,
        key: String,
        channel: &str,
        thread: Option<&str>,
        message: Value,
    ) -> Option<()> {
        let app = self.app()?;
        let mut address = json!({ "team_id": app.team_id, "channel": channel });
        if let Some(thread) = thread {
            address["thread_ts"] = json!(thread);
        }
        let outgoing = json!({
            "connection_id": self.connection()?,
            "agent_id": SENDER,
            "outgoing_id": key,
            "address": address,
            "message": message,
        });
        handed(self.core("channel.send", outgoing).await)
    }

    /// Puts an emoji on the message of a conversation that stands at `ts`; `None`: not now.
    pub(super) async fn send_sign(
        &self,
        key: String,
        channel: &str,
        ts: &str,
        emoji: &str,
    ) -> Option<()> {
        let app = self.app()?;
        let outgoing = json!({
            "connection_id": self.connection()?,
            "agent_id": SENDER,
            "outgoing_id": key,
            "address": { "team_id": app.team_id, "channel": channel, "ts": ts },
            "message": { "reaction": { "emoji": emoji } },
        });
        handed(self.core("channel.send", outgoing).await)
    }

    pub fn app(&self) -> Option<App> {
        self.read(|s| s.app.clone()).ok().flatten()
    }

    /// Whether `app` is still the connection: what an earlier token was answered says nothing about the one
    /// put in since.
    pub(super) fn still_connected(&self, app: &App) -> bool {
        self.app().is_some_and(|now| {
            (now.connected_at, now.connections) == (app.connected_at, app.connections)
        })
    }

    /// The person behind a link, by the server's records right now.
    pub fn person(&self, member: &str) -> Option<Person> {
        self.directory.person(member)
    }

    /// Who wrote from this Slack account: the linked profile as the company has it now, or why it is not served.
    pub fn served(&self, slack: &str) -> Result<(String, Link, Person), Gate> {
        let linked = self.read(|s| {
            let found = s.member_by_slack(slack);
            found.map(|(m, l)| (m.clone(), l.clone()))
        });
        let linked = linked.ok().flatten();
        let person = linked.as_ref().and_then(|(m, _)| self.person(m));
        match (relay::gate(linked.is_some(), person), linked) {
            (Gate::Pass(person), Some((member, link))) => Ok((member, link, person)),
            (gate, _) => Err(gate),
        }
    }
}
