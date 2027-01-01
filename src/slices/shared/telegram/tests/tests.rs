//! Tests of shared/telegram against a stand-in Bot API, a stand-in company and an in-memory store.
//! Nothing here reaches the network, Telegram or a real token.

use super::bot::{BotError, token_id};
use app_platform::ports::incoming::{Carry, Receive};
use super::engine::{Agent, Company, Core, Directory, Engine, Fut, Keep, Parts, Reach};
use super::model::{Nick, Person, State, nick_of};
use super::routes;
use app_core::access::{Access, Principal};
use app_platform::aicore::Refused;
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
    time::Duration,
};
use tower::ServiceExt;

const BOT: i64 = 999;
const TOKEN: &str = "999:ABCdefGHIjklMNOpqrSTUvwxYZ0123456789";

// ----- stand-ins -----

#[derive(Default)]
struct MemKeep {
    state: Mutex<State>,
    full: AtomicBool,
}

impl Keep for MemKeep {
    fn load(&self) -> Result<State, ()> {
        Ok(self.state.lock().unwrap().clone())
    }
    fn save(&self, state: &State) -> Result<(), ()> {
        if self.full.load(Ordering::SeqCst) {
            return Err(());
        }
        *self.state.lock().unwrap() = state.clone();
        Ok(())
    }
}

/// The core's connections: each with its last revision and whether it is on.
#[derive(Default)]
struct FakeCore {
    /// Telegram behind the adapter.
    bot: Arc<FakeBot>,
    asked: Mutex<Vec<(&'static str, Value)>>,
    connections: Mutex<BTreeMap<String, (u64, bool)>>,
    /// The token is one Telegram does not take.
    wrong_token: AtomicBool,
    /// The program does not answer.
    away: AtomicBool,
    /// The core's error to every send, as of a full disk.
    failing: Mutex<Option<&'static str>>,
    /// Sends whose topic is gone, by `outgoing_id`.
    gone: Mutex<Vec<Value>>,
    /// The core is still sending: it says `unknown` of every send.
    sending: AtomicBool,
    /// Why Telegram was last not heard, as the core tells it.
    reason: Mutex<Option<&'static str>>,
}

impl FakeCore {
    fn way(self: &Arc<Self>) -> Core {
        let core = Arc::clone(self);
        Arc::new(move |op, body| {
            let answer = core.answer(op, &body);
            core.asked.lock().unwrap().push((op, body));
            Box::pin(async move { answer })
        })
    }

    fn asked(&self, op: &str) -> Vec<Value> {
        let asked = self.asked.lock().unwrap();
        let of = asked.iter().filter(|(o, _)| *o == op);
        of.map(|(_, body)| body.clone()).collect()
    }

    fn on(&self, connection: &str) -> bool {
        let connections = self.connections.lock().unwrap();
        connections.get(connection).is_some_and(|(_, on)| *on)
    }

