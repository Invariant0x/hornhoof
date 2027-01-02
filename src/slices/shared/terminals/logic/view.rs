//! What the lookers of the terminal page see. One mirror of the core for an agent while anybody looks, shared by all:
//! the last whole screen and what came after it. Nothing of a screen is written anywhere.
use app_core::clock::now_ms;
use app_platform::{aicore::held_by, ports::linking::hex};
use base64::{Engine, engine::general_purpose::STANDARD};
use rand_core::{OsRng, RngCore};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tokio::sync::watch;

use super::{declare::core_refusal, ways::Ways};

/// A view nobody asked about for this long is gone.
const IDLE: Duration = Duration::from_secs(60);
/// The most kept of what came after a whole screen; past it the lookers begin again.
const MOST: usize = 1 << 20;
/// Brings a terminal emulator back to its start, before a whole screen is drawn into it.
const FRESH: &str = "\x1bc";

/// The words of the page for a state of the core, and why somebody has to know.
pub(super) fn words(state: &str, reason: Option<&str>) -> (&'static str, Option<&'static str>) {
    match state {
        "ready" | "unknown" => ("at_rest", None),
        "busy" => ("at_work", None),
        "sleeping" | "stopped" => ("shut", None),
        "blocked" => ("at_rest", Some(held_by(reason))),
        _ => ("opening", None),
    }
}

/// A screen as the core told it: what it takes to draw it and to type into it.
#[derive(Default)]
pub(super) struct Screen {
    pub watch: String,
    pub session: Option<String>,
    state: String,
    reason: Option<String>,
    since: u64,
    seq: u64,
    /// How many updates this mirror has had: what a looker has seen is told by it.
    n: u64,
    kept: Vec<(u64, String)>,
    /// The bytes of a character that is not complete yet.
    partial: Vec<u8>,
    /// Updates that came before the watch had its id.
    early: Vec<Value>,
}

impl Screen {
    /// An update of the watch. `false`: one is missing, another session is there, which has not the size of the lookers,
    /// or too much is kept. The lookers begin again.
    fn update(&mut self, frame: &Value) -> bool {
        let seq = frame["seq"].as_u64().unwrap_or_default();
        if seq <= self.seq {
            return true;
        }
        let session = frame["session_id"].as_str();
        if seq != self.seq + 1 || session.is_some_and(|new| self.session.as_deref() != Some(new)) {
            return false;
        }
        self.take(frame);
        self.kept.iter().map(|(_, piece)| piece.len()).sum::<usize>() <= MOST
    }

    fn take(&mut self, frame: &Value) {
        let text = |key: &str| frame[key].as_str().map(str::to_owned);
        self.seq = frame["seq"].as_u64().unwrap_or_default();
        self.n += 1;
        let (state, reason) = (text("state").unwrap_or_default(), text("reason"));
        if (&state, &reason) != (&self.state, &self.reason) {
            self.since = now_ms();
        }
        (self.state, self.reason) = (state, reason);
        self.session = text("session_id");
        let data = frame["data_base64"].as_str().unwrap_or_default();
        let data = STANDARD.decode(data).unwrap_or_default();
        // A terminal that ended sends an empty screen: what was read stays.
        let whole = frame["reset"] == true && (self.session.is_some() || !data.is_empty());
        if whole {
            self.kept.clear();
            self.partial.clear();
        }
        let mut piece = characters(&mut self.partial, &data);
        if whole {
            piece.insert_str(0, FRESH);
        }
        if !piece.is_empty() {
            self.kept.push((self.n, piece));
        }
    }

    /// The answer to a looker that has seen `after` updates.
    fn seen(&self, after: u64) -> Value {
        let (state, why) = words(&self.state, self.reason.as_deref());
        let mut said = json!({ "n": self.n, "agent": { "state": state, "since": self.since } });
        if let Some(why) = why {
            said["agent"]["why"] = json!(why);
        }
        let new = self.kept.iter().filter(|(n, _)| *n > after);
        let data: String = new.map(|(_, piece)| piece.as_str()).collect();
        if !data.is_empty() {
            said["data"] = json!(data);
        }
        said
    }
}

