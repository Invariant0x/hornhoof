//! Tests of shared/telegram against a stand-in Bot API, a stand-in company and an in-memory store.
//! Nothing here reaches the network, Telegram or a real token.

use super::bot::{BotApi, BotError, Reply, redact, token_shape};
use super::engine::{Company, Engine, Fut, Keep, Parts, parse_update};
use super::live::{agents_from, allowed_from, person_from, reach_from};
use super::model::{Agent, Directory, Link, Person, Reach, State, request_id, split};
use super::routes;
use app_core::access::{Access, Principal};
use app_platform::operations::OperationError;
use app_platform::ports::linking::code_of;
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
    },
};
use tower::ServiceExt;

const BOT: i64 = 999;
const TOKEN: &str = "123456:ABCdefGHIjklMNOpqrSTUvwxYZ0123456789";

// ----- stand-ins -----

#[derive(Default)]
struct MemKeep {
    state: Mutex<State>,
    token: Mutex<Option<String>>,
    broken: AtomicBool,
}

impl Keep for MemKeep {
    fn load(&self) -> Result<State, ()> {
        Ok(self.state.lock().unwrap().clone())
    }
    fn save(&self, state: &State) -> Result<(), ()> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(());
        }
        *self.state.lock().unwrap() = state.clone();
        Ok(())
    }
    fn token(&self) -> Option<String> {
        self.token.lock().unwrap().clone()
    }
    fn set_token(&self, token: Option<&str>) -> Result<(), ()> {
        *self.token.lock().unwrap() = token.map(str::to_owned);
        Ok(())
    }
}

#[derive(Default)]
struct FakeBot {
    calls: Mutex<Vec<(String, Value)>>,
    updates: Mutex<Vec<Value>>,
    /// Telegram ids present in every group.
    members: Mutex<BTreeSet<i64>>,
    /// People in the groups the bot was never told about.
    strangers: AtomicU64,
    /// One-shot failures, by method, in order.
    failures: Mutex<Vec<(String, BotError)>>,
    /// Results that replace the default ones, by method.
    results: Mutex<BTreeMap<String, Value>>,
    next_id: AtomicI64,
    /// Bytes `download` gives, whatever the path.
    file: Mutex<Vec<u8>>,
    /// Every call gives way to other tasks first, so concurrent requests interleave.
    slow: AtomicBool,
    /// Runs right after Telegram accepted a `sendMessage`, before the engine can keep that it did.
    after_send: Mutex<Option<Box<dyn FnMut() + Send>>>,
}

impl FakeBot {
    fn sent(&self) -> Vec<Value> {
        self.of("sendMessage")
    }
    fn of(&self, method: &str) -> Vec<Value> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _)| m == method)
            .map(|(_, p)| p.clone())
            .collect()
    }
    fn fail(&self, method: &str, code: Option<u16>, description: &str, retry_after: Option<u64>) {
        self.failures.lock().unwrap().push((
            method.into(),
            BotError {
                unsent: description == "never connected",
                code,
                description: description.into(),
                retry_after,
            },
        ));
    }
    fn result(&self, method: &str, value: Value) {
        self.results.lock().unwrap().insert(method.into(), value);
    }
    fn answer(&self, method: &str, params: &Value) -> Result<Value, BotError> {
        {
            let mut failures = self.failures.lock().unwrap();
            if let Some(at) = failures.iter().position(|(m, _)| m == method) {
                return Err(failures.remove(at).1);
            }
        }
        if let Some(v) = self.results.lock().unwrap().get(method) {
            return Ok(v.clone());
        }
        let next = self.next_id.fetch_add(1, Ordering::SeqCst) + 100;
        Ok(match method {
            "getMe" => json!({"id": BOT, "is_bot": true, "username": "hornbot"}),
            "deleteWebhook" => json!(true),
            "getUpdates" => json!(std::mem::take(&mut *self.updates.lock().unwrap())),
            "sendMessage" => json!({"message_id": next}),
            "getChat" => json!({"id": params["chat_id"], "type": "supergroup", "is_forum": true}),
            "getChatMember" => {
                let user = params["user_id"].as_i64().unwrap_or_default();
                if user == BOT {
                    json!({"status": "administrator", "can_manage_topics": true})
                } else if self.members.lock().unwrap().contains(&user) {
                    json!({"status": "member"})
                } else {
                    json!({"status": "left"})
                }
            }
            "getChatMemberCount" => {
                json!(
                    self.members.lock().unwrap().len() as u64
                        + 1
                        + self.strangers.load(Ordering::SeqCst)
                )
            }
            "createForumTopic" => json!({"message_thread_id": next}),
            "getFile" => json!({"file_path": "photos/file_7.jpg"}),
            _ => json!(true),
        })
    }
}

struct BotRef(Arc<FakeBot>);
impl BotApi for BotRef {
    fn download<'a>(&'a self, _path: &'a str) -> super::bot::Bytes<'a> {
        Box::pin(async { Ok(self.0.file.lock().unwrap().clone()) })
    }
    fn call<'a>(&'a self, method: &'static str, params: Value) -> Reply<'a> {
        Box::pin(async move {
            if self.0.slow.load(Ordering::SeqCst) {
                tokio::task::yield_now().await;
            }
            self.0
                .calls
                .lock()
                .unwrap()
                .push((method.into(), params.clone()));
            let answer = self.0.answer(method, &params);
            if method == "sendMessage"
                && answer.is_ok()
                && let Some(hook) = self.0.after_send.lock().unwrap().as_mut()
            {
                hook();
            }
            answer
        })
    }
}

#[derive(Default)]
struct FakeDir {
    agents: Mutex<Vec<Agent>>,
    /// The records of the crew cannot be read right now.
    unread: AtomicBool,
    orchestrator: Mutex<Option<String>>,
    departments: Mutex<Vec<Team>>,
    people: Mutex<BTreeMap<String, Person>>,
    /// Membership of this build offers no `person`: the answer is read as production reads it.
    no_person: AtomicBool,
    /// What membership itself refuses, (person, agent), whatever the departments say.
    refused: Mutex<BTreeSet<(String, String)>>,
    /// Membership gives no answer to `may_reach` and `reachable`.
    silent: AtomicBool,
}

impl Directory for FakeDir {
    fn agents(&self) -> Option<Vec<Agent>> {
        (!self.unread.load(Ordering::SeqCst)).then(|| self.agents.lock().unwrap().clone())
    }
    fn person(&self, member_id: &str, _link: &Link) -> Option<Person> {
        if self.no_person.load(Ordering::SeqCst) {
            return person_from(Err(OperationError::UnknownOperation));
        }
        self.people.lock().unwrap().get(member_id).cloned()
    }
    fn may_reach(&self, member_id: &str, link: &Link, agent_id: &str) -> Option<bool> {
        if self.silent.load(Ordering::SeqCst) {
            return None;
        }
        let person = self.person(member_id, link)?;
        let known = self.agents.lock().unwrap().iter().any(|a| a.id == agent_id);
        Some(
            person.active
                && known
                && !self.is_refused(member_id, agent_id)
                && (person.owner
                    || self.orchestrator.lock().unwrap().as_deref() == Some(agent_id)
                    || self.departments.lock().unwrap().iter().any(|t| {
                        t.person_ids.contains(member_id) && t.agent_ids.contains(agent_id)
                    })),
        )
    }
    fn reachable(&self, member_id: &str, link: &Link) -> Option<Reach> {
        if self.silent.load(Ordering::SeqCst) {
            return None;
        }
        let mut agents = Vec::new();
        let crew = self.agents.lock().unwrap().clone();
        for agent in crew {
            if self.may_reach(member_id, link, &agent.id)? {
                agents.push(agent.id);
            }
        }
        let orchestrator = self.orchestrator.lock().unwrap().clone();
        Some(Reach {
            agents,
            orchestrator,
        })
    }
}

impl FakeDir {
    fn is_refused(&self, member_id: &str, what: &str) -> bool {
        let refused = self.refused.lock().unwrap();
        refused.contains(&(member_id.to_owned(), what.to_owned()))
    }
}

/// A department as the stand-in membership keeps it: who is in it, which Telegram itself never sees.
#[derive(Clone)]
struct Team {
    agent_ids: BTreeSet<String>,
    person_ids: BTreeSet<String>,
}

type Responder = Box<dyn FnMut(&Method, &str, &Option<Value>) -> Result<(u16, Value), ()> + Send>;

type CompanyCall = (String, Method, String, Option<Value>);

struct FakeCompany {
    calls: Mutex<Vec<CompanyCall>>,
    respond: Mutex<Responder>,
}

impl FakeCompany {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            respond: Mutex::new(Box::new(default_company)),
        }
    }
    fn respond(
        &self,
        f: impl FnMut(&Method, &str, &Option<Value>) -> Result<(u16, Value), ()> + Send + 'static,
    ) {
        *self.respond.lock().unwrap() = Box::new(f);
    }
    fn calls_to(&self, part: &str) -> Vec<(String, Option<Value>)> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, _, sub, _)| sub.contains(part))
            .map(|(who, _, _, body)| (who.clone(), body.clone()))
            .collect()
    }
}

fn default_company(method: &Method, sub: &str, _body: &Option<Value>) -> Result<(u16, Value), ()> {
    Ok(if sub == "groups" {
        (
            200,
            json!({"groups": [{"id": "eng", "name": "Dept eng"}, {"id": "ops", "name": "Dept ops"}]}),
        )
    } else if sub.ends_with("/recent") {
        (200, json!([]))
    } else if sub.ends_with("/send") {
        (201, json!({"created": true, "letter": {"id": "L-1"}}))
    } else if sub.contains("/letters/") {
        (200, json!({"deliveryState": "pending"}))
    } else if sub.ends_with("/messages") && *method == Method::POST {
        (202, json!({"pending": true}))
    } else if sub.ends_with("/feed") {
        (200, json!({"messages": [], "cursor": "c0"}))
    } else {
        (404, json!({"code": "not_found"}))
    })
}

struct CompanyRef(Arc<FakeCompany>);
impl Company for CompanyRef {
    fn ask<'a>(
        &'a self,
        person: Principal,
        _owner: &'static str,
        method: Method,
        sub: String,
        body: Option<Value>,
    ) -> Fut<'a, Result<(u16, Value), ()>> {
        Box::pin(async move {
            self.0.calls.lock().unwrap().push((
                person.id.clone(),
                method.clone(),
                sub.clone(),
                body.clone(),
            ));
            (self.0.respond.lock().unwrap())(&method, &sub, &body)
        })
    }
}

/// message-media as it answers `receive`: who brought what, and every file taken.
type Brought = Arc<Mutex<Vec<(String, Value)>>>;

fn attachments(brought: &Brought) -> app_platform::ports::incoming::Receive {
    let brought = Arc::clone(brought);
    Arc::new(move |person: &Principal, input: Value| {
        let mut all = brought.lock().unwrap();
        all.push((person.id.clone(), input.clone()));
        Ok(json!({
            "outcome": "received", "id": format!("{:032x}", all.len()), "name": input["name"],
            "type": "image/jpeg", "size": 3,
        }))
    })
}

struct World {
    brought: Brought,
    engine: Arc<Engine>,
    keep: Arc<MemKeep>,
    bot: Arc<FakeBot>,
    dir: Arc<FakeDir>,
    company: Arc<FakeCompany>,
    clock: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    tokens: Arc<Mutex<Vec<String>>>,
}

fn agent(id: &str) -> Agent {
    Agent {
        id: id.into(),
        name: format!("Agent {id}"),
        binding: json!({"subscriptionId": format!("sub-{id}"), "profileId": "p", "machineId": null}),
    }
}

