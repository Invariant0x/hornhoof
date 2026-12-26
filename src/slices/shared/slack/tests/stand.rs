//! The stand of the tests: the engine and the router over the doors of `fakes.rs`, and the helpers that make
//! requests and scenes. An unexpected call to Slack is counted and answered with an error; every test says
//! it is zero.

use super::super::{
    engine::{Engine, Keep, Parts, Reach},
    model::{App, Link},
    routes,
    web::WebError,
};
pub use super::fakes::*;
pub use super::helpers::*;
use app_core::access::{Access, Principal};
use axum::{
    Extension, Router,
    body::{Body, to_bytes},
    http::{Request, header},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tower::ServiceExt;

/// A token as the tests have it: synthetic, never a real one.
pub const TOKEN: &str = "xoxb-1-1-test-token-value";
pub const START: u64 = 1_700_000_000_000;

pub struct Stand {
    pub engine: Arc<Engine>,
    pub fake: Arc<Fake>,
    pub memory: Arc<Memory>,
    pub people: Arc<People>,
    pub inbox: Arc<Inbox>,
    pub clock: Arc<AtomicU64>,
    pub paused: Arc<AtomicBool>,
    pub app: Router,
    pub brought: Brought,
}

impl Stand {
    pub fn new() -> Self {
        Self::with(true)
    }

    /// `hold`: whether the installation has a private place for the token.
    pub fn with(hold: bool) -> Self {
        let fake = Arc::new(Fake::default());
        let memory = Memory::new(hold);
        let people = Arc::new(People::default());
        let inbox = Arc::new(Inbox::default());
        *lock(&inbox.people) = people.clone();
        let clock = Arc::new(AtomicU64::new(START));
        let paused = Arc::new(AtomicBool::new(false));
        let (tick, flag, count) = (clock.clone(), paused.clone(), Arc::new(AtomicU64::new(0)));
        let brought = Brought::default();
        let engine = Engine::new(Parts {
            keep: memory.clone(),
            clients: clients(&fake),
            directory: people.clone(),
            clock: Arc::new(move || tick.load(Ordering::Relaxed)),
            random: Arc::new(move || [(count.fetch_add(1, Ordering::Relaxed) % 200) as u8 + 1; 16]),
            paused: Arc::new(move || flag.load(Ordering::Relaxed)),
            receive: attachments(&brought),
            carry: carried(),
        })
        .unwrap_or_else(|_| panic!("the stand's memory always loads"));
        engine.attach(inbox.clone());
        let app = routes(engine.clone());
        Self {
            engine,
            fake,
            memory,
            people,
            inbox,
            clock,
            paused,
            app,
            brought,
        }
    }

    pub fn advance(&self, ms: u64) {
        self.clock.fetch_add(ms, Ordering::Relaxed);
    }

    /// Anna and the other members, owner and not, are people of the company before a test begins.
    pub fn connect_app(&self) {
        self.fake
            .set("reactions.list", Ok(json!({ "ok": true, "items": [] })));
        self.memory
            .set_token(Some(TOKEN))
            .unwrap_or_else(|_| panic!("the stand holds secrets"));
        let _ = self.engine.change(|s| {
            s.app = Some(App {
                team_id: "T1".into(),
                team: "Crew".into(),
                url: "https://crew.slack.com/".into(),
                bot_user_id: "U0BOT".into(),
                bot_name: "hornhoof".into(),
                connected_at: START,
                connections: 1,
                no_files: false,
            });
        });
    }

    /// A linked person without the round trip through Slack.
    pub fn link(&self, member: &str, slack: &str, dm: &str, owner: bool) {
        self.people.add(member, true, owner);
        let _ = self.engine.change(|s| {
            s.links.insert(
                member.to_owned(),
                Link {
                    slack_id: slack.to_owned(),
                    dm: dm.to_owned(),
                    name: member.to_owned(),
                    owner,
                    linked_at: START,
                    threads: BTreeMap::new(),
                    heard: Default::default(),
                    reactions: None,
                },
            );
        });
    }

    pub fn consent(&self, send: bool) {
        let _ = self.engine.change(|s| {
            s.consent.send = send;
        });
    }
}

pub fn principal(id: &str, owner: bool) -> Principal {
    Principal {
        id: id.to_owned(),
        name: id.to_owned(),
        email: format!("{id}@example.test"),
        owner,
    }
}

/// A request as the platform hands it over: the signed-in person, local or from the external address.
pub fn who(id: &str, owner: bool, external: bool) -> Access {
    Access {
        user: Some(principal(id, owner)),
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

pub fn captain() -> Access {
    who("captain", true, false)
}

/// One request through the router. No answer body may hold the token.
pub async fn call(
    stand: &Stand,
    method: &str,
    path: &str,
    body: Value,
    actor: Access,
) -> (u16, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap_or_else(|_| panic!("a request"));
    let response = stand
        .app
        .clone()
        .layer(Extension(actor))
        .oneshot(request)
        .await
        .unwrap_or_else(|_| panic!("the router answers"));
    let code = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 65536)
        .await
        .unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains(TOKEN), "the token is in an answer: {text}");
    (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

pub fn auth_ok() -> Result<Value, WebError> {
    Ok(
        json!({ "ok": true, "team_id": "T1", "team": "Crew", "user_id": "U0BOT", "user": "hornhoof" }),
    )
}

/// A request nobody signed in for.
pub fn nobody() -> Access {
    Access {
        user: None,
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

impl Stand {
    /// The same installation after a restart: the same files, the same Slack, a new engine with nothing in
    /// memory but what was saved.
    pub fn restarted(&self) -> Arc<Engine> {
        let (tick, flag) = (self.clock.clone(), self.paused.clone());
        let engine = Engine::new(Parts {
            keep: self.memory.clone(),
            clients: clients(&self.fake),
            directory: self.people.clone(),
            clock: Arc::new(move || tick.load(Ordering::Relaxed)),
            random: Arc::new(|| [7; 16]),
            paused: Arc::new(move || flag.load(Ordering::Relaxed)),
            receive: attachments(&self.brought),
            carry: carried(),
        })
        .unwrap_or_else(|_| panic!("the stand's memory always loads"));
        engine.attach(self.inbox.clone());
        engine
    }

    /// Anna in her own direct channel `D1` with the thread of the agent `mira`, allowed to write to it.
    pub fn anna_with_mira(&self) {
        self.connect_app();
        self.link("anna", "U1", "D1", false);
        self.people.agent("mira", "Mira");
        self.people.may_reach("anna", "mira", Some(true));
        self.people.can_reach(
            "anna",
            Reach {
                agents: vec![("mira".into(), "Mira".into())],
                orchestrator: Some("mira".into()),
            },
        );
        let _ = self.engine.change(|s| {
            if let Some(l) = s.links.get_mut("anna") {
                l.threads.insert("mira".into(), ROOT.into());
            }
        });
        self.fake.set(
            "conversations.list",
            Ok(json!({ "ok": true, "channels": [{ "id": "D1", "user": "U1", "is_im": true }] })),
        );
        self.fake.set(
            "conversations.history#D1",
            Ok(json!({ "ok": true, "messages": [] })),
        );
    }

    /// What Slack says in the thread of Mira: her own root and then these lines of Anna.
    pub fn in_thread(&self, lines: &[(&str, &str)]) {
        let mut messages =
            vec![json!({ "ts": ROOT, "user": "U0BOT", "bot_id": "B1", "text": "Mira" })];
        for (ts, text) in lines {
            messages.push(json!({ "ts": ts, "user": "U1", "text": text, "thread_ts": ROOT }));
        }
        self.fake.set(
            "conversations.replies#D1",
            Ok(json!({ "ok": true, "messages": messages })),
        );
    }

    /// Anna writes "hello" in her direct channel, and Slack takes whatever the bot posts.
    pub fn anna_says_hello(&self) {
        self.fake.set(
            "conversations.list",
            Ok(json!({ "ok": true, "channels": [{ "id": "D1", "user": "U1", "is_im": true }] })),
        );
        self.fake.set(
            "chat.postMessage",
            Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
        );
        self.fake.set(
            "conversations.history#D1",
            Ok(json!({ "ok": true, "messages": [{ "ts": "1700000001.000100", "user": "U1", "text": "hello" }] })),
        );
    }

    pub fn posted(&self) -> Vec<Value> {
        self.fake
            .calls()
            .into_iter()
            .filter(|(m, _)| m == "chat.postMessage")
            .map(|(_, p)| p)
            .collect()
    }
}

/// The root message of the bot in the thread of Mira.
pub const ROOT: &str = "1700000000.500000";

/// One round of reading Slack and one of working.
pub async fn round(stand: &Stand) {
    stand.engine.poll_once().await.ok();
    stand.engine.work_once().await;
}

/// A member of the company, signed in on the local address.
pub fn member(id: &str) -> Access {
    who(id, false, false)
}

/// A fresh one-time code for a member, asked as the member does in the app.
pub async fn code_for(stand: &Stand, id: &str) -> String {
    let (code, body) = call(stand, "POST", "/link", Value::Null, member(id)).await;
    assert_eq!(code, 200, "{body}");
    code_of(&body).to_owned()
}

/// The code in the line the person is told to send.
pub fn code_of(issued: &Value) -> &str {
    let told = issued["instruction"].as_str().unwrap_or_default();
    told.strip_prefix("link ").unwrap_or_default()
}

/// What the Slack side does: the account sends `link <code>` in its direct channel.
pub fn send_code(stand: &Stand, code: &str, slack: &str, dm: &str) -> Result<String, &'static str> {
    let now = stand.engine.now();
    stand
        .engine
        .change(|s| s.request_link(code, slack, dm, now))
        .unwrap_or(Err("storage_unavailable"))
}

/// A member confirms in the app the Slack account that asked.
pub async fn confirm_as(stand: &Stand, id: &str, slack: &str) -> (u16, Value) {
    call(
        stand,
        "POST",
        "/link/confirm",
        json!({ "slackId": slack }),
        member(id),
    )
    .await
}

pub fn state_of(stand: &Stand) -> super::super::model::State {
    stand.engine.read(Clone::clone).unwrap_or_default()
}

/// A line of the group feed, its author written as the Centre of communication writes it.
pub(super) fn feed_line(id: &str, body: &str, author: app_core::relay::LineAuthor) -> Value {
    let mut line = json!({ "id": id, "body": body });
    for (key, value) in author.fields() {
        line[key] = json!(value);
    }
    line
}
