//! Tests of shared/telegram against a stand-in Bot API, a stand-in company and an in-memory store.
//! Nothing here reaches the network, Telegram or a real token.

use super::bot::{BotApi, BotError, Reply, redact, token_shape};
use super::engine::{Agent, Company, Directory, Engine, Fut, Keep, Parts, Reach, parse_update};
use super::model::{Nick, Person, State, nick_of, request_id};
use super::routes;
use app_core::access::{Access, Principal};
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
    /// The disk of the state is full, the private folder still takes the token.
    full: AtomicBool,
}

impl Keep for MemKeep {
    fn load(&self) -> Result<State, ()> {
        Ok(self.state.lock().unwrap().clone())
    }
    fn save(&self, state: &State) -> Result<(), ()> {
        if self.broken.load(Ordering::SeqCst) || self.full.load(Ordering::SeqCst) {
            return Err(());
        }
        *self.state.lock().unwrap() = state.clone();
        Ok(())
    }
    fn token(&self) -> Option<String> {
        self.token.lock().unwrap().clone()
    }
    fn set_token(&self, token: Option<&str>) -> Result<(), ()> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(());
        }
        *self.token.lock().unwrap() = token.map(str::to_owned);
        Ok(())
    }
}

/// A method, and what happens during its call.
type Meanwhile = (&'static str, Box<dyn FnOnce() + Send>);

#[derive(Default)]
struct FakeBot {
    calls: Mutex<Vec<(String, Value)>>,
    updates: Mutex<Vec<Value>>,
    /// Telegram ids present in every group.
    members: Mutex<BTreeSet<i64>>,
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
    /// Runs once, while the first call of this method is still on its way back.
    meanwhile: Mutex<Option<Meanwhile>>,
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
    fn meanwhile(&self, method: &'static str, f: impl FnOnce() + Send + 'static) {
        *self.meanwhile.lock().unwrap() = Some((method, Box::new(f)));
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
            // Telegram reports a setting once the bot has turned it on.
            "getMe" => json!({"id": BOT, "is_bot": true, "username": "hornbot",
                "has_topics_enabled": !self.of("setMySettings").is_empty()}),
            "deleteWebhook" => json!(true),
            "getUpdates" => json!(std::mem::take(&mut *self.updates.lock().unwrap())),
            "sendMessage" | "sendPhoto" | "sendDocument" => {
                json!({"message_id": next})
            }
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
            "createForumTopic" => json!({"message_thread_id": next}),
            "getFile" => json!({"file_path": "photos/file_7.jpg"}),
            _ => json!(true),
        })
    }
}