fn department(agents: &[&str], people: &[&str]) -> Team {
    Team {
        agent_ids: agents.iter().map(|s| (*s).to_owned()).collect(),
        person_ids: people.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn person(active: bool, owner: bool) -> Person {
    Person { active, owner }
}

/// A company with an orchestrator `mira`, agents `ada` (dept `eng`) and `bo` (dept `ops`), the owner `cap`,
/// `eve` in `eng` and `oz` in `ops`. A bot is connected and the port is attached.
fn world() -> World {
    let keep = Arc::new(MemKeep::default());
    let bot = Arc::new(FakeBot::default());
    let dir = Arc::new(FakeDir::default());
    let company = Arc::new(FakeCompany::new());
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let paused = Arc::new(AtomicBool::new(false));
    let tokens = Arc::new(Mutex::new(Vec::new()));
    *dir.agents.lock().unwrap() = vec![agent("mira"), agent("ada"), agent("bo")];
    *dir.orchestrator.lock().unwrap() = Some("mira".into());
    *dir.departments.lock().unwrap() =
        vec![department(&["ada"], &["eve"]), department(&["bo"], &["oz"])];
    *dir.people.lock().unwrap() = BTreeMap::from([
        ("cap".into(), person(true, true)),
        ("eve".into(), person(true, false)),
        ("oz".into(), person(true, false)),
    ]);
    let b = Arc::clone(&bot);
    let t = Arc::clone(&tokens);
    let c = Arc::clone(&clock);
    let p = Arc::clone(&paused);
    let counter = Arc::new(AtomicU64::new(0));
    let brought = Brought::default();
    *bot.file.lock().unwrap() = vec![1, 2, 3];
    let engine = Engine::new(Parts {
        keep: keep.clone(),
        bots: Arc::new(move |token: &str| {
            t.lock().unwrap().push(token.to_owned());
            Arc::new(BotRef(Arc::clone(&b))) as Arc<dyn BotApi>
        }),
        directory: dir.clone(),
        receive: attachments(&brought),
        clock: Arc::new(move || c.load(Ordering::SeqCst)),
        random: Arc::new(move || {
            let n = counter.fetch_add(1, Ordering::SeqCst);
            let mut bytes = [7u8; 16];
            bytes[..8].copy_from_slice(&n.to_le_bytes());
            bytes
        }),
        paused: Arc::new(move || p.load(Ordering::SeqCst)),
    })
    .unwrap();
    keep.set_token(Some(TOKEN)).unwrap();
    engine.change(|s| s.set_bot(BOT, "hornbot")).unwrap();
    engine.attach(Arc::new(CompanyRef(Arc::clone(&company))));
    World {
        brought,
        engine,
        keep,
        bot,
        dir,
        company,
        clock,
        paused,
        tokens,
    }
}

impl World {
    /// A new engine over the same kept state, bot, people and company: the server started again.
    fn restarted(&self) -> Arc<Engine> {
        let bot = Arc::clone(&self.bot);
        let bots: super::bot::Bots =
            Arc::new(move |_: &str| -> Arc<dyn BotApi> { Arc::new(BotRef(Arc::clone(&bot))) });
        let clock = Arc::clone(&self.clock);
        let paused = Arc::clone(&self.paused);
        let engine = Engine::new(Parts {
            keep: self.keep.clone(),
            bots,
            directory: self.dir.clone(),
            receive: attachments(&self.brought),
            clock: Arc::new(move || clock.load(Ordering::SeqCst)),
            random: Arc::new(|| [9u8; 16]),
            paused: Arc::new(move || paused.load(Ordering::SeqCst)),
        })
        .unwrap();
        engine.attach(Arc::new(CompanyRef(Arc::clone(&self.company))));
        engine
    }
    fn advance(&self, ms: u64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }
    fn now(&self) -> u64 {
        self.clock.load(Ordering::SeqCst)
    }
    fn code(&self, member: &str, owner: bool) -> String {
        let now = self.now();
        let random = self.engine.random();
        self.engine
            .change(|s| s.issue_code(member, member, owner, now, random).0)
            .unwrap()
    }
    /// Links `member` to Telegram id `tg` the whole way: code, `/start`, confirmation.
    fn link(&self, member: &str, tg: i64) {
        let owner = self
            .dir
            .people
            .lock()
            .unwrap()
            .get(member)
            .is_some_and(|p| p.owner);
        let code = self.code(member, owner);
        let now = self.now();
        self.engine
            .change(|s| s.request_link(&code, tg, "Tg", now))
            .unwrap()
            .unwrap();
        self.engine
            .change(|s| s.confirm_link(member, tg, now))
            .unwrap()
            .unwrap();
    }
    fn state(&self) -> State {
        self.engine.read(Clone::clone).unwrap()
    }
    async fn feed(&self, updates: Vec<Value>) {
        *self.bot.updates.lock().unwrap() = updates;
        self.engine.poll_once(0).await.unwrap();
    }
    async fn run(&self) {
        for _ in 0..3 {
            self.engine.work_once().await;
            // Telegram takes one message a second into a chat.
            self.advance(1_000);
        }
    }
    /// A group bound to `conversation` with topic 77, `members` in it by Telegram id.
    fn group(&self, chat: i64, conversation: &str, members: &[i64]) {
        self.engine
            .change(|s| {
                let g = s.groups.entry(chat.to_string()).or_default();
                let thread = 77 + g.topics.len() as i64;
                let topic = g.topics.entry(conversation.into()).or_default();
                topic.thread_id = Some(thread);
                topic.feed_started = true;
            })
            .unwrap();
        self.bot.members.lock().unwrap().extend(members);
    }
}

fn private(update_id: i64, from: i64, text: &str) -> Value {
    json!({"update_id": update_id, "message": {
        "message_id": update_id, "chat": {"id": from, "type": "private"},
        "from": {"id": from, "is_bot": false, "first_name": "Name", "username": "nick", "language_code": "ru"},
        "text": text,
    }})
}

fn in_group(update_id: i64, chat: i64, thread: Option<i64>, from: i64, text: &str) -> Value {
    let mut message = json!({
        "message_id": update_id, "chat": {"id": chat, "type": "supergroup", "title": "Eng", "is_forum": true},
        "from": {"id": from, "is_bot": false, "first_name": "Name"},
        "text": text,
    });
    if let Some(t) = thread {
        message["is_topic_message"] = json!(true);
        message["message_thread_id"] = json!(t);
    }
    json!({"update_id": update_id, "message": message})
}

// ----- link codes (D2, R3, R4, R5) -----

#[test]
fn a_code_has_128_random_bits_and_only_its_digest_is_kept() {
    let w = world();
    let first = w.code("eve", false);
    let second = w.code("oz", false);
    assert_eq!(first.len(), 22);
    assert_ne!(first, second);
    assert!(
        first
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    );
    assert_eq!(code_of([0u8; 16]).len(), 22);
    let saved = serde_json::to_string(&*w.keep.state.lock().unwrap()).unwrap();
    assert!(!saved.contains(&first) && !saved.contains(&second));
}

#[test]
fn start_makes_only_a_request_that_the_person_confirms_in_the_app() {
    let w = world();
    let code = w.code("eve", false);
    let now = w.now();
    let member = w
        .engine
        .change(|s| s.request_link(&code, 501, "Eve", now))
        .unwrap()
        .unwrap();
    assert_eq!(member, "eve");
    assert!(w.state().links.is_empty(), "no link before confirmation");
    assert_eq!(
        w.engine
            .change(|s| s.confirm_link("eve", 999_999, now))
            .unwrap(),
        Err("no_request"),
        "another Telegram id is not confirmed"
    );
    w.engine
        .change(|s| s.confirm_link("eve", 501, now))
        .unwrap()
        .unwrap();
    assert_eq!(w.state().links["eve"].telegram_id, 501);
}

#[test]
fn a_code_works_once_and_expires_after_ten_minutes() {
    let w = world();
    let code = w.code("eve", false);
    let now = w.now();
    assert!(
        w.engine
            .change(|s| s.request_link(&code, 501, "Eve", now))
            .unwrap()
            .is_ok()
    );
    assert_eq!(
        w.engine
            .change(|s| s.request_link(&code, 502, "X", now))
            .unwrap(),
        Err("code_invalid")
    );
    let late = w.code("oz", false);
    w.advance(10 * 60 * 1000 + 1);
    let now = w.now();
    assert_eq!(
        w.engine
            .change(|s| s.request_link(&late, 503, "Oz", now))
            .unwrap(),
        Err("code_invalid")
    );
}

#[test]
fn an_unconfirmed_request_expires() {
    let w = world();
    let code = w.code("eve", false);
    let now = w.now();
    w.engine
        .change(|s| s.request_link(&code, 501, "Eve", now))
        .unwrap()
        .unwrap();
    w.advance(10 * 60 * 1000 + 1);
    let now = w.now();
    assert_eq!(
        w.engine
            .change(|s| s.confirm_link("eve", 501, now))
            .unwrap(),
        Err("no_request")
    );
}

#[test]
fn one_telegram_account_links_one_profile() {
    let w = world();
    w.link("eve", 501);
    let code = w.code("oz", false);
    let now = w.now();
    assert_eq!(
        w.engine
            .change(|s| s.request_link(&code, 501, "Eve", now))
            .unwrap(),
        Err("telegram_taken")
    );
}

#[test]
fn wrong_codes_are_limited_per_account_and_never_lock_out_a_valid_code() {
    let w = world();
    let now = w.now();
    for _ in 0..5 {
        assert_eq!(
            w.engine
                .change(|s| s.request_link("guess", 600, "X", now))
                .unwrap(),
            Err("code_invalid")
        );
    }
    let good = w.code("eve", false);
    assert_eq!(
        w.engine
            .change(|s| s.request_link(&good, 600, "X", now))
            .unwrap(),
        Err("too_many_attempts")
    );
    assert!(!w.state().quiet_starts());
    for sender in 0..100 {
        let _ = w
            .engine
            .change(|s| s.request_link("guess", 700 + sender, "X", now));
    }
    assert!(
        w.state().quiet_starts(),
        "many strangers only silence the bot"
    );
    assert!(
        w.engine
            .change(|s| s.request_link(&good, 9000, "Y", now))
            .unwrap()
            .is_ok()
    );
    w.advance(60 * 60 * 1000 + 1);
    let now = w.now();
    let again = w.code("oz", false);
    assert!(
        w.engine
            .change(|s| s.request_link(&again, 600, "X", now))
            .unwrap()
            .is_ok(),
        "the hour passed"
    );
}

#[tokio::test]
async fn a_quiet_bot_does_not_answer_wrong_codes_but_answers_a_valid_one() {
    let w = world();
    let now = w.now();
    for sender in 0..60 {
        let _ = w
            .engine
            .change(|s| s.request_link("guess", 700 + sender, "X", now));
    }
    let good = w.code("eve", false);
    w.feed(vec![
        private(1, 900, "/start AAAAAAAAAAAAAAAAAAAAAA"),
        private(2, 901, &format!("/start {good}")),
    ])
    .await;
    w.run().await;
    let sent = w.bot.sent();
    assert!(sent.iter().all(|m| m["chat_id"] != 900));
    assert!(sent.iter().any(|m| m["chat_id"] == 901));
}

#[tokio::test]
async fn strangers_and_hints_are_bounded() {
    let w = world();
    w.feed((1..=30).map(|i| private(i, 777, "spam")).collect())
        .await;
    let state = w.state();
    assert_eq!(state.incoming.len(), 20);
    w.engine
        .change(|s| {
            for n in 0..205 {
                s.push_notice(super::model::Outgoing {
                    id: format!("o{n}"),
                    member_id: None,
                    agent_id: None,
                    conversation: "notice".into(),
                    chat_id: 1,
                    thread_id: None,
                    text: "t".into(),
                    bold: 0,
                    sent_parts: 0,
                    attempts: 0,
                    next_at: 0,
                });
            }
        })
        .unwrap();
    assert_eq!(w.state().outgoing.len(), 200);
}

#[tokio::test]
async fn a_linked_person_over_the_own_limit_is_told_to_wait() {
    let w = world();
    w.link("cap", 500);
    w.feed((1..=40).map(|i| private(i, 777, "spam")).collect())
        .await;
    w.paused.store(true, Ordering::SeqCst);
    w.feed((100..305).map(|i| private(i, 500, "mine")).collect())
        .await;
    let state = w.state();
    assert_eq!(
        state.incoming.iter().filter(|i| i.from_id == 500).count(),
        200,
        "strangers take none of it"
    );
    assert_eq!(
        state.overflow,
        vec![500],
        "one pending refusal per account, however many were refused"
    );
    w.paused.store(false, Ordering::SeqCst);
    w.engine.work_once().await;
    let told = w
        .bot
        .sent()
        .iter()
        .filter(|m| m["chat_id"] == 500 && m["text"].as_str().unwrap().contains("Wait"))
        .count();
    assert_eq!(told, 1, "one explicit refusal, not silence");
}

#[tokio::test]
async fn a_revoked_token_holds_all_sending_until_a_bot_is_connected_again() {
    let w = world();
    w.link("cap", 500);
    answer_for(&w, "cap", "mira", 500, "one");
    w.bot.fail("sendMessage", Some(401), "Unauthorized", None);
    w.engine.send_ready().await;
    assert_eq!(w.engine.status(), "token_revoked");
    w.engine.send_ready().await;
    assert_eq!(
        w.bot.sent().len(),
        1,
        "nothing more is tried with a revoked token"
    );
    assert_eq!(w.state().outgoing.len(), 1);
    let app = routes(Arc::clone(&w.engine));
    assert_eq!(
        call(
            &app,
            Method::PUT,
            "/bot",
            Some(json!({"token": TOKEN})),
            "cap",
            true
        )
        .await
        .0,
        200
    );
    w.advance(1_000);
    w.engine.send_ready().await;
    assert!(w.state().outgoing.is_empty());
    let sent = w.bot.sent();
    assert_eq!(
        (sent.len(), sent[1]["text"].clone()),
        (2, json!("one")),
        "same bot: the answer goes out"
    );
}

#[tokio::test]
async fn start_in_a_group_spends_the_code_and_links_nobody() {
    let w = world();
    let code = w.code("eve", false);
    w.engine
        .change(|s| s.groups.insert("-100".into(), Default::default()))
        .unwrap();
    w.feed(vec![in_group(
        1,
        -100,
        None,
        501,
        &format!("/start {code}"),
    )])
    .await;
    w.run().await;
    w.feed(vec![private(2, 501, &format!("/start {code}"))])
        .await;
    w.run().await;
    let state = w.state();
    assert!(state.pending.is_empty() && state.links.is_empty());
    assert!(
        w.bot.sent().iter().all(|m| m["chat_id"] != -100),
        "nothing is said in the group"
    );
}

#[tokio::test]
async fn start_through_telegram_answers_privately_in_the_senders_language() {
    let w = world();
    let code = w.code("eve", false);
    w.feed(vec![private(1, 501, &format!("/start {code}"))])
        .await;
    w.run().await;
    assert_eq!(w.state().pending["eve"].telegram_id, 501);
    let sent = w.bot.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["chat_id"], 501);
    assert!(sent[0]["text"].as_str().unwrap().contains("Подтвердите"));
}

#[tokio::test]
async fn two_starts_with_one_code_at_once_make_one_request() {
    let w = world();
    let code = w.code("eve", false);
    let now = w.now();
    let wins: usize = std::thread::scope(|scope| {
        let tries: Vec<_> = (0..8)
            .map(|n| {
                let (engine, code) = (&w.engine, &code);
                scope.spawn(move || {
                    engine
                        .change(|s| s.request_link(code, 600 + n, "X", now))
                        .unwrap()
                        .is_ok()
                })
            })
            .collect();
        tries
            .into_iter()
            .map(|t| usize::from(t.join().unwrap()))
            .sum()
    });
    assert_eq!(wins, 1);
    assert_eq!(w.state().pending.len(), 1);
}

// ----- identity by Telegram id only (D1) -----

#[tokio::test]
async fn a_message_belongs_to_the_linked_id_whatever_its_name_or_username() {
    let w = world();
    w.link("cap", 500);
    let mut renamed = private(1, 500, "hello");
    renamed["message"]["from"]["username"] = json!("someone_else");
    renamed["message"]["from"]["first_name"] = json!("Other");
    let mut impostor = private(2, 666, "hi");
    impostor["message"]["from"]["username"] = json!("nick");
    w.feed(vec![renamed, impostor]).await;
    w.run().await;
    let letters = w.company.calls_to("/send");
    assert_eq!(letters.len(), 1);
    assert_eq!(letters[0].0, "cap");
    assert!(
        w.bot.sent().iter().any(|m| m["chat_id"] == 666),
        "the impostor is told to link"
    );
}

// ----- queue: offset, order, pause, not ready (D-1, D-2) -----

#[tokio::test]
async fn the_offset_never_moves_past_an_update_that_was_not_kept() {
    let w = world();
    w.keep.broken.store(true, Ordering::SeqCst);
    *w.bot.updates.lock().unwrap() = vec![private(10, 500, "x")];
    assert!(w.engine.poll_once(0).await.is_err());
    assert_eq!(w.state().bot.unwrap().offset, 0);
    assert!(w.state().incoming.is_empty());
    w.keep.broken.store(false, Ordering::SeqCst);
    w.feed(vec![private(10, 500, "x"), private(10, 500, "x")])
        .await;
    let state = w.state();
    assert_eq!(state.bot.unwrap().offset, 11);
    assert_eq!(state.incoming.len(), 1, "a repeated update_id is kept once");
    w.feed(vec![private(9, 500, "old")]).await;
    assert_eq!(
        w.state().incoming.len(),
        1,
        "an update below the offset is ignored"
    );
}

#[tokio::test]
async fn polling_asks_for_member_changes_and_from_the_offset() {
    let w = world();
    w.feed(vec![private(41, 500, "x")]).await;
    w.feed(vec![]).await;
    let polls = w.bot.of("getUpdates");
    assert_eq!(polls[1]["offset"], 42);
    let wanted = polls[0]["allowed_updates"].as_array().unwrap();
    for kind in ["message", "message_reaction", "my_chat_member"] {
        assert!(wanted.contains(&json!(kind)));
    }
}

#[tokio::test]
async fn messages_of_one_chat_go_in_order_and_a_failure_holds_the_later_ones() {
    let w = world();
    w.link("cap", 500);
    let mut first = true;
    w.company.respond(move |m, sub, body| {
        if sub.ends_with("/send") && first {
            first = false;
            return Ok((503, json!({})));
        }
        default_company(m, sub, body)
    });
    w.feed(vec![private(1, 500, "one"), private(2, 500, "two")])
        .await;
    w.engine.work_once().await;
    assert_eq!(
        w.company.calls_to("/send").len(),
        1,
        "the second waits for the first"
    );
    w.advance(5_000);
    w.run().await;
    let texts: Vec<_> = w
        .company
        .calls_to("/send")
        .into_iter()
        .map(|(_, b)| b.unwrap()["text"].clone())
        .collect();
    assert_eq!(texts, vec![json!("one"), json!("one"), json!("two")]);
}

#[tokio::test]
async fn a_repeated_delivery_carries_the_same_request_id() {
    let w = world();
    w.link("cap", 500);
    let mut first = true;
    w.company.respond(move |m, sub, body| {
        if sub.ends_with("/send") && first {
            first = false;
            return Err(());
        }
        default_company(m, sub, body)
    });
    w.feed(vec![private(5, 500, "hi")]).await;
    w.engine.work_once().await;
    w.advance(5_000);
    w.engine.work_once().await;
    let ids: Vec<_> = w
        .company
        .calls_to("/send")
        .into_iter()
        .map(|(_, b)| b.unwrap()["id"].clone())
        .collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], ids[1]);
    assert_eq!(ids[0], json!(request_id(BOT, 500, 5)));
    assert!(w.state().incoming.is_empty());
}

