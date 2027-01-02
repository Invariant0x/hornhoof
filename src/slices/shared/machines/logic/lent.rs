//! The computer's side of `far`: what its ship asks is done for the agents it lent alone, under names of its own, and
//! what happens to them is told back.
use super::{
    client::Client,
    delegation,
    directory::{Directory, Shared},
    far::{PIECE, cut, refused},
    protocol::Command,
};
use app_platform::aicore::{self, Refused, Said};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, OnceLock, PoisonError},
};
use tokio::sync::mpsc;

/// What a ship may ask of the core at a connected computer, each about one agent it lent; `agent.declare` is
/// answered by the terminals there.
const OPEN: [&str; 21] = [
    "agent.declare",
    "agent.get",
    "catalog.replace",
    "delivery.cancel",
    "delivery.status",
    "delivery.submit",
    "delivery.upload",
    "delivery.watch",
    "intent.cancel",
    "intent.list",
    "memory.reset",
    "terminal.input",
    "terminal.inspect",
    "terminal.open",
    "terminal.resize",
    "terminal.sleep",
    "terminal.stop",
    "terminal.unwatch",
    "terminal.watch",
    "workspace.read",
    "workspace.write",
];
/// The most events, and about the most bytes of them, told at once.
const NEWS: (usize, usize) = (64, PIECE);

impl Client {
    /// Whom this computer lends its agents to, for their names here (`delegation::local_id`): new with every
    /// joining, since the core never gives a deleted name again.
    pub(super) fn lends_to(&self) -> String {
        format!("{}\0{}", self.server, self.lent)
    }
}

/// How the computer's side does what its ship asks.
#[derive(Clone, Copy)]
pub(super) struct Here {
    /// One request to the core of this computer.
    pub(super) core: fn(String, Value) -> Said,
    /// `agent.declare`, by the terminals of this computer. Blocks.
    pub(super) declare: fn(&Value) -> Option<Value>,
}

impl Default for Here {
    fn default() -> Self {
        Self {
            core: |op, body| Box::pin(async move { aicore::ask(&op, body).await }),
            declare: app_platform::ports::far_agent::ask,
        }
    }
}

/// Lines on their way in pieces, by the id the ship gave each.
static PIECES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);

fn pieces() -> std::sync::MutexGuard<'static, HashMap<String, String>> {
    PIECES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One packet of the ship: a piece of its line, or a call for the next piece of the answer.
pub(super) async fn served(from: &str, here: Here, mut packet: Value) -> (u16, Value) {
    let Some(id) = packet["id"].as_str().map(|id| format!("{from}{id}")) else {
        return (400, json!({ "error": "invalid" }));
    };
    let held = pieces().remove(&id).unwrap_or_default();
    let answer = match packet["text"].take() {
        Value::String(text) => {
            let line = held + &text;
            if packet["more"] == true {
                // A line the ship gave up on is not kept for ever.
                let mut pieces = pieces();
                if pieces.len() >= 16 {
                    pieces.clear();
                }
                pieces.insert(id, line);
                return (200, json!({}));
            }
            answered(from, here, &line).await
        }
        _ => held,
    };
    let (text, rest) = cut(&answer);
    let said = json!({ "text": text, "more": !rest.is_empty() });
    if !rest.is_empty() {
        pieces().insert(id, rest.to_owned());
    }
    (200, said)
}

async fn answered(from: &str, here: Here, line: &str) -> String {
    let asked = serde_json::from_str(line).unwrap_or_default();
    match done(from, here, asked).await {
        Ok(result) => json!({ "result": result }),
        Err(refused) => json!({ "error": {
            "code": refused.code, "why": refused.why, "retryable": refused.retryable } }),
    }
    .to_string()
}

/// The agent's name on the ship, when this computer lent it to that ship.
fn own(prefix: &str, named: &Value) -> Option<String> {
    named.as_str()?.strip_prefix(prefix).map(str::to_owned)
}

async fn done(from: &str, here: Here, mut asked: Value) -> Result<Value, Refused> {
    let prefix = &delegation::lent_prefix(from);
    let forbidden = || Refused {
        retryable: false,
        ..refused("forbidden")
    };
    let op = asked["op"].as_str().ok_or_else(forbidden)?.to_owned();
    if op == "agent.list" {
        let list = (here.core)(op, json!({})).await?;
        let agents = list["agents"].as_array().into_iter().flatten();
        let lent: Vec<String> = agents.filter_map(|name| own(prefix, name)).collect();
        return Ok(json!({ "agents": lent }));
    }
    let mut body = asked["body"].take();
    let agent = body["agent_id"].as_str().filter(|agent| !agent.is_empty());
    let lent = delegation::local_id(from, agent.ok_or_else(forbidden)?);
    if !OPEN.contains(&op.as_str()) {
        return Err(forbidden());
    }
    body["agent_id"] = json!(lent);
    let mut result = if op == "agent.declare" {
        let declare = here.declare;
        let told = tokio::task::spawn_blocking(move || declare(&body)).await;
        told.ok().flatten().ok_or_else(|| refused("away"))?
    } else {
        (here.core)(op, body).await?
    };
    if let Some(agent) = own(prefix, &result["agent_id"]) {
        result["agent_id"] = json!(agent);
    }
    Ok(result)
}