struct BotRef(Arc<FakeBot>);
impl BotApi for BotRef {
    fn upload<'a>(
        &'a self,
        method: &'static str,
        field: &'static str,
        mut params: Value,
        name: &'a str,
        _bytes: &'a [u8],
    ) -> Reply<'a> {
        params[field] = json!(name);
        self.call(method, params)
    }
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
            let due = self.0.meanwhile.lock().unwrap().take_if(|m| m.0 == method);
            if let Some((_, f)) = due {
                f();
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
    /// Membership of this build offers no `person`: that is no answer.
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
    fn account(&self, member_id: &str) -> Option<Option<(String, bool)>> {
        if self.no_person.load(Ordering::SeqCst) {
            return None;
        }
        let people = self.people.lock().unwrap();
        let found = people.get(member_id).filter(|p| p.active);
        Some(found.map(|p| (member_id.to_owned(), p.owner)))
    }
    fn may_reach(&self, member_id: &str, agent_id: &str) -> Option<bool> {
        if self.silent.load(Ordering::SeqCst) {
            return None;
        }
        let person = self.person(member_id)?;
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
    fn reachable(&self, member_id: &str) -> Option<Reach> {
        if self.silent.load(Ordering::SeqCst) {
            return None;
        }
        let mut agents = Vec::new();
        let crew = self.agents.lock().unwrap().clone();
        for agent in crew {
            if self.may_reach(member_id, &agent.id)? {
                agents.push((agent.id, agent.name));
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

/// message-media as it answers `carry`: the id's first character says what the file is.
fn files() -> app_platform::ports::incoming::Carry {
    Arc::new(|input: Value| {
        let (name, mime, data) = match &input["id"].as_str().unwrap_or_default()[..1] {
            "1" => ("cat.png", "image/png", Some("AQID")),
            "2" => ("plan.md", "text/markdown", Some("AQID")),
            "4" => return Ok(json!({"outcome": "refused", "reason": "media_not_found"})),
            "5" => return Err(app_platform::operations::OperationError::Invalid("thread")),
            _ => ("film.mp4", "video/mp4", None),
        };
        Ok(json!({"outcome": "carried", "name": name, "type": mime, "size": 3, "data": data}))
    })
}

fn file_line(n: u8) -> String {
    format!("[[hh-file:{}:3:x:y]]", n.to_string().repeat(32))
}

/// An answer of mira with these words and files waits to go to the captain's chat.
fn answer_with_files(w: &World, words: &str, files: &[u8]) {
    let lines: Vec<String> = files.iter().map(|n| file_line(*n)).collect();
    let said = format!("{words}\n{}", lines.join("\n"));
    let responded = json!({"deliveryState": "completed", "responseText": said});
    w.company.respond(move |m, sub, body| {
        if sub.contains("/letters/") {
            return Ok((200, responded.clone()));
        }
        default_company(m, sub, body)
    });
}

fn files_sent(w: &World) -> Vec<(String, Value)> {
    let calls = w.bot.calls.lock().unwrap();
    let sends = calls.iter().filter(|(m, _)| m.starts_with("send"));
    sends.cloned().collect()
}

#[tokio::test]
async fn a_line_with_files_goes_as_its_words_and_then_the_files() {
    let w = world();
    w.link("cap", 500);
    answer_with_files(&w, "Look", &[1, 2]);
    w.feed(vec![private(1, 500, "show")]).await;
    w.run().await;
    let sent = files_sent(&w);
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert_eq!(sent[0].1["text"], "Agent mira\nLook");
    assert_eq!(sent[1].0, "sendPhoto");
    assert_eq!(sent[1].1["photo"], "cat.png");
    assert_eq!(sent[1].1["caption"], "Agent mira");
    assert_eq!(sent[2].0, "sendDocument");
    assert_eq!(sent[2].1["document"], "plan.md");
    assert!(w.state().outgoing.is_empty());
}

#[tokio::test]
async fn a_file_said_in_the_app_goes_into_the_topic_as_a_file() {
    let w = world();
    w.link("cap", 500);
    w.engine
        .change(|s| {
            let link = s.links.get_mut("cap").unwrap();
            link.topics.insert("mira".into(), 5);
        })
        .unwrap();
    let turns = json!([{"letterId": "L1", "role": "assistant", "text": file_line(1)}]);
    w.company.respond(move |m, sub, body| {
        if sub == "mira/recent" {
            return Ok((200, turns.clone()));
        }
        default_company(m, sub, body)
    });
    w.run().await;
    let sent = files_sent(&w);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "sendPhoto");
    assert_eq!(sent[0].1["caption"], "Agent mira");
}

#[tokio::test]
async fn a_file_that_cannot_be_asked_for_is_told_after_the_words() {
    let w = world();
    w.link("cap", 500);
    answer_with_files(&w, "Look", &[5]);
    w.feed(vec![private(1, 500, "show")]).await;
    w.run().await;
    let sent = files_sent(&w);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(
        sent[1].1["text"].as_str().unwrap().contains('⚠'),
        "{sent:?}"
    );
    assert!(w.state().outgoing.is_empty(), "{:?}", w.state().outgoing);
}

#[tokio::test]
async fn a_file_too_large_goes_by_its_name_and_a_refused_one_is_told() {
    let w = world();
    w.link("cap", 500);
    answer_with_files(&w, "", &[3]);
    w.feed(vec![private(1, 500, "show")]).await;
    w.run().await;
    let sent = files_sent(&w);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].1["text"], "Agent mira\nfilm.mp4");
    answer_with_files(&w, "Look", &[4]);
    w.feed(vec![private(2, 500, "again")]).await;
    w.run().await;
    let sent = files_sent(&w);
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert_eq!(sent[1].1["text"], "Agent mira\nLook");
    assert!(
        sent[2].1["text"]
            .as_str()
            .unwrap()
            .starts_with("Agent mira\n⚠")
    );
    assert!(w.state().outgoing.is_empty());
}

#[tokio::test]
async fn a_restart_between_two_files_sends_the_second_only() {
    let w = world();
    w.link("cap", 500);
    answer_with_files(&w, "", &[1, 2]);
    w.feed(vec![private(1, 500, "show")]).await;
    w.engine.work_once().await;
    assert_eq!(files_sent(&w).len(), 1);
    w.advance(1_000);
    let again = w.restarted();
    again.work_once().await;
    again.work_once().await;
    let sent = files_sent(&w);
    let methods: Vec<&str> = sent.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(methods, ["sendPhoto", "sendDocument"]);
}

#[tokio::test]
async fn a_file_whose_answer_was_lost_is_not_sent_again_and_a_refused_photo_goes_as_a_document() {
    let w = world();
    w.link("cap", 500);
    answer_with_files(&w, "", &[1]);
    w.bot.fail("sendPhoto", None, "connection reset", None);
    w.feed(vec![private(1, 500, "show")]).await;
    w.run().await;
    w.advance(100_000);
    w.run().await;
    assert_eq!(files_sent(&w).len(), 1);
    assert!(w.state().outgoing.is_empty());
    w.bot
        .fail("sendPhoto", Some(400), "PHOTO_INVALID_DIMENSIONS", None);
    w.feed(vec![private(2, 500, "again")]).await;
    w.company.respond(|m, sub, body| {
        if sub.contains("/letters/") {
            let said = file_line(1);
            return Ok((
                200,
                json!({"deliveryState": "completed", "responseText": said}),
            ));
        }
        default_company(m, sub, body)
    });
    w.run().await;
    let sent = files_sent(&w);
    let methods: Vec<&str> = sent.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(
        methods,
        ["sendPhoto", "sendPhoto", "sendDocument"],
        "{sent:?}"
    );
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
        role: String::new(),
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
        carry: files(),
        clock: Arc::new(move || c.load(Ordering::SeqCst)),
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
            carry: files(),
            clock: Arc::new(move || clock.load(Ordering::SeqCst)),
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
    /// Writes `member`'s card: their nick in Telegram.
    fn nick(&self, member: &str, nick: &str) {
        let owner = self
            .dir
            .people
            .lock()
            .unwrap()
            .get(member)
            .is_some_and(|p| p.owner);
        let nick = Nick {
            nick: nick.into(),
            name: member.into(),
            owner,
        };
        self.engine.change(|s| s.set_nick(member, nick)).unwrap();
    }
    /// Links `member` to Telegram id `tg`: the nick in their card, then the first word under it.
    fn link(&self, member: &str, tg: i64) {
        self.nick(member, &format!("n_{member}"));
        let now = self.now();
        // Linking the same person again changes nothing.
        self.engine
            .change(|s| s.bind(&format!("n_{member}"), tg, now))
            .unwrap();
        assert_eq!(self.state().links[member].telegram_id, tg);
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

// ----- the nick written in the card (F89) -----

/// A private message from `tg` under `username`.
fn from(update_id: i64, tg: i64, username: &str, text: &str) -> Value {
    let mut update = private(update_id, tg, text);
    update["message"]["from"]["username"] = json!(username);
    update
}

#[test]
fn a_nick_is_understood_however_it_is_written() {
    for typed in ["@Eve_A", "eve_a", " https://t.me/Eve_A/ ", "t.me/eve_a"] {
        assert_eq!(nick_of(typed).as_deref(), Some("eve_a"), "{typed}");
    }
    assert_eq!(nick_of("  ").as_deref(), Some(""));
    for typed in ["eve a", "Ева", "https://example.com/eve", &"a".repeat(33)] {
        assert_eq!(nick_of(typed), None, "{typed}");
    }
}

#[tokio::test]
async fn the_first_word_under_the_nick_binds_the_id_and_from_then_on_the_id_counts() {
    let w = world();
    w.nick("eve", "eve_a");
    assert!(w.state().links.is_empty());
    w.feed(vec![from(1, 501, "Eve_A", "/start")]).await;
    assert_eq!(w.state().links["eve"].telegram_id, 501);
    w.run().await;
    assert!(
        w.company.calls_to("/send").is_empty(),
        "start is not a letter"
    );
    assert_eq!(w.bot.sent().len(), 1, "it is greeted");
    // Renamed: still theirs. The old nick taken by somebody else: a stranger.
    w.feed(vec![
        from(2, 501, "eve_new", "hello"),
        from(3, 666, "eve_a", "hi"),
    ])
    .await;
    w.run().await;
    assert_eq!(w.state().links["eve"].telegram_id, 501);
    assert_eq!(w.company.calls_to("/send").len(), 1);
    assert!(w.bot.sent().iter().any(|m| m["chat_id"] == 666));
    // The same nick saved again changes nothing; another one drops the binding at once.
    w.nick("eve", "eve_a");
    assert!(w.state().links.contains_key("eve"));
    w.nick("eve", "eve_new");
    assert!(w.state().links.is_empty());
}

#[tokio::test]
async fn each_person_writes_their_own_nick_and_the_owner_anyones() {
    let w = world();
    let app = routes(Arc::clone(&w.engine));
    let put = |path: &'static str, nick: &'static str, who: &'static str, owner: bool| {
        let app = app.clone();
        let body = Some(json!({ "nick": nick }));
        async move { call(&app, Method::PUT, path, body, who, owner).await }
    };
    assert_eq!(put("/nick/eve", "@Eve_A", "eve", false).await.0, 200);
    assert_eq!(put("/nick/oz", "oz_a", "eve", false).await.0, 403);
    assert_eq!(put("/nick/oz", "oz_a", "cap", true).await.0, 200);
    assert_eq!(
        put("/nick/oz", "eve_a", "oz", false).await,
        (
            409,
            json!({"error": "telegram_taken", "code": "telegram_taken"})
        )
    );
    assert_eq!(
        put("/nick/oz", "not a nick", "oz", false).await,
        (
            400,
            json!({"error": "nick_invalid", "code": "nick_invalid"})
        )
    );
    assert_eq!(put("/nick/nobody", "x_nick", "cap", true).await.0, 404);
    assert_eq!(w.state().nicks["eve"].nick, "eve_a");
    let (_, view) = call(&app, Method::GET, "/", None, "eve", false).await;
    assert_eq!(view["nick"], "eve_a");
    assert_eq!(view["linked"], false);
    assert!(view.get("admin").is_none() && !view.to_string().contains("oz_a"));
    let (_, view) = call(&app, Method::GET, "/", None, "cap", true).await;
    assert_eq!(view["admin"]["people"]["oz"], "oz_a");
    // One who has left holds no nick.
    w.dir.people.lock().unwrap().remove("eve");
    assert_eq!(put("/nick/oz", "eve_a", "oz", false).await.0, 200);
    assert!(!w.state().nicks.contains_key("eve"));
    // An emptied field drops the nick and the binding.
    w.feed(vec![from(1, 502, "eve_a", "/start")]).await;
    assert!(w.state().links.contains_key("oz"));
    assert_eq!(put("/nick/oz", "", "oz", false).await.0, 200);
    assert!(w.state().links.is_empty() && !w.state().nicks.contains_key("oz"));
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
                    conversation: "notice".into(),
                    chat_id: 1,
                    text: "t".into(),
                    ..Default::default()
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
        .filter(|m| m["chat_id"] == 500 && m["text"].as_str().unwrap().contains("Подождите"))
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
    for kind in [
        "message",
        "message_reaction",
        "my_chat_member",
        "callback_query",
    ] {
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
                text: text.into(),
                ..Default::default()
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
        .map(|p| p.strip_prefix("Agent mira\n").expect("every part is named"))
        .collect();
    assert_eq!(joined, long);
    assert!(w.state().outgoing.is_empty() && w.state().awaiting.is_empty());
}

#[test]
fn a_line_end_cuts_a_message_from_exactly_half_of_the_limit() {
    let split = |text: &str| {
        let text = text.to_owned();
        let item = super::model::Outgoing {
            text,
            ..Default::default()
        };
        item.pieces()
    };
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
                text: "t".into(),
                ..Default::default()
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
                    text: id.into(),
                    ..Default::default()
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

/// The structure brought to Telegram once: what is lacking.
async fn press(w: &World) -> Value {
    json!(super::structure::bring(&w.engine).await.err())
}

/// The bot was taken out of one group while it was disconnected: the next one is still tried.
#[tokio::test]
async fn a_group_telegram_refuses_to_show_does_not_stop_the_next_one() {
    for code in [400, 403] {
        let w = world();
        a_supergroup_of_the_owner(&w);
        w.engine
            .change(|s| {
                let group = s.groups.entry("-200".into()).or_default();
                group.added_by = Some(1);
            })
            .unwrap();
        // "-100" is asked first and refused.
        w.bot.fail("getChat", Some(code), "chat not found", None);
        assert_eq!(press(&w).await, Value::Null, "{code}");
        assert!(!w.state().groups["-200"].topics.is_empty());
        assert!(w.state().groups["-100"].topics.is_empty());
    }
}

fn private_topics_made(w: &World) -> usize {
    w.state().links.values().map(|l| l.topics.len()).sum()
}

#[tokio::test]
async fn the_structure_brought_again_makes_no_second_topic() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    assert_eq!(press(&w).await, Value::Null);
    let topics = &w.state().groups["-100"].topics;
    assert_eq!(
        topics.keys().cloned().collect::<Vec<_>>(),
        ["group:eng", "group:ops"]
    );
    press(&w).await;
    assert_eq!(
        w.bot.of("createForumTopic").len() - private_topics_made(&w),
        2
    );
}

#[tokio::test]
async fn a_press_says_what_the_supergroup_lacks() {
    let w = world();
    assert_eq!(press(&w).await, "not_linked");
    w.link("cap", 1);
    assert_eq!(press(&w).await, "no_supergroup");
    a_supergroup_of_the_owner(&w);
    w.bot
        .result("getChat", json!({"type": "supergroup", "is_forum": false}));
    assert_eq!(press(&w).await, "not_forum");
    w.bot.results.lock().unwrap().clear();
    w.bot.result("getChatMember", json!({"status": "member"}));
    assert_eq!(press(&w).await, "bot_not_admin");
    w.bot.result(
        "getChatMember",
        json!({"status": "administrator", "can_manage_topics": false}),
    );
    assert_eq!(press(&w).await, "no_topic_rights");
    w.bot.results.lock().unwrap().clear();
    w.engine
        .change(|s| s.groups.get_mut("-100").unwrap().added_by = Some(777))
        .unwrap();
    assert_eq!(
        press(&w).await,
        "not_added_by_owner",
        "a group somebody else put the bot into gets nothing, whoever runs it"
    );
    let made = w.bot.of("createForumTopic");
    assert!(
        made.iter().all(|p| p["chat_id"] == 1),
        "private topics only"
    );
}

#[tokio::test]
async fn a_lost_topic_answer_is_made_again_by_the_next_press() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.bot.fail("createForumTopic", None, "timeout", None);
    assert_eq!(press(&w).await, "telegram_unreachable");
    assert_eq!(press(&w).await, json!(null));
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
    assert_eq!(sent[0]["text"], "Agent ada\nanswer");
    assert_eq!(sent[0]["message_thread_id"], 77);
    let feeds = w.company.calls_to("/feed");
    assert_eq!(feeds[1].1.clone().unwrap()["after"], "c1");
}

fn group_line(w: &World) {
    w.engine
        .change(|s| {
            s.outgoing.push(super::model::Outgoing {
                id: "g1".into(),
                conversation: "group:eng".into(),
                chat_id: -100,
                text: "Ada: plan".into(),
                bold: 3,
                ..Default::default()
            })
        })
        .unwrap();
}

#[tokio::test]
async fn a_file_that_reached_the_group_takes_its_complaint_off_as_a_text_does() {
    let w = world();
    w.group(-100, "group:eng", &[]);
    group_line(&w);
    w.engine
        .change(|s| {
            s.outgoing[0].file = Some("1".repeat(32));
            s.groups.get_mut("-100").unwrap().blocked = Some("chat_gone".into());
        })
        .unwrap();
    w.engine.send_ready().await;
    assert_eq!(files_sent(&w)[0].0, "sendPhoto");
    assert!(w.state().outgoing.is_empty());
    assert_eq!(w.state().groups["-100"].blocked, None);
}

#[tokio::test]
async fn everybody_in_the_common_chat_reads_it_and_nothing_is_asked_about_them() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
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
    w.feed(vec![
        in_group(5, -100, Some(77), 999, "secret once more"),
        private(6, 999, "secret in private again"),
    ])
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

// ----- the structure is made by itself -----

#[tokio::test]
async fn adding_the_bot_to_a_group_is_enough() {
    let w = world();
    w.link("cap", 1);
    w.bot.members.lock().unwrap().insert(1);
    assert_eq!(press(&w).await, "no_supergroup");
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
    w.dir.agents.lock().unwrap()[1].role = "developer".into();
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
    press(&w).await;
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
        [
            json!("cap\nfrom the app"),
            json!("Agent ada (developer)\nanswer")
        ]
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
async fn disconnecting_keeps_the_bots_groups_and_topics_and_nothing_piles_up_without_a_token() {
    let w = world();
    w.link("cap", 500);
    w.group(-100, "group:eng", &[500]);
    w.engine
        .change(|s| {
            let link = s.links.get_mut("cap").unwrap();
            link.topics.insert("mira".into(), 9);
        })
        .unwrap();
    answer_for(&w, "cap", "mira", 500, "one");
    w.engine
        .change(|s| {
            let link = s.links.get_mut("cap").unwrap();
            link.heard.insert("mira".into(), Default::default());
        })
        .unwrap();
    // The history of the group: a line said while the bot was away, and nothing after it.
    w.company.respond(|m, sub, body| {
        if sub.ends_with("/feed") {
            let author = app_core::relay::LineAuthor::Agent("ada");
            let lines = match body.as_ref().and_then(|b| b.get("after")) {
                Some(_) => json!([]),
                None => json!([feed_line("l1", "while away", author)]),
            };
            return Ok((200, json!({"messages": lines, "cursor": "c1"})));
        }
        default_company(m, sub, body)
    });
    let app = routes(Arc::clone(&w.engine));
    let off = || call(&app, Method::DELETE, "/bot", None, "cap", true);

    // A token that cannot be removed leaves everything as it was.
    w.keep.broken.store(true, Ordering::SeqCst);
    assert_eq!(off().await.1["error"], "storage_unavailable");
    w.keep.broken.store(false, Ordering::SeqCst);
    assert!(w.keep.token().is_some());
    assert_eq!(w.state().outgoing.len(), 1);

    assert_eq!(off().await.0, 200);
    w.run().await;
    let state = w.state();
    assert!(state.outgoing.is_empty(), "{:?}", state.outgoing);

    let put = Some(json!({"token": TOKEN}));
    let on = call(&app, Method::PUT, "/bot", put, "cap", true).await;
    assert_eq!(on.0, 200);
    let state = w.state();
    let topic = &state.groups["-100"].topics["group:eng"];
    assert_eq!(topic.thread_id, Some(77));
    assert_eq!(state.links["cap"].topics["mira"], 9);
    assert!(state.links["cap"].heard.is_empty());
    assert!(state.outgoing.is_empty());

    w.run().await;
    let sent = w.bot.sent();
    assert!(sent.iter().all(|m| m["chat_id"] != -100), "{sent:?}");
    let after = &w.state().groups["-100"].topics["group:eng"].after;
    assert_eq!(after.as_deref(), Some("c1"));
}

#[tokio::test]
async fn a_poll_answered_after_the_disconnect_keeps_nothing() {
    let w = world();
    w.link("cap", 500);
    w.bot.slow.store(true, Ordering::SeqCst);
    *w.bot.updates.lock().unwrap() = vec![private(10, 500, "late")];
    let app = routes(Arc::clone(&w.engine));
    let (polled, off) = tokio::join!(
        w.engine.poll_once(0),
        call(&app, Method::DELETE, "/bot", None, "cap", true)
    );
    assert!(polled.is_ok());
    assert_eq!(off.0, 200);
    let state = w.state();
    assert!(state.incoming.is_empty());
    assert_eq!(state.bot.unwrap().offset, 0, "Telegram gives it again");
}

#[tokio::test]
async fn another_bot_starts_clean_and_the_same_bot_keeps_its_offset() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.feed(vec![private(30, 501, "x")]).await;
    w.engine
        .change(|s| {
            let link = s.links.get_mut("eve").unwrap();
            link.topics.insert("mira".into(), 9);
            link.heard.insert("mira".into(), Default::default());
        })
        .unwrap();
    w.engine.change(|s| s.set_bot(BOT, "hornbot")).unwrap();
    assert_eq!(w.state().bot.unwrap().offset, 31);
    w.engine.change(|s| s.set_bot(1234, "otherbot")).unwrap();
    let state = w.state();
    assert!(state.groups.is_empty() && state.incoming.is_empty());
    assert_eq!(state.bot.unwrap().offset, 0);
    let link = &state.links["eve"];
    assert!(link.topics.is_empty() && link.heard.is_empty());
}

#[tokio::test]
async fn a_conversation_has_one_place_so_an_earlier_supergroup_gets_nothing() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.group(-100, "group:eng", &[1]);
    w.group(-200, "group:eng", &[1]);
    assert_eq!(press(&w).await, Value::Null);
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
    assert_eq!(press(&w).await, Value::Null);
    w.run().await;
    assert!(!w.state().groups["-100"].topics.contains_key("group:gone"));
    assert!(w.bot.sent().iter().any(|m| m["text"] == "g2"));
    assert!(w.state().outgoing.is_empty());
}

// ----- what happens while the topics are being made -----

/// The company is paused, or the bot is disconnected, while the first topic is on its way.
fn stop_at_the_first_topic(w: &World, how: &str) {
    let (paused, keep) = (Arc::clone(&w.paused), Arc::clone(&w.keep));
    let pause = how == "pause";
    w.bot.meanwhile("createForumTopic", move || {
        if pause {
            paused.store(true, Ordering::SeqCst);
        } else {
            keep.set_token(None).unwrap();
        }
    });
}

#[tokio::test]
async fn a_pause_or_a_disconnect_starts_no_further_topic_and_keeps_the_one_made() {
    for how in ["pause", "disconnect"] {
        let w = world();
        a_supergroup_of_the_owner(&w);
        topics_on(&w);
        stop_at_the_first_topic(&w, how);
        w.engine.keep_up().await;
        assert_eq!(w.bot.of("createForumTopic").len(), 1, "{how}");
        let topic = &w.state().groups["-100"].topics["group:eng"];
        assert!(topic.thread_id.is_some(), "{how}: made by the same bot");

        w.paused.store(false, Ordering::SeqCst);
        w.keep.set_token(Some(TOKEN)).unwrap();
        press(&w).await;
        // Two groups and three agents of the owner, each once.
        assert_eq!(w.bot.of("createForumTopic").len(), 5, "{how}");
        assert_eq!(private_topics_made(&w), 3, "{how}");
    }
}

#[tokio::test]
async fn a_pause_or_a_disconnect_starts_no_further_private_topic() {
    for how in ["pause", "disconnect"] {
        let w = world();
        w.link("eve", 501);
        topics_on(&w);
        stop_at_the_first_topic(&w, how);
        w.engine.keep_up().await;
        assert_eq!(w.bot.of("createForumTopic").len(), 1, "{how}");
        assert_eq!(private_topics_made(&w), 1, "{how}: made by the same bot");
        assert_eq!(*w.engine.lacking.lock().unwrap(), None, "{how}");
    }
}

#[tokio::test]
async fn an_answer_of_the_former_bot_does_not_reach_the_new_one() {
    for refused in [false, true] {
        let w = world();
        w.link("eve", 501);
        topics_on(&w);
        if refused {
            w.bot
                .fail("createForumTopic", Some(400), "not enough rights", None);
            w.bot.fail("createForumTopic", None, "timeout", None);
        }
        let engine = Arc::clone(&w.engine);
        w.bot.meanwhile("createForumTopic", move || {
            engine.change(|s| s.set_bot(1234, "otherbot")).unwrap();
        });
        w.engine.keep_up().await;
        assert_eq!(w.bot.of("createForumTopic").len(), 1, "{refused}");
        assert!(w.state().links["eve"].topics.is_empty(), "{refused}");
        assert_eq!(*w.engine.lacking.lock().unwrap(), None, "{refused}");
    }
}

/// The walk broken off says nothing about what is lacking: what was said before stands.
#[tokio::test]
async fn a_walk_broken_off_does_not_say_what_is_lacking() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.bot.fail("createForumTopic", None, "timeout", None);
    stop_at_the_first_topic(&w, "pause");
    w.engine.keep_up().await;
    assert_eq!(*w.engine.lacking.lock().unwrap(), None);
}

#[tokio::test]
async fn a_topic_of_the_former_account_is_not_written_to_the_new_one() {
    let w = world();
    w.link("eve", 501);
    topics_on(&w);
    let engine = Arc::clone(&w.engine);
    w.bot.meanwhile("createForumTopic", move || {
        engine
            .change(|s| {
                let nick = s.nicks["eve"].clone();
                s.unlink("eve");
                s.bind(&nick.nick, 502, 2_000_000);
            })
            .unwrap();
    });
    press(&w).await;
    let link = &w.state().links["eve"];
    assert_eq!(link.telegram_id, 502);
    assert!(link.topics.is_empty(), "{:?}", link.topics);
}

/// The bot is replaced or disconnected, or the company paused, while the company is being asked.
#[tokio::test]
async fn own_lines_asked_for_the_former_bot_are_not_kept_for_the_new_one() {
    for how in ["other bot", "disconnect", "pause"] {
        let w = world();
        w.link("cap", 500);
        w.engine
            .change(|s| {
                let link = s.links.get_mut("cap").unwrap();
                link.topics = BTreeMap::from([("mira".into(), 7), ("ada".into(), 8)]);
            })
            .unwrap();
        let (engine, keep, paused) = (
            Arc::clone(&w.engine),
            Arc::clone(&w.keep),
            Arc::clone(&w.paused),
        );
        w.company.respond(move |m, sub, body| {
            if !sub.ends_with("/recent") {
                return default_company(m, sub, body);
            }
            match how {
                "other bot" => {
                    engine.change(|s| s.set_bot(1234, "otherbot")).unwrap();
                }
                "disconnect" => keep.set_token(None).unwrap(),
                _ => paused.store(true, Ordering::SeqCst),
            }
            Ok((
                200,
                json!([{"letterId": "L1", "role": "user", "text": "from the app"}]),
            ))
        });
        let company = CompanyRef(Arc::clone(&w.company));
        w.engine.personal_once(&company).await;
        assert_eq!(w.company.calls_to("/recent").len(), 1, "{how}");
        // A pause is no other bot: what was read for this one waits for its end.
        let kept = usize::from(how == "pause");
        let state = w.state();
        assert_eq!(state.outgoing.len(), kept, "{how}");
        assert_eq!(state.links["cap"].heard.len(), kept, "{how}");
    }
}

#[tokio::test]
async fn a_letter_taken_after_the_bot_was_replaced_leaves_nothing_to_the_new_one() {
    for status in [201, 403] {
        let w = world();
        w.link("eve", 501);
        w.feed(vec![private(1, 501, "hello")]).await;
        let engine = Arc::clone(&w.engine);
        w.company.respond(move |m, sub, body| {
            if !sub.ends_with("/send") {
                return default_company(m, sub, body);
            }
            engine.change(|s| s.set_bot(1234, "otherbot")).unwrap();
            Ok((status, json!({})))
        });
        w.engine.work_once().await;
        assert_eq!(w.company.calls_to("/send").len(), 1, "{status}");
        let state = w.state();
        assert!(state.awaiting.is_empty(), "{status}");
        assert!(state.replies.is_empty(), "{status}");
        assert!(state.outgoing.is_empty(), "{status}");
    }
}

#[tokio::test]
async fn a_pause_takes_nobody_further_out_of_the_group() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.link("eve", 2);
    w.link("oz", 3);
    w.bot.members.lock().unwrap().extend([2, 3]);
    assert_eq!(press(&w).await, Value::Null);
    for member in ["eve", "oz"] {
        let gone = person(false, false);
        w.dir.people.lock().unwrap().insert(member.into(), gone);
    }
    let paused = Arc::clone(&w.paused);
    w.bot.meanwhile("unbanChatMember", move || {
        paused.store(true, Ordering::SeqCst);
    });
    press(&w).await;
    assert_eq!(w.bot.of("banChatMember").len(), 1);
    w.paused.store(false, Ordering::SeqCst);
    press(&w).await;
    assert_eq!(w.bot.of("banChatMember").len(), 2);
}