#[tokio::test]
async fn a_pause_holds_the_queue_and_nothing_is_lost() {
    let w = world();
    w.link("cap", 500);
    w.paused.store(true, Ordering::SeqCst);
    w.feed(vec![private(1, 500, "hi")]).await;
    w.run().await;
    assert!(w.company.calls_to("/send").is_empty());
    assert_eq!(w.state().incoming.len(), 1);
    w.paused.store(false, Ordering::SeqCst);
    w.run().await;
    assert_eq!(w.company.calls_to("/send").len(), 1);
}

#[tokio::test]
async fn without_the_port_the_worker_waits_and_keeps_everything() {
    let keep = Arc::new(MemKeep::default());
    let bot = Arc::new(FakeBot::default());
    let b = Arc::clone(&bot);
    let engine = Engine::new(Parts {
        keep: keep.clone(),
        bots: Arc::new(move |_: &str| Arc::new(BotRef(Arc::clone(&b))) as Arc<dyn BotApi>),
        directory: Arc::new(FakeDir::default()),
        receive: attachments(&Brought::default()),
        clock: Arc::new(|| 1),
        random: Arc::new(|| [1; 16]),
        paused: Arc::new(|| false),
    })
    .unwrap();
    keep.set_token(Some(TOKEN)).unwrap();
    engine.change(|s| s.set_bot(BOT, "hornbot")).unwrap();
    *bot.updates.lock().unwrap() = vec![private(1, 500, "hi")];
    engine.poll_once(0).await.unwrap();
    engine.work_once().await;
    assert!(!engine.ready());
    assert_eq!(engine.read(|s| s.incoming.len()).unwrap(), 1);
}

// ----- rights from the server's records (D4, R6) -----

#[tokio::test]
async fn a_letter_goes_to_the_orchestrator_as_the_person_in_their_own_scope() {
    let w = world();
    w.link("cap", 500);
    w.feed(vec![private(1, 500, "status?")]).await;
    w.run().await;
    let (who, body) = w.company.calls_to("/send").remove(0);
    let body = body.unwrap();
    assert_eq!(who, "cap");
    assert_eq!(
        body["sender"],
        json!({"kind": "person", "id": "cap", "name": "cap"})
    );
    assert_eq!(body["scope"], "direct:cap");
    assert_eq!(body["source"], "telegram");
    assert_eq!(body["binding"]["subscriptionId"], "sub-mira");
    assert!(w.company.calls.lock().unwrap()[0].2.starts_with("mira/"));
}

/// Rights come only from the answer of membership: the owner mark kept in the link gives none (K13).
#[tokio::test]
async fn without_membership_person_the_owner_link_gives_no_rights_and_no_letter() {
    let w = world();
    w.link("cap", 500);
    let link = w.state().links["cap"].clone();
    assert!(link.owner);
    for missing in [
        OperationError::UnknownOperation,
        OperationError::UnknownOwner,
    ] {
        let person = person_from(Err(missing));
        assert!(!person.as_ref().is_some_and(|p| p.active));
        assert!(!person.as_ref().is_some_and(|p| p.owner));
    }
    w.dir.no_person.store(true, Ordering::SeqCst);
    w.feed(vec![private(1, 500, "status?")]).await;
    w.run().await;
    assert!(w.company.calls_to("/send").is_empty());
}

/// Who may write to whom is what membership answers: Telegram keeps no copy of the rule (§10–§11).
#[tokio::test]
async fn membership_decides_who_may_write_to_an_agent_and_to_a_group() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.dir
        .refused
        .lock()
        .unwrap()
        .insert(("eve".to_owned(), "mira".to_owned()));
    // Who may write into a department is the history's to say: it gets the message and refuses it.
    w.company.respond(|m, sub, body| {
        if sub.ends_with("/messages") {
            return Ok((403, json!({})));
        }
        default_company(m, sub, body)
    });
    w.feed(vec![private(1, 501, "status?")]).await;
    w.feed(vec![in_group(2, -100, Some(77), 501, "hi team")])
        .await;
    w.run().await;
    assert!(w.company.calls_to("/send").is_empty());
    assert!(
        w.state().incoming.is_empty(),
        "a refusal is not tried again"
    );
    let refusals = w.bot.sent();
    assert!(refusals.iter().all(|m| m["chat_id"] == 501), "{refusals:?}");
    assert!(!refusals.is_empty());
}

/// The answers of membership as production reads them: no answer waits, a refused question is a no.
#[test]
fn the_answers_of_membership_are_read_as_yes_no_or_wait() {
    assert_eq!(allowed_from(Ok(json!({"allowed": true}))), Some(true));
    let no = json!({"allowed": false, "reason": "no_department"});
    assert_eq!(allowed_from(Ok(no)), Some(false));
    assert_eq!(allowed_from(Ok(json!({}))), Some(false));
    assert_eq!(
        allowed_from(Err(OperationError::Invalid("agent"))),
        Some(false)
    );
    assert_eq!(allowed_from(Err(OperationError::Forbidden)), Some(false));
    for silent in [
        OperationError::UnknownOwner,
        OperationError::UnknownOperation,
        OperationError::Internal,
    ] {
        assert_eq!(allowed_from(Err(silent)), None);
    }
    let reach = json!({
        "agents": [{"id": "mira", "name": "Mira"}, {"id": "ada", "name": "Ada"}],
        "groups": [{"conversation": "group:eng", "name": "Eng"}],
        "orchestrator": "mira",
    });
    assert_eq!(
        reach_from(Ok(reach)),
        Some(Reach {
            agents: vec!["mira".to_owned(), "ada".to_owned()],
            orchestrator: Some("mira".to_owned()),
        })
    );
    let nobody = Some(Reach::default());
    assert_eq!(reach_from(Err(OperationError::Invalid("person"))), nobody);
    assert_eq!(reach_from(Err(OperationError::Internal)), None);
}