/// F101: the agents this computer lent are stopped and removed at its core, all the core keeps of them. `false`:
/// one is still there, and is tried again.
pub(super) async fn forget_lent(prefix: &str, core: fn(String, Value) -> Said) -> bool {
    let list = match core("agent.list".into(), json!({})).await {
        Ok(list) => list,
        // A computer without a core keeps no agent.
        Err(refused) => return refused.code == "absent",
    };
    let mut all = true;
    let agents = list["agents"].as_array().into_iter().flatten();
    for agent in agents.filter_map(Value::as_str) {
        if !agent.starts_with(prefix) {
            continue;
        }
        let named = json!({ "agent_id": agent });
        // One that never ran has nothing to stop; what still runs makes the deletion refuse.
        let _ = core("terminal.stop".into(), named.clone()).await;
        let Ok(have) = core("agent.get".into(), named).await else {
            all = false;
            continue;
        };
        let body = json!({ "agent_id": agent, "revision": have["revision"] });
        all &= core("agent.delete".into(), body).await.is_ok();
    }
    all
}

/// What this computer's company should be, stopped or not, by what its ship says: only one without a captain of its
/// own follows. `None`: nothing changes.
pub(super) fn to_pause(captain: bool, ship: Option<bool>, now: bool) -> Option<bool> {
    ship.filter(|paused| !captain && *paused != now)
}

static TOLD_HERE: OnceLock<mpsc::Sender<(String, Value)>> = OnceLock::new();

fn told(name: &str, body: &Value) {
    if let Some(news) = TOLD_HERE.get() {
        // What does not fit is lost: a screen is then asked anew, a letter's state is asked each minute.
        let _ = news.try_send((name.to_owned(), body.clone()));
    }
}

/// Tells the ship what its agents' core here says, in the order it was said, for as long as the computer runs.
pub(super) fn keep_telling(dir: fn() -> Option<Shared>) {
    let (news, mut heard) = mpsc::channel(512);
    if TOLD_HERE.set(news).is_err() {
        return;
    }
    aicore::on_event("terminal.update", |body| told("terminal.update", body));
    aicore::on_event("delivery.written", |body| told("delivery.written", body));
    aicore::on_event("agent.said", |body| told("agent.said", body));
    // What the ship watched at this core ended with its process.
    aicore::on_up(|| told("core.up", &Value::Null));
    tokio::spawn(async move {
        while let Some(first) = heard.recv().await {
            let mut size = first.1.to_string().len();
            let mut all = vec![first];
            while all.len() < NEWS.0
                && size < NEWS.1
                && let Ok(next) = heard.try_recv()
            {
                size += next.1.to_string().len();
                all.push(next);
            }
            if let Some(dir) = dir() {
                dir.tell_news(all).await;
            }
        }
    });
}

impl Directory {
    /// The events of the lent agents, by the names the ship has for them. Of this computer's own agents nothing goes.
    pub(super) async fn tell_news(&self, all: Vec<(String, Value)>) {
        let Ok(Some(client)) = self.client() else {
            return;
        };
        let prefix = delegation::lent_prefix(&client.lends_to());
        let lent = |(name, mut body): (String, Value)| {
            if name != "core.up" {
                body["agent_id"] = json!(own(&prefix, &body["agent_id"])?);
            }
            Some((name, body))
        };
        let news: Vec<(String, Value)> = all.into_iter().filter_map(lent).collect();
        if news.is_empty() {
            return;
        }
        let command = Command::News { news };
        let remote = client.server_remote();
        let sent = self.exchange(&client.server, &remote, command).await;
        if let Err(refusal) = sent {
            eprintln!("machines: the ship did not hear of its agents ({})", refusal.1);
        }
    }
}

/// What a computer asks its ship about an agent, with the ship's name for it. `None`: not an agent it lent, so
/// the ship is not asked.
pub(super) fn asked_of_ship(client: &Client, mut input: Value) -> Option<Value> {
    if let Some(agent) = input["agent"].as_str() {
        let lent = delegation::lent_prefix(&client.lends_to());
        input["agent"] = json!(agent.strip_prefix(&lent)?);
    }
    Some(input)
}
