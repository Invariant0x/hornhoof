//! The phones that the machines of the project have, and what they are told to do (F69). The installation does not
//! reach another machine's adb: each machine reports its phones as `phones{hardwareKey, model, transport, status}` and
//! carries out the orders sent to it by `hardwareKey`. The serial or the address of such a phone never gets here.
//! Until the transport of F69 is there `Silent` answers: no machine has reported anything.
use super::{
    Error, Result,
    lending::{Machine, Work},
    presence::Problem,
    registry::{Found, Phone},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    pin::Pin,
    sync::{Mutex, MutexGuard},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Transport {
    Usb,
    Wifi,
}
impl Transport {
    pub fn name(self) -> &'static str {
        match self {
            Self::Usb => "usb",
            Self::Wifi => "wifi",
        }
    }
}
/// What the adb of the machine lists the phone as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Standing {
    Device,
    Unauthorized,
    Offline,
    /// Announces wireless debugging near the computer and is not paired with it.
    Unpaired,
}
/// One phone as its machine reports it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Reported {
    pub hardware_key: String,
    pub model: Option<String>,
    pub transport: Transport,
    pub standing: Standing,
    /// The mark of its hardware serial, told of a phone that is ready.
    pub serial_mark: Option<String>,
}
/// What a machine is told to do with a phone of its own: `{"<verb>": args}` of the machines' contract.
pub(super) type Order = Value;
/// What must still hold when an order is given out to its machine.
pub(super) type Guard = Box<dyn Fn() -> Result<()> + Send>;
pub(super) type Answer<'a> = Pin<Box<dyn Future<Output = Result<Vec<u8>>> + Send + 'a>>;

pub(super) trait Fleet: Send + Sync {
    /// The machines of the project that are known to report, away or not.
    fn machines(&self) -> Vec<String>;
    /// The phones the machine reports now; `None`: it has reported nothing (it is away or not known).
    fn phones(&self, machine: &str) -> Option<Vec<Reported>>;
    /// Carry out the order on the phone of this machine with this key.
    fn order<'a>(
        &'a self,
        machine: &'a str,
        key: &'a str,
        order: Order,
        guard: Guard,
    ) -> Answer<'a>;
}
/// No transport to the machines yet: nothing is reported and nothing can be ordered.
pub(super) struct Silent;
impl Fleet for Silent {
    fn machines(&self) -> Vec<String> {
        Vec::new()
    }
    fn phones(&self, _: &str) -> Option<Vec<Reported>> {
        None
    }
    fn order<'a>(&'a self, _: &'a str, _: &'a str, _: Order, _: Guard) -> Answer<'a> {
        Box::pin(async { Err(Error::Unavailable) })
    }
}

/// What the machines say at one moment. The owner of the work is asked once for each machine, and each machine for its
/// report once, however many times the request needs them; only the machines that are online count as reporters: the
/// last report of one that went away or was revoked is old, and the phone is where an online machine reports it now.
pub(super) struct Sight<'a> {
    fleet: &'a dyn Fleet,
    work: &'a dyn Work,
    asked: Mutex<Asked>,
}
#[derive(Default)]
struct Asked {
    states: HashMap<String, Machine>,
    reports: HashMap<String, Option<Vec<Reported>>>,
}
impl<'a> Sight<'a> {
    pub fn new(fleet: &'a dyn Fleet, work: &'a dyn Work) -> Self {
        Self {
            fleet,
            work,
            asked: Mutex::default(),
        }
    }
    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// What the owner of the work says of the machine.
    pub fn state(&self, machine: &str) -> Machine {
        let mut asked = self.asked();
        let known = asked.states.get(machine).copied();
        known.unwrap_or_else(|| {
            let now = self.work.machine(machine);
            asked.states.insert(machine.to_owned(), now);
            now
        })
    }
    /// What the machine reports; `None`: nothing at all.
    pub fn phones(&self, machine: &str) -> Option<Vec<Reported>> {
        let mut asked = self.asked();
        if let Some(known) = asked.reports.get(machine) {
            return known.clone();
        }
        let now = self.fleet.phones(machine);
        asked.reports.insert(machine.to_owned(), now.clone());
        now
    }
    /// Which online machines report the phone with this key, and what each says of it.
    pub fn reporting(&self, key: &str) -> Vec<(String, Reported)> {
        let says = |machine: String| {
            if self.state(&machine) != Machine::Online {
                return None;
            }
            let phone = self
                .phones(&machine)?
                .into_iter()
                .find(|p| p.hardware_key == key)?;
            Some((machine, phone))
        };
        self.fleet.machines().into_iter().filter_map(says).collect()
    }
}

