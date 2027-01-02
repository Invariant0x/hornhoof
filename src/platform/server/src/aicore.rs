//! The link to the core: the program beside the server that holds the agents' terminals, letters and sign-ins. One
//! object of JSON per line over its stdin and stdout, protocol 1. It names no slice and decides nothing of theirs.

mod calls;
mod conn;
mod inbound;
mod program;
mod standing;

pub use inbound::{Taken, on_inbound};
pub use standing::{Standing, held_by};

use conn::Conn;
use serde_json::{Value, json};
use standing::Standings;
use std::{
    future::Future,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::Pin,
    sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError},
};
use tokio::sync::{mpsc, watch};

/// Why a request came to nothing: the core's own error, or `absent` (no program here), `away` (no answer),
/// `protocol` (another protocol).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub code: String,
    pub why: String,
    pub retryable: bool,
}

/// Whether what was handed to the core is off the ship's hands: taken, or refused for good. `None`: not now, and it
/// is handed again. Only a request the core will never take is refused for good; a full disk or a program that is
/// not there passes.
pub fn handed(answer: Result<Value, Refused>) -> Option<()> {
    match answer {
        Err(refused) if !matches!(refused.code.as_str(), "invalid_request" | "conflict") => None,
        _ => Some(()),
    }
}

impl Refused {
    fn new(code: &str, why: &str, retryable: bool) -> Self {
        Self {
            code: code.into(),
            why: why.into(),
            retryable,
        }
    }

    fn away() -> Self {
        Self::new("away", "The core does not answer.", true)
    }
}

/// What a core answers a request.
pub type Said = Pin<Box<dyn Future<Output = Result<Value, Refused>> + Send>>;

/// The way to the core of another computer: the one named, else the one the agent of the request sits at. `None`:
/// the agent is here.
pub type Road = fn(Option<&str>, &str, &Value) -> Option<Said>;

/// The computers whose cores can be asked now.
pub type Computers = fn() -> Vec<String>;

/// From now on a request about an agent of another computer goes its road: asked and followed as one here is.
pub fn reached_by(road: Road, computers: Computers) {
    let _ = SHIP.road.set(road);
    let _ = SHIP.computers.set(computers);
}

pub fn computers() -> Vec<String> {
    SHIP.computers.get().map(|list| list()).unwrap_or_default()
}

/// [`ask`] of the core of one computer, wherever the crew puts the agent; `None`: of this one.
pub async fn ask_at(computer: Option<&str>, op: &str, body: Value) -> Result<Value, Refused> {
    let Some(computer) = computer else {
        return SHIP.here(op, body, None).await;
    };
    match SHIP
        .road
        .get()
        .and_then(|road| road(Some(computer), op, &body))
    {
        Some(far) => far.await,
        None => Err(Refused::away()),
    }
}

/// An event of a core at another computer, told as one of the core here.
pub fn heard(name: &str, body: Value) {
    SHIP.heard(name, body);
}

/// What was subscribed at another computer's core may have ended: whoever asked [`on_up`] is told again.
pub fn again() {
    SHIP.again();
}

static SHIP: LazyLock<Arc<Link>> = LazyLock::new(Arc::default);

/// One request and its answer. Dropping the future is safe.
///
/// It waits while the program is coming up: at the start of the ship and in the first start after an end. It does
/// not wait while the link pauses before the next start of a program that keeps ending, nor at the ship's stop: the
/// answer is `away` at once, and [`on_up`] is the signal to try again.
pub async fn ask(op: &str, body: Value) -> Result<Value, Refused> {
    SHIP.request(op, body, None).await
}

/// Waits for `work` from whatever blocks: an operation of a slice may be called from inside another `block_on`, so a
/// thread of its own waits.
pub fn wait<T: Send>(work: impl Future<Output = T> + Send) -> Option<T> {
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            runtime.ok().map(|runtime| runtime.block_on(work))
        });
        waiting.join().ok().flatten()
    })
}

/// [`ask`] from whatever blocks.
pub fn ask_and_wait(op: &str, body: Value) -> Result<Value, Refused> {
    wait(ask(op, body)).unwrap_or_else(|| Err(Refused::away()))
}