// ----- private topics (R1) -----

#[tokio::test]
async fn the_personal_topics_of_each_linked_person_are_made_once() {
    let w = world();
    w.link("eve", 501);
    a_supergroup_of_the_owner(&w);
    topics_on(&w);
    press(&w).await;
    assert!(w.bot.of("setMySettings").is_empty(), "the bot has topics");
    let agents: BTreeSet<String> = w.state().links["eve"].topics.keys().cloned().collect();
    assert_eq!(
        agents,
        BTreeSet::from(["mira".to_owned(), "ada".to_owned()])
    );
    assert!(!w.state().links["cap"].topics.is_empty());
    let made = w.bot.of("createForumTopic").len();
    press(&w).await;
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
        (403, json!({"error": "forbidden", "code": "forbidden"}))
    );
    assert_eq!(
        put("cap", true, "not a token").await,
        (
            400,
            json!({"error": "token_invalid", "code": "token_invalid"})
        )
    );
    assert!(
        w.tokens.lock().unwrap().is_empty(),
        "a malformed token never reaches Telegram"
    );
    w.bot.fail("getMe", Some(401), "Unauthorized", None);
    assert_eq!(put("cap", true, TOKEN).await.1["error"], "token_invalid");
    let (status, out) = put("cap", true, TOKEN).await;
    assert_eq!(status, 200);
    assert_eq!(out, json!({"bot": {"username": "hornbot"}}));
    assert_eq!(w.keep.token().as_deref(), Some(TOKEN));
    assert!(!w.bot.of("deleteWebhook").is_empty());
    let saved = serde_json::to_string(&*w.keep.state.lock().unwrap()).unwrap();
    assert!(!saved.contains(TOKEN));
    let (_, view) = call(&app, Method::GET, "/", None, "cap", true).await;
    assert!(!view.to_string().contains(TOKEN));
    assert_eq!(view["bot"]["username"], "hornbot");
}

