//! The machines of the project (F69). They tell this slice their state (`fleet_state`): it is kept in a snapshot that
//! the queue and the registry read while they hold their locks, and a snapshot with nothing in it, or too old a one, is
//! closed (a machine is offline, nothing is reported, nobody owns it). The orders to phones of theirs they take
//! themselves (`orders.rs`). This slice calls nobody.
use super::{
    fleet::{Answer, Fleet, Guard, Order, Reported, Standing, Transport},
    orders::Orders,
    work::{Machine, Task, Turn, Work},
};
use app_platform::operations::OperationError;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The most an order may wait for its answer, in milliseconds.
pub(super) const ORDER_MAX_MS: u64 = 15_000;
/// The largest picture a capture carries between a machine and the server, in bytes.
pub(super) const FRAME_MOST: usize = 8 * 1024 * 1024;

/// How long what the machines told stands: older than this, it says nothing.
const FRESH: Duration = Duration::from_secs(15);

/// The last snapshot the machines told: who they are and who owns them, how each is, what it reports.
#[derive(Default)]
struct Seen {
    /// The number of the snapshot and when it came; `None` before the first.
    last: Option<(u64, Instant)>,
    machines: Vec<String>,
    owners: HashMap<String, String>,
    states: HashMap<String, Machine>,
    reports: HashMap<String, Option<Vec<Reported>>>,
}
/// `fleet_state {seq, machines}`: always the whole picture, never a difference.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    seq: u64,
    machines: Vec<Told>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Told {
    id: String,
    owner: Option<String>,
    state: State,
    phones: Option<Vec<Value>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Online,
    Offline,
    Revoked,
}
impl Seen {
    fn of(snapshot: Snapshot) -> Self {
        let mut seen = Self {
            last: Some((snapshot.seq, Instant::now())),
            ..Self::default()
        };
        for told in snapshot.machines {
            let state = match told.state {
                State::Online => Machine::Online,
                State::Offline => Machine::Offline,
                State::Revoked => Machine::Revoked,
            };
            seen.states.insert(told.id.clone(), state);
            // A revoked machine has no owner and reports nothing.
            if state == Machine::Revoked {
                continue;
            }
            if let Some(owner) = told.owner {
                seen.owners.insert(told.id.clone(), owner);
            }
            let phones = told
                .phones
                .map(|phones| phones.iter().filter_map(reported_phone).collect());
            seen.reports.insert(told.id.clone(), phones);
            seen.machines.push(told.id);
        }
        seen
    }
}
/// The machines as this slice knows them: the last snapshot they told and the orders put up for them.
#[derive(Clone, Default)]
pub(super) struct Linked {
    seen: Arc<Mutex<Seen>>,
    pub(super) orders: Orders,
}
impl Linked {
    /// What is known now: a snapshot that got old is emptied, its number stays.
    fn snapshot(&self) -> std::sync::MutexGuard<'_, Seen> {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.last.is_some_and(|(_, at)| at.elapsed() > FRESH) {
            let last = seen.last;
            *seen = Seen::default();
            seen.last = last;
        }
        seen
    }
    /// `fleet_state`: written at once, memory only. One whose number is not greater than the last is skipped, so that a
    /// late one does not bring a revoked machine back.
    pub fn told(&self, input: Value) -> std::result::Result<Value, OperationError> {
        let bad = |_: serde_json::Error| OperationError::Invalid("the input of the operation");
        let snapshot: Snapshot = serde_json::from_value(input).map_err(bad)?;
        let mut seen = self.snapshot();
        if seen.last.is_none_or(|(seq, _)| snapshot.seq > seq) {
            *seen = Seen::of(snapshot);
        }
        Ok(json!({}))
    }
    /// How many orders are put up and not yet taken (for a test).
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.orders.waiting()
    }
    /// The snapshot gets this much older (a test's clock).
    #[cfg(test)]
    pub fn age(&self, by: Duration) {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let last = seen.last;
        seen.last = last.and_then(|(seq, at)| Some((seq, at.checked_sub(by)?)));
    }
    /// The machines this person owns, as the last snapshot says.
    #[cfg(test)]
    pub fn owned_by(&self, person: &str) -> Vec<String> {
        let seen = self.snapshot();
        let owned = seen.owners.iter().filter(|(_, owner)| *owner == person);
        owned.map(|(machine, _)| machine.clone()).collect()
    }
}
fn reported_phone(phone: &Value) -> Option<Reported> {
    let transport = match phone["transport"].as_str()? {
        "usb" => Transport::Usb,
        "wifi" => Transport::Wifi,
        _ => return None,
    };
    let standing = match phone["status"].as_str()? {
        "device" => Standing::Device,
        "unauthorized" => Standing::Unauthorized,
        "offline" => Standing::Offline,
        _ => return None,
    };
    Some(Reported {
        hardware_key: phone["hardwareKey"].as_str()?.to_owned(),
        model: phone["model"].as_str().map(str::to_owned),
        transport,
        standing,
    })
}
impl Fleet for Linked {
    fn machines(&self) -> Vec<String> {
        self.snapshot().machines.clone()
    }
    fn phones(&self, machine: &str) -> Option<Vec<Reported>> {
        self.snapshot().reports.get(machine).cloned().flatten()
    }
    fn order<'a>(
        &'a self,
        machine: &'a str,
        key: &'a str,
        order: Order,
        guard: Guard,
    ) -> Answer<'a> {
        Box::pin(self.orders.ask(machine, key, order, guard))
    }
}
/// The owners of the work and the machines together: what the machines say of a machine, and the rest from the others.
pub(super) struct Joined {
    inner: Arc<dyn Work>,
    linked: Linked,
}
impl Joined {
    pub fn new(inner: Arc<dyn Work>, linked: Linked) -> Self {
        Self { inner, linked }
    }
}
impl Work for Joined {
    fn turn(&self, agent: &str, turn: &str) -> Turn {
        self.inner.turn(agent, turn)
    }
    fn task(&self, reference: &str) -> Option<Task> {
        self.inner.task(reference)
    }
    /// A machine the last look did not name is not online.
    fn machine(&self, machine: &str) -> Machine {
        let seen = self.linked.snapshot();
        seen.states
            .get(machine)
            .copied()
            .unwrap_or(Machine::Offline)
    }
}