/// No answer from membership is no right: the letter waits for one, it neither goes nor is refused.
#[tokio::test]
async fn a_letter_waits_while_membership_cannot_say_who_may_be_reached() {
    let w = world();
    w.link("eve", 501);
    w.dir.silent.store(true, Ordering::SeqCst);
    w.feed(vec![private(1, 501, "status?")]).await;
    w.run().await;
    assert!(w.company.calls_to("/send").is_empty());
    assert_eq!(w.state().incoming.len(), 1);
}

#[tokio::test]
async fn a_letter_waits_while_the_crew_cannot_be_read() {
    let w = world();
    w.link("eve", 501);
    w.dir.unread.store(true, Ordering::SeqCst);
    w.feed(vec![private(1, 501, "hi")]).await;
    w.engine.work_once().await;
    assert_eq!(w.state().incoming.len(), 1);
    assert!(w.bot.sent().is_empty(), "no refusal");
    w.dir.unread.store(false, Ordering::SeqCst);
    w.advance(10_000);
    w.engine.work_once().await;
    assert!(w.state().incoming.is_empty());
    assert_eq!(w.company.calls_to("mira/send").len(), 1);
}

#[test]
fn an_agent_whose_subscription_is_off_still_takes_letters() {
    let members =
        [json!({"id": "ada", "kind": "agent", "name": "Ada", "subscriptionId": "sub-ada"})];
    let off = [json!({"id": "sub-ada", "enabled": false, "profileId": "p", "machineId": "m"})];
    let agents = agents_from(&members, &off);
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].binding["subscriptionId"], "sub-ada");
}

#[tokio::test]
async fn a_member_reaches_the_orchestrator_and_agents_of_their_departments_only() {
    let w = world();
    w.link("eve", 501);
    w.engine
        .change(|s| {
            s.remember(501, 40, "ada", None, "");
            s.remember(501, 41, "bo", None, "");
        })
        .unwrap();
    let mut to_ada = private(1, 501, "to ada");
    to_ada["message"]["reply_to_message"] = json!({"message_id": 40, "from": {"id": BOT}});
    let mut to_bo = private(2, 501, "to bo");
    to_bo["message"]["reply_to_message"] = json!({"message_id": 41, "from": {"id": BOT}});
    w.feed(vec![to_ada, to_bo]).await;
    w.run().await;
    let subs: Vec<String> = w
        .company
        .calls
        .lock()
        .unwrap()
        .iter()
        .map(|c| c.2.clone())
        .filter(|s| s.ends_with("/send"))
        .collect();
    assert_eq!(
        subs,
        vec!["ada/send".to_owned()],
        "bo is in another department"
    );
    assert!(
        w.bot.sent().iter().any(|m| m["chat_id"] == 501),
        "the refusal goes privately"
    );
}

#[tokio::test]
async fn a_person_who_left_the_company_reaches_nobody() {
    let w = world();
    w.link("eve", 501);
    w.dir
        .people
        .lock()
        .unwrap()
        .insert("eve".into(), person(false, false));
    w.feed(vec![private(1, 501, "hi")]).await;
    w.run().await;
    assert!(w.company.calls_to("/send").is_empty());
}

fn answer_for(w: &World, member: &str, agent: &str, chat: i64, text: &str) {
    w.engine
        .change(|s| {
            s.outgoing.push(super::model::Outgoing {
                id: format!("a-{text}"),
                member_id: Some(member.into()),
                agent_id: Some(agent.into()),
                conversation: format!("direct:{agent}"),
                chat_id: chat,
                thread_id: None,
                text: text.into(),
                bold: 0,
                sent_parts: 0,
                attempts: 0,
                next_at: 0,
            })
        })
        .unwrap();
}

#[tokio::test]
async fn rights_are_checked_again_before_each_send() {
    let w = world();
    w.link("eve", 501);
    answer_for(&w, "eve", "ada", 501, "first answer");
    w.engine.send_ready().await;
    assert_eq!(w.bot.sent().len(), 1, "sent while eve is in eng");
    w.advance(1_000);
    answer_for(&w, "eve", "ada", 501, "secret answer");
    w.dir.departments.lock().unwrap()[0].person_ids.clear();
    w.engine.send_ready().await;
    assert_eq!(
        w.bot.sent().len(),
        1,
        "eve left eng before the second answer went out"
    );
    assert!(w.state().outgoing.is_empty());
    w.advance(1_000);
    answer_for(&w, "eve", "mira", 501, "from mira");
    w.dir
        .people
        .lock()
        .unwrap()
        .insert("eve".into(), person(false, false));
    w.engine.send_ready().await;
    assert_eq!(w.bot.sent().len(), 1, "eve left the company");
    w.dir
        .people
        .lock()
        .unwrap()
        .insert("eve".into(), person(true, false));
    w.advance(1_000);
    answer_for(&w, "eve", "mira", 777, "to another chat");
    w.engine.send_ready().await;
    assert_eq!(w.bot.sent().len(), 1, "only to the chat of the linked id");
}

#[tokio::test]
async fn an_answer_goes_back_to_the_chat_split_into_pieces_without_repeats() {
    let w = world();
    w.link("cap", 500);
    // Three parts of UTF-16, with pairs and line ends; no name of the sender inside.
    let long = "я😀 слово\n".repeat(900);
    let text = long.clone();
    w.company.respond(move |m, sub, body| {
        if sub.contains("/letters/") {
            return Ok((
                200,
                json!({"deliveryState": "completed", "responseText": text}),
            ));
        }
        default_company(m, sub, body)
    });
    w.feed(vec![private(1, 500, "write long")]).await;
    w.bot.fail("sendMessage", None, "never connected", None);
    w.run().await;
    w.advance(10_000);
    w.run().await;
    let sent = w.bot.sent();
    let pieces: Vec<&str> = sent.iter().map(|m| m["text"].as_str().unwrap()).collect();
    assert_eq!(pieces.len(), 4, "one failed try and three parts");
    assert_eq!(
        pieces[0], pieces[1],
        "the first part is retried, not the second"
    );
    assert!(pieces.iter().all(|p| p.encode_utf16().count() <= 4096));
    let bold = json!([{"type": "bold", "offset": 0, "length": 10}]);
    assert!(sent.iter().all(|m| m["entities"] == bold));
    let joined: String = pieces[1..]
        .iter()
        .map(|p| p.strip_prefix("Agent mira: ").expect("every part is named"))
        .collect();
    assert_eq!(joined, long);
    assert!(w.state().outgoing.is_empty() && w.state().awaiting.is_empty());
}

#[test]
fn split_counts_utf16_units_and_keeps_every_character() {
    assert!(split("").is_empty() && split(" \n ").is_empty());
    let emoji = "😀".repeat(4097);
    let parts = split(&emoji);
    assert_eq!(parts.len(), 3, "2048 emoji (4096 units) a piece");
    assert!(parts.iter().all(|p| p.encode_utf16().count() <= 4096));
    assert_eq!(parts.concat(), emoji);
    // An emoji right at the boundary moves whole to the next piece.
    let edge = format!("{}😀b", "a".repeat(4095));
    let parts = split(&edge);
    assert_eq!(parts, vec!["a".repeat(4095), "😀b".to_owned()]);
    // A line that ends in the second half of a piece is not cut in the middle.
    let lines = format!("{}\n{}", "x".repeat(3000), "y".repeat(3000));
    let parts = split(&lines);
    assert_eq!(
        parts,
        vec![format!("{}\n", "x".repeat(3000)), "y".repeat(3000)]
    );
    // The shared norm (app_core::relay::split, C1): the units before the line end count, so a line end
    // after exactly 2048 units cuts, and one after 2047 is in the first half and does not.
    let half = format!("{}\n{}", "x".repeat(2048), "y".repeat(3000));
    assert_eq!(
        split(&half),
        vec![format!("{}\n", "x".repeat(2048)), "y".repeat(3000)]
    );
    let early = format!("{}\n{}", "x".repeat(2047), "y".repeat(3000));
    assert_eq!(
        split(&early),
        vec![
            format!("{}\n{}", "x".repeat(2047), "y".repeat(2048)),
            "y".repeat(952)
        ]
    );
}

#[tokio::test]
async fn unlinking_stops_everything_that_waits_for_the_person() {
    let w = world();
    w.link("eve", 501);
    w.engine
        .change(|s| {
            s.outgoing.push(super::model::Outgoing {
                id: "x".into(),
                member_id: Some("eve".into()),
                agent_id: Some("mira".into()),
                conversation: "direct:mira".into(),
                chat_id: 501,
                thread_id: None,
                text: "t".into(),
                bold: 0,
                sent_parts: 0,
                attempts: 0,
                next_at: 0,
            })
        })
        .unwrap();
    w.engine.change(|s| s.unlink("eve")).unwrap();
    w.run().await;
    assert!(w.bot.sent().is_empty());
    w.feed(vec![private(1, 501, "hi")]).await;
    w.run().await;
    assert!(w.company.calls_to("/send").is_empty());
}

#[tokio::test]
async fn a_blocked_chat_closes_the_item_and_retry_after_is_kept() {
    let w = world();
    w.link("cap", 500);
    for id in ["a", "b"] {
        w.engine
            .change(|s| {
                s.outgoing.push(super::model::Outgoing {
                    id: id.into(),
                    member_id: Some("cap".into()),
                    agent_id: Some("mira".into()),
                    conversation: "direct:mira".into(),
                    chat_id: 500,
                    thread_id: None,
                    text: id.into(),
                    bold: 0,
                    sent_parts: 0,
                    attempts: 0,
                    next_at: 0,
                })
            })
            .unwrap();
    }
    w.bot
        .fail("sendMessage", Some(429), "Too Many Requests", Some(30));
    w.engine.send_ready().await;
    assert_eq!(w.state().outgoing[0].next_at, w.now() + 30_000);
    w.advance(30_000);
    w.bot.fail(
        "sendMessage",
        Some(403),
        "Forbidden: bot was blocked by the user",
        None,
    );
    w.engine.send_ready().await;
    assert_eq!(w.state().outgoing.len(), 1);
    assert_eq!(w.state().outgoing[0].id, "b");
}

#[tokio::test]
async fn only_429_5xx_and_silence_are_retried() {
    let w = world();
    w.link("cap", 500);
    for (code, retried) in [
        (Some(429), true),
        (Some(502), true),
        (None, true),
        (Some(400), false),
        (Some(403), false),
    ] {
        w.advance(60_000);
        answer_for(&w, "cap", "mira", 500, "x");
        w.bot.fail("sendMessage", code, "never connected", None);
        w.engine.send_ready().await;
        assert_eq!(!w.state().outgoing.is_empty(), retried, "{code:?}");
        w.engine.change(|s| s.outgoing.clear()).unwrap();
    }
}

// ----- groups (R1, R2, R8, B3) -----

/// A supergroup with topics the bot was added to, with the owner (Telegram id 1) linked and in it.
fn a_supergroup_of_the_owner(w: &World) {
    w.link("cap", 1);
    w.engine
        .change(|s| {
            let group = s.groups.entry("-100".into()).or_default();
            group.title = "Ship".into();
            group.added_by = Some(1);
        })
        .unwrap();
    w.bot.members.lock().unwrap().insert(1);
}

fn topics_on(w: &World) {
    w.bot.result(
        "getMe",
        json!({"id": BOT, "is_bot": true, "username": "hornbot", "has_topics_enabled": true}),
    );
}

async fn press(app: &axum::Router) -> (u16, Value) {
    call(app, Method::POST, "/repeat", None, "cap", true).await
}

#[tokio::test]
async fn one_press_makes_every_group_a_topic_and_a_second_makes_nothing() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    let app = routes(Arc::clone(&w.engine));
    assert_eq!(press(&app).await, (200, json!({"lacking": null})));
    let topics = &w.state().groups["-100"].topics;
    assert_eq!(
        topics.keys().cloned().collect::<Vec<_>>(),
        ["group:eng", "group:ops"]
    );
    press(&app).await;
    assert_eq!(
        w.bot.of("createForumTopic").len() - private_topics_made(&w),
        2
    );
}

fn private_topics_made(w: &World) -> usize {
    w.state().links.values().map(|l| l.topics.len()).sum()
}

#[tokio::test]
async fn two_presses_at_once_make_each_topic_once() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.bot.slow.store(true, Ordering::SeqCst);
    let app = routes(Arc::clone(&w.engine));
    let (a, b) = tokio::join!(press(&app), press(&app));
    assert_eq!((a.0, b.0), (200, 200));
    assert_eq!(
        w.bot.of("createForumTopic").len() - private_topics_made(&w),
        2
    );
}

