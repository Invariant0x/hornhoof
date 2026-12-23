//! The worker of shared/slack: the state, where it is kept, and the doors to Slack and to the rest of the
//! company. State changes are made on a copy, saved, and only then kept in memory, so a failed save changes
//! nothing. The loops that move messages are in `flow.rs` and `outflow.rs`.

use super::model::{App, Link, Person, State};
use super::web::{Clients, WebApi};
use app_core::relay::Journal;
use app_platform::ports::incoming::Receive;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

pub(crate) use app_platform::ports::company::Company;
#[cfg(test)]
pub(crate) use app_platform::ports::company::Fut;

/// Where the state and the token are kept. The token is never in the state.
pub(crate) trait Keep: Send + Sync {
    fn load(&self) -> Result<State, ()>;
    fn save(&self, state: &State) -> Result<(), ()>;
    /// Whether this installation has a private place for the token at all.
    fn can_hold_secret(&self) -> bool;
    fn token(&self) -> Option<String>;
    fn set_token(&self, token: Option<&str>) -> Result<(), ()>;
}

/// The company's answer to a question of access: nothing is decided here, so an unanswered question is
/// neither a yes nor a no. The message waits.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Verdict {
    Allowed,
    Denied(String),
    Unavailable,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Agent {
    pub id: String,
    pub name: String,
    pub binding: Value,
}

/// What one person may reach, as the server answers it: agents and group conversations, by id and name.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Reach {
    pub agents: Vec<(String, String)>,
    pub groups: Vec<(String, String)>,
    /// The agent that takes a message not addressed to anyone, when the server names one.
    pub orchestrator: Option<String>,
}

/// The company as the server has it right now. The rules of access (`may_reach`, `may_join`, `reachable`)
/// are the membership operations; this slice has no copy of them.
pub(crate) trait Directory: Send + Sync {
    fn person(&self, member: &str, link: &Link) -> Option<Person>;
    fn may_reach(&self, member: &str, agent: &str) -> Verdict;
    fn reachable(&self, member: &str) -> Option<Reach>;
    /// `Err` when the records of the crew cannot be read right now: that is no «no such agent».
    fn agent(&self, id: &str) -> Result<Option<Agent>, ()>;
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
    status: Mutex<&'static str>,
    /// Held through a whole structure transfer or binding, Slack calls included, so two never interleave.
    pub setup: tokio::sync::Mutex<()>,
    /// Whom each department channel was last made to hold: a change of rights on the ship shows against it.
    holds: Mutex<BTreeMap<String, BTreeSet<String>>>,
    /// The direct channels of the bot, as last listed, and when.
    pub dialogs: Mutex<Option<(u64, Value)>>,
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

    /// The person behind a link, by the server's records right now.
    pub fn person(&self, member: &str, link: &Link) -> Option<Person> {
        self.directory.person(member, link)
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
            }),
            _ => Err(super::web::WebError {
                error: Some("invalid_auth".into()),
                retry_after: None,
            }),
        }
    }
}