/// `told` gets the body of each event of this name, in the order they came. It only hands the work on.
pub fn on_event(name: &'static str, told: fn(&Value)) {
    SHIP.on_event(name, Arc::new(told));
}

/// `again` is called each time the program came up, and at once where it is up already: what was subscribed at the
/// core ended with its process.
pub fn on_up(again: fn()) {
    SHIP.on_up(Arc::new(again));
}

/// Watches how an agent stands. After each start of the program every agent it knows is watched again. Where that
/// fails, what was said of the agent before holds no more: it may have been said by the core of another computer.
pub async fn follow(agent: &str) -> Result<(), Refused> {
    SHIP.follow(agent).await
}

/// How a followed agent stands; `None` while the core has not said.
pub fn standing(agent: &str) -> Option<Standing> {
    SHIP.standings.get(agent)
}

/// `told` gets the agent whose standing changed.
pub fn on_standing(told: fn(&str)) {
    lock(&SHIP.moved).push(Arc::new(told));
}

/// Starts the program of this computer and keeps it running until the ship stops. Without one (`APP_DIST` unset
/// or without `aicore/app-server`) nothing runs and [`ask`] answers `absent`.
pub fn start() {
    if let Some(program) = program::Program::of_the_ship() {
        SHIP.run(program);
        app_core::pause::on_set(|| {
            tokio::spawn(SHIP.pass_pause_on());
        });
    }
}

fn watched(agent: &str) -> Value {
    json!({ "agent_id": agent, "state_only": true })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Calls a listener with no lock held. One that panics is its own trouble and stops nobody else.
fn call(listener: impl FnOnce()) {
    // The panic hook has said what happened.
    let _ = catch_unwind(AssertUnwindSafe(listener));
}

type Told = Arc<dyn Fn(&Value) + Send + Sync>;
type Again = Arc<dyn Fn() + Send + Sync>;
type Moved = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone, Default)]
enum Phase {
    #[default]
    Absent,
    Coming,
    Up(Arc<Conn>),
    Away,
    Protocol,
}

enum News {
    Event(String, Value),
    Standing(String),
}

struct Link {
    phase: watch::Sender<Phase>,
    standings: Standings,
    events: Mutex<Vec<(&'static str, Told)>>,
    ups: Mutex<Vec<Again>>,
    moved: Mutex<Vec<Moved>>,
    /// Listeners are called by a task of their own, so that none of them stops the reading.
    news: mpsc::UnboundedSender<News>,
    untold: Mutex<Option<mpsc::UnboundedReceiver<News>>>,
    paused: fn() -> bool,
    pausing: tokio::sync::Mutex<()>,
    road: OnceLock<Road>,
    computers: OnceLock<Computers>,
}

impl Default for Link {
    fn default() -> Self {
        let (news, untold) = mpsc::unbounded_channel();
        Self {
            phase: watch::Sender::default(),
            standings: Standings::default(),
            events: Mutex::default(),
            ups: Mutex::default(),
            moved: Mutex::default(),
            news,
            untold: Mutex::new(Some(untold)),
            paused: app_core::pause::is_paused,
            pausing: tokio::sync::Mutex::default(),
            road: OnceLock::new(),
            computers: OnceLock::new(),
        }
    }
}

impl Link {
    fn run(self: &Arc<Self>, program: program::Program) {
        let Some(mut untold) = lock(&self.untold).take() else {
            return;
        };
        self.phase.send_replace(Phase::Coming);
        let link = self.clone();
        tokio::spawn(async move {
            while let Some(news) = untold.recv().await {
                link.tell(&news);
            }
        });
        tokio::spawn(program::keep(self.clone(), program));
    }

    fn on_event(&self, name: &'static str, told: Told) {
        lock(&self.events).push((name, told));
    }

    /// One who registers when the program is already up is told at once. The lock that `up` takes its copy under
    /// makes it once: a listener is either in the copy or sees the program up.
    fn on_up(&self, again: Again) {
        let up = {
            let mut ups = lock(&self.ups);
            ups.push(again.clone());
            matches!(*self.phase.borrow(), Phase::Up(_))
        };
        if up {
            call(|| again());
        }
    }