#[tokio::test]
async fn a_press_says_what_the_supergroup_lacks() {
    let w = world();
    let app = routes(Arc::clone(&w.engine));
    assert_eq!(press(&app).await.1["lacking"], "not_linked");
    w.link("cap", 1);
    assert_eq!(press(&app).await.1["lacking"], "no_supergroup");
    a_supergroup_of_the_owner(&w);
    w.bot
        .result("getChat", json!({"type": "supergroup", "is_forum": false}));
    assert_eq!(press(&app).await.1["lacking"], "not_forum");
    w.bot.results.lock().unwrap().clear();
    w.bot.result("getChatMember", json!({"status": "member"}));
    assert_eq!(press(&app).await.1["lacking"], "bot_not_admin");
    w.bot.result(
        "getChatMember",
        json!({"status": "administrator", "can_manage_topics": false}),
    );
    assert_eq!(press(&app).await.1["lacking"], "no_topic_rights");
    w.bot.results.lock().unwrap().clear();
    w.engine
        .change(|s| s.groups.get_mut("-100").unwrap().added_by = Some(777))
        .unwrap();
    assert_eq!(
        press(&app).await.1["lacking"],
        "not_added_by_owner",
        "a group somebody else put the bot into gets nothing, whoever runs it"
    );
    assert!(w.bot.of("createForumTopic").is_empty());
}

#[tokio::test]
async fn a_lost_topic_answer_is_made_again_by_the_next_press() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    let app = routes(Arc::clone(&w.engine));
    w.bot.fail("createForumTopic", None, "timeout", None);
    assert_eq!(press(&app).await.1["lacking"], "telegram_unreachable");
    assert_eq!(press(&app).await.1["lacking"], json!(null));
    assert_eq!(w.state().groups["-100"].topics.len(), 2);
}

#[tokio::test]
async fn each_topic_of_the_supergroup_is_its_own_conversation() {
    let w = world();
    w.link("oz", 502);
    w.group(-100, "group:eng", &[]);
    w.group(-100, "group:ops", &[502]);
    w.feed(vec![in_group(1, -100, Some(78), 502, "to ops")])
        .await;
    w.run().await;
    assert_eq!(w.company.calls_to("groups/ops/messages").len(), 1);
    assert!(w.company.calls_to("groups/eng/messages").is_empty());
}

#[tokio::test]
async fn a_group_without_topics_keeps_no_text() {
    let w = world();
    w.engine
        .change(|s| {
            s.groups.entry("-100".into()).or_default();
        })
        .unwrap();
    w.feed(vec![in_group(1, -100, Some(77), 501, "private talk")])
        .await;
    assert!(w.state().incoming.is_empty());
}

#[tokio::test]
async fn a_department_message_goes_to_its_one_history_as_the_person() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.feed(vec![in_group(1, -100, Some(77), 501, "hi team")])
        .await;
    w.run().await;
    let posts = w.company.calls_to("groups/eng/messages");
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].0, "eve");
    let body = posts[0].1.clone().unwrap();
    assert_eq!(body["clientId"], json!(request_id(BOT, -100, 1)));
    assert_eq!(body["via"], "telegram");
    assert!(
        w.company.calls_to("/send").is_empty(),
        "no copy into a personal letter"
    );
}

#[tokio::test]
async fn another_topic_of_the_group_is_nobodys_and_a_refusal_goes_privately() {
    let w = world();
    w.link("eve", 501);
    w.link("oz", 502);
    w.group(-100, "group:eng", &[501]);
    w.company.respond(|m, sub, body| {
        if sub.ends_with("/messages") {
            return Ok((403, json!({})));
        }
        default_company(m, sub, body)
    });
    w.feed(vec![
        in_group(1, -100, Some(77), 502, "let me in"),
        in_group(2, -100, Some(5), 501, "other topic"),
    ])
    .await;
    w.run().await;
    assert_eq!(w.company.calls_to("/messages").len(), 1);
    let sent = w.bot.sent();
    assert!(sent.iter().all(|m| m["chat_id"] != -100));
    assert!(sent.iter().any(|m| m["chat_id"] == 502));
}

#[tokio::test]
async fn new_lines_of_the_conversation_go_to_the_topic_except_those_from_telegram() {
    let w = world();
    w.link("cap", 1);
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.engine
        .change(|s| {
            s.groups
                .get_mut("-100")
                .unwrap()
                .topics
                .get_mut("group:eng")
                .unwrap()
                .feed_started = false
        })
        .unwrap();
    let mut round = 0;
    w.company.respond(move |m, sub, body| {
        if sub.ends_with("/feed") {
            round += 1;
            return Ok((200, if round == 1 {
                json!({"messages": [feed_line("old", "before binding", app_core::relay::LineAuthor::Agent("ada"))], "cursor": "c1"})
            } else if round > 2 {
                json!({"messages": [], "cursor": "c3"})
            } else {
                json!({"messages": [
                    feed_line("l2", "answer", app_core::relay::LineAuthor::Agent("ada")),
                    from_telegram(feed_line("l3", "from tg", app_core::relay::LineAuthor::Person { id: "eve", name: "Eve" })),
                ], "cursor": "c3"})
            }));
        }
        default_company(m, sub, body)
    });
    w.engine.work_once().await;
    w.engine.work_once().await;
    w.engine.work_once().await;
    let sent: Vec<_> = w
        .bot
        .sent()
        .into_iter()
        .filter(|m| m["chat_id"] == -100)
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["text"], "Agent ada: answer");
    assert_eq!(sent[0]["message_thread_id"], 77);
    let feeds = w.company.calls_to("/feed");
    assert_eq!(feeds[1].1.clone().unwrap()["after"], "c1");
}

fn group_line(w: &World) {
    w.engine
        .change(|s| {
            s.outgoing.push(super::model::Outgoing {
                id: "g1".into(),
                member_id: None,
                agent_id: None,
                conversation: "group:eng".into(),
                chat_id: -100,
                thread_id: None,
                text: "Ada: plan".into(),
                bold: 3,
                sent_parts: 0,
                attempts: 0,
                next_at: 0,
            })
        })
        .unwrap();
}

#[tokio::test]
async fn everybody_in_the_common_chat_reads_it_and_nothing_is_asked_about_them() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.bot.strangers.store(3, Ordering::SeqCst);
    group_line(&w);
    w.engine.send_ready().await;
    assert_eq!(w.bot.sent().len(), 1);
    assert_eq!(
        w.bot.sent()[0]["entities"],
        json!([{"type": "bold", "offset": 0, "length": 3}])
    );
    assert!(w.bot.of("getChatMemberCount").is_empty());
}

// ----- the border: whom the bot does not know -----

#[tokio::test]
async fn a_stranger_is_answered_once_in_each_chat_and_nothing_of_theirs_goes_further() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    let mut admin = in_group(3, -100, Some(77), 501, "secret of an anonymous admin");
    admin["message"]["sender_chat"] = json!({"id": -100, "type": "supergroup"});
    w.feed(vec![
        in_group(1, -100, Some(77), 999, "secret of a stranger"),
        in_group(2, -100, Some(77), 999, "secret again"),
        admin,
        private(4, 999, "secret in private"),
    ])
    .await;
    let kept = serde_json::to_string(&w.state()).unwrap();
    assert!(!kept.contains("secret"), "{kept}");
    w.run().await;
    w.feed(vec![in_group(5, -100, Some(77), 999, "secret once more")])
        .await;
    w.run().await;
    assert!(w.company.calls_to("/messages").is_empty());
    assert!(w.company.calls_to("/send").is_empty());
    let mut told: Vec<(i64, Option<i64>)> = w
        .bot
        .sent()
        .iter()
        .map(|m| {
            (
                m["chat_id"].as_i64().unwrap(),
                m["message_thread_id"].as_i64(),
            )
        })
        .collect();
    told.sort_unstable();
    // The stranger in the group, the anonymous admin there, and the stranger in private.
    assert_eq!(told, [(-100, Some(77)), (-100, Some(77)), (999, None)]);
}

#[tokio::test]
async fn what_a_linked_person_forwards_is_theirs_and_edits_and_bots_are_nobodys() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    let mut forwarded = in_group(1, -100, Some(77), 501, "words of a stranger");
    forwarded["message"]["forward_origin"] = json!({"type": "user", "sender_user": {"id": 999}});
    let mut bot = in_group(2, -100, Some(77), 501, "from a bot");
    bot["message"]["from"]["is_bot"] = json!(true);
    let mut edited = in_group(3, -100, Some(77), 501, "edited");
    edited["edited_message"] = edited["message"].take();
    w.feed(vec![forwarded, bot, edited]).await;
    w.run().await;
    let posts = w.company.calls_to("/messages");
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].0, "eve");
    assert!(w.bot.sent().is_empty());
}

// ----- the pace of Telegram -----

#[tokio::test]
async fn a_group_gets_twenty_messages_a_minute_and_loses_none() {
    let w = world();
    w.group(-100, "group:eng", &[]);
    for n in 0..25 {
        group_line(&w);
        w.engine
            .change(|s| s.outgoing.last_mut().unwrap().id = format!("g{n}"))
            .unwrap();
    }
    w.engine.send_ready().await;
    w.engine.send_ready().await;
    assert_eq!(w.bot.sent().len(), 1, "one a second");
    for _ in 0..58 {
        w.advance(1_000);
        w.engine.send_ready().await;
    }
    assert_eq!(w.bot.sent().len(), 20);
    for _ in 0..10 {
        w.advance(1_000);
        w.engine.send_ready().await;
    }
    assert_eq!(w.bot.sent().len(), 25);
    assert!(w.state().outgoing.is_empty());
}

// ----- the move goes on by itself -----

#[tokio::test]
async fn after_the_press_adding_the_bot_to_a_group_is_enough() {
    let w = world();
    w.link("cap", 1);
    w.bot.members.lock().unwrap().insert(1);
    let app = routes(Arc::clone(&w.engine));
    assert_eq!(press(&app).await.1["lacking"], "no_supergroup");
    let added = |update_id: i64, by: i64, before: &str| {
        json!({"update_id": update_id, "my_chat_member": {
            "chat": {"id": -100, "type": "supergroup", "title": "Ship"},
            "from": {"id": by, "is_bot": false, "first_name": "Name"},
            "old_chat_member": {"status": before, "user": {"id": BOT, "is_bot": true}},
            "new_chat_member": {"status": "administrator", "user": {"id": BOT, "is_bot": true}},
        }})
    };
    // A stranger puts the bot into their group; the owner promoting it there does not make it theirs.
    w.feed(vec![added(1, 777, "left"), added(2, 1, "member")])
        .await;
    w.run().await;
    assert!(w.state().groups["-100"].topics.is_empty());
    w.feed(vec![added(3, 1, "left")]).await;
    w.run().await;
    assert_eq!(w.state().groups["-100"].topics.len(), 2);
    assert_eq!(
        w.bot.of("setMySettings"),
        [json!({"has_topics_enabled": true})]
    );
    assert!(!w.state().links["cap"].topics.is_empty());
}

#[tokio::test]
async fn what_was_said_in_the_app_goes_to_the_topic_of_the_agent_once() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.company.respond(|m, sub, body| {
        if sub == "ada/recent" {
            return Ok((200, json!([
                {"letterId": "L1", "role": "user", "text": "from the app"},
                {"letterId": "L1", "role": "assistant", "text": "answer"},
                {"letterId": "L2", "role": "user", "text": "from telegram", "source": "telegram"},
            ])));
        }
        default_company(m, sub, body)
    });
    let app = routes(Arc::clone(&w.engine));
    press(&app).await;
    let thread = w.state().links["cap"].topics["ada"];
    for _ in 0..5 {
        w.advance(10_000);
        w.run().await;
    }
    let said: Vec<Value> = w
        .bot
        .sent()
        .into_iter()
        .filter(|m| m["message_thread_id"] == thread && m["chat_id"] == 1)
        .map(|m| m["text"].clone())
        .collect();
    assert_eq!(
        said,
        [json!("cap: from the app"), json!("Agent ada: answer")]
    );
}

#[tokio::test]
async fn closing_a_group_drops_what_waits_for_it() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    group_line(&w);
    w.engine.change(|s| s.close_group("-100")).unwrap();
    w.run().await;
    assert!(w.bot.sent().is_empty());
    assert!(w.state().outgoing.is_empty());
}