/// The complete characters of `partial` and `bytes`; what is left of one waits in `partial`.
fn characters(partial: &mut Vec<u8>, bytes: &[u8]) -> String {
    partial.extend_from_slice(bytes);
    let mut said = String::new();
    loop {
        let (good, bad) = match std::str::from_utf8(partial) {
            Ok(all) => (all.len(), Some(0)),
            Err(error) => (error.valid_up_to(), error.error_len()),
        };
        said.push_str(&String::from_utf8_lossy(&partial[..good]));
        match bad {
            Some(0) => partial.clear(),
            Some(bad) => {
                said.push(char::REPLACEMENT_CHARACTER);
                partial.drain(..good + bad);
                continue;
            }
            None => {
                partial.drain(..good);
            }
        }
        return said;
    }
}

/// What a looker has not seen, if there is any.
fn news(mirror: &Mirror, after: u64) -> Option<Value> {
    let screen = lock(&mirror.screen);
    (screen.n > after).then(|| screen.seen(after))
}

pub(crate) struct Mirror {
    pub(super) screen: Mutex<Screen>,
    /// Told when the screen changed or the mirror is gone.
    moved: watch::Sender<()>,
    /// Held over a request about this mirror: the watch itself, then keys in the order they came.
    pub asking: Mutex<()>,
}

struct View {
    agent: String,
    asked: Instant,
}

#[derive(Default)]
struct Open {
    mirrors: HashMap<String, Arc<Mirror>>,
    views: HashMap<String, View>,
}

impl Open {
    /// Ends the mirror of an agent with every view of it.
    fn drop_agent(&mut self, agent: &str) -> Option<Arc<Mirror>> {
        self.views.retain(|_, view| view.agent != agent);
        let gone = self.mirrors.remove(agent);
        if let Some(mirror) = &gone {
            mirror.moved.send_replace(());
        }
        gone
    }

    /// Ends the mirror of `agent` only if it is still `mirror` (never drops a newer replacement).
    fn drop_mirror(&mut self, agent: &str, mirror: &Arc<Mirror>) -> Option<Arc<Mirror>> {
        self.mirrors
            .get(agent)
            .is_some_and(|now| Arc::ptr_eq(now, mirror))
            .then(|| self.drop_agent(agent))
            .flatten()
    }
}