    fn answer(&self, op: &str, body: &Value) -> Result<Value, Refused> {
        let refused = |code: &str| Refused {
            code: code.into(),
            why: String::new(),
            retryable: code == "away",
        };
        if self.away.load(Ordering::SeqCst) {
            return Err(refused("away"));
        }
        if let Some(code) = *self.failing.lock().unwrap()
            && op == "channel.send"
        {
            return Err(refused(code));
        }
        // What the core takes as an id (`validate_identifier` of its platform).
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        for key in ["connection_id", "agent_id", "outgoing_id", "request_id"] {
            let bad = |id: &str| id.len() > 128 || !id.chars().all(plain);
            if body[key].as_str().is_some_and(bad) {
                return Err(refused("invalid_request"));
            }
        }
        let id = body["connection_id"].as_str().unwrap().to_owned();
        let revision = body["revision"].as_u64();
        let mut connections = self.connections.lock().unwrap();
        match op {
            "channel.status"
                if body["outgoing_id"].is_string() && self.sending.load(Ordering::Relaxed) =>
            {
                Ok(json!({"status": "unknown"}))
            }
            "channel.status" if self.gone.lock().unwrap().contains(&body["outgoing_id"]) => {
                Ok(json!({"status": "rejected", "reason": "topic_gone"}))
            }
            "channel.status" if body["outgoing_id"].is_string() => {
                Ok(json!({"status": "sent", "receipt": {"message_id": 9}}))
            }
            "channel.status" => {
                let (revision, on) = *connections.get(&id).ok_or_else(|| refused("not_found"))?;
                let reason = *self.reason.lock().unwrap();
                let status = match (on, reason) {
                    (false, _) => "disconnected",
                    (true, Some("token_revoked")) => "auth_required",
                    (true, Some(_)) => "retry",
                    (true, None) => "ok",
                };
                Ok(json!({"revision": revision, "status": status, "reason": reason}))
            }
            "channel.connect" | "channel.disconnect" => {
                let revision = revision.unwrap();
                let last = connections.get(&id).map_or(0, |c| c.0);
                if revision <= last {
                    return Err(refused("conflict"));
                }
                connections.insert(id, (revision, op == "channel.connect"));
                Ok(json!({}))
            }
            "channel.send" => Ok(json!({"status": "not_sent"})),
            "channel.manage" => {
                if self.wrong_token.load(Ordering::SeqCst) {
                    return Ok(json!({"status": "auth_required"}));
                }
                let bot: i64 = id.strip_prefix("telegram-").unwrap().parse().unwrap();
                Ok(self.bot.receipt(bot, body["action"].as_str().unwrap(), &body["args"]))
            }
            _ => Err(refused("unknown_operation")),
        }
    }
}

/// A method, and what happens during its call.
type Meanwhile = (&'static str, Box<dyn FnOnce() + Send>);

#[derive(Default)]
struct FakeBot {
    calls: Mutex<Vec<(String, Value)>>,
    /// Telegram ids present in every group.
    members: Mutex<BTreeSet<i64>>,
    /// One-shot failures, by method, in order.
    failures: Mutex<Vec<(String, BotError)>>,
    /// Results that replace the default ones, by method.
    results: Mutex<BTreeMap<String, Value>>,
    next_id: AtomicI64,
    /// Runs once, while the first call of this method is still on its way back.
    meanwhile: Mutex<Option<Meanwhile>>,
}

impl FakeBot {
    fn of(&self, method: &str) -> Vec<Value> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _)| m == method)
            .map(|(_, p)| p.clone())
            .collect()
    }
    fn fail(&self, method: &str, code: Option<u16>) {
        let failure = (method.into(), BotError { code });
        self.failures.lock().unwrap().push(failure);
    }
    fn meanwhile(&self, method: &'static str, f: impl FnOnce() + Send + 'static) {
        *self.meanwhile.lock().unwrap() = Some((method, Box::new(f)));
    }
    fn result(&self, method: &str, value: Value) {
        self.results.lock().unwrap().insert(method.into(), value);
    }
    /// One call as the adapter answers it: recorded, then what Telegram said of it.
    fn receipt(&self, bot: i64, action: &str, params: &Value) -> Value {
        let call = (action.to_owned(), params.clone());
        self.calls.lock().unwrap().push(call);
        let answer = self.answer(action, params);
        let due = self.meanwhile.lock().unwrap().take_if(|m| m.0 == action);
        if let Some((_, f)) = due {
            f();
        }
        match answer {
            Ok(mut result) => {
                if action == "get_me" {
                    result["id"] = json!(bot);
                }
                json!({"status": "ok", "result": result})
            }
            Err(BotError { code: Some(401) }) => json!({"status": "auth_required"}),
            Err(BotError { code: Some(429) }) => {
                json!({"status": "retry", "reason": "rate_limited"})
            }
            Err(BotError { code: None }) => {
                json!({"status": "retry", "reason": "telegram_unreachable"})
            }
            Err(_) => json!({"status": "rejected"}),
        }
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
            "get_me" => json!({"id": BOT, "is_bot": true, "username": "hornbot",
                "has_topics_enabled": !self.of("enable_private_topics").is_empty()}),
            "get_chat" => json!({"id": params["chat_id"], "type": "supergroup", "is_forum": true}),
            "get_chat_member" => {
                let user = params["user_id"].as_i64().unwrap_or_default();
                if user == BOT {
                    json!({"status": "administrator", "can_manage_topics": true})
                } else if self.members.lock().unwrap().contains(&user) {
                    json!({"status": "member"})
                } else {
                    json!({"status": "left"})
                }
            }
            "create_forum_topic" => json!({"message_thread_id": next}),
            _ => json!(true),
        })
    }
}