#[tokio::test]
async fn another_bot_starts_clean_and_the_same_bot_keeps_its_offset() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.feed(vec![private(30, 501, "x")]).await;
    assert!(!w.engine.change(|s| s.set_bot(BOT, "hornbot")).unwrap());
    assert_eq!(w.state().bot.unwrap().offset, 31);
    assert!(w.engine.change(|s| s.set_bot(1234, "otherbot")).unwrap());
    let state = w.state();
    assert!(state.groups.is_empty() && state.incoming.is_empty());
    assert_eq!(state.bot.unwrap().offset, 0);
    assert!(state.links.contains_key("eve"), "people stay linked");
}

#[tokio::test]
async fn another_bot_forgets_the_private_topics_of_the_old_one() {
    let w = world();
    w.link("eve", 501);
    w.engine
        .change(|s| {
            let link = s.links.get_mut("eve").unwrap();
            link.topics.insert("mira".into(), 9);
            link.pending_topics.insert("ada".into(), 1);
            link.heard.insert("mira".into(), Default::default());
        })
        .unwrap();
    w.engine.change(|s| s.set_bot(1234, "otherbot")).unwrap();
    let state = w.state();
    let link = &state.links["eve"];
    assert!(link.topics.is_empty() && link.pending_topics.is_empty() && link.heard.is_empty());
}

#[tokio::test]
async fn a_conversation_has_one_place_so_an_earlier_supergroup_gets_nothing() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.group(-100, "group:eng", &[1]);
    w.group(-200, "group:eng", &[1]);
    let app = routes(Arc::clone(&w.engine));
    assert_eq!(press(&app).await.0, 200);
    let state = w.state();
    assert_eq!(state.groups["-100"].topics.len(), 2);
    assert!(state.groups["-200"].topics.is_empty());
}

#[tokio::test]
async fn a_lost_topic_of_a_department_that_is_gone_does_not_hold_the_group() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.group(-100, "group:gone", &[1]);
    w.group(-100, "group:eng", &[1]);
    w.engine
        .change(|s| {
            let g = s.groups.get_mut("-100").unwrap();
            g.topics.get_mut("group:gone").unwrap().thread_id = None;
            for (id, conversation) in [("g1", "group:gone"), ("g2", "group:eng")] {
                s.outgoing.push(super::model::Outgoing {
                    id: id.into(),
                    conversation: conversation.into(),
                    chat_id: -100,
                    text: id.into(),
                    ..Default::default()
                });
            }
        })
        .unwrap();
    let app = routes(Arc::clone(&w.engine));
    assert_eq!(press(&app).await.0, 200);
    w.run().await;
    assert!(!w.state().groups["-100"].topics.contains_key("group:gone"));
    assert!(w.bot.sent().iter().any(|m| m["text"] == "g2"));
    assert!(w.state().outgoing.is_empty());
}

#[tokio::test]
async fn a_code_sent_to_another_group_is_spent_though_the_structure_is_brought_first() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.engine.change(|s| s.moved = true).unwrap();
    let code = w.code("eve", false);
    w.feed(vec![in_group(
        1,
        -200,
        None,
        501,
        &format!("/start {code}"),
    )])
    .await;
    w.engine.work_once().await;
    assert!(w.state().codes.is_empty(), "the code is burned (R5)");
}

// ----- private topics (R1) -----

#[tokio::test]
async fn a_press_makes_the_personal_topics_of_each_linked_person_once() {
    let w = world();
    w.link("eve", 501);
    a_supergroup_of_the_owner(&w);
    topics_on(&w);
    let app = routes(Arc::clone(&w.engine));
    press(&app).await;
    assert!(w.bot.of("setMySettings").is_empty(), "the bot has topics");
    let agents: BTreeSet<String> = w.state().links["eve"].topics.keys().cloned().collect();
    assert_eq!(
        agents,
        BTreeSet::from(["mira".to_owned(), "ada".to_owned()])
    );
    assert!(!w.state().links["cap"].topics.is_empty());
    let made = w.bot.of("createForumTopic").len();
    press(&app).await;
    assert_eq!(w.bot.of("createForumTopic").len(), made);
    let thread = w.state().links["eve"].topics["ada"];
    let mut m = private(1, 501, "in ada's topic");
    m["message"]["is_topic_message"] = json!(true);
    m["message"]["message_thread_id"] = json!(thread);
    w.feed(vec![m]).await;
    w.run().await;
    assert!(
        w.company
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.2 == "ada/send")
    );
}

// ----- the API and its boundary (E3, R9) -----

fn access(id: &str, owner: bool) -> Access {
    Access {
        user: Some(Principal {
            id: id.into(),
            name: id.into(),
            email: String::new(),
            owner,
        }),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

async fn call(
    app: &axum::Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    who: &str,
    owner: bool,
) -> (u16, Value) {
    let caller = (!who.is_empty()).then(|| access(who, owner));
    send(app, method, path, body, caller).await
}

/// The same request from an outside address (a public link): `access.external`.
async fn call_outside(
    app: &axum::Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    who: &str,
    owner: bool,
) -> (u16, Value) {
    let mut outside = access(who, owner);
    outside.external = true;
    send(app, method, path, body, Some(outside)).await
}

async fn send(
    app: &axum::Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    access: Option<Access>,
) -> (u16, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(access) = access {
        request = request.extension(access);
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status().as_u16();
    assert_eq!(response.headers()["cache-control"], "no-store");
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_owner_connects_a_bot_and_the_token_is_kept_apart_and_never_shown() {
    let w = world();
    *w.keep.token.lock().unwrap() = None;
    w.engine.change(|s| s.bot = None).unwrap();
    let app = routes(Arc::clone(&w.engine));
    let put = |who: &'static str, owner: bool, token: &'static str| {
        let app = app.clone();
        async move {
            call(
                &app,
                Method::PUT,
                "/bot",
                Some(json!({"token": token})),
                who,
                owner,
            )
            .await
        }
    };
    assert_eq!(
        put("eve", false, TOKEN).await,
        (403, json!({"error": "forbidden"}))
    );
    assert_eq!(
        put("cap", true, "not a token").await,
        (400, json!({"error": "token_invalid"}))
    );
    assert!(
        w.tokens.lock().unwrap().is_empty(),
        "a malformed token never reaches Telegram"
    );
    w.bot.fail("getMe", Some(401), "Unauthorized", None);
    assert_eq!(put("cap", true, TOKEN).await.1["error"], "token_invalid");
    let (status, out) = put("cap", true, TOKEN).await;
    assert_eq!(status, 200);
    assert_eq!(
        out,
        json!({"bot": {"username": "hornbot"}, "replaced": true})
    );
    assert_eq!(w.keep.token().as_deref(), Some(TOKEN));
    assert!(!w.bot.of("deleteWebhook").is_empty());
    let saved = serde_json::to_string(&*w.keep.state.lock().unwrap()).unwrap();
    assert!(!saved.contains(TOKEN));
    let (_, view) = call(&app, Method::GET, "/", None, "cap", true).await;
    assert!(!view.to_string().contains(TOKEN));
    assert_eq!(view["admin"]["tokenStored"], true);
}

#[test]
fn the_token_is_cut_out_of_any_error_text() {
    let text =
        format!("error sending request for url (https://api.telegram.org/bot{TOKEN}/getUpdates)");
    let clean = redact(&text, TOKEN);
    assert!(!clean.contains("ABCdef"));
    assert!(clean.contains("/bot[token]/getUpdates"));
    assert_eq!(
        redact("at /bot42:secretpart_xyz/x and /bot99:other", ""),
        "at /bot[token]/x and /bot[token]"
    );
    assert!(token_shape(TOKEN));
    assert!(
        !token_shape("123:short")
            && !token_shape("abc:ABCdefGHIjklMNOpqrSTUvwxYZ")
            && !token_shape("")
    );
}

#[tokio::test]
async fn a_person_gets_a_code_with_a_deep_link_and_sees_only_their_own_link() {
    let w = world();
    w.link("oz", 502);
    let app = routes(Arc::clone(&w.engine));
    let (status, out) = call(&app, Method::POST, "/link", None, "eve", false).await;
    assert_eq!(status, 200);
    let code = out["code"].as_str().unwrap();
    assert_eq!(
        out["deepLink"],
        format!("https://t.me/hornbot?start={code}")
    );
    let (_, view) = call(&app, Method::GET, "/", None, "eve", false).await;
    assert_eq!(view["link"]["state"], "none");
    assert!(view.get("admin").is_none());
    assert!(!view.to_string().contains("502"));
    let now = w.now();
    w.engine
        .change(|s| s.request_link(code, 501, "Eve", now))
        .unwrap()
        .unwrap();
    let (_, view) = call(&app, Method::GET, "/", None, "eve", false).await;
    assert_eq!(view["link"]["state"], "pending");
    let r = call(
        &app,
        Method::POST,
        "/link/confirm",
        Some(json!({"telegramId": 501})),
        "eve",
        false,
    )
    .await;
    assert_eq!(r.0, 200);
    // The linked account is called by its Telegram name, to the person and to the owner.
    let (_, view) = call(&app, Method::GET, "/", None, "eve", false).await;
    assert_eq!(view["link"]["telegramName"], "Eve");
    let (_, view) = call(&app, Method::GET, "/", None, "cap", true).await;
    assert_eq!(view["admin"]["links"][0]["account"], "Eve");
    let r = call(&app, Method::DELETE, "/link", None, "eve", false).await;
    assert_eq!(r.1["state"], "none");
    assert!(!w.state().links.contains_key("eve"));
}

#[tokio::test]
async fn crew_and_anonymous_callers_are_refused() {
    let w = world();
    let app = routes(Arc::clone(&w.engine));
    assert_eq!(
        call(&app, Method::POST, "/link", None, "", false).await.0,
        401
    );
    assert_eq!(
        call(&app, Method::POST, "/link", None, "crew:mira", false)
            .await
            .0,
        403
    );
    assert_eq!(
        call(&app, Method::DELETE, "/links/eve", None, "eve", false)
            .await
            .0,
        403
    );
}

#[tokio::test]
async fn the_owner_revokes_a_link() {
    let w = world();
    w.link("eve", 501);
    let app = routes(Arc::clone(&w.engine));
    assert_eq!(
        call(&app, Method::DELETE, "/links/eve", None, "cap", true)
            .await
            .0,
        200
    );
    assert_eq!(
        call(&app, Method::DELETE, "/links/eve", None, "cap", true)
            .await
            .0,
        404
    );
    assert!(w.state().links.is_empty());
}

#[test]
fn the_platform_keeps_the_record_private_and_setup_local_to_the_owner() {
    use app_platform::facts::{Remote, Sub, Who};
    let facts = super::super::facts::FACTS;
    assert!(facts.private);
    for prefix in ["/bot", "/links", "/repeat"] {
        let rule = facts
            .access
            .iter()
            .find(|r| matches!(r.sub, Sub::Prefix(p) if p == prefix))
            .unwrap();
        assert_eq!(rule.policy.who, Who::Owner);
        assert_eq!(rule.policy.remote, Remote::Closed);
    }
}

#[test]
fn files_keep_the_token_in_the_private_directory_only() {
    // Both folders come from the platform's temporary space; the private one stands where the grant puts it.
    let temp = super::super::granted().temp("tgfiles").unwrap();
    let data = temp.sub_create("data", 0o700).unwrap();
    let state = app_platform::storage::Store::new(data.path().to_path_buf(), 1 << 20)
        .for_slice("shared/telegram")
        .unwrap();
    let secret = temp.sub_create("telegram", 0o700).unwrap();
    let files = super::live::Files {
        state,
        secret: Some(secret.try_clone().unwrap()),
    };
    files.set_token(Some(TOKEN)).unwrap();
    let mut s = State::default();
    s.set_bot(BOT, "hornbot");
    files.save(&s).unwrap();
    assert_eq!(files.token().as_deref(), Some(TOKEN));
    assert_eq!(files.load().unwrap().bot.unwrap().username, "hornbot");
    let state_text = data.read_to_string("state/telegram.json").unwrap();
    assert!(!state_text.contains(TOKEN));
    assert_eq!(secret.stat("secret.json").unwrap().mode & 0o777, 0o600);
}

// ----- parsing -----

#[test]
fn a_reply_names_an_agent_only_when_it_answers_the_bot() {
    let mut m = private(1, 500, "x");
    m["message"]["reply_to_message"] = json!({"message_id": 3, "from": {"id": 42}});
    let kept = parse_update(&m, BOT).unwrap();
    let super::model::KeptWhat::Message(item) = &kept.what[0] else {
        panic!()
    };
    assert_eq!(item.reply_to, None);
    m["message"]["reply_to_message"]["from"]["id"] = json!(BOT);
    let kept = parse_update(&m, BOT).unwrap();
    let super::model::KeptWhat::Message(item) = &kept.what[0] else {
        panic!()
    };
    assert_eq!(item.reply_to, Some(3));
    let other = parse_update(&json!({"update_id": 7, "edited_message": {}}), BOT).unwrap();
    assert!(other.what.is_empty(), "other updates only move the offset");
}

#[tokio::test]
async fn a_cursor_gone_from_the_history_starts_again_from_its_end() {
    let w = world();
    w.link("cap", 500);
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.engine
        .change(|s| {
            s.groups
                .get_mut("-100")
                .unwrap()
                .topics
                .get_mut("group:eng")
                .unwrap()
                .after = Some("g-0000000001".into())
        })
        .unwrap();
    let mut round = 0;
    w.company.respond(move |m, sub, body| {
        if sub.ends_with("/feed") {
            round += 1;
            return Ok(match round {
                1 => (410, json!({"code": "cursor_gone"})),
                2 => (200, json!({"messages": [{"id": "g-0000000050", "body": "old"}], "cursor": "g-0000000050"})),
                _ => (200, json!({"messages": [], "cursor": "g-0000000050"})),
            });
        }
        default_company(m, sub, body)
    });
    w.run().await;
    let feeds = w.company.calls_to("/feed");
    assert_eq!(feeds[1].1.clone().unwrap().get("after"), None);
    assert_eq!(feeds[1].1.clone().unwrap()["via"], "telegram");
    assert_eq!(
        w.state().groups["-100"].topics["group:eng"]
            .after
            .as_deref(),
        Some("g-0000000050")
    );
    assert!(
        w.bot.sent().is_empty(),
        "old lines are not replayed into the topic"
    );
}

// ----- review reproductions (fork-f89-review): each is red while its defect is there -----

/// A 400 that no retry can cure (too long, empty text, can't parse) closes its item; the chat goes on.
#[tokio::test]
async fn review_a_permanent_bad_request_does_not_hold_the_chat_forever() {
    let w = world();
    w.link("cap", 500);
    answer_for(&w, "cap", "mira", 500, "first");
    answer_for(&w, "cap", "mira", 500, "second");
    w.bot.fail(
        "sendMessage",
        Some(400),
        "Bad Request: message is too long",
        None,
    );
    w.engine.send_ready().await;
    w.advance(1_000);
    w.engine.send_ready().await;
    let texts: Vec<String> = w
        .bot
        .sent()
        .iter()
        .filter_map(|p| p["text"].as_str().map(str::to_owned))
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("second")),
        "the next answer is not held behind a hopeless one: {texts:?}"
    );
    assert!(
        w.state().outgoing.iter().all(|o| o.id != "a-first"),
        "the hopeless item is closed"
    );
}

/// Anyone can write to a bot: an unlinked sender hears «not linked» once, not on every message.
#[tokio::test]
async fn review_an_unlinked_sender_is_answered_once_not_per_message() {
    let w = world();
    w.feed((1..=20).map(|i| private(i, 777, "hi")).collect())
        .await;
    w.run().await;
    let to_stranger = w.bot.sent().iter().filter(|p| p["chat_id"] == 777).count();
    assert!(to_stranger <= 1, "{to_stranger} notices to one stranger");
    assert!(w.state().outgoing.len() <= 1);
}

#[tokio::test]
async fn a_group_message_to_a_department_that_is_gone_is_refused_not_kept() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    let mut silent = true;
    w.company.respond(move |m, sub, body| {
        if sub.ends_with("/messages") {
            if std::mem::take(&mut silent) {
                return Err(());
            }
            return Ok((404, json!({"code": "not_found"})));
        }
        default_company(m, sub, body)
    });
    w.feed(vec![in_group(1, -100, Some(77), 501, "hello")])
        .await;
    w.engine.work_once().await;
    assert_eq!(w.state().incoming.len(), 1, "no answer keeps it");
    w.advance(10_000);
    w.engine.work_once().await;
    assert!(w.state().incoming.is_empty());
    assert!(
        w.bot.sent().iter().any(|m| m["chat_id"] == 501),
        "the sender is told"
    );
}

#[tokio::test]
async fn an_answer_nobody_may_receive_is_not_waited_for() {
    let w = world();
    w.link("eve", 501);
    for (n, member) in ["eve", "ghost"].iter().enumerate() {
        w.engine
            .change(|s| {
                s.awaiting.push(super::model::Awaiting {
                    request_id: format!("tg-{n}"),
                    agent_id: "mira".into(),
                    member_id: (*member).into(),
                    conversation: "direct:mira".into(),
                    chat_id: 501,
                    thread_id: None,
                })
            })
            .unwrap();
    }
    w.engine.work_once().await;
    assert_eq!(
        w.state().awaiting.len(),
        1,
        "the one without a link is gone"
    );
    w.dir.people.lock().unwrap().remove("eve");
    w.engine.work_once().await;
    assert_eq!(
        w.state().awaiting.len(),
        1,
        "no answer from the people directory only waits"
    );
    w.dir
        .people
        .lock()
        .unwrap()
        .insert("eve".into(), person(false, false));
    w.engine.work_once().await;
    assert!(
        w.state().awaiting.is_empty(),
        "a person who left gets nothing"
    );
    assert_eq!(w.company.calls_to("/letters/").len(), 1);
}

#[tokio::test]
async fn a_private_topic_with_no_answer_is_made_again() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    topics_on(&w);
    let app = routes(Arc::clone(&w.engine));
    press(&app).await;
    w.engine
        .change(|s| s.links.get_mut("cap").unwrap().topics.clear())
        .unwrap();
    w.bot.fail("createForumTopic", None, "timeout", None);
    assert_eq!(press(&app).await.1["lacking"], "telegram_unreachable");
    assert_eq!(
        w.state().links["cap"].pending_topics.len(),
        1,
        "the unknown outcome is remembered"
    );
    press(&app).await;
    assert!(!w.state().links["cap"].topics.is_empty());
    assert!(w.state().links["cap"].pending_topics.is_empty());
}
// ----- review reproductions, round 2 (fork-f89-review, over 5941c61): each is red while its defect is there -----

