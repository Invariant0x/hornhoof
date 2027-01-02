//! `deliver`: from the chat to the core, which types a letter into the terminal of its agent.

use super::{
    chat::{Chat, unwritten},
    crew::Crew,
    log::{Kind, Letter, Log},
    ship::Said,
};
use app_core::{
    clock::now_ms,
    exclusion::{excluded, is_excluded, memory_reset_at},
};
use app_platform::{
    aicore::{Refused, held_by},
    ports::{incoming, linking::hex, round},
    work::{MachineOfMember, machine_of_member},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, SecondsFormat};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::{sync::mpsc, task::spawn_blocking, time::interval};

/// The one timer of the ship.
const ROUND: Duration = Duration::from_secs(60);
/// A recording the speech program had no room for is asked for again after this: its end rings nobody.
const HEARING: Duration = Duration::from_secs(3);
/// The most bytes of a file that one request to the core carries.
const PART: usize = 4 * 1024 * 1024;
/// The largest file that the chat takes.
const MOST: usize = 50 * 1024 * 1024;

/// What there is to see to.
#[derive(Debug, PartialEq)]
pub enum Ring {
    /// Something may have changed for this agent.
    Agent(String),
    /// The core typed this letter of this agent.
    Written(String, String),
    /// Something that any letter may have waited for has changed.
    All,
    /// The crew record was saved, or a minute passed: an agent may sit elsewhere than a core keeps it.
    Seats,
    /// A core came up or a computer is heard again: what was watched there ended, what it knows may be less than the
    /// ship gave it, and it may keep an agent that has left it.
    Up,
}

/// Why an agent's letters wait. `passing`: the same may go through later, so those behind wait too.
struct Held {
    /// `Null`: there is nothing to say, it waits for the words of its recording.
    why: Value,
    passing: bool,
}

impl Held {
    fn by(code: &str, refused: &Refused) -> Self {
        let passing = refused.retryable || ["away", "absent", "protocol"].contains(&&*refused.code);
        Self {
            why: failed(code),
            passing,
        }
    }

    fn here(code: &str, passing: bool) -> Self {
        Self {
            why: failed(code),
            passing,
        }
    }
}

/// The way of the letters to the core. All of it is in memory only.
pub struct Post {
    send: mpsc::UnboundedSender<Ring>,
    pub rung: Mutex<Option<mpsc::UnboundedReceiver<Ring>>>,
    /// Held by the `deliver` that is under way: for each agent there is one at a time.
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Why the last `deliver` could not give an agent its letters.
    refused: Mutex<HashMap<String, Value>>,
    /// Whose letters are watched since a core came up, and at which computer. A new watch would drop what the old one
    /// had under way.
    watched: Mutex<HashMap<String, Option<String>>>,
    /// Whose recording is to be asked for again: one timer for each agent.
    hearing: Arc<Mutex<HashSet<String>>>,
}