#[derive(Default)]
pub(crate) struct Lookers(Mutex<Open>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Lookers {
    /// The mirror a view of this agent looks at. None: the view is gone. Asking keeps it.
    pub(super) fn mirror(&self, agent: &str, view: &str) -> Option<Arc<Mirror>> {
        let mut open = lock(&self.0);
        let held = open.views.get_mut(view).filter(|held| held.agent == agent)?;
        held.asked = Instant::now();
        open.mirrors.get(agent).cloned()
    }

    /// Waits until there is more than `after`, at most `wait`. None: the view is gone.
    pub(super) async fn read(
        &self,
        agent: &str,
        view: &str,
        after: u64,
        wait: Duration,
    ) -> Option<Value> {
        let mirror = self.mirror(agent, view)?;
        let mut moved = mirror.moved.subscribe();
        let end = tokio::time::Instant::now() + wait;
        loop {
            moved.borrow_and_update();
            self.mirror(agent, view)?;
            if let Some(said) = news(&mirror, after) {
                return Some(said);
            }
            if tokio::time::timeout_at(end, moved.changed()).await.is_err() {
                self.mirror(agent, view)?;
                return Some(lock(&mirror.screen).seen(after));
            }
        }
    }

    /// The event `terminal.update` of the core.
    pub(crate) fn update(&self, frame: &Value) -> Option<Arc<Mirror>> {
        let agent = frame["agent_id"].as_str().unwrap_or_default();
        let mirror = lock(&self.0).mirrors.get(agent).cloned()?;
        let mut screen = lock(&mirror.screen);
        if screen.watch.is_empty() {
            screen.early.push(frame.clone());
            return None;
        }
        // The watch of how an agent stands tells of the same agent under another id.
        if frame["watch_id"] != screen.watch.as_str() {
            return None;
        }
        let kept = screen.update(frame);
        drop(screen);
        if kept {
            mirror.moved.send_replace(());
            None
        } else {
            lock(&self.0).drop_mirror(agent, &mirror)
        }
    }

    /// The agent is at another core: its views end, and the page asks for a new one.
    pub(super) fn forget(&self, agent: &str) {
        lock(&self.0).drop_agent(agent);
    }

    /// The core came up anew: what was watched ended with its process.
    pub(crate) fn clear(&self) {
        let mut open = lock(&self.0);
        let agents: Vec<String> = open.mirrors.keys().cloned().collect();
        for agent in agents {
            open.drop_agent(&agent);
        }
    }
}

/// A new view of the agent's terminal, on the mirror there is or a new one. Blocks.
pub(super) fn attach(ways: &Ways, agent: &str) -> Result<(String, Arc<Mirror>), Value> {
    let mut bytes = [0_u8; 16];
    OsRng.fill_bytes(&mut bytes);
    let view = hex(&bytes);
    let mut open = lock(&ways.lookers.0);
    let held = View {
        agent: agent.to_owned(),
        asked: Instant::now(),
    };
    open.views.insert(view.clone(), held);
    if let Some(mirror) = open.mirrors.get(agent).cloned() {
        drop(open);
        // Its first screen may still be on the way, and with it the session that takes the size.
        drop(lock(&mirror.asking));
        return Ok((view, mirror));
    }
    let mirror = Arc::new(Mirror {
        screen: Mutex::default(),
        moved: watch::Sender::default(),
        asking: Mutex::default(),
    });
    open.mirrors.insert(agent.to_owned(), mirror.clone());
    let asking = lock(&mirror.asking);
    drop(open);
    // The screen is not locked over the request: the core's news must be able to reach it.
    let first = (ways.core)("terminal.watch", json!({ "agent_id": agent }));
    let first = match first {
        Ok(first) => first,
        Err(refused) => {
            lock(&ways.lookers.0).drop_agent(agent);
            return Err(core_refusal(refused));
        }
    };
    let mut screen = lock(&mirror.screen);
    screen.watch = first["watch_id"].as_str().unwrap_or_default().to_owned();
    screen.take(&first);
    let early = std::mem::take(&mut screen.early);
    let kept = early
        .iter()
        .filter(|frame| frame["watch_id"] == screen.watch.as_str())
        .collect::<Vec<_>>()
        .into_iter()
        .all(|frame| screen.update(frame));
    drop(screen);
    drop(asking);
    if kept {
        mirror.moved.send_replace(());
    } else {
        let gone = lock(&ways.lookers.0).drop_mirror(agent, &mirror);
        if let Some(gone) = gone {
            unwatch(ways, agent, &gone);
        }
    }
    Ok((view, mirror))
}

/// Ends a view; with the last one of an agent its watch ends. Blocks.
pub(super) fn detach(ways: &Ways, agent: &str, view: &str) {
    let mut open = lock(&ways.lookers.0);
    if open.views.get(view).is_none_or(|held| held.agent != agent) {
        return;
    }
    open.views.remove(view);
    if open.views.values().any(|held| held.agent == agent) {
        return;
    }
    let mirror = open.drop_agent(agent);
    drop(open);
    if let Some(mirror) = mirror {
        unwatch(ways, agent, &mirror);
    }
}

/// Ends the views nobody asked about. Blocks.
pub(crate) fn sweep(ways: &Ways, now: Instant) {
    let open = lock(&ways.lookers.0);
    let idle = open.views.iter();
    let idle: Vec<(String, String)> = idle
        .filter(|(_, held)| now.saturating_duration_since(held.asked) >= IDLE)
        .map(|(view, held)| (held.agent.clone(), view.clone()))
        .collect();
    drop(open);
    for (agent, view) in idle {
        detach(ways, &agent, &view);
    }
}

pub(crate) fn unwatch(ways: &Ways, agent: &str, mirror: &Mirror) {
    // A watch that is being asked for is ended once it is known.
    let _asking = lock(&mirror.asking);
    let watch = lock(&mirror.screen).watch.clone();
    let body = json!({ "agent_id": agent, "watch_id": watch });
    // A core that is gone holds no watch.
    let _ = (ways.core)("terminal.unwatch", body);
}

#[cfg(test)]
#[path = "../tests/view_tests.rs"]
mod tests;
