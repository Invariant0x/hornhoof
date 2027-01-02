//! The doors of the stand: a core that answers what the test says and keeps what it was given, files in memory,
//! a company with the people the test names, the groups they see and the letters of the chat. Nothing here
//! reaches the network.

use super::super::{
    engine::{Agent, Company, Directory, Fut, Keep, Reach},
    manage::SlackError,
    model::{Person, State},
};
use app_core::access::Principal;
use app_platform::aicore::Refused;
use axum::http::Method;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

type Callback = Box<dyn Fn(&str) + Send + Sync>;

/// The core as a test says it is: actions of the adapter are scripted by name, or by name and channel
/// (`name#channel`); connections and sends are kept as they were given.
#[derive(Default)]
pub struct Fake {
    calls: Mutex<Vec<(String, Value)>>,
    queued: Mutex<BTreeMap<String, VecDeque<Result<Value, SlackError>>>>,
    always: Mutex<BTreeMap<String, Result<Value, SlackError>>>,
    unexpected: AtomicUsize,
    /// Every `channel.connect`, in order.
    connects: Mutex<Vec<Value>>,
    /// The connections there are and their revisions.
    connections: Mutex<BTreeMap<String, u64>>,
    /// Every `channel.send`, a repeat of a key aside.
    sends: Mutex<Vec<Value>>,
    /// Sends Slack refused, by `outgoing_id`, and the code it gave for them.
    pub refused: Mutex<Vec<Value>>,
    pub why: Mutex<Option<&'static str>>,
    /// The core is still sending: it says `unknown` of every send.
    pub sending: AtomicBool,
    /// How the core says a connection stands; `ok` when the test says nothing.
    pub health: Mutex<Option<&'static str>>,
    hook: Mutex<Option<Callback>>,
    /// Whom each connection was given to.
    pinned: Mutex<BTreeMap<String, Value>>,
}

impl Fake {
    /// Every action `key` gets this answer.
    pub fn set(&self, key: &str, answer: Result<Value, SlackError>) {
        lock(&self.always).insert(key.to_owned(), answer);
    }

    /// Actions `key` are answered as if the test had said nothing.
    pub fn unset(&self, key: &str) {
        lock(&self.always).remove(key);
    }

    /// The next action `key` gets this answer, then the ones after it.
    pub fn then(&self, key: &str, answer: Result<Value, SlackError>) {
        lock(&self.queued)
            .entry(key.to_owned())
            .or_default()
            .push_back(answer);
    }

    /// Something that happens when an action is asked (before it is answered): a failing disk, say.
    pub fn on_call(&self, f: impl Fn(&str) + Send + Sync + 'static) {
        *lock(&self.hook) = Some(Box::new(f));
    }

    pub fn calls(&self) -> Vec<(String, Value)> {
        lock(&self.calls).clone()
    }

    pub fn count(&self, action: &str) -> usize {
        lock(&self.calls)
            .iter()
            .filter(|(a, _)| a == action)
            .count()
    }

    pub fn unexpected(&self) -> usize {
        self.unexpected.load(Ordering::Relaxed)
    }

    pub fn connects(&self) -> Vec<Value> {
        lock(&self.connects).clone()
    }

    pub fn connections(&self) -> Vec<String> {
        lock(&self.connections).keys().cloned().collect()
    }

    pub fn sends(&self) -> Vec<Value> {
        lock(&self.sends).clone()
    }

    fn action(&self, action: &str, args: &Value) -> Value {
        lock(&self.calls).push((action.to_owned(), args.clone()));
        if let Some(hook) = lock(&self.hook).as_ref() {
            hook(action);
        }
        let keys = [
            format!("{action}#{}", args["channel"].as_str().unwrap_or("")),
            action.to_owned(),
        ];
        let next = keys.iter().find_map(|key| {
            let mut queued = lock(&self.queued);
            queued.get_mut(key).and_then(VecDeque::pop_front)
        });
        let answer = next.or_else(|| {
            let always = lock(&self.always);
            keys.iter().find_map(|key| always.get(key).cloned())
        });
        let answer = answer.unwrap_or_else(|| {
            self.unexpected.fetch_add(1, Ordering::Relaxed);
            refused("unexpected_call")
        });
        match answer {
            Ok(result) => json!({ "status": "ok", "result": result }),
            Err(SlackError { error: None, .. }) => json!({ "status": "unknown" }),
            Err(e) => json!({ "status": "rejected", "slack_error": e.error }),
        }
    }

