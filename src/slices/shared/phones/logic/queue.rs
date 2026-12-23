//! Who holds a phone, who waits for it, for how long (V1 queue.ts, binding.ts). A phone serves one agent at a time,
//! in its turn and for its task; the next agent waits in a first-in first-out line and nobody is displaced.
use super::{
    Error, Result,
    ledger::{Ledger, Session, end_of, rand_id, verdict},
    presence::{Ask, Links},
    registry::{Open, Phone, Registry},
    screen::{Screens, Watch},
    work::{Machine, Turn, Work},
};
use serde::Serialize;
use std::{
    future::Future,
    sync::{Arc, Mutex, MutexGuard},
};

/// How long a session lasts without an action, in milliseconds.
pub(super) const LEASE_MS: u64 = 30_000;
pub(super) type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// An agent in a turn of its work: the one that borrows a phone.
#[derive(Clone, Debug)]
pub(super) struct Agent {
    pub id: String,
    pub project: String,
    pub turn: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Status {
    Queued,
    Active,
    Ended,
    Cancelled,
}
/// Why a session ended or a place in the line was cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reason {
    #[cfg(test)]
    Completed,
    Cancelled,
    Lost,
    Stopped,
    ComputerOffline,
    MachineRevoked,
}
/// What the agent is told of its session: a place in the line or the session itself.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Receipt {
    pub id: String,
    pub phone: String,
    pub task: String,
    pub status: Status,
    /// The place in the line, from 1; 0 when not waiting.
    pub position: usize,
    pub reason: Option<Reason>,
}
/// What an action runs under: the session it was checked against.
#[derive(Clone, Debug)]
pub(super) struct Held {
    pub phone: Phone,
    pub session: String,
    pub generation: u64,
}
#[derive(Clone)]
pub(super) struct Queue {
    /// The registry of this queue's project; it asks the queue whether a phone is held.
    pub registry: Registry,
    pub(super) ledger: Arc<Ledger>,
    work: Arc<dyn Work>,
    clock: Clock,
    /// One operation at a time, so that two agents never both take a free phone.
    ops: Arc<Mutex<()>>,
    /// Whether a person's screen holds a phone of this computer; set by the bridge that owns the screens.
    screens: Arc<Watch>,
    /// How a phone of this computer is there, as the bridge last saw it.
    links: Arc<Ask>,
}
impl Queue {
    pub fn new(project: &str, open: Open, work: Arc<dyn Work>, clock: Clock) -> Self {
        let ledger = Arc::new(Ledger::default());
        Self {
            registry: Registry::new(project, open, ledger.clone()),
            ledger,
            work,
            clock,
            ops: Arc::default(),
            screens: Arc::default(),
            links: Arc::default(),
        }
    }
    /// The bridge tells the queue how to ask whether a phone of this computer is there.
    pub fn watch_links(&self, links: Arc<dyn Links>) {
        self.links.set(links);
    }
    /// The bridge tells the queue how to ask about the screens of people.
    pub fn watch(&self, screens: Arc<dyn Screens>) {
        self.screens.set(screens);
    }
    fn one(&self) -> MutexGuard<'_, ()> {
        self.ops.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(super) fn now(&self) -> u64 {
        (self.clock)()
    }
    fn same_project(&self, me: &Agent) -> Result<()> {
        if me.project == self.registry.project() {
            Ok(())
        } else {
            Err(Error::NotAllowed)
        }
    }
    /// The session of this agent in this turn: not another project's, not another agent's, not another turn's.
    fn mine(&self, me: &Agent, id: &str) -> Result<Session> {
        self.same_project(me)?;
        let found = self
            .ledger
            .with(|b| b.list.iter().find(|s| s.id == id).cloned());
        let session = found.ok_or(Error::Unknown)?;
        if session.agent != me.id || me.turn.as_deref() != Some(session.turn.as_str()) {
            return Err(Error::SessionGone);
        }
        Ok(session)
    }
    fn receipt(&self, id: &str) -> Receipt {
        self.ledger.with(|b| {
            let session = b
                .list
                .iter()
                .find(|s| s.id == id)
                .expect("the session was kept");
            let position = if session.status == Status::Queued {
                1 + b
                    .list
                    .iter()
                    .filter(|o| {
                        o.phone == session.phone
                            && o.status == Status::Queued
                            && o.order < session.order
                    })
                    .count()
            } else {
                0
            };
            Receipt {
                id: session.id.clone(),
                phone: session.phone.clone(),
                task: session.task.clone(),
                status: session.status,
                position,
                reason: session.reason,
            }
        })
    }
    /// What became of the sessions of a phone since the last look, then who is next. The machine, the lease, the
    /// turns and the owner's Stop are read here and nowhere else.
    fn settle(&self, phone: &Phone) -> Result<()> {
        let machine = phone
            .machine
            .as_deref()
            .map_or(Machine::Online, |m| self.work.machine(m));
        let now = self.now();
        let live: Vec<Session> = self.ledger.with(|b| {
            let of_phone = |s: &&Session| s.phone == phone.id && s.live();
            b.list.iter().filter(of_phone).cloned().collect()
        });
        let mut ended = Vec::new();
        for session in &live {
            let turn = self.work.turn(&session.agent, &session.turn);
            if let Some(verdict) = verdict(session, phone, machine, &turn, now) {
                // A holder of an old generation is over without a new one: the phone has it already.
                let new = session.generation != phone.generation;
                ended.push((session.id.clone(), session.holds() && !new, verdict));
            }
        }
        for (id, _, (status, reason)) in &ended {
            self.ledger.with(|b| {
                if let Some(s) = b.list.iter_mut().find(|s| s.id == *id) {
                    s.end(*status, *reason);
                }
            });
        }
        if ended.iter().any(|(_, held, _)| *held) {
            self.registry.bump(&phone.id)?;
        }
        if phone.lending && machine == Machine::Online {
            self.next(phone)?;
        }
        Ok(())
    }
    /// The first in line gets a free phone, under a new generation and a new lease.
    fn next(&self, phone: &Phone) -> Result<()> {
        let screen = self.screens.holds(phone);
        let first = self.ledger.with(|b| {
            if b.list.iter().any(|s| s.phone == phone.id && s.holds()) || screen {
                return None;
            }
            let queued = b
                .list
                .iter()
                .filter(|s| s.phone == phone.id && s.status == Status::Queued);
            queued.min_by_key(|s| s.order).map(|s| s.id.clone())
        });
        let Some(id) = first else {
            return Ok(());
        };
        let generation = self.registry.bump(&phone.id)?;
        self.registry.frames.forget(&phone.id);
        let lease = self.now() + LEASE_MS;
        self.ledger.place(&id, Status::Active, generation, lease);
        // Written, now looked at again: a person's screen that was put on the phone since the first look has it (it
        // was on the phone before the agent was told it had it), and the agent is back in line in the same place. It
        // did nothing under this generation, so the next time it is given the phone the generation is raised again.
        if self.screens.holds(phone) {
            self.ledger.place(&id, Status::Queued, 0, 0);
        }
        Ok(())
    }
    /// What became of the sessions of a phone that has changed under them (it moved), and who is next.
    pub fn refresh(&self, phone: &str) -> Result<()> {
        let _one = self.one();
        self.settle(&self.registry.get(phone)?)
    }
    /// The agent asks for the phone: its session at once, or its place in the line.
    pub fn acquire(&self, me: &Agent, phone: &str, task: Option<&str>) -> Result<Receipt> {
        let _one = self.one();
        self.same_project(me)?;
        let turn = me.turn.as_deref().ok_or(Error::SessionGone)?;
        let Turn::Running { task: own } = self.work.turn(&me.id, turn) else {
            return Err(Error::SessionGone);
        };
        let task = own
            .as_deref()
            .or(task)
            .and_then(|reference| self.work.task(reference))
            .ok_or(Error::TaskNeeded)?;
        // A task of another person's assistant stays private even inside the project.
        if task.assistants.iter().any(|assistant| *assistant != me.id) {
            return Err(Error::NotAllowed);
        }
        let record = self.registry.get(phone)?;
        if !record.lending {
            return Err(Error::Stopped);
        }
        if let Some(machine) = record.machine.as_deref()
            && self.work.machine(machine) != Machine::Online
        {
            return Err(Error::Unavailable);
        }
        // A phone that is not there ready (adb of this computer, or the machine that reports it) is refused at once,
        // and nobody waits for it.
        if let Some(problem) = self.links.link(&record).problem {
            return Err(Error::NotThere(problem));
        }
        self.settle(&record)?;
        let record = self.registry.get(phone)?;
        let id = self.ledger.with(|b| {
            let held = |s: &&Session| s.phone == record.id && s.agent == me.id && s.turn == turn;
            if let Some(same) = b.list.iter().filter(held).find(|s| s.live()) {
                return same.id.clone();
            }
            b.next += 1;
            let id = format!("{:032x}", rand_id() ^ u128::from(b.next));
            b.list.push(Session {
                id: id.clone(),
                phone: record.id.clone(),
                serial: record.serial.clone(),
                machine: record.machine.clone(),
                agent: me.id.clone(),
                turn: turn.to_owned(),
                task: task.id.clone(),
                status: Status::Queued,
                generation: 0,
                lease_until: 0,
                order: b.next,
                reason: None,
            });
            id
        });
        self.next(&record)?;
        Ok(self.receipt(&id))
    }
    /// The session of this agent, or its place in the line, as it is now (what the tests look at).
    #[cfg(test)]
    pub fn session(&self, me: &Agent, id: &str) -> Result<Receipt> {
        let _one = self.one();
        let session = self.mine(me, id)?;
        self.settle(&self.registry.get(&session.phone)?)?;
        Ok(self.receipt(id))
    }
    #[cfg(test)]
    pub fn release(&self, me: &Agent, id: &str) -> Result<Receipt> {
        let _one = self.one();
        let session = self.mine(me, id)?;
        let held = session.holds();
        self.ledger.with(|b| {
            if let Some(s) = b.list.iter_mut().find(|s| s.id == id).filter(|s| s.live()) {
                let status = end_of(s);
                s.end(status, Reason::Completed);
            }
        });
        let phone = self.registry.get(&session.phone)?;
        if held {
            self.registry.bump(&phone.id)?;
        }
        self.settle(&phone)?;
        Ok(self.receipt(id))
    }
    /// Runs `run` for the holder of an active session, and for no one else, and gives its answer only if the session
    /// is still the holder's under the same generation of the phone when the work is done. The action keeps the
    /// session alive.
    pub async fn act<T, F, Fut>(&self, me: &Agent, id: &str, run: F) -> Result<T>
    where
        F: FnOnce(Held) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        let held = self.acting(me, id)?;
        let answer = run(held.clone()).await;
        self.unchanged(&held)?;
        answer
    }
    fn acting(&self, me: &Agent, id: &str) -> Result<Held> {
        let _one = self.one();
        let session = self.mine(me, id)?;
        let phone = self.registry.get(&session.phone)?;
        self.settle(&phone)?;
        let held = self.held_by(id)?;
        let lease = self.now() + LEASE_MS;
        self.ledger.with(|b| {
            if let Some(s) = b.list.iter_mut().find(|s| s.id == id) {
                s.lease_until = lease;
            }
        });
        Ok(held)
    }
    /// The session is active and the phone is at the generation it was given out under, or the session is over.
    fn held_by(&self, id: &str) -> Result<Held> {
        let session = self
            .ledger
            .with(|b| b.list.iter().find(|s| s.id == id).cloned())
            .ok_or(Error::SessionGone)?;
        if session.status != Status::Active {
            // Over: the person who stopped the phone is told so, and nobody else is told more than "gone".
            return Err(match session.reason {
                Some(Reason::Stopped) => Error::Stopped,
                _ => Error::SessionGone,
            });
        }
        let phone = self.registry.get(&session.phone)?;
        if !phone.lending || phone.generation != session.generation {
            // Stopped, or fenced off by another generation: it ends, and the phone may go to the next in line.
            let (why, told) = if phone.lending {
                (Reason::Lost, Error::SessionGone)
            } else {
                (Reason::Stopped, Error::Stopped)
            };
            self.ledger.with(|b| {
                if let Some(s) = b.list.iter_mut().find(|s| s.id == id) {
                    s.end(Status::Ended, why);
                }
            });
            self.settle(&phone)?;
            return Err(told);
        }
        Ok(Held {
            phone,
            session: session.id,
            generation: session.generation,
        })
    }
    /// After the work: the same session, still active, under the generation the work started under.
    pub(super) fn unchanged(&self, held: &Held) -> Result<()> {
        let _one = self.one();
        self.settle(&self.registry.get(&held.phone.id)?)?;
        let now = self.held_by(&held.session)?;
        (now.generation == held.generation)
            .then_some(())
            .ok_or(Error::SessionGone)
    }
    /// The phone's person stopped it: the line is cancelled and the holder ends. The registry has started the new
    /// generation already. Nothing is sent to a node that could be slow, so a revoked session is over at once.
    pub fn stop(&self, phone: &str) {
        let _one = self.one();
        self.ledger.with(|b| {
            for s in b.list.iter_mut().filter(|s| s.phone == phone && s.live()) {
                let status = end_of(s);
                s.end(status, Reason::Stopped);
            }
        });
    }
    /// The owner of the work, as the queue asks it.
    pub fn work(&self) -> Arc<dyn Work> {
        self.work.clone()
    }
    /// Whether an agent holds the phone adb calls `serial` on this computer: a person may not take its screen.
    pub fn holding(&self, serial: &str) -> bool {
        self.ledger.holding(serial)
    }
}