    async fn request(
        &self,
        op: &str,
        body: Value,
        watched: Option<String>,
    ) -> Result<Value, Refused> {
        if let Some(far) = self.road.get().and_then(|road| road(None, op, &body)) {
            let answer = far.await;
            if let (Some(agent), Ok(result)) = (&watched, &answer)
                && self.standings.watched(agent, result)
            {
                let _ = self.news.send(News::Standing(agent.clone()));
            }
            return answer;
        }
        self.here(op, body, watched).await
    }

    async fn follow(&self, agent: &str) -> Result<(), Refused> {
        let asked = self.request("terminal.watch", watched(agent), Some(agent.to_owned()));
        let asked = asked.await.map(drop);
        if asked.is_err() {
            self.standings.forget(agent);
        }
        asked
    }

    /// One request to the program of this computer.
    async fn here(&self, op: &str, body: Value, watched: Option<String>) -> Result<Value, Refused> {
        let mut phase = self.phase.subscribe();
        loop {
            let now = phase.borrow_and_update().clone();
            match now {
                Phase::Up(conn) => return conn.request(op, body, watched).await,
                Phase::Coming => {}
                Phase::Away => return Err(Refused::away()),
                Phase::Absent => {
                    return Err(Refused::new("absent", "There is no core here.", false));
                }
                Phase::Protocol => {
                    let why = "The core speaks another protocol.";
                    return Err(Refused::new("protocol", why, false));
                }
            }
            phase.changed().await.map_err(|_| Refused::away())?;
        }
    }

    fn heard(&self, name: &str, body: Value) {
        if name == "terminal.update"
            && let Some(agent) = self.standings.updated(&body)
        {
            let _ = self.news.send(News::Standing(agent));
        }
        let _ = self.news.send(News::Event(name.to_owned(), body));
    }

    fn again(&self) {
        let ups = lock(&self.ups).clone();
        ups.iter().for_each(|again| call(|| again()));
    }

    /// While the company's work is stopped the core keeps letters and reminders and starts nothing. It is told at each
    /// start, before anybody else asks it for anything, and at each change.
    async fn pass_pause_on(&self) {
        // One at a time, each with what holds by then: the last change is the last word.
        let _one = self.pausing.lock().await;
        if let Err(refused) = self.request(self.pause_word(), json!({}), None).await
            && refused.code != "away"
        {
            eprintln!("aicore: the pause was not passed on: {}", refused.code);
        }
    }

    fn pause_word(&self) -> &'static str {
        if (self.paused)() {
            "core.pause"
        } else {
            "core.resume"
        }
    }

    /// The program answered `core.info`.
    fn up(self: &Arc<Self>, conn: &Arc<Conn>) {
        let ups = {
            let ups = lock(&self.ups);
            self.phase.send_replace(Phase::Up(conn.clone()));
            ups.clone()
        };
        ups.iter().for_each(|again| call(|| again()));
        let conn = conn.clone();
        tokio::spawn(async move {
            let Ok(list) = conn.request("agent.list", json!({}), None).await else {
                return;
            };
            let agents = list["agents"].as_array().into_iter().flatten();
            for agent in agents.filter_map(Value::as_str) {
                let asked = conn.request("terminal.watch", watched(agent), Some(agent.into()));
                if let Err(refused) = asked.await {
                    eprintln!("aicore: an agent is not watched: {}", refused.code);
                }
            }
        });
    }

    /// The program is gone: what it held of the agents went with it.
    fn lost(&self) {
        for agent in self.standings.clear() {
            let _ = self.news.send(News::Standing(agent));
        }
    }

    fn tell(&self, news: &News) {
        match news {
            News::Event(name, body) => {
                let told: Vec<Told> = lock(&self.events)
                    .iter()
                    .filter(|(wanted, _)| wanted == name)
                    .map(|(_, told)| told.clone())
                    .collect();
                told.iter().for_each(|told| call(|| told(body)));
            }
            News::Standing(agent) => {
                let moved = lock(&self.moved).clone();
                moved.iter().for_each(|told| call(|| told(agent)));
            }
        }
    }
}

#[cfg(test)]
mod calls_tests;
#[cfg(test)]
pub(crate) mod tests;
