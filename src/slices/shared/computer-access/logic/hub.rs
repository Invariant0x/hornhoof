//! F104: what the ship knows of its computers and what runs on them. Nothing here waits: a line for a helper is put
//! in the queue of its computer, the output of a command is kept in its job until the line that asked reads it.
//! On a computer that joined a ship the same queue goes up to the ship (`carry`).
use app_core::access::Principal;
use base64::{Engine, engine::general_purpose::STANDARD};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// The computer this installation runs on; the others are named by their machine id.
pub const HERE: &str = "";
/// A helper says something at least every 10 s; silent longer than this, its computer does not answer.
pub const SILENT: Duration = Duration::from_secs(30);
/// A job nobody reads this long has lost its line.
const UNREAD: Duration = Duration::from_secs(60);
/// The most output of one command kept unread.
const KEPT: usize = 8 * 1024 * 1024;
/// The most one read or one `data` carries.
pub const PIECE: usize = 128 * 1024;
/// The most `carry` gives at once.
const CARRIED: usize = 512 * 1024;
const MAX_LOG: usize = 5000;
/// What the record says of a command until its computer, back again, tells how it ended.
const LOST: &str = "the connection was lost, the command may still run";
/// Seconds after the switch: by then a launcher that looks would have come.
const LATE: u64 = 120;
pub const COMMAND_MAX: usize = 64 * 1024;

/// The switch of one computer, as it is kept.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Card {
    /// The switch.
    pub on: bool,
    /// Its helper has come since the switch was turned on.
    pub allowed: bool,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub os: String,
    /// The language of who turned the switch: launchers up to 2.1.19 ask on that computer in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    /// When the switch was last turned on, seconds since 1970.
    #[serde(default)]
    pub since: u64,
}