/// An order for the phone an agent holds on another machine: sent to the one machine that reports its key, by the key,
/// never to the adb of this computer. Two machines that report the key take no order; none, nowhere to send it.
pub(super) async fn reach(
    fleet: &dyn Fleet,
    work: &dyn Work,
    phone: &Phone,
    order: Order,
    guard: Guard,
) -> Result<Vec<u8>> {
    if phone.machine.is_none() {
        return Err(Error::Unknown);
    }
    let key = &phone.hardware_key;
    let mut at = Sight::new(fleet, work).reporting(key);
    match (at.pop(), at.is_empty()) {
        (Some((machine, _)), true) => fleet.order(&machine, key, order, guard).await,
        (Some(_), false) => Err(Error::NotThere(Problem::Conflict)),
        (None, _) => Err(Error::NotThere(Problem::NotListed)),
    }
}

/// How a client names a phone a machine reports without the key: a digest of the salt of this installation, the
/// machine and the key. It is the same at every look, and it tells nothing of the key.
fn reference(salt: &[u8; 32], machine: &str, key: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(salt);
    hash.update(machine.as_bytes());
    hash.update([0]);
    hash.update(key.as_bytes());
    format!("{:x}", hash.finalize())
}
/// Every phone the online machines report ready, once, with its reference; a key two machines report is not offered.
fn ready(sight: &Sight, salt: &[u8; 32]) -> Vec<(String, String, Reported)> {
    let mut seen: Vec<(String, String, Reported)> = Vec::new();
    for machine in sight.fleet.machines() {
        if sight.state(&machine) != Machine::Online {
            continue;
        }
        for phone in sight.phones(&machine).unwrap_or_default() {
            let at = reference(salt, &machine, &phone.hardware_key);
            seen.push((at, machine.clone(), phone));
        }
    }
    let twice = |key: &str| seen.iter().filter(|s| s.2.hardware_key == key).count() > 1;
    let ok = |s: &&(String, String, Reported)| {
        s.2.standing == Standing::Device && !twice(&s.2.hardware_key)
    };
    seen.iter().filter(ok).cloned().collect()
}
/// The marks of the phones an online computer has connected already, so no other computer offers them as unpaired.
pub(super) fn connected(sight: &Sight) -> Vec<String> {
    let of = |machine: String| sight.phones(&machine).unwrap_or_default();
    let online = sight
        .fleet
        .machines()
        .into_iter()
        .filter(|machine| sight.state(machine) == Machine::Online);
    let all = online.flat_map(of);
    let offline = all.filter(|p| p.standing == Standing::Offline);
    offline.map(|p| p.hardware_key).collect()
}
/// What a person may add or has yet to allow: the phones the machines report that are not `taken`, ready ones first.
pub(super) fn offered(sight: &Sight, salt: &[u8; 32], taken: &mut HashSet<String>) -> Vec<Value> {
    let mut found = Vec::new();
    for (at, machine, p) in ready(sight, salt) {
        if taken.insert(p.hardware_key.clone()) {
            found.push(json!({"ref": at, "machine": machine, "model": p.model, "transport": p.transport.name()}));
        }
    }
    for machine in sight.fleet.machines() {
        if sight.state(&machine) != Machine::Online {
            continue;
        }
        for p in sight.phones(&machine).unwrap_or_default() {
            let state = match p.standing {
                Standing::Unauthorized => "unauthorized",
                Standing::Unpaired => "unpaired",
                Standing::Device | Standing::Offline => continue,
            };
            if taken.insert(p.hardware_key.clone()) {
                let at = reference(salt, &machine, &p.hardware_key);
                found.push(json!({"ref": at, "machine": machine, "model": null, "transport": p.transport.name(), "state": state}));
            }
        }
    }
    found
}
/// The phone a client named by `reference` as the registry will keep it. Nobody reporting it (any more) is a change.
pub(super) fn found(sight: &Sight, salt: &[u8; 32], reference: &str) -> Result<Found> {
    let (_, machine, phone) = ready(sight, salt)
        .into_iter()
        .find(|(at, ..)| at == reference)
        .ok_or(Error::Changed)?;
    Ok(Found {
        machine: Some(machine),
        serial: String::new(),
        hardware_key: phone.hardware_key,
    })
}