/// shared/message-media: what was kept, and the files it gives back by id.
#[derive(Default)]
struct FakeMedia {
    kept: Mutex<Vec<Value>>,
    files: Mutex<BTreeMap<String, Value>>,
}

impl FakeMedia {
    fn receive(self: &Arc<Self>) -> Receive {
        let media = Arc::clone(self);
        Arc::new(move |_, input| {
            let mut kept = media.kept.lock().unwrap();
            kept.push(input.clone());
            let id = format!("{:032x}", kept.len());
            let name = input["name"].clone();
            Ok(json!({"outcome": "received", "id": id, "name": name,
                      "type": input["type"], "size": 3}))
        })
    }

    fn carry(self: &Arc<Self>) -> Carry {
        let media = Arc::clone(self);
        Arc::new(move |input| {
            let files = media.files.lock().unwrap();
            let found = files.get(input["id"].as_str().unwrap());
            let gone = json!({"outcome": "refused", "reason": "media_not_found"});
            Ok(found.cloned().unwrap_or(gone))
        })
    }
}

#[derive(Default)]
struct FakeDir {
    agents: Mutex<Vec<Agent>>,
    orchestrator: Mutex<Option<String>>,
    departments: Mutex<Vec<Team>>,
    people: Mutex<BTreeMap<String, Person>>,
    /// Membership of this build offers no `person`: that is no answer.
    no_person: AtomicBool,
}