impl Default for Post {
    fn default() -> Self {
        let (send, rung) = mpsc::unbounded_channel();
        Self {
            send,
            rung: Mutex::new(Some(rung)),
            turns: Mutex::default(),
            refused: Mutex::default(),
            watched: Mutex::default(),
            hearing: Arc::default(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn failed(code: &str) -> Value {
    json!({ "why": code })
}

/// Calls `deliver` for whoever is rung. Once a minute for everyone, since a limit or a busy core ends with no news,
/// and the dispatcher looks at what waits.
pub async fn run(chat: Arc<Chat>) {
    let Some(mut rung) = lock(&chat.post.rung).take() else {
        return;
    };
    let ringing = chat.clone();
    tokio::spawn(async move {
        let mut every = interval(ROUND);
        every.tick().await;
        loop {
            every.tick().await;
            // By the seats too: one that was at work where it left, or could not be stopped, is called off now.
            ringing.ring(Ring::Seats);
            let _ = spawn_blocking(round::go).await;
        }
    });
    while let Some(ring) = rung.recv().await {
        chat.heard(ring).await;
    }
}

impl Chat {
    pub fn ring(&self, what: Ring) {
        let _ = self.post.send.send(what);
    }

    /// Does what a ring asks. Agents are seen to side by side.
    pub async fn heard(self: &Arc<Self>, ring: Ring) {
        let seats = matches!(ring, Ring::Seats | Ring::Up);
        let agents = match ring {
            Ring::Agent(agent) => vec![agent],
            Ring::Written(agent, id) => return self.written(&agent, &id),
            Ring::All | Ring::Seats => self.concerned(),
            Ring::Up => {
                lock(&self.post.watched).clear();
                // A computer that is heard again holds nobody up any more: the pages ask anew.
                self.tell();
                self.concerned()
            }
        };
        let chat = self.clone();
        tokio::spawn(async move {
            // The computer an agent left is told before the one it came to is given anything.
            if seats {
                chat.leave().await;
            }
            for agent in agents {
                let chat = chat.clone();
                tokio::spawn(async move { chat.deliver(&agent).await });
            }
        });
    }

    /// An agent that a core keeps and the crew seats at another computer has left it, by the core's own list. One at
    /// work there ends its turn first; then it is called off there, and what it is not done with goes to the core it
    /// sits at. That core may be one it has come back to unheard: what was typed for it elsewhere since is cancelled.
    pub async fn leave(&self) {
        let far = self.ship.computers().into_iter().map(Some);
        for at in std::iter::once(None).chain(far) {
            let list = self.ship.core_at(at.clone(), "agent.list", json!({}));
            let Ok(list) = list.await else {
                continue;
            };
            let agents = list["agents"].as_array().into_iter().flatten();
            for agent in agents.filter_map(Value::as_str) {
                // Another ship's agents and those bound to no computer are left alone.
                let seat = self.with(|_, crew| Ok(crew.seat(agent)));
                let Some(seat) = seat.ok().flatten() else {
                    continue;
                };
                let turn = self.turn(agent);
                let _turn = turn.lock().await;
                let core = |op, body| self.ship.core_at(at.clone(), op, body);
                let here = at.clone().unwrap_or_default();
                if seat != at {
                    let frame = core("terminal.inspect", json!({ "agent_id": agent })).await;
                    let frame = frame.unwrap_or_default();
                    if frame["state"] == "busy" {
                        continue;
                    }
                    if self.stop_at(&core, agent, &here).await {
                        self.moved_on(agent, &here, frame["state"] == "ready");
                        self.ship.follow(agent).await;
                    }
                    continue;
                }
                for open in self.open(agent) {
                    if open.typed && open.given.as_ref() != Some(&here) {
                        // What is not reached now is asked again the next time.
                        let _ = self.take_back(&core, agent, &open.id, &here).await;
                    }
                }
            }
        }
    }

    /// The agents aboard, those off the crew, and whoever else something is kept of.
    fn concerned(&self) -> Vec<String> {
        let all = self.with(|log, crew| {
            let kept = log.state.agents.keys();
            let all = crew.groups[0].members.iter().chain(kept);
            Ok(all.cloned().collect::<BTreeSet<_>>())
        });
        let mut all = all.unwrap_or_default();
        all.extend(excluded());
        all.into_iter().collect()
    }

    /// Why the letters of an agent wait: its computer is not heard, else what stood against giving them, else what
    /// holds the agent up.
    pub fn why(&self, agent: &str) -> Option<Value> {
        // Read from the crew record: this is asked while the log is held.
        let crew = self.ship.crew().map(|(record, ..)| record);
        let seat = crew.map(|record| machine_of_member(&record, agent));
        if let Some(MachineOfMember::Machine(at)) = seat
            && !self.ship.computers().contains(&at)
        {
            return Some(failed("away"));
        }
        let refused = lock(&self.post.refused).get(agent).cloned();
        refused.or_else(|| {
            let now = self.ship.standing(agent)?;
            match (now.state.as_str(), now.reason.as_deref()) {
                ("blocked", reason) => Some(failed(held_by(reason))),
                // Its program starts when another one makes way.
                ("sleeping", Some("no_room")) => Some(failed("memory")),
                _ => None,
            }
        })
    }

    pub fn is_busy(&self, agent: &str) -> bool {
        self.ship.standing(agent).is_some_and(|now| now.state == "busy")
    }

    fn turn(&self, agent: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.post.turns).entry(agent.to_owned()).or_default().clone()
    }

    /// Asks the core the agent sits at to say what it types for it, once for each start of that core.
    async fn watch(&self, agent: &str) -> Result<(), Refused> {
        let seat = self.with(|_, crew| Ok(crew.seat(agent)));
        let at = seat.ok().flatten().flatten();
        if lock(&self.post.watched).get(agent) == Some(&at) {
            return Ok(());
        }
        let watch = json!({ "agent_id": agent });
        self.ship.core("delivery.watch", watch).await?;
        lock(&self.post.watched).insert(agent.to_owned(), at);
        Ok(())
    }

    /// The computer an agent sits at; empty: this one, or none.
    fn seat_of(&self, agent: &str) -> String {
        let seat = self.with(|_, crew| Ok(crew.seat(agent)));
        seat.ok().flatten().flatten().unwrap_or_default()
    }

    fn open(&self, agent: &str) -> Vec<Sent> {
        let open = self.with(|log, _| {
            let open = log.all_open_of(agent).into_iter();
            Ok(open
                .map(|open| Sent {
                    quiet: !open.letter.wakes(agent),
                    id: open.letter.id.clone(),
                    given: open.given,
                    typed: open.written.is_some(),
                })
                .collect())
        });
        open.unwrap_or_default()
    }

    /// The letters given to the core of a computer the agent has left count as not given, so that they go where it
    /// sits. What it is done with is dropped: an answered one, and after a turn that ended any that wanted no answer.
    fn moved_on(&self, agent: &str, from: &str, ended: bool) {
        let moved = self.with(|log, _| {
            log.go_through(agent, |open| {
                if open.given.as_deref() != Some(from) {
                    return true;
                }
                let taken_in = ended && !open.letter.asks(agent);
                let done = open.written.is_some() && (open.answered || taken_in);
                open.given = None;
                open.written = None;
                open.over = false;
                !done
            })
            .map_err(unwritten)
        });
        if let Err((_, said)) = moved {
            eprintln!("inbox: the letters of {agent} do not move: {}", said["error"]);
        }
    }

    /// Does everything that is due for an agent: what is not done, the next round does.
    pub async fn deliver(&self, agent: &str) {
        let turn = self.turn(agent);
        let _turn = turn.lock().await;
        if is_excluded(agent) {
            self.call_off(agent).await;
            return;
        }
        let (held, came) = match self.see_to(agent).await {
            Ok(came) => (None, came),
            Err(why) => (Some(why), true),
        };
        let new = {
            let mut refused = lock(&self.post.refused);
            match held {
                Some(why) => refused.insert(agent.to_owned(), why.clone()) != Some(why),
                None => refused.remove(agent).is_some(),
            }
        };
        if new || came {
            self.tell();
        }
    }

    /// `Ok`: whether letters came for the agent. `Err`: why its letters wait.
    async fn see_to(&self, agent: &str) -> Result<bool, Value> {
        // A computer it left that is not heard now is not waited for.
        let (seat, heard) = (self.seat_of(agent), self.ship.computers());
        for at in self.open(agent).into_iter().filter_map(|open| open.given) {
            if at != seat && !at.is_empty() && !heard.contains(&at) {
                self.moved_on(agent, &at, false);
            }
        }
        let given = self.unwritten_of(agent);
        if !given.is_empty() {
            self.follow(agent).await?;
        }
        let reset = memory_reset_at(agent);
        let carried = self.with(|log, _| Ok(log.reset_of(agent)));
        if reset > carried.map_err(|_| failed("failed"))? {
            self.forget_talk(agent, reset, &given).await?;
        } else {
            self.ask_after(agent).await;
        }
        let due = self.due(agent);
        // What the core has and has not typed waits too, but for what waits for another letter.
        let waits = |open: &Sent| open.given.is_some() && !open.typed && !open.quiet;
        if !due.is_empty() || self.open(agent).iter().any(waits) {
            self.give_all(agent, &due).await?;
        }
        Ok(!due.is_empty())
    }

    fn unwritten_of(&self, agent: &str) -> Vec<String> {
        let given = self.with(|log, _| Ok(log.unwritten(agent)));
        given.unwrap_or_default()
    }

    /// Watches what the core types. A write that broke off the core settles itself, by the talk of the agent.
    async fn follow(&self, agent: &str) -> Result<(), Value> {
        match self.watch(agent).await {
            // The core knows nothing of this agent, so it has none of its letters.
            Err(refused) if refused.code == "not_found" => {
                let seat = Some(self.seat_of(agent));
                for open in self.open(agent) {
                    if !open.typed && open.given == seat {
                        self.forgotten(agent, &open.id);
                    }
                }
                Ok(())
            }
            watched => watched.map_err(|r| failed(&r.code)),
        }
    }

    /// The captain reset the agent's memory: the talk in its terminal ends at the core too.
    async fn forget_talk(&self, agent: &str, reset: u64, given: &[String]) -> Result<(), Value> {
        let named = json!({ "agent_id": agent });
        match self.ship.core("agent.get", named.clone()).await {
            Err(refused) if refused.code == "not_found" => {}
            have => {
                let have = have.map_err(|r| failed(&r.code))?;
                let before = self.with(|log, _| {
                    let old = |id: &&String| log.letter(id).is_some_and(|l| l.at <= reset);
                    Ok(given.iter().filter(old).cloned().collect::<Vec<_>>())
                });
                let core = |op, body| self.ship.core(op, body);
                for id in before.map_err(|_| failed("failed"))? {
                    let taken = self.take_back(&core, agent, &id, &self.seat_of(agent)).await;
                    taken.map_err(|r| failed(&r.code))?;
                }
                core("terminal.stop", named).await.map_err(|r| failed(&r.code))?;
                let body = json!({ "agent_id": agent, "revision": have["revision"],
                    "request_id": format!("reset-{reset}") });
                core("memory.reset", body).await.map_err(|r| failed(&r.code))?;
            }
        }
        let kept = self.with(|log, _| log.carried_out(agent, reset).map_err(unwritten));
        kept.map(drop).map_err(|_| failed("failed"))
    }

    /// Takes up what has come for an agent and drops what it is done with. Answers the letters the core does not have.
    fn due(&self, agent: &str) -> Vec<Letter> {
        let (now, seat) = (self.ship.standing(agent), self.seat_of(agent));
        let due = self.with(|log, _| {
            log.go_through(agent, |open| {
                let Some(written) = open.written else {
                    return true;
                };
                // One given to a computer the agent has left is seen to when it is called off there.
                if open.given.as_ref() != Some(&seat) {
                    return true;
                }
                // The turn that took it in is over; one that asks wants an answer besides. Until then the agent is at
                // work for who wrote it, also after a first word to them. A program is put to sleep only at rest.
                open.over |= now.as_ref().is_some_and(|now| {
                    matches!(now.state.as_str(), "ready" | "sleeping") && now.since > written
                });
                !open.over || open.letter.asks(agent) && !open.answered
            })
            .map_err(unwritten)?;
            let open = log.all_open_of(agent).into_iter();
            let due = open.filter(|open| open.given.is_none());
            Ok(due.map(|open| open.letter.clone()).collect())
        });
        due.unwrap_or_else(|(_, said)| {
            eprintln!("inbox: nothing is given to {agent}: {}", said["error"]);
            Vec::new()
        })
    }

    /// An agent off the crew: nothing of it goes on, and no letter waits for it.
    async fn call_off(&self, agent: &str) {
        let core = |op, body| self.ship.core(op, body);
        if self.stop_at(&core, agent, &self.seat_of(agent)).await {
            let _ = self.with(|log, _| log.go_through(agent, |_| false).map_err(unwritten));
        }
    }

    /// A letter that a core has not typed is cancelled there; one that it has typed is noted. One that it has begun to
    /// type cannot be taken back. `Err`: the core is to be asked again.
    async fn take_back(
        &self,
        core: &impl Core,
        agent: &str,
        id: &str,
        at: &str,
    ) -> Result<(), Refused> {
        let (name, said) = named(core, agent, id).await;
        let said = match said {
            Ok(said) if said["status"] == "written" => {
                self.note(agent, id, at, true);
                return Ok(());
            }
            Ok(_) => {
                let body = json!({ "agent_id": agent, "delivery_id": name });
                core("delivery.cancel", body).await
            }
            refused => refused,
        };
        match said {
            Err(refused) if refused.retryable => Err(refused),
            _ => Ok(()),
        }
    }

    /// Leaves an agent no letter, no alarm and no process at one core. `false`: not all of it yet.
    async fn stop_at(&self, core: &impl Core, agent: &str, at: &str) -> bool {
        // Of one off the crew only what the core has is still told; of one that moved also what it may have.
        let mut untyped: BTreeSet<String> = self.unwritten_of(agent).into_iter().collect();
        let open = self.open(agent).into_iter().filter(|open| !open.typed);
        untyped.extend(open.map(|open| open.id));
        for id in untyped {
            if self.take_back(core, agent, &id, at).await.is_err() {
                return false;
            }
        }
        let named = json!({ "agent_id": agent });
        match core("intent.list", named.clone()).await {
            Err(refused) => refused.code == "not_found",
            Ok(alarms) => {
                for id in alarms["items"].as_array().into_iter().flatten() {
                    let id = id["intent_id"].as_str().unwrap_or_default();
                    let body = json!({ "agent_id": agent, "call_id": format!("off-{id}"), "intent_id": id });
                    // One that has just rung is no longer there to be cancelled.
                    if let Err(refused) = core("intent.cancel", body).await
                        && refused.code != "not_found"
                    {
                        return false;
                    }
                }
                // The turn that the core would go back to ends with the process.
                core("terminal.stop", named).await.is_ok()
            }
        }
    }

    /// Gives the core the letters of an agent, one after another. `Err`: why the first that did not go waits. One
    /// that the core refuses for good does not hold those behind it.
    async fn give_all(&self, agent: &str, due: &[Letter]) -> Result<(), Value> {
        let (ship, of) = (self.ship.clone(), agent.to_owned());
        let said = spawn_blocking(move || ship.declare(&of)).await;
        let said = said.map_err(|_| failed("failed"))?;
        if let Some(code) = said["refused"]["code"].as_str() {
            let mut why = failed(code);
            if said["refused"]["until"].is_u64() {
                why["until"] = said["refused"]["until"].clone();
            }
            return Err(why);
        }
        self.watch(agent).await.map_err(|r| failed(&r.code))?;
        // The core has taken the agent again: what stood against it is over, however long the letters take.
        let former = lock(&self.post.refused).remove(agent);
        if former.is_some() {
            self.tell();
        }
        let mut first = None;
        for letter in due {
            match self.give(agent, letter).await {
                Ok(()) => self.note(agent, &letter.id, &self.seat_of(agent), false),
                Err(held) => {
                    if !held.why.is_null() {
                        first.get_or_insert(held.why);
                    }
                    if held.passing {
                        break;
                    }
                }
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// One letter with its files. The core keeps one id once, so a letter given again after a lost answer is one.
    async fn give(&self, agent: &str, letter: &Letter) -> Result<(), Held> {
        let group = self.with(|_, crew| Ok(group_name(crew, letter)));
        let group = group.map_err(|_| Held::here("failed", true))?;
        // The core takes no letter without an author.
        let author = match letter.from.name.trim() {
            "" => &letter.from.id,
            _ => &letter.from.name,
        };
        let (words, lines) = incoming::trailing(&letter.text);
        let core = |op, body| self.ship.core(op, body);
        let (delivery, _) = named(&core, agent, &letter.id).await;
        let mut text = words.to_owned();
        let quiet = !letter.wakes(agent);
        let mut files = Vec::new();
        for (n, line) in lines.into_iter().enumerate() {
            let Some((id, _, _, name)) = incoming::file_of(line) else {
                continue;
            };
            let name = name.replace("%5D", "]").replace("%25", "%");
            let spoken = self.spoken(agent, letter, id).await?;
            let with_words = |named: &str| spoken.map(|words| format!("{named} (its words: {words})"));
            let line = if quiet {
                // It is named; the agent takes it by its tool if it has to.
                Some(format!("file: {}", with_words(&name).unwrap_or(name)))
            } else {
                match self.attach(agent, &delivery, letter, n, id, &name).await? {
                    Some(file) => {
                        let line = with_words(file["name"].as_str().unwrap_or_default());
                        files.push(file);
                        line
                    }
                    None => Some(format!("{name}: the file is gone")),
                }
            };
            if let Some(line) = line {
                text = format!("{text}\n{line}").trim_start().to_owned();
            }
        }
        let at = DateTime::from_timestamp_millis(letter.at as i64).unwrap_or_default();
        let mut metadata = json!({ "from": letter.from.id, "kind": letter.from.kind });
        if let Some(group) = group {
            metadata["group"] = group.into();
        }
        let mut body = json!({
            "agent_id": agent,
            "delivery_id": delivery,
            "kind": "observation",
            "author": author,
            "source": letter.via.as_deref().unwrap_or("chat"),
            "created_at": at.to_rfc3339_opts(SecondsFormat::Millis, true),
            "text": text,
            "metadata": metadata,
        });
        // Nobody reads an answer to the board or to an alarm: what they tell carries no address for one.
        if letter.group().is_some() || letter.from.kind != Kind::Ship {
            body["kind"] = "letter".into();
            body["letter_id"] = letter.id.as_str().into();
            body["reply_ref"] = letter.group().unwrap_or(&letter.from.id).into();
        }
        // A person who asks is told the agent's first words while it works.
        if letter.asks(agent) {
            body["first_words"] = true.into();
        }
        if quiet {
            body["quiet"] = true.into();
        }
        if !files.is_empty() {
            body["files"] = files.into();
        }
        match self.ship.core("delivery.submit", body).await {
            // It has this id: it took the letter and the answer was lost.
            Err(refused) if refused.code != "conflict" => Err(Held::by(&refused.code, &refused)),
            _ => Ok(()),
        }
    }

    /// An operation of shared/message-media on a file of a letter.
    async fn of_file(&self, letter: &Letter, op: &'static str, mut asked: Value) -> Result<Value, Held> {
        asked["thread"] = match letter.group() {
            Some(group) => group.into(),
            None => format!("direct:{}", letter.to[0]).into(),
        };
        let ship = self.ship.clone();
        let said = spawn_blocking(move || ship.media(&super::ship::me(), op, asked)).await;
        let said = said.ok().and_then(Result::ok);
        // The ship's own trouble, which may pass; a file that is gone is answered, not failed.
        said.ok_or_else(|| Held::here("file", true))
    }

    /// What is said in a recording of a letter. The letter waits while the words may still come.
    async fn spoken(&self, agent: &str, letter: &Letter, id: &str) -> Result<Option<String>, Held> {
        let said = self.of_file(letter, "words", json!({ "id": id })).await?;
        if said["hearing"] == true {
            self.hear_again(agent);
            let why = Value::Null;
            return Err(Held { why, passing: false });
        }
        let words = said["text"].as_str().filter(|words| !words.is_empty());
        Ok(words.map(str::to_owned))
    }

    /// Rings for the agent in a moment, once however often its recording is asked for before.
    fn hear_again(&self, agent: &str) {
        let waiting = self.post.hearing.clone();
        if !lock(&waiting).insert(agent.to_owned()) {
            return;
        }
        let (ring, agent) = (self.post.send.clone(), agent.to_owned());
        tokio::spawn(async move {
            tokio::time::sleep(HEARING).await;
            lock(&waiting).remove(&agent);
            let _ = ring.send(Ring::Agent(agent));
        });
    }

    /// A file of a letter as the core takes it, its bytes sent up first. `None`: there is no such file any more.
    async fn attach(
        &self,
        agent: &str,
        delivery: &str,
        letter: &Letter,
        n: usize,
        id: &str,
        name: &str,
    ) -> Result<Option<Value>, Held> {
        let carried = self.of_file(letter, "carry", json!({ "id": id, "most": MOST })).await?;
        let data = carried["data"].as_str();
        let Some(bytes) = data.and_then(|data| STANDARD.decode(data).ok()) else {
            return Ok(None);
        };
        let name = carried["name"].as_str().unwrap_or(name);
        let name: String = name
            .chars()
            .map(|c| match c {
                '/' | '\\' | ':' => '_',
                c if c.is_control() => '_',
                c => c,
            })
            .collect();
        let mut file = json!({ "name": name, "mime": carried["type"] });
        if bytes.is_empty() {
            file["data_b64"] = "".into();
            return Ok(Some(file));
        }
        let upload = hex(&Sha256::digest(format!("{agent}\0{delivery}\0{n}")));
        let send = |part: usize| {
            let chunk = &bytes[part * PART..bytes.len().min((part + 1) * PART)];
            let body = json!({
                "agent_id": agent,
                "delivery_id": delivery,
                "upload_id": upload,
                "size": bytes.len(),
                "offset": part * PART,
                "data_b64": STANDARD.encode(chunk),
            });
            self.ship.core("delivery.upload", body)
        };
        for part in 0..=(bytes.len() - 1) / PART {
            match send(part).await {
                // The letter was taken before with these bytes.
                Err(refused) if refused.code != "conflict" => {
                    return Err(Held::by("file", &refused));
                }
                _ => {}
            }
        }
        file["upload_id"] = upload.into();
        Ok(Some(file))
    }

    /// The core at `at` has the letter, by its id or a name of it; `typed`: it has typed it too.
    fn note(&self, agent: &str, id: &str, at: &str, typed: bool) {
        let noted = self.with(|log, _| {
            log.go_through(agent, |open| {
                if is_name_of(id, &open.letter.id) {
                    open.given.get_or_insert_with(|| at.to_owned());
                    open.written = open.written.or(typed.then(now_ms));
                }
                true
            })
            .map_err(unwritten)
        });
        if let Err((_, said)) = noted {
            eprintln!("inbox: a letter to {agent} is not noted: {}", said["error"]);
        }
        self.tell();
    }

    /// The core said that it typed a letter.
    pub fn written(&self, agent: &str, id: &str) {
        self.note(agent, id, &self.seat_of(agent), true);
    }

    /// Asks what became of what the core has and has not said it typed.
    async fn ask_after(&self, agent: &str) {
        let seat = self.seat_of(agent);
        let mut queued = false;
        for open in self.open(agent) {
            // Where one that waits for another letter is queued, those behind it are.
            if open.quiet && queued {
                continue;
            }
            let Some(at) = open.given.filter(|_| !open.typed) else {
                continue;
            };
            // The one that has it is asked, which may be a computer the agent is leaving.
            let core = |op, body| match at == seat {
                true => self.ship.core(op, body),
                false => self.ship.core_at((!at.is_empty()).then(|| at.clone()), op, body),
            };
            let id = open.id;
            match named(&core, agent, &id).await.1 {
                Ok(said) if said["status"] == "written" => {
                    self.note(agent, &id, &at, true);
                }
                Err(refused) if refused.code == "not_found" => self.forgotten(agent, &id),
                _ => queued |= open.quiet,
            }
        }
    }

    /// The core does not know a letter it was given: it is given again.
    fn forgotten(&self, agent: &str, id: &str) {
        let _ = self.with(|log: &mut Log, _| {
            log.go_through(agent, |open| {
                if open.letter.id == id {
                    open.given = None;
                }
                true
            })
            .map_err(unwritten)
        });
    }
}

/// A letter an agent is not done with, as far as the cores go.
struct Sent {
    /// It wakes nobody and comes with the next one that does.
    quiet: bool,
    id: String,
    given: Option<String>,
    typed: bool,
}

/// How one core is asked.
trait Core: Fn(&'static str, Value) -> Said + Send + Sync {}
impl<T: Fn(&'static str, Value) -> Said + Send + Sync> Core for T {}

/// The name under which a core can have a letter, and what it says of it. One that it has cancelled stays cancelled
/// there, as after a move to another computer and back: the letter goes under the next name.
async fn named(core: &impl Core, agent: &str, id: &str) -> (String, Result<Value, Refused>) {
    let (mut name, mut n) = (id.to_owned(), 1);
    loop {
        let body = json!({ "agent_id": agent, "delivery_id": name });
        let said = core("delivery.status", body).await;
        if !said.as_ref().is_ok_and(|said| said["status"] == "cancelled") {
            return (name, said);
        }
        n += 1;
        name = format!("{id}.{n}");
    }
}

fn is_name_of(name: &str, id: &str) -> bool {
    let next = name.strip_prefix(id).and_then(|rest| rest.strip_prefix('.'));
    name == id || next.is_some_and(|n| n.parse::<u32>().is_ok())
}

fn group_name(crew: &Crew, letter: &Letter) -> Option<String> {
    let group = letter.group().and_then(|group| crew.group(group));
    group.map(|group| group.name.clone())
}

#[cfg(test)]
#[path = "../tests/deliver_tests.rs"]
mod tests;