/// «Exactly once, including a pause»: a linked person who writes a lot during a pause loses nothing.
#[tokio::test]
async fn review_a_linked_person_loses_no_message_written_during_a_pause() {
    let w = world();
    w.link("cap", 500);
    w.paused.store(true, Ordering::SeqCst);
    w.feed(
        (1..=25)
            .map(|i| private(i, 500, &format!("m{i}")))
            .collect(),
    )
    .await;
    w.paused.store(false, Ordering::SeqCst);
    for _ in 0..10 {
        w.run().await;
    }
    assert_eq!(w.company.calls_to("/send").len(), 25);
}

/// A held group (a stranger joined) must not crowd out personal answers: they never share one bound.
#[tokio::test]
async fn review_held_group_lines_do_not_crowd_out_a_personal_answer() {
    let w = world();
    w.link("cap", 500);
    let later = w.now() + 3_600_000;
    w.engine
        .change(|s| {
            // Ten times what one group may hold before its history stops being read.
            for i in 0..super::model::MAX_GROUP_HELD * 10 {
                s.outgoing.push(super::model::Outgoing {
                    id: format!("g-{i}"),
                    member_id: None,
                    agent_id: None,
                    conversation: "group:eng".into(),
                    chat_id: -100,
                    thread_id: None,
                    text: "line".into(),
                    bold: 0,
                    sent_parts: 0,
                    attempts: 0,
                    next_at: later,
                });
            }
            s.awaiting.push(super::model::Awaiting {
                request_id: "r1".into(),
                agent_id: "mira".into(),
                member_id: "cap".into(),
                conversation: "direct:mira".into(),
                chat_id: 500,
                thread_id: None,
            });
        })
        .unwrap();
    w.company.respond(|_, sub, _| {
        Ok(if sub.contains("/letters/") {
            (
                200,
                json!({"deliveryState": "completed", "responseText": "your answer"}),
            )
        } else {
            (404, json!({}))
        })
    });
    w.engine.work_once().await;
    let delivered = w.bot.sent().iter().any(|p| {
        p["chat_id"] == 500
            && p["text"]
                .as_str()
                .is_some_and(|t| t.contains("your answer"))
    });
    let kept = w.state().outgoing.iter().any(|o| o.id == "a-r1")
        || w.state().awaiting.iter().any(|a| a.request_id == "r1");
    assert!(
        delivered || kept,
        "the personal answer is sent or still kept"
    );
}

/// Through a public link a participant links and unlinks their own Telegram. The owner takes a new link only at
/// the local address, and sees and drops it from outside. The bot, the links of others and repeating stay local,
/// and the owner's part of the overview is not given.
#[tokio::test]
async fn through_a_public_link_a_participant_links_and_nothing_of_the_owners_is_given() {
    let w = world();
    w.link("oz", 502);
    let app = routes(Arc::clone(&w.engine));
    let ask = |code: &str, tg: i64| {
        let now = w.now();
        w.engine
            .change(|s| s.request_link(code, tg, "Tg", now))
            .unwrap()
            .unwrap();
    };
    let (status, issued) = call_outside(&app, Method::POST, "/link", None, "eve", false).await;
    assert_eq!(status, 200, "{issued}");
    ask(issued["code"].as_str().unwrap(), 501);
    let confirm = Some(json!({ "telegramId": 501 }));
    let (status, _) =
        call_outside(&app, Method::POST, "/link/confirm", confirm, "eve", false).await;
    assert_eq!(status, 200);

    // The owner: a code and its confirmation at home only.
    let (status, issued) = call(&app, Method::POST, "/link", None, "cap", true).await;
    assert_eq!(status, 200, "{issued}");
    ask(issued["code"].as_str().unwrap(), 900);
    let confirm = Some(json!({ "telegramId": 900 }));
    let before = w.state();
    for (path, body) in [("/link", None), ("/link/confirm", confirm.clone())] {
        let (status, answer) = call_outside(&app, Method::POST, path, body, "cap", true).await;
        assert_eq!(
            (status, answer["error"].as_str()),
            (403, Some("forbidden")),
            "{path}"
        );
    }
    assert_eq!(w.state(), before);
    let (status, _) = call(&app, Method::POST, "/link/confirm", confirm, "cap", true).await;
    assert_eq!(status, 200);

    for (who, owner) in [("eve", false), ("cap", true)] {
        let (status, view) = call_outside(&app, Method::GET, "/", None, who, owner).await;
        assert_eq!(
            (status, view["link"]["state"].as_str()),
            (200, Some("linked"))
        );
        assert!(view.get("admin").is_none(), "{who}: {view}");
        let (status, _) = call_outside(&app, Method::DELETE, "/link", None, who, owner).await;
        assert_eq!(status, 200, "{who}");
        assert!(!w.state().links.contains_key(who));
    }
    let before = w.state();
    let requests = [
        (Method::POST, "/repeat", None),
        (Method::PUT, "/bot", Some(json!({"token": TOKEN}))),
        (Method::DELETE, "/bot", None),
        (Method::DELETE, "/links/oz", None),
    ];
    for (method, path, body) in requests {
        for (who, owner) in [("eve", false), ("cap", true)] {
            let (status, answer) =
                call_outside(&app, method.clone(), path, body.clone(), who, owner).await;
            assert_eq!(
                (status, answer["error"].as_str()),
                (403, Some("forbidden")),
                "{method} {path} as {who}"
            );
        }
    }
    assert_eq!(w.state(), before);
    assert!(w.bot.calls.lock().unwrap().is_empty());
}

// ----- one line of the company, one message in Telegram (the captain's acceptance of relay) -----

const ONCE: &str = "the one line";

/// A line of the group feed, its author written as the Centre of communication writes it.
fn feed_line(id: &str, body: &str, author: app_core::relay::LineAuthor) -> Value {
    let mut line = json!({ "id": id, "body": body });
    for (key, value) in author.fields() {
        line[key] = json!(value);
    }
    line
}

fn from_telegram(mut line: Value) -> Value {
    line["via"] = json!("telegram");
    line
}

/// A bound group whose history gives the same line on every reading, as a repeated portion would.
fn once_world() -> World {
    let w = world();
    w.link("cap", 500);
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.company.respond(|m, sub, body| {
        if sub.ends_with("/feed") {
            let line = feed_line(
                "g-0000000007",
                ONCE,
                app_core::relay::LineAuthor::Agent("ada"),
            );
            return Ok((200, json!({"messages": [line], "cursor": "g-0000000007"})));
        }
        default_company(m, sub, body)
    });
    w
}