impl Directory for FakeDir {
    fn agents(&self) -> Option<Vec<Agent>> {
        Some(self.agents.lock().unwrap().clone())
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
        let person = self.person(member_id)?;
        let known = self.agents.lock().unwrap().iter().any(|a| a.id == agent_id);
        Some(
            person.active
                && known
                && (person.owner
                    || self.orchestrator.lock().unwrap().as_deref() == Some(agent_id)
                    || self.departments.lock().unwrap().iter().any(|t| {
                        t.person_ids.contains(member_id) && t.agent_ids.contains(agent_id)
                    })),
        )
    }
    fn reachable(&self, member_id: &str) -> Option<Reach> {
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

/// A department as the stand-in membership keeps it: who is in it, which Telegram itself never sees.
#[derive(Clone)]
struct Team {
    agent_ids: BTreeSet<String>,
    person_ids: BTreeSet<String>,
}

type Responder = Box<dyn FnMut(&Method, &str, &Option<Value>) -> Result<(u16, Value), ()> + Send>;

struct FakeCompany {
    respond: Mutex<Responder>,
    /// The groups a person sees in Communications, where a test tells them apart: id and name.
    seen: Mutex<BTreeMap<String, Vec<(&'static str, &'static str)>>>,
    /// The number of the chat's news, as its summary names it.
    news: tokio::sync::watch::Sender<u64>,
}

impl FakeCompany {
    fn new() -> Self {
        Self {
            respond: Mutex::new(Box::new(default_company)),
            seen: Mutex::default(),
            news: tokio::sync::watch::Sender::new(1),
        }
    }
    fn respond(
        &self,
        f: impl FnMut(&Method, &str, &Option<Value>) -> Result<(u16, Value), ()> + Send + 'static,
    ) {
        *self.respond.lock().unwrap() = Box::new(f);
    }
}

fn default_company(_method: &Method, sub: &str, _body: &Option<Value>) -> Result<(u16, Value), ()> {
    Ok(if sub == "groups" {
        (
            200,
            json!({"groups": [{"id": "eng", "name": "Dept eng"}, {"id": "ops", "name": "Dept ops"}]}),
        )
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
            if sub == "groups"
                && let Some(seen) = self.0.seen.lock().unwrap().get(&person.id)
            {
                let seen = seen.iter().map(|(id, name)| json!({"id": id, "name": name}));
                return Ok((200, json!({"groups": seen.collect::<Vec<_>>()})));
            }
            // The summary holds the one who has seen its newest until there is something new, as the chat's does.
            let seen = sub.strip_prefix("summary?after=").map(str::parse::<u64>);
            if sub == "summary" || seen.is_some() {
                let mut news = self.0.news.subscribe();
                if seen == Some(Ok(*news.borrow_and_update())) {
                    let _ = tokio::time::timeout(Duration::from_secs(20), news.changed()).await;
                }
                let revision = *news.borrow();
                let mut told = (self.0.respond.lock().unwrap())(&method, "summary", &body)
                    .map_or_else(|()| json!({}), |(_, told)| told);
                told["revision"] = json!(revision);
                return Ok((200, told));
            }
            (self.0.respond.lock().unwrap())(&method, &sub, &body)
        })
    }
}

struct World {
    media: Arc<FakeMedia>,
    engine: Arc<Engine>,
    keep: Arc<MemKeep>,
    core: Arc<FakeCore>,
    bot: Arc<FakeBot>,
    dir: Arc<FakeDir>,
    company: Arc<FakeCompany>,
    clock: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
}

fn agent(id: &str) -> Agent {
    Agent {
        id: id.into(),
        name: format!("Agent {id}"),
        role: String::new(),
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
    let media = Arc::new(FakeMedia::default());
    let dir = Arc::new(FakeDir::default());
    let company = Arc::new(FakeCompany::new());
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let paused = Arc::new(AtomicBool::new(false));
    *dir.agents.lock().unwrap() = vec![agent("mira"), agent("ada"), agent("bo")];
    *dir.orchestrator.lock().unwrap() = Some("mira".into());
    *dir.departments.lock().unwrap() =
        vec![department(&["ada"], &["eve"]), department(&["bo"], &["oz"])];
    *dir.people.lock().unwrap() = BTreeMap::from([
        ("cap".into(), person(true, true)),
        ("eve".into(), person(true, false)),
        ("oz".into(), person(true, false)),
    ]);
    let c = Arc::clone(&clock);
    let p = Arc::clone(&paused);
    let core = Arc::new(FakeCore {
        bot: Arc::clone(&bot),
        ..FakeCore::default()
    });
    core.connections
        .lock()
        .unwrap()
        .insert("telegram-999".into(), (1, true));
    let engine = Engine::new(Parts {
        keep: keep.clone(),
        core: core.way(),
        directory: dir.clone(),
        receive: media.receive(),
        carry: media.carry(),
        clock: Arc::new(move || c.load(Ordering::SeqCst)),
        paused: Arc::new(move || p.load(Ordering::SeqCst)),
    })
    .unwrap();
    engine
        .change(|s| {
            s.connected = true;
            s.set_bot(BOT, "hornbot")
        })
        .unwrap();
    engine.attach(Arc::new(CompanyRef(Arc::clone(&company))));
    World {
        media,
        engine,
        keep,
        core,
        bot,
        dir,
        company,
        clock,
        paused,
    }
}

impl World {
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
    /// A group bound to `conversation` with topic 77, `members` in it by Telegram id.
    fn group(&self, chat: i64, conversation: &str, members: &[i64]) {
        self.engine
            .change(|s| {
                let g = s.groups.entry(chat.to_string()).or_default();
                let thread = 77 + g.topics.len() as i64;
                let topic = g.topics.entry(conversation.into()).or_default();
                topic.thread_id = Some(thread);
            })
            .unwrap();
        self.bot.members.lock().unwrap().extend(members);
    }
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
    let word = |username: &str, tg: i64| {
        let now = w.now();
        w.engine.change(|s| s.bind(username, tg, now)).unwrap();
    };
    word("Eve_A", 501);
    assert_eq!(w.state().links["eve"].telegram_id, 501);
    // Renamed: still theirs. The old nick taken by somebody else: a stranger.
    word("eve_new", 501);
    word("eve_a", 666);
    assert_eq!(w.state().links["eve"].telegram_id, 501);
    assert_eq!(w.state().links.len(), 1);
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
    let now = w.now();
    w.engine.change(|s| s.bind("eve_a", 502, now)).unwrap();
    assert!(w.state().links.contains_key("oz"));
    assert_eq!(put("/nick/oz", "", "oz", false).await.0, 200);
    assert!(w.state().links.is_empty() && !w.state().nicks.contains_key("oz"));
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
        "get_me",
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
        w.bot.fail("get_chat", Some(code));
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
        w.bot.of("create_forum_topic").len() - private_topics_made(&w),
        2
    );
}

#[tokio::test]
async fn a_press_says_what_the_supergroup_lacks() {
    let w = world();
    assert_eq!(press(&w).await, "not_linked");
    w.link("cap", 1);
    assert_eq!(press(&w).await, Value::Null);
    a_supergroup_of_the_owner(&w);
    w.bot
        .result("get_chat", json!({"type": "supergroup", "is_forum": false}));
    assert_eq!(press(&w).await, "not_forum");
    w.bot.results.lock().unwrap().clear();
    w.bot.result("get_chat_member", json!({"status": "member"}));
    assert_eq!(press(&w).await, "bot_not_admin");
    w.bot.result(
        "get_chat_member",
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
    let made = w.bot.of("create_forum_topic");
    assert!(
        made.iter().all(|p| p["chat_id"] == 1),
        "private topics only"
    );
}

#[tokio::test]
async fn a_lost_topic_answer_is_made_again_by_the_next_press() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.bot.fail("create_forum_topic", None);
    assert_eq!(press(&w).await, "telegram_unreachable");
    assert_eq!(press(&w).await, json!(null));
    assert_eq!(w.state().groups["-100"].topics.len(), 2);
}

#[tokio::test]
async fn adding_the_bot_to_a_group_is_enough() {
    let w = world();
    w.link("cap", 1);
    w.bot.members.lock().unwrap().insert(1);
    assert_eq!(press(&w).await, Value::Null);
    let seen = |added_by: Option<i64>| {
        w.engine
            .change(|s| s.seen_group(-100, "Ship".into(), true, added_by))
            .unwrap();
    };
    // A stranger puts the bot into their group; the owner promoting it there does not make it theirs.
    seen(Some(777));
    seen(None);
    assert_eq!(press(&w).await, "not_added_by_owner");
    assert!(w.state().groups["-100"].topics.is_empty());
    seen(Some(1));
    assert_eq!(press(&w).await, Value::Null);
    assert_eq!(w.state().groups["-100"].topics.len(), 2);
    assert_eq!(
        w.bot.of("enable_private_topics"),
        [json!({})]
    );
    assert!(!w.state().links["cap"].topics.is_empty());
}

#[tokio::test]
async fn the_page_tells_how_the_core_hears_telegram() {
    let w = world();
    let app = routes(Arc::clone(&w.engine));
    let status = || async {
        let view = call(&app, Method::GET, "/", None, "cap", true).await.1;
        view["status"].as_str().unwrap().to_owned()
    };
    assert_eq!(status().await, "running");
    for reason in ["token_revoked", "bot_taken", "telegram_unreachable"] {
        *w.core.reason.lock().unwrap() = Some(reason);
        assert_eq!(status().await, reason);
    }
    w.core.away.store(true, Ordering::SeqCst);
    assert_eq!(status().await, "telegram_unreachable");
}

#[tokio::test]
async fn disconnecting_keeps_the_bots_groups_and_topics() {
    let w = world();
    w.link("cap", 500);
    w.group(-100, "group:eng", &[500]);
    w.engine
        .change(|s| {
            let link = s.links.get_mut("cap").unwrap();
            link.topics.insert("mira".into(), 9);
        })
        .unwrap();
    let app = routes(Arc::clone(&w.engine));
    let off = || call(&app, Method::DELETE, "/bot", None, "cap", true);

    // A core that does not answer leaves everything as it was.
    w.core.away.store(true, Ordering::SeqCst);
    assert_eq!(off().await.1["error"], "telegram_unreachable");
    w.core.away.store(false, Ordering::SeqCst);
    assert!(w.state().connected && w.core.on("telegram-999"));

    assert_eq!(off().await.0, 200);
    assert!(!w.state().connected && !w.core.on("telegram-999"));
    let (_, view) = call(&app, Method::GET, "/", None, "cap", true).await;
    assert_eq!((&view["status"], &view["bot"]), (&json!("idle"), &Value::Null));

    let put = Some(json!({"token": TOKEN}));
    let on = call(&app, Method::PUT, "/bot", put, "cap", true).await;
    assert_eq!(on.0, 200);
    let state = w.state();
    let topic = &state.groups["-100"].topics["group:eng"];
    assert_eq!(topic.thread_id, Some(77));
    assert_eq!(state.links["cap"].topics["mira"], 9);
}

#[tokio::test]
async fn another_bot_starts_clean_and_the_same_bot_keeps_its_topics() {
    let w = world();
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.engine
        .change(|s| {
            let link = s.links.get_mut("eve").unwrap();
            link.topics.insert("mira".into(), 9);
        })
        .unwrap();
    w.engine.change(|s| s.set_bot(BOT, "hornbot")).unwrap();
    assert_eq!(w.state().links["eve"].topics["mira"], 9);
    w.engine.change(|s| s.set_bot(1234, "otherbot")).unwrap();
    let state = w.state();
    assert!(state.groups.is_empty());
    assert!(state.links["eve"].topics.is_empty());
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
async fn a_lost_topic_of_a_department_that_is_gone_is_dropped() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.group(-100, "group:gone", &[1]);
    w.group(-100, "group:eng", &[1]);
    w.engine
        .change(|s| {
            let g = s.groups.get_mut("-100").unwrap();
            g.topics.get_mut("group:gone").unwrap().thread_id = None;
        })
        .unwrap();
    assert_eq!(press(&w).await, Value::Null);
    assert!(!w.state().groups["-100"].topics.contains_key("group:gone"));
    assert!(w.state().groups["-100"].topics.contains_key("group:eng"));
}

// ----- what happens while the topics are being made -----

/// The company is paused, or the bot is disconnected, while the first topic is on its way.
fn stop_at_the_first_topic(w: &World, how: &str) {
    let (paused, engine) = (Arc::clone(&w.paused), Arc::clone(&w.engine));
    let pause = how == "pause";
    w.bot.meanwhile("create_forum_topic", move || {
        if pause {
            paused.store(true, Ordering::SeqCst);
        } else {
            engine.change(|s| s.connected = false).unwrap();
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
        assert_eq!(w.bot.of("create_forum_topic").len(), 1, "{how}");
        let topic = &w.state().groups["-100"].topics["group:eng"];
        assert!(topic.thread_id.is_some(), "{how}: made by the same bot");

        w.paused.store(false, Ordering::SeqCst);
        w.engine.change(|s| s.connected = true).unwrap();
        press(&w).await;
        // Two groups and three agents of the owner, each once.
        assert_eq!(w.bot.of("create_forum_topic").len(), 5, "{how}");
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
        assert_eq!(w.bot.of("create_forum_topic").len(), 1, "{how}");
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
            w.bot.fail("create_forum_topic", Some(400));
            w.bot.fail("create_forum_topic", None);
        }
        let engine = Arc::clone(&w.engine);
        w.bot.meanwhile("create_forum_topic", move || {
            engine.change(|s| s.set_bot(1234, "otherbot")).unwrap();
        });
        w.engine.keep_up().await;
        assert_eq!(w.bot.of("create_forum_topic").len(), 1, "{refused}");
        assert!(w.state().links["eve"].topics.is_empty(), "{refused}");
        assert_eq!(*w.engine.lacking.lock().unwrap(), None, "{refused}");
    }
}

/// The walk broken off says nothing about what is lacking: what was said before stands.
#[tokio::test]
async fn a_walk_broken_off_does_not_say_what_is_lacking() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.bot.fail("create_forum_topic", None);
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
    w.bot.meanwhile("create_forum_topic", move || {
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
    w.bot.meanwhile("remove_chat_member", move || {
        paused.store(true, Ordering::SeqCst);
    });
    press(&w).await;
    assert_eq!(w.bot.of("remove_chat_member").len(), 1);
    w.paused.store(false, Ordering::SeqCst);
    press(&w).await;
    assert_eq!(w.bot.of("remove_chat_member").len(), 2);
}

// ----- private topics (R1) -----

/// A person's message outside the topics would make a new one each time.
#[tokio::test]
async fn a_bot_whose_people_may_make_topics_is_set_right() {
    let w = world();
    w.link("cap", 1);
    w.bot.result(
        "get_me",
        json!({"id": BOT, "is_bot": true, "username": "hornbot", "has_topics_enabled": true,
            "allows_users_to_create_topics": true}),
    );
    press(&w).await;
    assert_eq!(w.bot.of("enable_private_topics"), [json!({})]);
}

#[tokio::test]
async fn the_personal_topics_of_each_linked_person_are_made_once() {
    let w = world();
    w.link("eve", 501);
    a_supergroup_of_the_owner(&w);
    topics_on(&w);
    press(&w).await;
    assert!(w.bot.of("enable_private_topics").is_empty(), "the bot has topics");
    let agents: BTreeSet<String> = w.state().links["eve"].topics.keys().cloned().collect();
    assert_eq!(
        agents,
        BTreeSet::from(["mira".to_owned(), "ada".to_owned()])
    );
    assert!(!w.state().links["cap"].topics.is_empty());
    let made = w.bot.of("create_forum_topic").len();
    press(&w).await;
    assert_eq!(w.bot.of("create_forum_topic").len(), made);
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
async fn the_owner_connects_a_bot_and_the_token_goes_to_the_core_and_nowhere_else() {
    let w = world();
    w.core.connections.lock().unwrap().clear();
    w.engine
        .change(|s| {
            s.bot = None;
            s.connected = false;
        })
        .unwrap();
    let app = routes(Arc::clone(&w.engine));
    let put = |who: &'static str, owner: bool, token: &'static str| {
        let app = app.clone();
        let body = Some(json!({ "token": token }));
        async move { call(&app, Method::PUT, "/bot", body, who, owner).await }
    };
    assert_eq!(put("eve", false, TOKEN).await.0, 403);
    assert_eq!(put("cap", true, "not a token").await.1["error"], "token_invalid");
    assert!(
        w.core.asked.lock().unwrap().is_empty(),
        "a malformed token never leaves the ship"
    );
    w.core.wrong_token.store(true, Ordering::SeqCst);
    assert_eq!(put("cap", true, TOKEN).await.1["error"], "token_invalid");
    assert!(!w.core.on("telegram-999"), "a refused token is not left polling");
    w.core.wrong_token.store(false, Ordering::SeqCst);
    let (status, out) = put("cap", true, TOKEN).await;
    assert_eq!((status, out), (200, json!({"bot": {"username": "hornbot"}})));
    assert!(w.core.on("telegram-999"));
    let connect = w.core.asked("channel.connect");
    assert_eq!(connect.last().unwrap()["config"]["bot_token"], TOKEN);
    let actions = w.core.asked("channel.manage");
    assert_eq!(actions.last().unwrap()["action"], "delete_webhook");
    let saved = serde_json::to_string(&*w.keep.state.lock().unwrap()).unwrap();
    assert!(!saved.contains(TOKEN));
    let (_, view) = call(&app, Method::GET, "/", None, "cap", true).await;
    assert!(!view.to_string().contains(TOKEN));
    assert_eq!(view["bot"]["username"], "hornbot");
}

#[tokio::test]
async fn another_bot_takes_the_place_of_the_former_and_only_once_it_is_kept() {
    let w = world();
    let app = routes(Arc::clone(&w.engine));
    let other = "654321:ZYXwvuTSRqpoNMLkjiHGFedcBA9876543210";
    let on = || {
        let put = Some(json!({"token": other}));
        call(&app, Method::PUT, "/bot", put, "cap", true)
    };
    w.keep.full.store(true, Ordering::SeqCst);
    assert_eq!(on().await.1["error"], "storage_unavailable");
    assert!(w.core.on("telegram-999") && !w.core.on("telegram-654321"));
    assert_eq!(w.state().bot.unwrap().id, BOT);
    w.keep.full.store(false, Ordering::SeqCst);
    assert_eq!(on().await.0, 200);
    assert!(!w.core.on("telegram-999") && w.core.on("telegram-654321"));
    assert_eq!(w.state().bot.unwrap().id, 654321);
}

#[test]
fn only_a_token_as_botfather_gives_it_has_the_shape() {
    assert_eq!(token_id(TOKEN), Some(BOT));
    for typed in ["123:short", "abc:ABCdefGHIjklMNOpqrSTUvwxYZ", ""] {
        assert_eq!(token_id(typed), None, "{typed}");
    }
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
fn the_record_is_kept_in_the_slices_own_file() {
    let temp = std::env::temp_dir().join(format!("tg-files-{}", std::process::id()));
    let state = app_platform::storage::Store::new(temp.clone(), 1 << 20)
        .for_slice("shared/telegram")
        .unwrap();
    let files = super::live::Files { state };
    let mut s = State::default();
    s.set_bot(BOT, "hornbot");
    files.save(&s).unwrap();
    assert_eq!(files.load().unwrap().bot.unwrap().username, "hornbot");
    std::fs::remove_dir_all(temp).unwrap();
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
    w.bot.fail("create_forum_topic", None);
    assert_eq!(press(&w).await, "telegram_unreachable");
    assert!(w.state().links["cap"].topics.is_empty());
    press(&w).await;
    assert!(!w.state().links["cap"].topics.is_empty());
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
    assert_eq!(w.bot.of("remove_chat_member"), [gone]);
    // Invited again by the owner, they stay.
    press(&w).await;
    assert_eq!(w.bot.of("remove_chat_member").len(), 1);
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
    assert_eq!(w.bot.of("remove_chat_member").len(), 2);
}

#[tokio::test]
async fn a_bot_without_the_right_to_remove_says_who_is_still_in_the_group() {
    let w = world();
    eve_leaves_a_group(&w).await;
    w.bot.fail("remove_chat_member", Some(400));
    assert_eq!(press(&w).await, Value::Null);
    assert_eq!(*w.engine.still_in.lock().unwrap(), ["eve"]);
    // Once the right is given, it is done by itself.
    press(&w).await;
    assert!(w.engine.still_in.lock().unwrap().is_empty());
    assert_eq!(w.bot.of("remove_chat_member").len(), 2);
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
    let banned = w.bot.of("remove_chat_member");
    assert_eq!(banned.last(), Some(&json!({"chat_id": -200, "user_id": 2})));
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
async fn the_lounge_is_the_general_topic() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    with_the_lounge(&w);
    press(&w).await;
    assert_eq!(w.bot.of("edit_general_forum_topic").len(), 1);
    let made: Vec<Value> = w.bot.of("create_forum_topic");
    assert_eq!(made.iter().filter(|p| p["chat_id"] == -100).count(), 1);
}

#[tokio::test]
async fn a_ship_with_no_language_names_its_lounge_as_the_captains_telegram_speaks() {
    let w = world();
    w.link("cap", 1);
    w.engine
        .change(|s| s.links.get_mut("cap").unwrap().lang = "ru".into())
        .unwrap();
    a_supergroup_of_the_owner(&w);
    with_the_lounge(&w);
    press(&w).await;
    assert_eq!(w.bot.of("edit_general_forum_topic")[0]["name"], "Курилка");
}

#[tokio::test]
async fn a_personal_topic_is_named_by_the_name_and_the_role() {
    let w = world();
    w.dir.agents.lock().unwrap()[1].role = "дежурный инженер".into();
    a_supergroup_of_the_owner(&w);
    press(&w).await;
    let names: Vec<Value> = w
        .bot
        .of("create_forum_topic")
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
#[path = "talk.rs"]
mod talk;
#[path = "feed.rs"]
mod feed;
#[path = "groups.rs"]
mod groups;
#[path = "words.rs"]
mod words;
#[path = "files.rs"]
mod files;
#[path = "reactions.rs"]
mod reactions;

#[tokio::test]
async fn the_tool_connects_the_bot_as_the_page_does_and_never_says_the_token() {
    let w = world();
    w.engine.change(|s| s.connected = false).unwrap();
    let secret = |name: &str| (name == "Bot").then(|| TOKEN.to_owned());
    let ask = json!({"key": "Bot"});
    let refused = super::connected(&w.engine, &ask, || false, secret).await;
    assert_eq!(refused["refused"], "A member asked, and this is the captain's.");
    let lost = super::connected(&w.engine, &json!({"key": "Gone"}), || true, secret).await;
    assert_eq!(lost["refused"], "The vault gave no record named \"Gone\".");
    assert!(w.core.asked("channel.connect").is_empty());
    let done = super::connected(&w.engine, &ask, || true, secret).await;
    assert_eq!(done["done"], "The bot @hornbot is connected.");
    assert_eq!(w.core.asked("channel.connect").len(), 1);
    assert!(!format!("{refused}{lost}{done}").contains(TOKEN));
}