#[tokio::test]
async fn a_state_that_cannot_be_saved_leaves_the_former_token() {
    let w = world();
    let app = routes(Arc::clone(&w.engine));
    let other = "654321:ZYXwvuTSRqpoNMLkjiHGFedcBA9876543210";
    let on = || {
        let put = Some(json!({"token": other}));
        call(&app, Method::PUT, "/bot", put, "cap", true)
    };

    // Another bot was connected before: its token stays with its state.
    w.engine.change(|s| s.set_bot(1234, "otherbot")).unwrap();
    w.keep.full.store(true, Ordering::SeqCst);
    assert_eq!(on().await.1["error"], "storage_unavailable");
    assert_eq!(w.keep.token().as_deref(), Some(TOKEN));
    assert_eq!(w.state().bot.unwrap().id, 1234);

    // No bot before: no token is left behind.
    w.keep.full.store(false, Ordering::SeqCst);
    w.engine.change(|s| s.bot = None).unwrap();
    *w.keep.token.lock().unwrap() = None;
    w.keep.full.store(true, Ordering::SeqCst);
    assert_eq!(on().await.1["error"], "storage_unavailable");
    assert_eq!(w.keep.token(), None);
}

#[tokio::test]
async fn a_disconnect_that_cannot_be_saved_keeps_the_bot_connected() {
    let w = world();
    w.link("cap", 500);
    answer_for(&w, "cap", "mira", 500, "one");
    let app = routes(Arc::clone(&w.engine));
    let off = || call(&app, Method::DELETE, "/bot", None, "cap", true);

    w.keep.full.store(true, Ordering::SeqCst);
    assert_eq!(off().await.1["error"], "storage_unavailable");
    assert_eq!(w.keep.token().as_deref(), Some(TOKEN));

    w.keep.full.store(false, Ordering::SeqCst);
    assert_eq!(off().await.0, 200);
    assert_eq!(w.keep.token(), None);
    assert!(w.state().outgoing.is_empty());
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
async fn crew_and_anonymous_callers_are_refused() {
    let w = world();
    let app = routes(Arc::clone(&w.engine));
    let body = Some(json!({"nick": "x_nick"}));
    let put = |who: &'static str| call(&app, Method::PUT, "/nick/eve", body.clone(), who, false);
    assert_eq!(put("").await.0, 401);
    assert_eq!(put("crew:mira").await.0, 403);
}

#[test]
fn the_platform_keeps_the_record_private_and_setup_local_to_the_owner() {
    use app_platform::facts::{Remote, Sub, Who};
    let facts = super::super::facts::FACTS;
    assert!(facts.private);
    let rule = facts
        .access
        .iter()
        .find(|r| matches!(r.sub, Sub::Prefix(p) if p == "/bot"))
        .unwrap();
    assert_eq!(rule.policy.who, Who::Owner);
    assert_eq!(rule.policy.remote, Remote::Closed);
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
                    told: false,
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
    w.dir.no_person.store(true, Ordering::SeqCst);
    w.engine.work_once().await;
    assert_eq!(
        w.state().awaiting.len(),
        1,
        "no answer from the people directory only waits"
    );
    w.dir.no_person.store(false, Ordering::SeqCst);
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
    press(&w).await;
    w.engine
        .change(|s| s.links.get_mut("cap").unwrap().topics.clear())
        .unwrap();
    w.bot.fail("createForumTopic", None, "timeout", None);
    assert_eq!(press(&w).await, "telegram_unreachable");
    assert!(w.state().links["cap"].topics.is_empty());
    press(&w).await;
    assert!(!w.state().links["cap"].topics.is_empty());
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
                    conversation: "group:eng".into(),
                    chat_id: -100,
                    text: "line".into(),
                    next_at: later,
                    ..Default::default()
                });
            }
            s.awaiting.push(super::model::Awaiting {
                request_id: "r1".into(),
                agent_id: "mira".into(),
                member_id: "cap".into(),
                conversation: "direct:mira".into(),
                chat_id: 500,
                thread_id: None,
                told: false,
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

/// The captain at the published address is the captain; a participant there is a participant, as before.
#[tokio::test]
async fn through_a_public_link_the_captain_is_given_the_owners_part_and_a_participant_is_not() {
    let w = world();
    let app = routes(Arc::clone(&w.engine));
    let body = Some(json!({"nick": "eve_a"}));
    let (status, _) =
        call_outside(&app, Method::PUT, "/nick/eve", body.clone(), "eve", false).await;
    assert_eq!(status, 200);
    let (status, view) = call_outside(&app, Method::GET, "/", None, "cap", true).await;
    assert_eq!(status, 200);
    assert!(view.get("admin").is_some(), "{view}");
    let (status, _) = call_outside(&app, Method::PUT, "/nick/eve", body.clone(), "cap", true).await;
    assert_eq!(status, 200);
    for (method, path, body) in [
        (Method::PUT, "/nick/cap", body),
        (Method::PUT, "/bot", Some(json!({"token": TOKEN}))),
        (Method::DELETE, "/bot", None),
    ] {
        let (status, answer) = call_outside(&app, method.clone(), path, body, "eve", false).await;
        assert_eq!(
            (status, answer["error"].as_str()),
            (403, Some("forbidden")),
            "{method} {path}"
        );
    }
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

/// A bound group whose history has one line, given to whoever has not read past it.
fn once_world() -> World {
    let w = world();
    w.link("cap", 500);
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.company.respond(|m, sub, body| {
        if sub.ends_with("/feed") {
            let id = "g-0000000007";
            let line = feed_line(id, ONCE, app_core::relay::LineAuthor::Agent("ada"));
            let read = body.as_ref().is_some_and(|b| b["after"] == id);
            let lines = if read { json!([]) } else { json!([line]) };
            return Ok((200, json!({"messages": lines, "cursor": id})));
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
async fn a_line_of_the_history_is_sent_once() {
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
        r#"{"bot":{"id":1,"username":"b","offset":2},"#,
        r#""nicks":{"oz":{"nick":"oz_a","name":"Oz","owner":false}},"#,
        r#""links":{"cap":{"telegramId":1,"name":"Cap","owner":true,"linkedAt":7,"topics":{"mira":4},"#,
        r#""heard":{"mira":["a"]}}},"#,
        r#""groups":{},"incoming":[],"awaiting":[],"outgoing":[],"replies":[],"#,
        r#""noticed":{"900":9},"overflow":[],"inflight":{}}"#,
    );
    let state: super::model::State = serde_json::from_str(kept).unwrap();
    assert_eq!(serde_json::to_string(&state).unwrap(), kept);
    // A file from before the nicks: its bindings stay, the rest is dropped.
    let earlier = kept.replace(
        r#""nicks":{"oz":{"nick":"oz_a","name":"Oz","owner":false}},"#,
        r#""moved":true,"codes":[],"pending":{},"badStarts":{},"#,
    );
    let earlier = earlier.replace(r#""heard""#, r#""pendingTopics":{"ada":1},"heard""#);
    let state: super::model::State = serde_json::from_str(&earlier).unwrap();
    assert_eq!(state.links["cap"].telegram_id, 1);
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
async fn a_members_photo_arrives_as_its_caption_and_the_line_of_its_file() {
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
    let id = format!("{:032x}", 1);
    let line = format!("[[hh-file:{id}:3:image/jpeg:file_7.jpg]]");
    assert_eq!(parts, ["look", line.as_str()], "{text}");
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
        ["[Telegram] hologram (depth: 3)", "plain words"]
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
    assert_eq!(body["text"], "+ «the plan»");
    let posts = w.company.calls_to("groups/eng/messages");
    let text = posts[0].1.clone().unwrap();
    assert_eq!(text["text"], "+ «in the topic»");
}

#[tokio::test]
async fn a_reaction_leaves_out_the_name_line_and_one_taken_away_says_nothing() {
    let w = world();
    w.link("eve", 501);
    w.engine
        .change(|s| {
            s.remember(501, 40, "ada", None, "Ada (Developer)\nDone.");
            s.replies.last_mut().unwrap().signed = true;
        })
        .unwrap();
    let reaction = |update_id: i64, old: Value, new: Value| {
        json!({"update_id": update_id, "message_reaction": {
            "chat": {"id": 501, "type": "private"}, "message_id": 40,
            "user": {"id": 501, "first_name": "Name"}, "old_reaction": old, "new_reaction": new,
        }})
    };
    let up = json!([{"type": "emoji", "emoji": "👍"}]);
    w.feed(vec![
        reaction(1, json!([]), up.clone()),
        reaction(2, up, json!([])),
    ])
    .await;
    w.run().await;
    assert_eq!(letters(&w), ["👍 «Done.»"]);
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
        text.contains("content: not received: Bad Request: file is too big"),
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

/// The owner's group with topics, Eve linked and in it, and then out of the project.
async fn eve_leaves_a_group(w: &World) {
    a_supergroup_of_the_owner(w);
    w.link("eve", 2);
    w.bot.members.lock().unwrap().extend([1, 2]);
    assert_eq!(press(w).await, Value::Null);
    w.dir
        .people
        .lock()
        .unwrap()
        .insert("eve".into(), person(false, false));
}

#[tokio::test]
async fn who_leaves_the_project_is_taken_out_of_the_group_once() {
    let w = world();
    eve_leaves_a_group(&w).await;
    press(&w).await;
    let gone = json!({"chat_id": -100, "user_id": 2});
    assert_eq!(w.bot.of("banChatMember"), [gone]);
    let back = json!({"chat_id": -100, "user_id": 2, "only_if_banned": true});
    assert_eq!(w.bot.of("unbanChatMember"), [back]);
    // Invited again by the owner, they stay.
    press(&w).await;
    assert_eq!(w.bot.of("banChatMember").len(), 1);
    assert!(w.engine.still_in.lock().unwrap().is_empty());
    // Taken back into the project and excluded again, they are taken out again.
    for active in [true, false] {
        w.dir
            .people
            .lock()
            .unwrap()
            .insert("eve".into(), person(active, false));
        press(&w).await;
    }
    assert_eq!(w.bot.of("banChatMember").len(), 2);
}

#[tokio::test]
async fn a_bot_without_the_right_to_remove_says_who_is_still_in_the_group() {
    let w = world();
    eve_leaves_a_group(&w).await;
    let refusal = "Bad Request: not enough rights to restrict/unrestrict chat member";
    w.bot.fail("banChatMember", Some(400), refusal, None);
    assert_eq!(press(&w).await, Value::Null);
    assert_eq!(*w.engine.still_in.lock().unwrap(), ["eve"]);
    // Once the right is given, it is done by itself.
    press(&w).await;
    assert!(w.engine.still_in.lock().unwrap().is_empty());
    assert_eq!(w.bot.of("unbanChatMember").len(), 1);
}

#[tokio::test]
async fn who_was_taken_out_of_the_former_group_is_taken_out_of_the_new_one() {
    let w = world();
    eve_leaves_a_group(&w).await;
    press(&w).await;
    // The owner moves the Centre into another group, which Eve is in already.
    w.engine
        .change(|s| {
            s.groups.remove("-100");
            let group = s.groups.entry("-200".into()).or_default();
            group.title = "Ship".into();
            group.added_by = Some(1);
        })
        .unwrap();
    w.bot.members.lock().unwrap().insert(2);
    press(&w).await;
    press(&w).await;
    let banned = w.bot.of("banChatMember");
    assert_eq!(banned.last(), Some(&json!({"chat_id": -200, "user_id": 2})));
}

#[tokio::test]
async fn a_late_refusal_of_the_earlier_token_does_not_stop_sending_with_the_new_one() {
    let w = world();
    w.link("cap", 500);
    answer_for(&w, "cap", "mira", 500, "one");
    w.bot.fail("sendMessage", Some(401), "Unauthorized", None);
    let keep = Arc::clone(&w.keep);
    w.bot.meanwhile("sendMessage", move || {
        let _ = keep.set_token(Some("999:the-new-token-of-the-same-bot"));
    });
    w.engine.send_ready().await;
    assert_ne!(w.engine.status(), "token_revoked");
    w.advance(1_000);
    w.engine.send_ready().await;
    assert_eq!(w.bot.sent().len(), 2);
    assert!(w.state().outgoing.is_empty());
}

#[tokio::test]
async fn a_poll_answered_for_an_earlier_token_says_nothing_about_the_new_one() {
    for (refused, token) in [
        (true, Some("999:the-new-token-of-the-same-bot")),
        (false, None),
    ] {
        let w = world();
        if refused {
            w.bot.fail("getUpdates", Some(401), "Unauthorized", None);
        }
        let keep = Arc::clone(&w.keep);
        w.bot.meanwhile("getUpdates", move || {
            let _ = keep.set_token(token);
        });
        let _ = w.engine.poll_once(0).await;
        assert_eq!(w.engine.status(), "idle", "refused: {refused}");
    }
}

#[tokio::test]
async fn a_round_of_sending_stops_once_its_token_is_no_longer_the_bots() {
    // Disconnected, which also empties the queue, or another token put in.
    for token in [None, Some("999:the-new-token-of-the-same-bot")] {
        let w = world();
        w.link("cap", 500);
        w.link("eve", 600);
        answer_for(&w, "cap", "mira", 500, "one");
        answer_for(&w, "eve", "ada", 600, "two");
        let (keep, engine) = (Arc::clone(&w.keep), Arc::downgrade(&w.engine));
        w.bot.meanwhile("sendMessage", move || {
            let _ = keep.set_token(token);
            if token.is_none() {
                engine.upgrade().map(|e| e.change(|s| s.outgoing.clear()));
            }
        });
        w.engine.send_ready().await;
        assert_eq!(w.bot.sent().len(), 1, "{token:?}: {:?}", w.bot.sent());
    }
}

/// What the inbox lists on a real ship: the lounge first.
fn with_the_lounge(w: &World) {
    w.company.respond(|m, sub, body| {
        if sub == "groups" {
            return Ok((
                200,
                json!({"groups": [{"id": "crew", "name": "Crew lounge"}, {"id": "eng", "name": "Dept eng"}]}),
            ));
        }
        default_company(m, sub, body)
    });
}

#[tokio::test]
async fn the_lounge_is_the_general_topic_and_what_is_said_there_reaches_it() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    with_the_lounge(&w);
    press(&w).await;
    assert_eq!(w.bot.of("editGeneralForumTopic").len(), 1);
    let made: Vec<Value> = w.bot.of("createForumTopic");
    assert_eq!(made.iter().filter(|p| p["chat_id"] == -100).count(), 1);
    w.feed(vec![in_group(1, -100, None, 1, "hello all")]).await;
    w.run().await;
    assert_eq!(w.company.calls_to("groups/crew/messages").len(), 1);
    // A lounge made before as a topic of its own takes it too.
    w.engine
        .change(|s| {
            let lounge = s
                .groups
                .get_mut("-100")
                .unwrap()
                .topics
                .get_mut("group:crew");
            lounge.unwrap().thread_id = Some(55);
        })
        .unwrap();
    w.feed(vec![in_group(2, -100, None, 1, "again")]).await;
    w.run().await;
    assert_eq!(w.company.calls_to("groups/crew/messages").len(), 2);
}

#[tokio::test]
async fn a_line_of_the_lounge_goes_to_general_without_a_topic_id() {
    let w = world();
    w.link("cap", 1);
    w.group(-100, "group:crew", &[1]);
    w.engine
        .change(|s| {
            let lounge = s
                .groups
                .get_mut("-100")
                .unwrap()
                .topics
                .get_mut("group:crew");
            lounge.unwrap().thread_id = Some(1);
        })
        .unwrap();
    w.company.respond(|m, sub, body| {
        if sub.ends_with("/feed") {
            let line = feed_line("l1", "morning", app_core::relay::LineAuthor::Agent("ada"));
            let read = body.as_ref().is_some_and(|b| b["after"] == "l1");
            let lines = if read { json!([]) } else { json!([line]) };
            return Ok((200, json!({"messages": lines, "cursor": "l1"})));
        }
        default_company(m, sub, body)
    });
    w.run().await;
    let sent = w.bot.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].get("message_thread_id").is_none(), "{sent:?}");
}

#[tokio::test]
async fn start_is_greeted_and_the_captain_without_a_group_gets_the_button_that_adds_the_bot() {
    let w = world();
    w.link("cap", 1);
    w.link("eve", 501);
    w.bot.members.lock().unwrap().insert(1);
    w.feed(vec![
        private(1, 1, "/start ship"),
        private(2, 501, "/start"),
    ])
    .await;
    w.run().await;
    let sent = w.bot.sent();
    let to = |chat: i64| sent.iter().find(|m| m["chat_id"] == chat).unwrap();
    // The language of the message stands in for a ship that has none written.
    assert!(
        to(1)["text"]
            .as_str()
            .unwrap()
            .starts_with("Здравствуйте, капитан")
    );
    assert_eq!(
        to(1)["reply_markup"]["inline_keyboard"][0][0]["url"],
        "https://t.me/hornbot?startgroup=ship&admin=manage_topics+restrict_members"
    );
    assert!(to(501).get("reply_markup").is_none());
    assert!(w.company.calls_to("/send").is_empty());
}

#[tokio::test]
async fn whom_nobody_answers_is_told_what_to_do_in_their_language() {
    let w = world();
    *w.dir.orchestrator.lock().unwrap() = None;
    w.dir
        .people
        .lock()
        .unwrap()
        .insert("new".into(), person(true, false));
    w.link("new", 700);
    w.link("eve", 501);
    w.feed(vec![private(1, 700, "Привет"), private(2, 501, "Привет")])
        .await;
    w.run().await;
    let sent = w.bot.sent();
    let to = |chat: i64| {
        let message = sent.iter().find(|m| m["chat_id"] == chat).unwrap();
        message["text"].as_str().unwrap().to_owned()
    };
    assert!(
        to(700).starts_with("У вас пока нет своего агента"),
        "{sent:?}"
    );
    assert!(
        to(501).ends_with("Напишите в тему своего агента."),
        "{sent:?}"
    );
}

fn bot_added(update_id: i64, by: i64) -> Value {
    json!({"update_id": update_id, "my_chat_member": {
        "chat": {"id": -100, "type": "supergroup", "title": "Ship"},
        "from": {"id": by, "is_bot": false, "first_name": "Name"},
        "old_chat_member": {"status": "left"},
        "new_chat_member": {"status": "administrator"},
    }})
}

fn pressed(update_id: i64, from: i64) -> Value {
    json!({"update_id": update_id, "callback_query": {
        "id": "q", "data": "take:-100",
        "from": {"id": from, "is_bot": false, "first_name": "Name"},
        "message": {"message_id": 1, "chat": {"id": from, "type": "private"}},
    }})
}

#[tokio::test]
async fn a_group_somebody_else_brought_the_bot_into_is_the_captains_only_by_their_press() {
    let w = world();
    w.link("cap", 1);
    w.link("eve", 501);
    w.bot.members.lock().unwrap().insert(1);
    w.feed(vec![bot_added(1, 9)]).await;
    w.run().await;
    w.engine.brought.store(0, Ordering::Relaxed);
    w.run().await;
    let asked: Vec<Value> = w.bot.sent();
    assert_eq!(asked.len(), 1, "asked once: {asked:?}");
    assert_eq!(asked[0]["chat_id"], 1);
    assert!(asked[0]["text"].as_str().unwrap().contains("«Ship»"));
    assert_eq!(
        asked[0]["reply_markup"]["inline_keyboard"][0][0]["callback_data"],
        "take:-100"
    );

    w.feed(vec![pressed(2, 501)]).await;
    w.run().await;
    assert_eq!(w.state().groups["-100"].added_by, Some(9));
    assert!(w.state().groups["-100"].topics.is_empty());

    w.feed(vec![pressed(3, 1)]).await;
    w.run().await;
    assert_eq!(w.state().groups["-100"].added_by, Some(1));
    assert!(!w.state().groups["-100"].topics.is_empty());
    assert!(w.company.calls_to("/send").is_empty());
}

#[tokio::test]
async fn a_group_in_use_is_asked_about_only_when_it_is_somebody_elses() {
    let w = world();
    w.link("cap", 1);
    w.group(-100, "group:eng", &[1]);
    w.run().await;
    let asked = || {
        w.bot
            .sent()
            .iter()
            .filter(|m| m.get("reply_markup").is_some())
            .count()
    };
    assert_eq!(asked(), 0, "nobody is recorded as who brought the bot");

    // The former captain's group.
    w.engine
        .change(|s| s.groups.get_mut("-100").unwrap().added_by = Some(9))
        .unwrap();
    w.engine.brought.store(0, Ordering::Relaxed);
    w.run().await;
    assert_eq!(asked(), 1);
}

#[tokio::test]
async fn a_captain_who_brought_the_bot_themselves_is_not_asked() {
    let w = world();
    w.link("cap", 1);
    w.bot.members.lock().unwrap().insert(1);
    w.feed(vec![bot_added(1, 1)]).await;
    w.run().await;
    assert!(!w.state().groups["-100"].topics.is_empty());
    assert!(w.bot.sent().iter().all(|m| m.get("reply_markup").is_none()));
}

#[tokio::test]
async fn the_greeting_comes_after_the_topics_of_a_person_just_met() {
    let w = world();
    w.link("cap", 1);
    // The person is met between the round's upkeep and its reading of what came.
    w.feed(vec![private(1, 1, "/start")]).await;
    w.engine.brought.store(0, Ordering::Relaxed);
    let company = w.engine.company().unwrap();
    assert!(w.engine.incoming_once(company.as_ref()).await);
    w.engine.send_ready().await;
    let calls = w.bot.calls.lock().unwrap();
    let at = |method: &str| calls.iter().rposition(|(m, _)| m == method).unwrap();
    assert!(at("createForumTopic") < at("sendMessage"), "{calls:?}");
}

#[tokio::test]
async fn a_ship_with_no_language_names_its_lounge_as_the_captains_telegram_speaks() {
    let w = world();
    w.link("cap", 1);
    w.feed(vec![private(1, 1, "/start")]).await;
    w.run().await;
    // The group comes after «Start», which gave the button that chooses it.
    a_supergroup_of_the_owner(&w);
    with_the_lounge(&w);
    press(&w).await;
    assert_eq!(w.bot.of("editGeneralForumTopic")[0]["name"], "Курилка");
}

#[tokio::test]
async fn a_group_brought_before_the_first_word_has_its_lounge_named_in_the_captains_language() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    with_the_lounge(&w);
    // Another nick in the card: nobody is bound until its first word.
    w.nick("cap", "boss");
    w.feed(vec![from(1, 1, "boss", "/start")]).await;
    w.run().await;
    assert_eq!(w.bot.of("editGeneralForumTopic")[0]["name"], "Курилка");
}

#[tokio::test]
async fn a_limit_is_told_once_for_all_that_wait_and_in_the_persons_language() {
    let w = world();
    w.link("eve", 501);
    w.company
        .respond(|m, sub, body| match sub.contains("/letters/") {
            true => Ok((
                200,
                json!({"deliveryState": "queued", "errorCode": "limit"}),
            )),
            false => default_company(m, sub, body),
        });
    w.feed((1..=3).map(|i| private(i, 501, "ada: hello")).collect())
        .await;
    w.run().await;
    assert_eq!(w.state().awaiting.len(), 3);
    let texts: Vec<Value> = w.bot.sent().iter().map(|m| m["text"].clone()).collect();
    let limit = "Достигнут лимит подписки. Сообщение остаётся в очереди.";
    assert_eq!(texts, [limit]);
}

#[tokio::test]
async fn typing_is_shown_while_an_agent_has_a_turn_and_no_longer() {
    let w = world();
    w.link("cap", 1);
    w.group(-100, "group:eng", &[1]);
    w.engine
        .change(|s| {
            let link = s.links.get_mut("cap").unwrap();
            link.topics.insert("ada".into(), 31);
        })
        .unwrap();
    let busy = Arc::new(AtomicBool::new(true));
    let now = Arc::clone(&busy);
    w.company.respond(move |m, sub, body| {
        let writing: &[&str] = if now.load(Ordering::SeqCst) {
            &["ada"]
        } else {
            &[]
        };
        if sub == "writing" {
            return Ok((200, json!({"writing": writing})));
        }
        if sub.ends_with("/feed") {
            return Ok((200, json!({"messages": [], "writing": writing})));
        }
        default_company(m, sub, body)
    });
    let typed = || w.bot.of("sendChatAction");
    w.engine.work_once().await;
    assert_eq!(
        typed(),
        [
            json!({"chat_id": 1, "message_thread_id": 31, "action": "typing"}),
            json!({"chat_id": -100, "message_thread_id": 77, "action": "typing"}),
        ]
    );
    w.advance(1_000);
    w.engine.work_once().await;
    assert_eq!(typed().len(), 2, "said again only when it runs out");
    w.advance(4_000);
    w.engine.work_once().await;
    assert_eq!(typed().len(), 4);
    busy.store(false, Ordering::SeqCst);
    w.advance(4_000);
    w.engine.work_once().await;
    assert_eq!(typed().len(), 4);
}

#[tokio::test]
async fn the_lounge_starts_empty_and_a_department_brings_its_last_lines() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    let said = Arc::new(AtomicBool::new(false));
    let later = Arc::clone(&said);
    w.company.respond(move |m, sub, body| {
        if sub == "groups" {
            return Ok((
                200,
                json!({"groups": [{"id": "crew", "name": "Crew lounge"}, {"id": "eng", "name": "Dept eng"}]}),
            ));
        }
        if sub.ends_with("/feed") {
            let id = if later.load(Ordering::SeqCst) { "new" } else { "old" };
            let after = body.as_ref().and_then(|b| b["after"].as_str());
            let line = feed_line(id, id, app_core::relay::LineAuthor::Agent("ada"));
            let lines = if after == Some(id) { vec![] } else { vec![line] };
            return Ok((200, json!({"messages": lines, "cursor": id})));
        }
        default_company(m, sub, body)
    });
    press(&w).await;
    w.run().await;
    said.store(true, Ordering::SeqCst);
    w.advance(60_000);
    w.run().await;
    let sent = w.bot.sent();
    let group = sent.iter().filter(|m| m["chat_id"] == -100);
    let in_lounge: Vec<&str> = group
        .clone()
        .filter(|m| m.get("message_thread_id").is_none())
        .filter_map(|m| m["text"].as_str())
        .collect();
    assert_eq!(in_lounge, ["Agent ada\nnew"]);
    assert_eq!(
        group.count(),
        3,
        "the department had its last line too: {sent:?}"
    );
}

#[tokio::test]
async fn a_personal_topic_is_named_by_the_name_and_the_role() {
    let w = world();
    w.dir.agents.lock().unwrap()[1].role = "дежурный инженер".into();
    a_supergroup_of_the_owner(&w);
    press(&w).await;
    let names: Vec<Value> = w
        .bot
        .of("createForumTopic")
        .into_iter()
        .filter(|p| p["chat_id"] == 1)
        .map(|p| p["name"].clone())
        .collect();
    assert!(
        names.contains(&json!("Agent ada · дежурный инженер")),
        "{names:?}"
    );
    assert!(names.contains(&json!("Agent bo")), "{names:?}");
}

#[path = "audit.rs"]
mod audit;