    /// The core pins a connection to the team, app and bot it was first given, a disconnect aside.
    fn pin(&self, connection: &str, config: &Value) -> Result<(), Refused> {
        let identity = ["team_id", "api_app_id", "bot_user_id"].map(|k| config[k].clone());
        let token_alone = config.as_object().is_some_and(|c| c.len() == 1);
        let identity = (!token_alone).then(|| json!(identity));
        let mut pinned = lock(&self.pinned);
        match (pinned.get(connection), identity) {
            (Some(former), identity) if identity.as_ref() != Some(former) => Err(refusal("conflict")),
            (_, Some(identity)) => {
                pinned.insert(connection.to_owned(), identity);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn ask(&self, op: &str, body: &Value) -> Result<Value, Refused> {
        for key in ["connection_id", "agent_id", "outgoing_id", "request_id"] {
            if body[key].as_str().is_some_and(|id| !taken_as_id(id)) {
                return Err(refusal("invalid_request"));
            }
        }
        let connection = body["connection_id"].as_str().unwrap_or_default();
        match op {
            "channel.status" if body["outgoing_id"].is_string() => {
                let sends = lock(&self.sends);
                let number = sends
                    .iter()
                    .position(|s| s["outgoing_id"] == body["outgoing_id"]);
                let number = number.ok_or_else(|| refusal("not_found"))?;
                if self.sending.load(Ordering::Relaxed) {
                    return Ok(json!({ "status": "unknown" }));
                }
                if lock(&self.refused).contains(&body["outgoing_id"]) {
                    return Ok(json!({ "status": "rejected", "reason": *lock(&self.why) }));
                }
                let ts = format!("1700000100.{number:06}");
                // Slack split a long text in two.
                let timestamps = [ts.clone(), format!("1700000200.{number:06}")];
                Ok(json!({ "status": "sent", "receipt": { "ts": ts, "timestamps": timestamps } }))
            }
            "channel.status" => {
                if let Some(hook) = lock(&self.hook).as_ref() {
                    hook("status");
                }
                let revision = lock(&self.connections).get(connection).copied();
                let revision = revision.ok_or_else(|| refusal("not_found"))?;
                let status = lock(&self.health).unwrap_or("ok");
                Ok(json!({ "status": status, "revision": revision }))
            }
            "channel.connect" => {
                self.pin(connection, &body["config"])?;
                let revision = body["revision"].as_u64().unwrap_or_default();
                lock(&self.connections).insert(connection.to_owned(), revision);
                lock(&self.connects).push(body.clone());
                Ok(json!({}))
            }
            "channel.disconnect" => {
                if let Some(hook) = lock(&self.hook).as_ref() {
                    hook("disconnect");
                }
                if lock(&self.always).contains_key(op) {
                    return Err(refusal("unavailable"));
                }
                lock(&self.connections).remove(connection);
                Ok(json!({}))
            }
            "channel.manage" => {
                let action = body["action"].as_str().unwrap_or_default();
                Ok(self.action(action, &body["args"]))
            }
            "channel.send" => {
                let mut sends = lock(&self.sends);
                if !sends.iter().any(|s| s["outgoing_id"] == body["outgoing_id"]) {
                    sends.push(body.clone());
                }
                Ok(json!({}))
            }
            _ => Err(refusal("not_found")),
        }
    }
}

fn refusal(code: &str) -> Refused {
    Refused {
        code: code.into(),
        why: String::new(),
        retryable: false,
    }
}

/// What the core takes as an id (`validate_identifier` of its platform).
fn taken_as_id(id: &str) -> bool {
    let plain = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_');
    (1..=128).contains(&id.len()) && !matches!(id, "." | "..") && id.bytes().all(plain)
}

pub fn core(fake: &Arc<Fake>) -> super::super::engine::Core {
    let fake = fake.clone();
    Arc::new(move |op, body| {
        let fake = fake.clone();
        Box::pin(async move { fake.ask(op, &body) })
    })
}

pub fn refused(error: &str) -> Result<Value, SlackError> {
    Err(SlackError {
        error: Some(error.to_owned()),
        retry_after: None,
    })
}

/// The files in memory. `hold` says whether the installation has a private place for the token.
pub struct Memory {
    pub state: Mutex<State>,
    pub secret: Mutex<Option<String>>,
    pub hold: AtomicBool,
    pub saves: AtomicUsize,
    pub fail_save: AtomicBool,
    pub fail_token: AtomicBool,
}

impl Memory {
    pub fn new(hold: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            secret: Mutex::new(None),
            hold: AtomicBool::new(hold),
            saves: AtomicUsize::new(0),
            fail_save: AtomicBool::new(false),
            fail_token: AtomicBool::new(false),
        })
    }

    /// What is on "disk" apart from the secret.
    pub fn saved_text(&self) -> String {
        serde_json::to_string(&*lock(&self.state)).unwrap_or_default()
    }
}

impl Keep for Memory {
    fn load(&self) -> Result<State, ()> {
        Ok(lock(&self.state).clone())
    }