fn sends_of_once(w: &World) -> usize {
    let sent = w.bot.sent();
    let of_line = |p: &&Value| p["text"].as_str().is_some_and(|t| t.contains(ONCE));
    sent.iter().filter(of_line).count()
}

#[tokio::test]
async fn a_repeated_portion_of_the_history_sends_its_line_once() {
    let w = once_world();
    for _ in 0..4 {
        w.engine.work_once().await;
        w.advance(120_000);
    }
    assert_eq!(sends_of_once(&w), 1);
    assert!(w.state().outgoing.is_empty());
}

#[tokio::test]
async fn after_a_restart_a_line_already_sent_is_not_sent_again() {
    let w = once_world();
    w.engine.work_once().await;
    assert_eq!(sends_of_once(&w), 1);
    let engine = w.restarted();
    for _ in 0..3 {
        engine.work_once().await;
        w.advance(120_000);
    }
    assert_eq!(sends_of_once(&w), 1);
}

#[tokio::test]
async fn a_send_refused_by_telegram_is_not_sent_and_is_tried_again_once() {
    let w = once_world();
    w.bot
        .fail("sendMessage", Some(500), "Internal Server Error", None);
    w.engine.work_once().await;
    assert_eq!(sends_of_once(&w), 1, "the refused try");
    assert_eq!(w.state().outgoing.len(), 1, "kept for the next try");
    for _ in 0..4 {
        w.advance(120_000);
        w.engine.work_once().await;
    }
    assert_eq!(sends_of_once(&w), 2, "one refused try and one message");
    assert!(w.state().outgoing.is_empty());
}

#[tokio::test]
async fn a_send_whose_success_could_not_be_kept_is_never_sent_again() {
    let w = once_world();
    let keep = Arc::clone(&w.keep);
    *w.bot.after_send.lock().unwrap() = Some(Box::new(move || {
        keep.broken.store(true, Ordering::SeqCst);
    }));
    w.engine.work_once().await;
    assert_eq!(sends_of_once(&w), 1);
    *w.bot.after_send.lock().unwrap() = None;
    w.keep.broken.store(false, Ordering::SeqCst);
    for _ in 0..3 {
        w.advance(120_000);
        w.engine.work_once().await;
    }
    let again = w.restarted();
    for _ in 0..3 {
        w.advance(120_000);
        again.work_once().await;
    }
    assert_eq!(sends_of_once(&w), 1, "never a second message");
}

#[tokio::test]
async fn a_send_without_an_answer_is_never_repeated_and_one_never_connected_is() {
    for (how, sends) in [("lost", 1), ("never connected", 2)] {
        let w = world();
        w.link("eve", 501);
        answer_for(&w, "eve", "mira", 501, "Done.");
        w.bot.fail("sendMessage", None, how, None);
        w.run().await;
        w.advance(120_000);
        w.run().await;
        assert_eq!(w.bot.sent().len(), sends, "{how}");
    }
}

/// The linking records as the file of today's code holds them: read, and written back byte for byte.
#[test]
fn the_kept_file_is_read_and_written_byte_for_byte() {
    let kept = concat!(
        r#"{"bot":{"id":1,"username":"b","offset":2},"moved":true,"#,
        r#""codes":[{"digest":"ab12","memberId":"eve","name":"Eve","owner":false,"expiresAt":5}],"#,
        r#""pending":{"oz":{"telegramId":502,"telegramName":"oz","owner":false,"name":"Oz","expiresAt":6}},"#,
        r#""links":{"cap":{"telegramId":1,"name":"Cap","owner":true,"linkedAt":7,"topics":{"mira":4},"#,
        r#""pendingTopics":{},"heard":{"mira":["a"]}}},"#,
        r#""groups":{},"incoming":[],"awaiting":[],"outgoing":[],"replies":[],"#,
        r#""badStarts":{"900":[8]},"noticed":{"900":9},"overflow":[],"inflight":{},"carried":{}}"#,
    );
    let state: super::model::State = serde_json::from_str(kept).unwrap();
    assert_eq!(serde_json::to_string(&state).unwrap(), kept);
}

#[tokio::test]
async fn the_request_shows_the_username_when_the_account_has_one() {
    let w = world();
    let code = w.code("eve", false);
    let mut update = private(1, 501, &format!("/start {code}"));
    update["message"]["from"]["username"] = json!("eve_at");
    w.feed(vec![update]).await;
    w.run().await;
    let app = routes(Arc::clone(&w.engine));
    let (_, view) = call(&app, Method::GET, "/", None, "eve", false).await;
    assert_eq!(view["link"]["telegramUsername"], "eve_at");
}

// ----- anything that comes in reaches the agent (F89) -----

/// A private message that holds `content` instead of words.
fn holding(update_id: i64, from: i64, content: Value) -> Value {
    let mut update = private(update_id, from, "");
    let message = update["message"].as_object_mut().unwrap();
    message.remove("text");
    message.extend(content.as_object().unwrap().clone());
    update
}

fn photo() -> Value {
    json!({"caption": "look", "photo": [
        {"file_id": "small", "file_unique_id": "s", "width": 9, "height": 9},
        {"file_id": "large", "file_unique_id": "l", "width": 90, "height": 90},
    ]})
}

fn letters(w: &World) -> Vec<String> {
    w.company
        .calls_to("/send")
        .into_iter()
        .map(|(_, body)| body.unwrap()["text"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_members_photo_arrives_with_its_caption_content_and_metadata() {
    let w = world();
    w.link("eve", 501);
    w.feed(vec![holding(1, 501, photo())]).await;
    w.run().await;
    let brought = w.brought.lock().unwrap().clone();
    assert_eq!(brought.len(), 1, "one photo in two sizes is one file");
    assert_eq!(brought[0].0, "eve");
    assert_eq!(brought[0].1["thread"], "direct:mira");
    assert_eq!(brought[0].1["name"], "file_7.jpg");
    assert_eq!(w.bot.of("getFile"), [json!({"file_id": "large"})]);
    let text = letters(&w).remove(0);
    let parts: Vec<&str> = text.split("\n\n").collect();
    assert_eq!(parts[0], "look");
    assert!(parts[1].starts_with(r#"[Telegram] {"photo":["#), "{text}");
    assert!(
        !text.contains("file_id") && !text.contains("large"),
        "{text}"
    );
    let id = format!("{:032x}", 1);
    assert_eq!(
        parts[2],
        format!("[[hh-file:{id}:3:image/jpeg:file_7.jpg]]")
    );
}

#[tokio::test]
async fn a_kind_nobody_named_arrives_without_words_and_plain_words_arrive_as_they_were() {
    let w = world();
    w.link("cap", 500);
    w.feed(vec![
        holding(1, 500, json!({"hologram": {"depth": 3}})),
        private(2, 500, "plain words"),
    ])
    .await;
    w.run().await;
    assert_eq!(
        letters(&w),
        [r#"[Telegram] {"hologram":{"depth":3}}"#, "plain words"]
    );
}

#[tokio::test]
async fn a_line_about_the_group_itself_costs_no_turn_and_fetches_no_file() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    let lines = [
        json!({"new_chat_members": [{"id": 502, "first_name": "Oz"}]}),
        json!({"left_chat_member": {"id": 502, "first_name": "Oz"}}),
        json!({"pinned_message": {"message_id": 3, "caption": "look", "photo": photo()["photo"]}}),
        json!({"new_chat_title": "Crew"}),
        json!({"new_chat_photo": photo()["photo"]}),
        json!({"migrate_to_chat_id": -200}),
    ];
    let mut updates: Vec<Value> = (1..).zip(lines).map(|(n, l)| holding(n, 501, l)).collect();
    updates.push(holding(9, 501, photo()));
    for update in &mut updates {
        let message = &mut update["message"];
        message["chat"] = json!({"id": -100, "type": "supergroup", "title": "Crew"});
        message["is_topic_message"] = json!(true);
        message["message_thread_id"] = json!(77);
    }
    w.feed(updates).await;
    w.run().await;
    let posts = w.company.calls_to("groups/eng/messages");
    assert_eq!(posts.len(), 1, "the photo alone: {posts:?}");
    assert_eq!(w.bot.of("getFile"), [json!({"file_id": "large"})]);
}

#[tokio::test]
async fn a_reaction_goes_to_the_agent_and_the_topic_of_its_message() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.engine
        .change(|s| {
            s.remember(501, 40, "ada", None, "the plan");
            s.remember(-100, 41, "", Some(77), "in the topic");
        })
        .unwrap();
    let reaction = |update_id: i64, chat: i64, kind: &str, message: i64| {
        json!({"update_id": update_id, "message_reaction": {
            "chat": {"id": chat, "type": kind}, "message_id": message,
            "user": {"id": 501, "first_name": "Name"}, "old_reaction": [],
            "new_reaction": [{"type": "emoji", "emoji": "+"}],
        }})
    };
    w.feed(vec![
        reaction(1, 501, "private", 40),
        reaction(2, -100, "supergroup", 41),
    ])
    .await;
    w.run().await;
    let (_, sub, body) = {
        let calls = w.company.calls.lock().unwrap();
        let sent = calls.iter().find(|c| c.2.ends_with("/send")).unwrap();
        (sent.0.clone(), sent.2.clone(), sent.3.clone().unwrap())
    };
    assert_eq!(sub, "ada/send");
    assert!(
        body["text"]
            .as_str()
            .unwrap()
            .contains(r#""message":"the plan""#)
    );
    let posts = w.company.calls_to("groups/eng/messages");
    let text = posts[0].1.clone().unwrap();
    assert!(text["text"].as_str().unwrap().contains("in the topic"));
}

#[tokio::test]
async fn a_file_telegram_will_not_give_leaves_with_the_reason() {
    let w = world();
    w.link("cap", 500);
    w.bot
        .fail("getFile", Some(400), "Bad Request: file is too big", None);
    let video = json!({"video": {"file_id": "v", "file_unique_id": "v", "file_size": 30_000_000}});
    w.feed(vec![holding(1, 500, video)]).await;
    w.run().await;
    let text = letters(&w).remove(0);
    assert!(
        text.contains(r#""content":"not received: Bad Request: file is too big""#),
        "{text}"
    );
    assert!(w.brought.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_letter_tried_again_stores_its_file_once() {
    let w = world();
    w.link("cap", 500);
    let mut refused = true;
    w.company.respond(move |m, sub, body| {
        if sub.ends_with("/send") && std::mem::take(&mut refused) {
            return Ok((503, json!({})));
        }
        default_company(m, sub, body)
    });
    w.feed(vec![holding(1, 500, photo())]).await;
    w.run().await;
    w.advance(600_000);
    w.run().await;
    let sent = letters(&w);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], sent[1]);
    assert_eq!(w.brought.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn nothing_of_a_strangers_message_is_kept() {
    let w = world();
    let content = json!({"caption": "secret", "document": {"file_id": "secret-id", "file_name": "secret.txt"}});
    w.feed(vec![holding(1, 999, content)]).await;
    let kept = serde_json::to_string(&w.state()).unwrap();
    assert!(!kept.contains("secret"), "{kept}");
    w.run().await;
    assert!(w.bot.of("getFile").is_empty() && w.brought.lock().unwrap().is_empty());
}

#[test]
fn a_message_and_a_route_kept_before_are_read() {
    let kept = r#"{"incoming":[{"updateId":1,"chatId":2,"private":true,"fromId":2,"fromName":"n","text":"hi"}],
        "replies":[{"chatId":2,"messageId":3,"agentId":"ada"}]}"#;
    let state: State = serde_json::from_str(kept).unwrap();
    assert!(state.incoming[0].files.is_empty() && state.incoming[0].rest.is_null());
    assert_eq!(state.reply_agent(2, 3), Some("ada"));
}

#[test]
fn the_lines_of_a_group_push_out_no_line_of_a_direct_chat() {
    let mut state = State::default();
    state.remember(501, 1, "ada", None, "answer");
    for id in 0..600 {
        state.remember(-100, id, "", None, "noise");
    }
    assert_eq!(state.reply_agent(501, 1), Some("ada"));
    let of_group = state.replies.iter().filter(|r| r.chat_id == -100);
    assert_eq!(of_group.clone().count(), 500);
    assert_eq!(of_group.map(|r| r.message_id).min(), Some(100));
}
