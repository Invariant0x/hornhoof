//! The worker of shared/slack: the state, where it is kept, and the doors to Slack and to the rest of the
//! company. State changes are made on a copy, saved, and only then kept in memory, so a failed save changes
//! nothing. The loops that move messages are in `flow.rs` and `outflow.rs`.

use super::model::{App, Person, State};
use super::structure::Connection;
use super::web::{Clients, WebApi};
use app_core::relay::Journal;
use app_platform::ports::incoming::{Carry, Receive};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

pub(crate) use app_platform::ports::company::{Agent, Company, Directory};
#[cfg(test)]
pub(crate) use app_platform::ports::company::{Fut, Reach};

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
    clients: Clients,
    pub(super) directory: Arc<dyn Directory>,
    company: RwLock<Option<Arc<dyn Company>>>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    random: Arc<dyn Fn() -> [u8; 16] + Send + Sync>,
    pub(super) paused: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Where the files of a message go.
    pub(super) receive: Receive,
    /// The bytes of a file of a conversation.
    pub(super) carry: Carry,
    status: Mutex<&'static str>,
    /// Held through a whole structure transfer or binding, Slack calls included, so two never interleave.
    pub setup: tokio::sync::Mutex<()>,
    /// Whom each department channel was last made to hold: a change of rights on the ship shows against it.
    holds: Mutex<BTreeMap<String, BTreeSet<String>>>,
    /// The direct channels of the bot, as last listed: when, and by which connection.
    pub dialogs: Mutex<Option<(u64, Connection, Value)>>,
    /// Strangers already answered, by channel and account. Forgotten at a restart.
    pub answered: Mutex<BTreeSet<(String, String)>>,
    /// How many requests of one method the last round of reading made: the pause follows it.
    pub places: AtomicUsize,
    /// When Slack was last brought to what the Centre holds.
    pub brought: AtomicU64,
    /// What Slack refused then: tried again the next time, and shown to the owner until it passes.
    pub refused: Mutex<Vec<Refusal>>,
    /// When the own dialogues of the people in the app were last looked at.
    pub heard_at: AtomicU64,
    /// When a person's reactions may be asked for again, and whose turn it is.
    pub react_after: AtomicU64,
    pub react_turn: AtomicUsize,
    /// Which of the old threads is asked next.
    pub old: AtomicUsize,
    /// Where a rate limit cut the last round of reading: the next one goes on from there.
    pub cut: AtomicUsize,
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
    pub clients: Clients,
    pub directory: Arc<dyn Directory>,
    pub clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    pub random: Arc<dyn Fn() -> [u8; 16] + Send + Sync>,
    pub paused: Arc<dyn Fn() -> bool + Send + Sync>,
    pub receive: Receive,
    pub carry: Carry,
}

pub(crate) const INBOX: &str = "shared/inbox";

impl Engine {
    pub fn new(parts: Parts) -> Result<Arc<Self>, ()> {
        let state = parts.keep.load()?;
        Ok(Arc::new(Self {
            keep: parts.keep,
            state: Journal::new(state),
            clients: parts.clients,
            directory: parts.directory,
            company: RwLock::new(None),
            clock: parts.clock,
            random: parts.random,
            paused: parts.paused,
            receive: parts.receive,
            carry: parts.carry,
            react_after: AtomicU64::new(0),
            react_turn: AtomicUsize::new(0),
            status: Mutex::new("idle"),
            setup: tokio::sync::Mutex::new(()),
            cut: AtomicUsize::new(0),
            holds: Mutex::default(),
            places: AtomicUsize::new(0),
            old: AtomicUsize::new(0),
            brought: AtomicU64::new(0),
            refused: Mutex::default(),
            heard_at: AtomicU64::new(0),
            dialogs: Mutex::default(),
            answered: Mutex::default(),
        }))
    }

    pub(super) fn held(&self, channel: &str) -> BTreeSet<String> {
        let holds = self.holds.lock();
        holds
            .ok()
            .and_then(|h| h.get(channel).cloned())
            .unwrap_or_default()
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

    /// The pause between two rounds of reading: Slack takes about 50 history or replies requests a minute.
    pub fn pause(&self) -> Duration {
        let places = self.places.load(Ordering::Relaxed) as u64;
        Duration::from_millis((places * 1_500).max(3_000))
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
        self.cut.store(0, Ordering::Relaxed);
        self.brought.store(0, Ordering::Relaxed);
        self.react_after.store(0, Ordering::Relaxed);
        if let Ok(mut holds) = self.holds.lock() {
            holds.clear();
        }
        if let Ok(mut answered) = self.answered.lock() {
            answered.clear();
        }
        if let Ok(mut refused) = self.refused.lock() {
            refused.clear();
        }
    }

    pub fn keep(&self) -> &dyn Keep {
        self.keep.as_ref()
    }

    /// The client of the connected app, when there is one and its token is stored.
    pub fn api(&self) -> Option<Arc<dyn WebApi>> {
        let token = self.keep.token()?;
        self.read(|s| s.app.is_some())
            .ok()?
            .then(|| (self.clients)(&token))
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

    /// Known to the server and excluded from the ship.
    pub fn excluded(&self, member: &str) -> bool {
        self.person(member).is_some_and(|p| !p.active)
    }

    /// `auth.test` for a token: the workspace and the bot, or why not.
    pub async fn identify(&self, token: &str) -> Result<App, super::web::WebError> {
        let me = (self.clients)(token).call("auth.test", json!({})).await?;
        let field = |k: &str| me[k].as_str().map(str::to_owned);
        match (field("team_id"), field("user_id")) {
            (Some(team_id), Some(bot_user_id)) => Ok(App {
                team: field("team").unwrap_or_else(|| team_id.clone()),
                url: field("url").unwrap_or_default(),
                team_id,
                bot_name: field("user").unwrap_or_else(|| bot_user_id.clone()),
                bot_user_id,
                connected_at: 0,
                connections: 0,
                no_files: false,
            }),
            _ => Err(super::web::WebError {
                error: Some("invalid_auth".into()),
                retry_after: None,
            }),
        }
    }
}