    fn save(&self, state: &State) -> Result<(), ()> {
        if self.fail_save.load(Ordering::Relaxed) {
            return Err(());
        }
        self.saves.fetch_add(1, Ordering::Relaxed);
        *lock(&self.state) = state.clone();
        Ok(())
    }

    fn can_hold_secret(&self) -> bool {
        self.hold.load(Ordering::Relaxed)
    }

    fn token(&self) -> Option<String> {
        lock(&self.secret).clone()
    }

    fn set_token(&self, token: Option<&str>) -> Result<(), ()> {
        if !self.can_hold_secret() || self.fail_token.load(Ordering::Relaxed) {
            return Err(());
        }
        *lock(&self.secret) = token.map(str::to_owned);
        Ok(())
    }
}

/// The company as the test says it is. A question nobody answered is `None`, as in the server before
/// membership declares the operation.
#[derive(Default)]
pub struct People {
    pub persons: Mutex<BTreeMap<String, Person>>,
    pub reach: Mutex<BTreeMap<(String, String), Option<bool>>>,
    pub join: Mutex<BTreeMap<(String, String), Option<bool>>>,
    pub reachable: Mutex<BTreeMap<String, Reach>>,
    pub agents: Mutex<Vec<Agent>>,
    /// The records of the crew cannot be read right now.
    pub unread: AtomicBool,
    pub groups: Mutex<Vec<(String, String)>>,
}

impl People {
    pub fn add(&self, member: &str, active: bool, owner: bool) {
        lock(&self.persons).insert(member.to_owned(), Person { active, owner });
    }

    /// The answer of the port `GET groups` for one person: every group the test lets them join.
    fn groups_of(&self, member: &str) -> Result<(u16, Value), ()> {
        let names = lock(&self.groups).clone();
        let mut groups = Vec::new();
        for ((who, key), verdict) in lock(&self.join).iter() {
            match verdict {
                _ if who != member => {}
                Some(true) => {
                    let id = key.trim_start_matches("group:");
                    let name = names
                        .iter()
                        .find(|(k, _)| k == key)
                        .map(|(_, n)| n.as_str());
                    groups.push(json!({ "id": id, "name": name.unwrap_or(id) }));
                }
                Some(false) => {}
                None => return Err(()),
            }
        }
        Ok((200, json!({ "groups": groups })))
    }

    pub fn agent(&self, id: &str, name: &str) {
        lock(&self.agents).push(Agent {
            id: id.to_owned(),
            name: name.to_owned(),
            role: String::new(),
        });
    }

    pub fn may_reach(&self, member: &str, agent: &str, verdict: Option<bool>) {
        lock(&self.reach).insert((member.to_owned(), agent.to_owned()), verdict);
    }

