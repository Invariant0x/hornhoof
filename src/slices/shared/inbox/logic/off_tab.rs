//! F72: the in-process mailbox index, one running delivery per agent and its pause.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tokio::sync::OnceCell;

use super::{Binding, Failure, InboxState, read, valid_agent_id};

pub(super) const HOLDER: &str = "server";
/// A limit, a sign-in or consent: asked again once a minute.
const COOLDOWN: Duration = Duration::from_secs(60);

/// The pause, the memory reset and the binding under which a time of the next try was set.
pub(super) type Stamp = (u64, u64, Binding);

/// The line of an agent a letter is taken on: what people write, what colleagues, the board and the ship
/// write, or a task's work. Each takes one turn at a time beside the others, so a person waits for nobody but
/// a person.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub(in super::super) enum Seat {
    Talk,
    Crew,
    Work,
}

impl Seat {
    pub(super) const ALL: [Seat; 3] = [Seat::Talk, Seat::Crew, Seat::Work];
}

/// The key of the worker of one line.
pub(super) fn seat(agent: &str, of: Seat) -> String {
    match of {
        Seat::Talk => agent.to_owned(),
        Seat::Crew => format!("{agent}\ncrew"),
        Seat::Work => format!("{agent}\nwork"),
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Default)]
pub(super) struct OffTabRuntime {
    indexed: OnceCell<()>,
    /// Told of each letter taken, so that it does not wait for the next tick.
    pub(super) arrived: tokio::sync::Notify,
    /// The workers that have something to do, `(line, agent)`.
    ready: Mutex<HashSet<(Seat, String)>>,
    /// The agents whose box holds `answers_owed`: the first officer of now, or an earlier one.
    owing: Mutex<BTreeSet<String>>,
    /// Boxes with a turn closed as unknown that may still be answered.
    late: Mutex<BTreeSet<String>>,
    active: Mutex<HashSet<String>>,
    cooldown: Mutex<HashMap<String, Instant>>,
    later: Mutex<HashMap<String, (u64, Stamp)>>,
    /// When a start was first seen to fail without a reason, and under which pause.
    silent: Mutex<HashMap<String, (u64, u64)>>,
}

impl OffTabRuntime {
    /// Called under the recipient lock, after a durable write or once during recovery.
    /// A parked reply only needs acknowledgement. Other active leases must never replay.
    pub(super) fn observe(&self, agent: &str, ready: [bool; 3], owes: bool, late: bool) {
        if late {
            lock(&self.late).insert(agent.to_owned());
        } else {
            lock(&self.late).remove(agent);
        }
        if owes {
            lock(&self.owing).insert(agent.to_owned());
        } else {
            lock(&self.owing).remove(agent);
        }
        for (of, ready) in Seat::ALL.into_iter().zip(ready) {
            self.observe_seat(agent, of, ready);
        }
    }

    pub(super) fn observe_seat(&self, agent: &str, of: Seat, ready: bool) {
        lock(&self.later).remove(&seat(agent, of));
        let mut waiting = lock(&self.ready);
        if ready {
            waiting.insert((of, agent.to_owned()));
        } else {
            waiting.remove(&(of, agent.to_owned()));
        }
    }

    pub(super) fn wait_until(&self, agent: &str, at: u64, stamp: Stamp) {
        lock(&self.later).insert(agent.to_owned(), (at, stamp));
    }

    /// Nothing of this agent is due yet; anything written to its box since then clears that.
    pub(super) fn too_early(&self, agent: &str, now: u64, stamp: &Stamp) -> bool {
        lock(&self.later)
            .get(agent)
            .is_some_and(|(at, under)| *at > now && under == stamp)
    }

    /// Seed once from disk. The crew covers older projects whose mailboxes predate the index.
    /// Later ticks consult only the ready set, even on a ship with many idle agents.
    /// Every talk comes before the crew's letters, and those before any work.
    pub(super) async fn waiting(&self, state: &InboxState) -> Vec<(Seat, String)> {
        let _ = self
            .indexed
            .get_or_try_init(|| async {
                let mut ids = read::recipients(state).await?;
                if let Some(crew) = (state.seats)() {
                    ids.extend(
                        crew.members
                            .iter()
                            .filter(|m| m["kind"] == "agent")
                            .filter_map(|m| m["id"].as_str().map(str::to_owned)),
                    );
                }
                ids.sort_unstable();
                ids.dedup();
                for id in ids.into_iter().filter(|s| valid_agent_id(s)) {
                    let _guard = state.locks.lock(&id).await?;
                    if let Ok(doc) = state.read_doc(&id).await {
                        let owes = !doc.answers_owed.is_empty();
                        let late = !doc.late_turns().is_empty();
                        self.observe(&id, doc.ready_for_worker(), owes, late);
                    }
                }
                Ok::<_, Failure>(())
            })
            .await;
        let mut waiting: Vec<_> = lock(&self.ready).iter().cloned().collect();
        waiting.sort();
        waiting
    }

    /// The boxes with answers the crew has not heard, found by the same one reading of the boxes.
    pub(super) async fn owing(&self, state: &InboxState) -> Vec<String> {
        self.waiting(state).await;
        lock(&self.owing).iter().cloned().collect()
    }

    /// Read after `waiting`, which finds them.
    pub(super) fn late(&self) -> Vec<String> {
        lock(&self.late).iter().cloned().collect()
    }

    pub(super) fn is_running(&self, agent_id: &str) -> bool {
        lock(&self.active).contains(agent_id)
    }

    pub(super) fn in_cooldown(&self, agent_id: &str) -> bool {
        let mut map = lock(&self.cooldown);
        let active = map.get(agent_id).is_some_and(|&u| Instant::now() < u);
        if !active {
            map.remove(agent_id);
        }
        active
    }

    pub(super) fn set_cooldown(&self, agent_id: &str) {
        lock(&self.cooldown).insert(agent_id.to_owned(), Instant::now() + COOLDOWN);
    }

    /// Since when this process has seen `request` fail with no pause in between: a pause and a restart count anew.
    pub(super) fn silent_since(&self, request: &str, pause: u64, now: u64) -> u64 {
        let mut map = lock(&self.silent);
        let seen = map.entry(request.to_owned()).or_insert((now, pause));
        if seen.1 != pause {
            *seen = (now, pause);
        }
        seen.0
    }

    #[cfg(test)]
    pub(super) fn forget_cooldown(&self, agent_id: &str) {
        lock(&self.cooldown).remove(agent_id);
    }

    /// False when a delivery of this agent already runs.
    pub(super) fn try_start(&self, agent_id: &str) -> bool {
        lock(&self.active).insert(agent_id.to_owned())
    }

    pub(super) fn finish(&self, agent_id: &str) {
        lock(&self.active).remove(agent_id);
    }
}
