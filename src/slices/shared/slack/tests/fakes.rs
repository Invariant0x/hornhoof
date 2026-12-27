//! The doors of the stand: a Slack that answers what the test says and counts every call, files in memory,
//! a company with the people the test names, and the inbox as a recorder. Nothing here reaches the network.

use super::super::{
    engine::{Agent, Company, Directory, Fut, Keep, Reach},
    model::{Person, State},
    web::{Bytes, Clients, Reply, WebApi, WebError, refused_file},
};
use app_core::access::Principal;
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
type InboxCall = (String, String, String, Option<Value>);

/// Slack as a test says it is: answers are scripted by method, or by method and channel (`method#channel`).
#[derive(Default)]
pub struct Fake {
    calls: Mutex<Vec<(String, Value)>>,
    queued: Mutex<BTreeMap<String, VecDeque<Result<Value, WebError>>>>,
    always: Mutex<BTreeMap<String, Result<Value, WebError>>>,
    unexpected: AtomicUsize,
    tokens: Mutex<Vec<String>>,
    hook: Mutex<Option<Callback>>,
    /// What Slack answers for a file at this address, as (status, is it HTML); 200 with bytes otherwise.
    files: Mutex<BTreeMap<String, (u16, bool)>>,
    downloads: Mutex<Vec<String>>,
    uploads: Mutex<Vec<(String, Vec<u8>)>>,
}

impl Fake {
    /// Every call of `key` gets this answer.
    pub fn set(&self, key: &str, answer: Result<Value, WebError>) {
        lock(&self.always).insert(key.to_owned(), answer);
    }

    /// The next call of `key` gets this answer, then the ones after it.
    pub fn then(&self, key: &str, answer: Result<Value, WebError>) {
        lock(&self.queued)
            .entry(key.to_owned())
            .or_default()
            .push_back(answer);
    }

    /// Something that happens when a method is called (before it answers): a failing disk, say.
    pub fn on_call(&self, f: impl Fn(&str) + Send + Sync + 'static) {
        *lock(&self.hook) = Some(Box::new(f));
    }

    pub fn calls(&self) -> Vec<(String, Value)> {
        lock(&self.calls).clone()
    }

    pub fn count(&self, method: &str) -> usize {
        lock(&self.calls)
            .iter()
            .filter(|(m, _)| m == method)
            .count()
    }

    pub fn unexpected(&self) -> usize {
        self.unexpected.load(Ordering::Relaxed)
    }

    pub fn file(&self, url: &str, status: u16, html: bool) {
        lock(&self.files).insert(url.to_owned(), (status, html));
    }

    /// The addresses the token was sent to for a file.
    pub fn downloads(&self) -> Vec<String> {
        lock(&self.downloads).clone()
    }

    /// The bytes put to Slack's upload addresses.
    pub fn uploads(&self) -> Vec<(String, Vec<u8>)> {
        lock(&self.uploads).clone()
    }

    pub fn tokens(&self) -> Vec<String> {
        lock(&self.tokens).clone()
    }
}

impl WebApi for Fake {
    fn call<'a>(&'a self, method: &'static str, params: Value) -> Reply<'a> {
        Box::pin(async move {
            lock(&self.calls).push((method.to_owned(), params.clone()));
            if let Some(hook) = lock(&self.hook).as_ref() {
                hook(method);
            }
            let keys = [
                format!("{method}#{}", params["channel"].as_str().unwrap_or("")),
                method.to_owned(),
            ];
            for key in &keys {
                if let Some(answer) = lock(&self.queued)
                    .get_mut(key)
                    .and_then(VecDeque::pop_front)
                {
                    return answer;
                }
            }
            for key in &keys {
                if let Some(answer) = lock(&self.always).get(key) {
                    return answer.clone();
                }
            }
            self.unexpected.fetch_add(1, Ordering::Relaxed);
            Err(WebError {
                error: Some("unexpected_call".into()),
                retry_after: None,
            })
        })
    }

    fn upload<'a>(&'a self, url: &'a str, bytes: Vec<u8>) -> Reply<'a> {
        Box::pin(async move {
            lock(&self.uploads).push((url.to_owned(), bytes));
            Ok(Value::Null)
        })
    }

    fn download<'a>(&'a self, url: &'a str, mime: &'a str) -> Bytes<'a> {
        Box::pin(async move {
            lock(&self.downloads).push(url.to_owned());
            let (status, html) = lock(&self.files).get(url).copied().unwrap_or((200, false));
            match refused_file(status, None, html, mime) {
                Some(miss) => Err(miss),
                None => Ok(b"abc".to_vec()),
            }
        })
    }
}