    pub fn may_join(&self, member: &str, conversation: &str, verdict: Option<bool>) {
        lock(&self.join).insert((member.to_owned(), conversation.to_owned()), verdict);
    }

    pub fn can_reach(&self, member: &str, reach: Reach) {
        lock(&self.reachable).insert(member.to_owned(), reach);
    }
}

impl Directory for People {
    fn agents(&self) -> Option<Vec<Agent>> {
        (!self.unread.load(Ordering::Relaxed)).then(|| lock(&self.agents).clone())
    }

    fn account(&self, member: &str) -> Option<Option<(String, bool)>> {
        let person = lock(&self.persons).get(member).copied()?;
        Some(person.active.then(|| (member.to_owned(), person.owner)))
    }

    fn may_reach(&self, member: &str, agent: &str) -> Option<bool> {
        *lock(&self.reach).get(&(member.to_owned(), agent.to_owned()))?
    }

    fn reachable(&self, member: &str) -> Option<Reach> {
        lock(&self.reachable).get(member).cloned()
    }
}

/// The inbox as the slice asks it: who sees which group, from the company of the test, the letters of the chat
/// and those written into it.
#[derive(Default)]
pub struct Inbox {
    pub people: Mutex<Arc<People>>,
    pub letters: Mutex<Vec<Value>>,
    /// What was written into the chat, and by whom.
    pub written: Mutex<Vec<(String, Value)>>,
    /// The status of the next writes; 200 when the test says nothing.
    pub answer: Mutex<Option<u16>>,
    /// The number of the chat's news, as its summary names it.
    pub news: tokio::sync::watch::Sender<u64>,
}

impl Inbox {
    fn page(&self, sub: &str) -> Value {
        let query = sub.split_once('?').map_or("", |(_, q)| q);
        let value = |key: &str| {
            let mut pairs = query.split('&').filter_map(|p| p.split_once('='));
            pairs.find(|(k, _)| *k == key).map(|(_, v)| v.to_owned())
        };
        let with = value("with");
        let after = value("after").and_then(|v| v.parse::<u64>().ok());
        let mut letters: Vec<Value> = lock(&self.letters)
            .iter()
            .filter(|l| after.is_none_or(|a| l["at"].as_u64() > Some(a)))
            .filter(|l| {
                with.as_ref().is_none_or(|with| {
                    let to = l["to"].as_array();
                    // A talk with an agent holds what it wrote too.
                    l["from"]["id"] == with.as_str()
                        || to.is_some_and(|to| to.contains(&json!(with)))
                })
            })
            .cloned()
            .collect();
        if let Some(limit) = value("limit").and_then(|v| v.parse::<usize>().ok()) {
            letters.drain(..letters.len().saturating_sub(limit));
        }
        json!({ "letters": letters })
    }
}

impl Company for Inbox {
    fn ask<'a>(
        &'a self,
        person: Principal,
        _owner: &'static str,
        _method: Method,
        sub: String,
        body: Option<Value>,
    ) -> Fut<'a, Result<(u16, Value), ()>> {
        Box::pin(async move {
            match body {
                Some(letter) => {
                    lock(&self.written).push((person.id.clone(), letter));
                    Ok((lock(&self.answer).unwrap_or(200), json!({})))
                }
                None if sub.starts_with("letters") => Ok((200, self.page(&sub))),
                // The summary holds the one who has seen its newest until there is something new, as the chat's does.
                None if sub.starts_with("summary") => {
                    let mut news = self.news.subscribe();
                    let seen = sub.strip_prefix("summary?after=").and_then(|n| n.parse().ok());
                    if seen == Some(*news.borrow_and_update()) {
                        let held = std::time::Duration::from_secs(20);
                        let _ = tokio::time::timeout(held, news.changed()).await;
                    }
                    let revision = *news.borrow();
                    Ok((200, json!({"revision": revision, "writing": []})))
                }
                None => lock(&self.people).groups_of(&person.id),
            }
        })
    }
}