impl Card {
    pub fn state(&self) -> &'static str {
        match (self.on, self.allowed) {
            (false, _) => "off",
            (true, false) => "asked",
            (true, true) => "on",
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Taken {
    pub at: u64,
    pub agent: String,
    pub computer: String,
    machine: String,
    pub command: String,
    run: String,
    /// `exit N`, or why it has no exit code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Book {
    pub computers: BTreeMap<String, Card>,
    #[serde(default)]
    pub log: Vec<Taken>,
}

/// What an agent tool asks of the ship.
pub enum Ask {
    Run {
        computer: String,
        command: String,
        /// Its input follows in `In`.
        stdin: bool,
        /// Its stdout alone is kept: the bytes of a file.
        raw: bool,
    },
    In {
        id: String,
        data: String,
        more: bool,
    },
    Read {
        id: String,
    },
    Stop {
        id: String,
    },
}

struct Job {
    computer: String,
    agent: String,
    raw: bool,
    out: Vec<u8>,
    end: Option<Result<i64, String>>,
    read: Instant,
}

/// Lines on their way to the other side, numbered from 1.
#[derive(Default)]
struct Queue {
    last: u64,
    lines: VecDeque<(u64, Value)>,
    bytes: usize,
}

fn size(line: &Value) -> usize {
    line["data"].as_str().map_or(0, str::len) + line["command"].as_str().map_or(0, str::len) + 64
}

impl Queue {
    fn push(&mut self, line: Value) {
        self.last += 1;
        self.bytes += size(&line);
        self.lines.push_back((self.last, line));
    }
    fn pop(&mut self) -> Option<Value> {
        let (_, line) = self.lines.pop_front()?;
        self.bytes -= size(&line);
        Some(line)
    }
}

#[derive(Default)]
struct Computer {
    queue: Queue,
    heard: Option<Instant>,
    /// What the ship's machines call a joined computer and the launcher this one; in memory only.
    name: Option<String>,
    /// Who added a joined computer, as the ship's machines tell; in memory only.
    owner: Option<String>,
    /// Over `carry`: what the other side named itself, and the last of its lines taken.
    boot: Option<String>,
    got: u64,
}

#[derive(Default)]
struct State {
    book: Book,
    computers: HashMap<String, Computer>,
    jobs: HashMap<String, Job>,
}

impl State {
    fn queue(&mut self, computer: &str, line: Value) {
        let to = self.computers.entry(computer.to_owned()).or_default();
        to.queue.push(line);
    }

    /// A joined computer whose switch is on is told so: what was on its way went with a side that started anew.
    fn tell_on(&mut self, computer: &str) {
        let card = self.book.computers.get(computer);
        let ask = Hub::wanted(card)["ask"].as_str().map(str::to_owned);
        if computer != HERE && ask.is_some() {
            self.queue(computer, asking(ask.as_deref()));
        }
    }

    /// The name each computer goes by: its card's own, else the one the ship's machines told, numbered where
    /// another has it.
    fn names(&self) -> BTreeMap<String, String> {
        let cards = self.book.computers.iter();
        let mut names: BTreeMap<String, String> = cards
            .filter(|(_, card)| !card.name.is_empty())
            .map(|(key, card)| (key.clone(), card.name.clone()))
            .collect();
        let told: BTreeMap<&String, &String> = self
            .computers
            .iter()
            .filter_map(|(key, c)| Some((key, c.name.as_ref()?)))
            .collect();
        for (key, said) in told {
            if !names.contains_key(key) {
                let name = free(said, |name| names.values().any(|taken| taken == name));
                names.insert(key.clone(), name);
            }
        }
        names
    }

    fn online(&self, computer: &str) -> bool {
        let heard = self.computers.get(computer).and_then(|c| c.heard);
        heard.is_some_and(|at| at.elapsed() < SILENT)
    }

    /// A command is over, once: the record has how.
    fn finish(&mut self, id: &str, end: Result<i64, String>) {
        let Some(job) = self.jobs.get_mut(id).filter(|j| j.end.is_none()) else {
            return;
        };
        let how = ended(&end);
        job.end = Some(end);
        let taken = self.book.log.iter_mut().rev().find(|t| t.run == id);
        if let Some(taken) = taken {
            taken.ended = Some(how);
        }
    }

    /// Every command of a computer is over, with the reason; what was not yet sent there is never sent.
    fn fail(&mut self, computer: &str, why: &str) {
        if let Some(to) = self.computers.get_mut(computer) {
            for (_, line) in &mut to.queue.lines {
                if matches!(line["t"].as_str(), Some("run" | "in")) {
                    // Its number stays: the other side counts them.
                    to.queue.bytes -= size(line);
                    *line = json!({ "t": "alive" });
                    to.queue.bytes += size(line);
                }
            }
        }
        let jobs = self.jobs.iter().filter(|(_, j)| j.computer == computer);
        let over: Vec<String> = jobs.map(|(id, _)| id.clone()).collect();
        for id in over {
            self.finish(&id, Err(why.to_owned()));
        }
    }

    /// The command is ended where it runs and forgotten.
    fn stop(&mut self, id: &str, why: &str) {
        let running = self.jobs.get(id).filter(|j| j.end.is_none());
        if let Some(computer) = running.map(|j| j.computer.clone()) {
            self.queue(&computer, json!({ "t": "stop", "id": id }));
            self.finish(id, Err(why.to_owned()));
        }
        self.jobs.remove(id);
    }
}

/// How a command ended, as the record has it.
fn ended(end: &Result<i64, String>) -> String {
    match end {
        Ok(code) => format!("exit {code}"),
        Err(why) => why.clone(),
    }
}

/// Two Macs of one name are told apart by a number: a command names its computer.
fn free(said: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut name = said.to_owned();
    let mut number = 2;
    while taken(&name) {
        name = format!("{said} {number}");
        number += 1;
    }
    name
}

type Save = dyn Fn(&Book) -> bool + Send + Sync;

pub struct Hub {
    state: Mutex<State>,
    save: Box<Save>,
    /// What this process is named over `carry`.
    pub boot: String,
}

/// The status and the body a line is answered with.
pub type Said = (u16, Value);

pub fn refused(words: impl Into<String>) -> Said {
    (409, json!({ "error": words.into() }))
}

pub fn id() -> String {
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn word(line: &Value, key: &str) -> String {
    let said = line[key].as_str().unwrap_or_default();
    said.chars().take(200).collect()
}

impl Hub {
    /// `name` is what the launcher calls this computer.
    pub fn new(
        book: Book,
        name: Option<String>,
        save: impl Fn(&Book) -> bool + Send + Sync + 'static,
    ) -> Self {
        let mut state = State {
            book,
            ..State::default()
        };
        state.computers.entry(HERE.to_owned()).or_default().name = name;
        let all: Vec<String> = state.book.computers.keys().cloned().collect();
        all.iter().for_each(|computer| state.tell_on(computer));
        Self {
            state: Mutex::new(state),
            save: Box::new(save),
            boot: id(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn change(&self, state: &mut State, computer: &str, act: impl FnOnce(&mut Card)) -> bool {
        act(state.book.computers.entry(computer.to_owned()).or_default());
        (self.save)(&state.book)
    }

    /// This computer and every other that has a switch or a name, as the screen and the agents are told them.
    pub fn list(&self) -> Vec<Value> {
        let state = self.state();
        let names = state.names();
        let mut keys: BTreeSet<&str> = state.book.computers.keys().map(String::as_str).collect();
        keys.extend(names.keys().map(String::as_str));
        keys.insert(HERE);
        let one = |key: &&str| {
            let card = state.book.computers.get(*key).cloned().unwrap_or_default();
            json!({
                "machine": key,
                "name": names.get(*key),
                "os": card.os,
                "state": card.state(),
                "online": state.online(key),
                // No helper has come: the card says what to run there.
                "late": card.state() == "asked"
                    && app_core::clock::now_secs() >= card.since + LATE,
            })
        };
        keys.iter().map(one).collect()
    }

    /// The computer was disconnected from the ship: its switch and what ran there are forgotten.
    pub fn forget(&self, computer: &str) {
        let mut state = self.state();
        state.fail(computer, "the computer was disconnected");
        state.computers.remove(computer);
        state.book.computers.remove(computer);
        (self.save)(&state.book);
    }

    /// On a joined computer: the ship ended it. What ran for the ship ends, and the helper is told `off`, now or
    /// in answer to its next `hello`, for no switch here is on.
    pub fn ended(&self) {
        let mut state = self.state();
        state.fail(HERE, "the computer was disconnected");
        state.computers.remove(SHIP);
        state.queue(HERE, json!({ "t": "off" }));
        self.change(&mut state, HERE, |card| {
            card.on = false;
            card.allowed = false;
            card.ask = None;
        });
    }

    /// Who turns the switch of a computer and reads its record: the captain any, a person the one they added.
    pub fn may(&self, who: &Principal, computer: &str) -> bool {
        let state = self.state();
        let owner = state.computers.get(computer).and_then(|c| c.owner.as_ref());
        who.owner || owner == Some(&who.id)
    }

    /// The last commands of one computer, the newest first.
    pub fn record(&self, computer: &str) -> Vec<Value> {
        let state = self.state();
        let mine = state.book.log.iter().rev();
        let mine = mine.filter(|t| t.machine == computer).take(10);
        mine.map(|t| json!(t)).collect()
    }

    /// The person flips the switch of a computer. `joined` is false for the computer of this installation.
    pub fn switch(&self, computer: &str, on: bool, lang: &str) -> bool {
        let mut state = self.state();
        let saved = self.change(&mut state, computer, |card| {
            if on {
                card.on = true;
                card.ask = Some(lang.to_owned());
                card.since = app_core::clock::now_secs();
            } else {
                card.on = false;
                card.allowed = false;
                card.ask = None;
            }
        });
        if !on {
            // Also to one not heard for a while: over the fleet its helper may still be connected.
            state.queue(computer, json!({ "t": "off" }));
            state.fail(computer, "access was turned off");
        }
        // A joined computer's launcher asks its own installation whether it is wanted.
        if computer != HERE {
            state.queue(computer, asking(on.then_some(lang)));
        }
        // What the failed commands wrote in the record.
        (self.save)(&state.book) && saved
    }

    /// What `wanted` prints on this computer.
    pub fn wanted(card: Option<&Card>) -> Value {
        let ask = card
            .filter(|c| c.on)
            .map(|c| c.ask.as_deref().unwrap_or("en"));
        json!({ "ask": ask })
    }

    /// One line of the helper of a computer.
    pub fn heard(&self, computer: &str, line: &Value) {
        let mut state = self.state();
        let from = state.computers.entry(computer.to_owned()).or_default();
        from.heard = Some(Instant::now());
        let id = line["id"].as_str().unwrap_or_default();
        match line["t"].as_str() {
            Some("hello") => {
                // A new connection: what ran over the last one ended with it.
                state.fail(computer, "the computer reconnected");
                let card = state.book.computers.get(computer);
                let refused = !card.is_some_and(|c| c.on);
                let said = word(line, "name");
                let name = free(&said, |name| {
                    let mut others = state.book.computers.iter();
                    others.any(|(key, card)| key != computer && card.name == name)
                });
                self.change(&mut state, computer, |card| {
                    card.name = name;
                    card.os = word(line, "os");
                    card.allowed = !refused;
                });
                if refused {
                    state.queue(computer, json!({ "t": "off" }));
                }
            }
            Some("out") => {
                let data = line["data"].as_str().and_then(|d| STANDARD.decode(d).ok());
                let Some(job) = state.jobs.get_mut(id).filter(|j| j.computer == computer) else {
                    return;
                };
                let wanted = job.end.is_none() && !(job.raw && line["err"] == true);
                if let Some(data) = data.filter(|_| wanted) {
                    job.out.extend(data);
                    if job.out.len() > KEPT {
                        state.finish(id, Err("too much output was not read".to_owned()));
                        state.queue(computer, json!({ "t": "stop", "id": id }));
                    }
                }
            }
            Some("done") => {
                let end = match line["code"].as_i64() {
                    Some(code) if line["error"].is_null() => Ok(code),
                    _ => Err(word(line, "error")),
                };
                let mut log = state.book.log.iter_mut().rev();
                let late = log.find(|t| t.run == id && t.machine == computer);
                if let Some(late) = late.filter(|t| t.ended.as_deref() == Some(LOST)) {
                    late.ended = Some(ended(&end));
                    (self.save)(&state.book);
                } else if state.jobs.get(id).is_some_and(|j| j.computer == computer) {
                    state.finish(id, end);
                    (self.save)(&state.book);
                }
            }
            Some("off") => {
                self.change(&mut state, computer, |card| {
                    card.on = false;
                    card.allowed = false;
                    card.ask = None;
                });
                state.fail(computer, "access was turned off on the computer");
                (self.save)(&state.book);
            }
            _ => {}
        }
    }

    /// The next line for the helper of this computer.
    pub fn next(&self, computer: &str) -> Option<Value> {
        self.state().computers.get_mut(computer)?.queue.pop()
    }

    /// The connection to the helper of this computer is new or gone: nothing queued for it is done, what ran is over.
    pub fn lost(&self, computer: &str) {
        let mut state = self.state();
        let from = state.computers.entry(computer.to_owned()).or_default();
        from.queue = Queue::default();
        from.heard = None;
        state.fail(computer, "the computer went away");
        (self.save)(&state.book);
    }

    /// On a joined computer: a line of the ship for the helper here.
    pub fn down(&self, line: Value) {
        self.state().queue(HERE, line);
    }

    fn target(state: &State, computer: &str) -> Result<(String, String), Said> {
        let found = state.names().into_iter().find(|(_, name)| name == computer);
        let Some((key, _)) = found else {
            return Err(refused(format!("No computer is named {computer}.")));
        };
        match state.book.computers.get(&key).map_or("off", Card::state) {
            "off" => {
                return Err(refused(format!(
                    "Full access to {computer} is off: a person turns it on with the switch on its card."
                )));
            }
            "asked" => {
                return Err(refused(format!(
                    "Full access to {computer} is on, but the computer has not answered yet."
                )));
            }
            _ => {}
        }
        if !state.online(&key) {
            let why = format!("{computer} does not answer: it is asleep, off or out of reach.");
            return Err(refused(why));
        }
        Ok((key, computer.to_owned()))
    }

    /// A new job on a computer, written in the record before anything is sent there.
    fn start(
        &self,
        state: &mut State,
        agent: &str,
        (key, name): (String, String),
        command: String,
        raw: bool,
    ) -> Result<String, Said> {
        let id = id();
        state.book.log.push(Taken {
            at: app_core::clock::now_secs(),
            agent: agent.to_owned(),
            computer: name,
            machine: key.clone(),
            command,
            run: id.clone(),
            ended: None,
        });
        let over = state.book.log.len().saturating_sub(MAX_LOG);
        state.book.log.drain(..over);
        if !(self.save)(&state.book) {
            return Err(refused("The record could not be written."));
        }
        let job = Job {
            computer: key,
            agent: agent.to_owned(),
            raw,
            out: Vec::new(),
            end: None,
            read: Instant::now(),
        };
        state.jobs.insert(id.clone(), job);
        Ok(id)
    }

    /// One thing a line asked. `logged` is the command or path as the record is to have it.
    pub fn ask(&self, agent: &str, ask: Ask, logged: String) -> Said {
        self.asked(agent, ask, logged).unwrap_or_else(|no| no)
    }

    fn asked(&self, agent: &str, ask: Ask, logged: String) -> Result<Said, Said> {
        let mut state = self.state();
        let gone = || refused("That command is over.");
        let mine = |j: &Job| j.agent == agent;
        match ask {
            Ask::Run {
                computer,
                command,
                stdin,
                raw,
            } => {
                if command.is_empty() || command.len() > COMMAND_MAX {
                    return Err(refused("A command is 1 to 65536 bytes."));
                }
                let to = Self::target(&state, &computer)?;
                let key = to.0.clone();
                let id = self.start(&mut state, agent, to, logged, raw)?;
                let line = json!({ "t": "run", "id": id, "command": command, "stdin": stdin });
                state.queue(&key, line);
                Ok((200, json!({ "id": id })))
            }
            Ask::In { id, data, more } => {
                let job = state.jobs.get_mut(&id).filter(|j| mine(j)).ok_or_else(gone)?;
                // The command ended before its input did: its end is read.
                if job.end.is_some() {
                    return Ok((410, json!({})));
                }
                job.read = Instant::now();
                let key = job.computer.clone();
                // Input goes no faster than the computer takes it: asked again a moment later.
                let waiting = state.computers.get(&key).map_or(0, |c| c.queue.bytes);
                if waiting >= KEPT {
                    return Ok((429, json!({})));
                }
                state.queue(
                    &key,
                    json!({ "t": "in", "id": id, "data": data, "more": more }),
                );
                Ok((200, json!({})))
            }
            Ask::Read { id } => {
                let job = state.jobs.get_mut(&id).filter(|j| mine(j)).ok_or_else(gone)?;
                job.read = Instant::now();
                let piece: Vec<u8> = job.out.drain(..job.out.len().min(PIECE)).collect();
                let mut body = json!({ "data": STANDARD.encode(&piece), "done": false });
                // The end is told once all of the output was.
                if job.out.is_empty()
                    && let Some(end) = &job.end
                {
                    body["done"] = true.into();
                    match end {
                        Ok(code) => body["code"] = (*code).into(),
                        Err(why) => body["error"] = why.clone().into(),
                    }
                    state.jobs.remove(&id);
                }
                Ok((200, body))
            }
            Ask::Stop { id } => {
                if state.jobs.get(&id).is_some_and(mine) {
                    state.stop(&id, "stopped");
                    (self.save)(&state.book);
                }
                Ok((200, json!({})))
            }
        }
    }

    fn stop_where(&self, why: &str, pick: impl Fn(&Job) -> bool) {
        let mut state = self.state();
        let ids: Vec<String> = state
            .jobs
            .iter()
            .filter(|(_, job)| pick(job))
            .map(|(id, _)| id.clone())
            .collect();
        ids.iter().for_each(|id| state.stop(id, why));
        if !ids.is_empty() {
            (self.save)(&state.book);
        }
    }

    /// Looked at every few seconds: a silent computer ends its commands, an unread command is ended.
    pub fn sweep(&self) {
        if app_core::pause::is_paused() {
            self.stop_where("the project is paused", |_| true);
        }
        let excluded = |job: &Job| app_core::exclusion::is_excluded(&job.agent);
        self.stop_where("the agent was excluded", excluded);
        let mut state = self.state();
        let lost: Vec<String> = state
            .jobs
            .values()
            .filter(|j| j.end.is_none() && !state.online(&j.computer))
            .map(|j| j.computer.clone())
            .collect();
        let mut changed = !lost.is_empty();
        for computer in lost {
            state.fail(&computer, LOST);
        }
        let unread: Vec<String> = state
            .jobs
            .iter()
            .filter(|(_, job)| job.read.elapsed() > UNREAD)
            .map(|(id, _)| id.clone())
            .collect();
        changed |= !unread.is_empty();
        unread.iter().for_each(|id| state.stop(id, "not read"));
        if changed {
            (self.save)(&state.book);
        }
    }

    /// `carry` of the operations: takes the lines of the other side of `computer` not yet taken and gives ours not
    /// yet confirmed. `take` is what a taken line does here. True when the other side started anew.
    pub fn carry(
        &self,
        computer: &str,
        input: &Value,
        mut take: impl FnMut(&Value),
    ) -> (Value, bool) {
        let mut taken = Vec::new();
        let (got, lines, anew) = {
            let mut state = self.state();
            let boot = input["boot"].as_str();
            let other = state.computers.entry(computer.to_owned()).or_default();
            // What it has before its first word here is of the process before this one.
            let first = other.boot.is_none();
            let anew = boot.is_some() && !first && other.boot.as_deref() != boot;
            for (key, kept) in [("name", &mut other.name), ("owner", &mut other.owner)] {
                let said = word(input, key);
                if !said.is_empty() {
                    *kept = Some(said);
                }
            }
            if anew {
                other.got = 0;
                // What ran is over; a no that is still on its way is not lost with it.
                let dropped = std::mem::take(&mut other.queue);
                for (_, line) in dropped.lines {
                    if line["t"] == "off" {
                        other.queue.push(line);
                    }
                }
            }
            if boot.is_some() {
                other.boot = boot.map(str::to_owned);
            }
            let confirmed = input["got"].as_u64().filter(|_| !first).unwrap_or(0);
            while other
                .queue
                .lines
                .front()
                .is_some_and(|(n, _)| *n <= confirmed)
            {
                other.queue.pop();
            }
            for one in input["lines"].as_array().into_iter().flatten() {
                if one["n"].as_u64() == Some(other.got + 1) {
                    other.got += 1;
                    taken.push(one["line"].clone());
                }
            }
            let mut room = CARRIED;
            let lines: Vec<Value> = other
                .queue
                .lines
                .iter()
                .take_while(|(_, line)| {
                    let fits = size(line) <= room;
                    room = room.saturating_sub(size(line));
                    fits
                })
                .map(|(n, line)| json!({ "n": n, "line": line }))
                .collect();
            let got = other.got;
            if anew {
                state.fail(computer, "the computer restarted");
                (self.save)(&state.book);
                state.tell_on(computer);
            }
            (got, lines, anew)
        };
        taken.iter().for_each(&mut take);
        (
            json!({ "boot": self.boot, "got": got, "lines": lines }),
            anew,
        )
    }

    /// Whether a command of this computer is not over.
    pub fn expects(&self, computer: &str) -> bool {
        let state = self.state();
        let mut jobs = state.jobs.values();
        jobs.any(|j| j.computer == computer && j.end.is_none())
    }

    /// On a joined computer: the line goes up to the ship.
    pub fn up(&self, line: Value) {
        self.state().queue(SHIP, line);
    }

    /// On a joined computer: the switch of the ship for it, on with the language of who turned it.
    pub fn told_to_ask(&self, lang: Option<&str>) {
        let mut state = self.state();
        self.change(&mut state, HERE, |card| {
            card.on = lang.is_some();
            card.allowed &= card.on;
            card.ask = lang.map(str::to_owned);
        });
    }

    /// On a joined computer: its helper has come.
    pub fn came(&self) {
        let mut state = self.state();
        self.change(&mut state, HERE, |card| card.allowed = card.on);
    }
}

/// On a joined computer the queue up to the ship is kept under this name, beside the queue to its own helper.
pub const SHIP: &str = "ship";

/// The line that tells a joined computer its switch: a language while it is on.
fn asking(lang: Option<&str>) -> Value {
    json!({ "t": "ask", "lang": lang })
}

#[cfg(test)]
#[path = "../tests/hub.rs"]
mod tests;