pub fn clients(fake: &Arc<Fake>) -> Clients {
    let fake = fake.clone();
    Arc::new(move |token: &str| {
        lock(&fake.tokens).push(token.to_owned());
        fake.clone() as Arc<dyn WebApi>
    })
}

pub fn refused(error: &str) -> Result<Value, WebError> {
    Err(WebError {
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
            binding: json!({ "profileId": format!("p-{id}") }),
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

/// The rest of the company (inbox) as a recorder: every call, and the status it answers.
#[derive(Default)]
pub struct Inbox {
    pub calls: Mutex<Vec<InboxCall>>,
    pub answers: Mutex<VecDeque<Result<(u16, Value), ()>>>,
    pub otherwise: Mutex<Option<(u16, Value)>>,
    /// Who sees which group, from the company of the test.
    pub people: Mutex<Arc<People>>,
    /// Something that happens while the company is being asked, by the address asked.
    hook: Mutex<Option<Callback>>,
}

impl Inbox {
    pub fn recorded(&self) -> Vec<InboxCall> {
        lock(&self.calls).clone()
    }

    pub fn on_ask(&self, f: impl Fn(&str) + Send + Sync + 'static) {
        *lock(&self.hook) = Some(Box::new(f));
    }

    /// The calls to one address (`mira/send`, `groups/ops/messages`): the others, such as the question about a
    /// letter or the reading of the feed, are the work of the same round and are not deliveries.
    pub fn sent_to(&self, sub: &str) -> Vec<InboxCall> {
        let all = self.recorded();
        all.into_iter().filter(|(_, _, s, _)| s == sub).collect()
    }

    pub fn sends(&self) -> usize {
        self.recorded()
            .iter()
            .filter(|(_, _, sub, _)| sub.ends_with("/send"))
            .count()
    }
}

impl Company for Inbox {
    fn ask<'a>(
        &'a self,
        person: Principal,
        owner: &'static str,
        method: Method,
        sub: String,
        body: Option<Value>,
    ) -> Fut<'a, Result<(u16, Value), ()>> {
        Box::pin(async move {
            // The list of groups is a question, not a delivery: it is not recorded.
            if method == Method::GET && sub == "groups" {
                return lock(&self.people).groups_of(&person.id);
            }
            if let Some(hook) = lock(&self.hook).as_ref() {
                hook(&sub);
            }
            let after = body.as_ref().map(|b| b["after"].clone());
            lock(&self.calls).push((
                person.id.clone(),
                owner.to_owned(),
                format!("{method} {sub}")
                    .replace("POST ", "")
                    .replace("GET ", ""),
                body,
            ));
            if let Some(answer) = lock(&self.answers).pop_front() {
                return answer;
            }
            let mut answer = lock(&self.otherwise).clone().unwrap_or((200, json!({})));
            // Whoever has read the feed up to its cursor gets none of its lines again.
            if after.is_some_and(|a| a.is_string() && a == answer.1["cursor"]) {
                answer.1["messages"] = json!([]);
            }
            Ok(answer)
        })
    }
}

/// message-media as it answers `receive`: who brought what, and every file taken.
pub type Brought = Arc<Mutex<Vec<(String, Value)>>>;

pub fn attachments(brought: &Brought) -> app_platform::ports::incoming::Receive {
    let brought = Arc::clone(brought);
    Arc::new(move |person: &Principal, input: Value| {
        let mut all = lock(&brought);
        all.push((person.id.clone(), input.clone()));
        Ok(json!({
            "outcome": "received", "id": format!("{:032x}", all.len()), "name": input["name"],
            "type": "image/png", "size": 3,
        }))
    })
}

/// The files of the ship: `0…01` is a report of three bytes, `0…02` is larger than what goes, others are not
/// there.
pub fn carried() -> app_platform::ports::incoming::Carry {
    Arc::new(|input: Value| {
        let id = input["id"].as_str().unwrap_or_default();
        if input["thread"] == "" {
            return Err(app_platform::operations::OperationError::Invalid("thread"));
        }
        Ok(match id.trim_start_matches('0') {
            "1" => json!({ "outcome": "carried", "name": "report.pdf", "data": "YWJj" }),
            "2" => json!({ "outcome": "carried", "name": "film.mp4", "data": null }),
            _ => json!({ "outcome": "refused", "reason": "media_not_found" }),
        })
    })
}
