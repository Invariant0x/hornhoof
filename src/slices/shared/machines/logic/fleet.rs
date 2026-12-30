//! The fleet of the company: computers that people add to give power, never a subscription.
//!
//! A person gets a code for their own computer (24 hours, one use, the book keeps only its digest); the computer that
//! uses it is the person's. An agent runs on the computer the crew names for it, with the profile assigned to the agent:
//! there is no choice of a machine, no fallback, no other profile.
//! The rules of the machines and of the orders given to them. The routes that use them are in fleet_api.rs and api.rs.
use super::{
    Error, Result,
    directory::online,
    protocol::{
        Host, PhoneReport, Share, UP_CHUNK, WINDOW, digest, nonce, now, orders_room, valid_id,
        valid_name,
    },
};
use app_core::access::Principal;
use app_platform::{
    documents::CrewSnapshot,
    work::{MachineOfMember, machine_of_member},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// How long a code for joining lives, in seconds.
pub const CODE_LIFETIME: u64 = 86_400;
/// The share of a computer that may be given, in percent, both ends allowed.
pub const SHARE_MIN: u8 = 10;
pub const SHARE_MAX: u8 = 100;
/// The most orders that wait for one machine, and the most a reply carries at a time (bytes).
const MAX_WAITING: usize = 64;
pub const MAX_BYTES: usize = 4 * app_platform::TEXT_BYTES;

/// The computer was just heard from; one that had been away is a return.
fn heard(machine: &mut FleetMachine) {
    if !online(machine.seen) {
        app_core::returns::publish();
    }
    machine.seen = now();
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Fleet {
    /// The one active code of a person, by the person's id: only its digest and its end.
    pub codes: BTreeMap<String, JoinCode>,
    pub machines: BTreeMap<String, FleetMachine>,
    /// The key of the project that phones are fingerprinted with: made here once, given to a machine in the answer to its `Join`
    /// and to nothing else, never told by any route.
    #[serde(default)]
    pub project_key: String,
    /// The network the door of the machines listens on, as the owner chose it: off until chosen (logic/door.rs).
    #[serde(default)]
    pub door: super::door::Choice,
    /// The nonces of the packets of each machine of the fleet that are still in the window, by machine id.
    #[serde(skip)]
    pub replay: BTreeMap<String, BTreeMap<String, u64>>,
    /// Orders waiting for the next poll of a machine, and orders given and not answered yet, by order id.
    #[serde(skip)]
    pub queue: BTreeMap<String, Vec<WireOrder>>,
    #[serde(skip)]
    pub given: BTreeMap<String, WireOrder>,
    /// The calls sent to machines, by order id: the proxy waits on its slot, the reply of the machine fills it.
    #[serde(skip)]
    pub calls: BTreeMap<String, CallSlot>,
    /// The number of the last picture of the fleet told to phones; it grows while this process lives.
    #[serde(skip)]
    pub seq: u64,
    /// The orders for phones that were taken from phones and are out on a machine, by the id phones gave, each with the end of its limit.
    #[serde(skip)]
    pub taken: BTreeMap<String, std::time::Instant>,
    /// What phones is to be told of the orders that are over (`finish_order`).
    #[serde(skip)]
    pub finished: Vec<super::orders::Finished>,
    /// The pictures of the captures that wait, by order id: an entry is made when a capture is taken from phones (it stands for `FRAME_MOST` of the room the pictures
    /// may take together, `FRAME_TOTAL`) and goes with the order, however it ends.
    #[serde(skip)]
    pub frames: BTreeMap<String, Vec<u8>>,
}
/// The ship's vault (`agent` of `shared/vault`): the status and the body it answers an agent with.
#[derive(Clone)]
pub struct ShipVault(pub std::sync::Arc<dyn Fn(Value) -> Value + Send + Sync>);
/// A call to a machine: waiting for its reply, or answered with the data of it.
#[derive(Clone, Debug, PartialEq)]
pub enum CallSlot {
    Waiting { machine: String },
    Answered(Value),
}
/// What the proxy finds when it looks at the slot of its call.
#[derive(Clone, Debug, PartialEq)]
pub enum CallState {
    Waiting,
    Answered(Value),
    /// The slot is gone: the machine was ended while the call waited.
    Gone,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct JoinCode {
    pub digest: String,
    pub expires: u64,
    /// The address of the project the code was issued for: a machine is let in by that address only.
    pub origin: String,
}
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct FleetMachine {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<super::protocol::Hardware>,
    pub id: String,
    pub owner_id: String,
    pub name: String,
    pub cores: u32,
    pub memory_mb: u64,
    pub cpu_percent: u8,
    pub ram_percent: u8,
    pub revoked: bool,
    /// The tasks this machine was given, by id: what it may still send of them once it is disconnected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub left: BTreeMap<String, Left>,
    /// What the machine last reported of its phones (only fingerprints, names, transports and statuses): the last report replaces the one
    /// before. In memory only: a server started again has none until the next poll of the machine, which says them all. None: it has
    /// reported nothing; Some(empty): it reported that it has none.
    #[serde(skip)]
    pub phones: Option<Vec<PhoneReport>>,
    /// When the machine last answered; not kept, as for the other computers.
    #[serde(skip)]
    pub seen: u64,
    /// F96: the version its last hello named.
    #[serde(skip)]
    pub version: Option<String>,
}
/// A task a machine was given.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Left {
    pub agent: String,
    /// The head taken from the machine after it was disconnected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<String>,
}
/// One machine of the fleet as the crew lists it for the owner of the project.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub revoked: bool,
}
pub struct IssuedCode {
    pub code: String,
    pub expires: u64,
    pub origin: String,
}
/// What a computer says about itself when it uses a code.
pub struct Join {
    pub machine: String,
    pub name: String,
    pub cores: u32,
    pub memory_mb: u64,
    pub cpu_percent: u8,
    pub ram_percent: u8,
    /// The address of the project the computer is joining by.
    pub origin: String,
}
/// The machine the crew names for the agent is this one.
pub fn runs_on(crew: &CrewSnapshot, agent: &str, machine: &str) -> Result<()> {
    match machine_of_member(crew, agent) {
        MachineOfMember::Machine(own) if own == machine => Ok(()),
        _ => Err(Error::DENIED),
    }
}

impl Fleet {
    /// A code for the person's own computer; a new one ends the person's old one. The code is shown once, to the person.
    pub fn issue_code(&mut self, person: &str, origin: &str) -> Result<IssuedCode> {
        if person.is_empty() || origin.is_empty() {
            return Err(Error::INVALID);
        }
        let code = nonce()?;
        let expires = now() + CODE_LIFETIME;
        self.codes.insert(
            person.to_owned(),
            JoinCode {
                digest: digest(code.as_bytes()),
                expires,
                origin: origin.to_owned(),
            },
        );
        Ok(IssuedCode {
            code,
            expires,
            origin: origin.to_owned(),
        })
    }
    /// The end of the viewer's own active code: nobody sees another person's, the owner of the project included.
    pub fn pending(&self, viewer: &Principal) -> Option<u64> {
        let code = self.codes.get(&viewer.id)?;
        (code.expires > now()).then_some(code.expires)
    }
    /// Whose code it is, while it can be used at this address.
    pub fn issuer(&self, code: &str, origin: &str) -> Result<String> {
        let (wanted, now) = (digest(code.as_bytes()), now());
        let mut codes = self.codes.iter();
        codes
            .find(|(_, held)| held.digest == wanted && held.expires > now && held.origin == origin)
            .map(|(person, _)| person.clone())
            .ok_or(Error::DENIED)
    }
    /// A computer uses its code, once: it becomes the machine of the person who issued it, and is told the key of the project. The key
    /// is made only for a join that is taken.
    pub fn join(&mut self, code: &str, join: Join) -> Result<Joined> {
        let person = self.issuer(code, &join.origin)?;
        let now = now();
        let shares = SHARE_MIN..=SHARE_MAX;
        if !valid_id(&join.machine)
            || !valid_name(&join.name)
            || join.cores == 0
            || join.memory_mb == 0
            || !shares.contains(&join.cpu_percent)
            || !shares.contains(&join.ram_percent)
        {
            return Err(Error::INVALID);
        }
        // A computer removed before comes back as new with a new code. So does the person's own that is not there: the
        // answer to its join was lost, and it does not know that it is in the fleet.
        if self.machines.get(&join.machine).is_some_and(|m| {
            !m.revoked && (m.owner_id != person || super::directory::online(m.seen))
        }) {
            return Err(Error::CONFLICT);
        }
        let machine = FleetMachine {
            hardware: None,
            id: join.machine,
            owner_id: person.clone(),
            name: join.name,
            cores: join.cores,
            memory_mb: join.memory_mb,
            cpu_percent: join.cpu_percent,
            ram_percent: join.ram_percent,
            revoked: false,
            left: BTreeMap::new(),
            phones: None,
            seen: now,
            version: None,
        };
        self.codes.remove(&person);
        self.machines.insert(machine.id.clone(), machine.clone());
        let project_key = self.ensure_project_key()?;
        Ok(Joined {
            machine,
            project_key,
        })
    }
    /// Any team member can disconnect a machine. The crew still names it for its agents,
    /// so that they wait with the reason «revoked» and nothing moves them to another machine.
    pub fn revoke(&mut self, machine: &str) -> Result<()> {
        if !self.machines.contains_key(machine) {
            return Err(Error::INVALID);
        }
        self.end_machine(machine);
        Ok(())
    }
    /// A machine that is ended has no orders waiting or given, and no calls.
    fn end_machine(&mut self, machine: &str) {
        if let Some(target) = self.machines.get_mut(machine) {
            target.revoked = true;
        }
        self.queue.remove(machine);
        // Before the orders go: what was out on its phones is told to phones.
        self.end_taken(machine);
        self.given.retain(|_, order| order.machine_id() != machine);
        // The calls that waited on it are over: their slots go, and the proxy that waits on one finds it gone.
        let over: Vec<String> = self
            .calls
            .iter()
            .filter(|(_, slot)| matches!(slot, CallSlot::Waiting { machine: on } if on == machine))
            .map(|(order, _)| order.clone())
            .collect();
        for order in over {
            self.finish_call(&order);
        }
    }
    /// May one more call be queued for this machine: fewer than `MAX_WAITING` orders wait.
    pub fn room_for(&self, machine: &str) -> Result<()> {
        if self
            .queue
            .get(machine)
            .is_some_and(|waiting| waiting.len() >= MAX_WAITING)
        {
            return Err(Error::LIMIT);
        }
        Ok(())
    }
    pub(super) fn queue_provider(
        &mut self,
        machine: &str,
        path: &str,
        body: Value,
    ) -> Result<String> {
        self.at_hand(machine)?;
        self.room_for(machine)?;
        let order = nonce()?;
        self.enqueue(WireOrder::Provider {
            order: order.clone(),
            machine_id: machine.to_owned(),
            path: path.to_owned(),
            body,
        })?;
        let machine = machine.to_owned();
        self.calls
            .insert(order.clone(), CallSlot::Waiting { machine });
        Ok(order)
    }
    /// The slot of a call that waits takes the answer; a slot that is not there (the call is over) takes nothing.
    fn fill_call(&mut self, order: &str, data: Value) {
        if let Some(slot @ CallSlot::Waiting { .. }) = self.calls.get_mut(order) {
            *slot = CallSlot::Answered(data);
        }
    }
    /// What the slot of a call says now.
    pub fn call_state(&self, order: &str) -> CallState {
        match self.calls.get(order) {
            None => CallState::Gone,
            Some(CallSlot::Waiting { .. }) => CallState::Waiting,
            Some(CallSlot::Answered(data)) => CallState::Answered(data.clone()),
        }
    }
    /// Whether no poll of its machine has taken the order yet.
    pub fn is_queued(&self, order: &str) -> bool {
        self.queue.values().flatten().any(|o| o.id() == order)
    }
    /// Whether its machine may still answer a call that waits with no clock: it is heard, and it has the order or
    /// is yet to take it.
    pub fn may_answer(&self, order: &str) -> Result<()> {
        let Some(CallSlot::Waiting { machine }) = self.calls.get(order) else {
            return Ok(());
        };
        self.at_hand(machine)?;
        if !self.is_queued(order) && !self.given.contains_key(order) {
            return Err(Error::MACHINE_OFFLINE);
        }
        Ok(())
    }
    /// A computer that started again answers nothing about a task's files that it had taken: the order is gone.
    pub fn restarted(&mut self, machine: &str) {
        self.given.retain(|_, order| {
            !matches!(order, WireOrder::Provider { machine_id, path, .. } if machine_id == machine && path == "task")
        });
    }
    /// The call is over, answered or not: nothing of it is left, neither its slot nor its order (waiting or given).
    pub fn finish_call(&mut self, order: &str) {
        for waiting in self.queue.values_mut() {
            waiting.retain(|queued| queued.id() != order);
        }
        self.given.remove(order);
        self.calls.remove(order);
    }
    /// Every machine of the fleet, ended or not, by id.
    pub fn listed(&self) -> Vec<Listing> {
        self.machines
            .values()
            .map(|machine| Listing {
                id: machine.id.clone(),
                name: machine.name.clone(),
                owner: machine.owner_id.clone(),
                revoked: machine.revoked,
            })
            .collect()
    }
    /// A machine of the fleet that may act now: it is known and not revoked.
    fn live(&self, machine: &str) -> Result<&FleetMachine> {
        let found = self.machines.get(machine).ok_or(Error::DENIED)?;
        if found.revoked {
            return Err(Error::REVOKED);
        }
        Ok(found)
    }
    /// A machine that takes work now: it may act and it is online.
    pub fn at_hand(&self, machine: &str) -> Result<()> {
        if !online(self.live(machine)?.seen) {
            return Err(Error::MACHINE_OFFLINE);
        }
        Ok(())
    }
    fn enqueue(&mut self, order: WireOrder) -> Result<()> {
        // What one answer cannot carry even alone is never queued: the head of a queue can always be taken.
        if go_together([&order]) == 0 {
            return Err(Error::TOO_LARGE);
        }
        self.queue
            .entry(order.machine_id().to_owned())
            .or_default()
            .push(order);
        Ok(())
    }
}

/// An order as it goes to a machine in the answer to its poll. `machine_id` and `agent` are in every one: the machine checks them.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all_fields = "camelCase")]
pub enum WireOrder {
    /// A request to a subscription on the joined computer, carried only in memory.
    #[serde(rename = "provider")]
    Provider {
        order: String,
        machine_id: String,
        path: String,
        body: Value,
    },
    /// One act on a phone this machine reports: `verb` is one of `PHONE_VERBS` and `args` of its form; the machine answers within `limit_ms`.
    #[serde(rename = "phone")]
    Phone {
        order: String,
        machine_id: String,
        hardware_key: String,
        verb: String,
        args: Value,
        limit_ms: u64,
    },
}
impl WireOrder {
    pub fn id(&self) -> &str {
        match self {
            Self::Provider { order, .. } | Self::Phone { order, .. } => order,
        }
    }
    pub fn machine_id(&self) -> &str {
        match self {
            Self::Provider { machine_id, .. } | Self::Phone { machine_id, .. } => machine_id,
        }
    }
}
/// What a machine says of itself with a code and what it is answered: the project key is in this answer only.
pub struct Joined {
    pub machine: FleetMachine,
    pub project_key: String,
}
/// What a machine may say of the state of a phone: the closed set, the words of adb (a session opens only on «device»). Anything else,
/// «conflict» (the server's word) and «ready» included, is refused.
pub const PHONE_STATUSES: [&str; 4] = ["device", "unauthorized", "offline", "unpaired"];
/// The form of what a machine tells of its phones: at most 32; each a fingerprint of 64 lower-case hex, a name (as `valid_name`, at most
/// 64 characters), a transport that is usb or wifi (typed on the wire), a status of `PHONE_STATUSES`; no fingerprint twice. Nothing of
/// them is kept here.
pub fn check_phones(phones: &[PhoneReport]) -> Result<()> {
    if phones.len() > 32 {
        return Err(Error::INVALID);
    }
    let mut seen = BTreeSet::new();
    for phone in phones {
        if !valid_id(&phone.hardware_key)
            || !valid_name(&phone.model)
            || !PHONE_STATUSES.contains(&phone.status.as_str())
            || phone.serial_mark.as_deref().is_some_and(|m| !valid_id(m))
            || !seen.insert(phone.hardware_key.as_str())
        {
            return Err(Error::INVALID);
        }
    }
    Ok(())
}

impl Fleet {
    /// The key of the project, made once.
    pub fn ensure_project_key(&mut self) -> Result<String> {
        if self.project_key.is_empty() {
            self.project_key = nonce()?;
        }
        Ok(self.project_key.clone())
    }
    /// A packet of a machine of the fleet: the machine is known and not revoked, the nonce was not used in the window (at most 8192 kept, so
    /// that a call that goes in parts fits it).
    pub fn admit(&mut self, machine: &str, nonce: &str, issued: u64) -> Result<()> {
        self.live(machine)?;
        self.once(machine, nonce, issued)
    }
    /// A packet of a disconnected machine, for its farewell alone: known, and the nonce new.
    pub fn admit_left(&mut self, machine: &str, nonce: &str, issued: u64) -> Result<()> {
        if !self
            .machines
            .get(machine)
            .is_some_and(|found| found.revoked)
        {
            return Err(Error::DENIED);
        }
        self.once(machine, nonce, issued)
    }
    fn once(&mut self, machine: &str, nonce: &str, issued: u64) -> Result<()> {
        let stamp = now();
        let window = self.replay.entry(machine.to_owned()).or_default();
        window.retain(|_, end| *end >= stamp);
        if window.len() >= 8192 {
            return Err(Error::LIMIT);
        }
        if window.insert(nonce.to_owned(), issued + WINDOW).is_some() {
            return Err(Error::DENIED);
        }
        Ok(())
    }
    /// What a disconnected machine may still say of `task`; of any other machine, nothing. A task it is not
    /// recorded for (given before the ship kept that) has no agent: task-copies then takes the work only as a
    /// branch of its own.
    pub fn left(&self, machine: &str, task: &str) -> Result<Left> {
        self.machines
            .get(machine)
            .filter(|found| found.revoked)
            .map(|found| found.left.get(task).cloned().unwrap_or_default())
            .ok_or(Error::REVOKED)
    }
    /// The machine has a copy of `task` from now on: what it may still send once it is disconnected.
    pub fn given_task(&mut self, machine: &str, task: &str, agent: String) {
        if let Some(found) = self.machines.get_mut(machine) {
            let left = Left { agent, taken: None };
            found.left.insert(task.to_owned(), left);
        }
    }
    pub fn took(&mut self, machine: &str, task: &str, commit: &str) {
        if let Some(found) = self.machines.get_mut(machine) {
            found.left.entry(task.to_owned()).or_default().taken = Some(commit.to_owned());
        }
    }
    /// The machine says it is there again, with what it gives.
    pub fn hello(&mut self, machine: &str, share: Share, host: Host) -> Result<()> {
        self.live(machine)?;
        let shares = SHARE_MIN..=SHARE_MAX;
        let memory_mb = host.mem_bytes / (1 << 20);
        if !shares.contains(&share.cpu_percent)
            || !shares.contains(&share.ram_percent)
            || host.cpus == 0
            || memory_mb == 0
        {
            return Err(Error::INVALID);
        }
        let found = self.machines.get_mut(machine).ok_or(Error::DENIED)?;
        found.cpu_percent = share.cpu_percent;
        found.ram_percent = share.ram_percent;
        found.cores = host.cpus;
        found.memory_mb = memory_mb;
        heard(found);
        Ok(())
    }
    /// The machine asks for its orders; the phones it tells are checked for their form (`check_phones`) and kept in memory only.
    /// What waits for it is given once.
    pub fn poll(
        &mut self,
        machine: &str,
        phones: Option<&[PhoneReport]>,
    ) -> Result<Vec<WireOrder>> {
        self.live(machine)?;
        if let Some(phones) = phones {
            check_phones(phones)?;
        }
        if let Some(found) = self.machines.get_mut(machine) {
            heard(found);
            // The last report replaces the one before; a poll that says nothing of phones leaves it.
            if let Some(phones) = phones {
                found.phones = Some(phones.to_vec());
            }
        }
        // In their order, as many as one answer carries: the others wait for the next poll. Each goes alone (`enqueue`), so one goes at least.
        let mut orders = self.queue.remove(machine).unwrap_or_default();
        let later = orders.split_off(go_together(&orders));
        if !later.is_empty() {
            self.queue.insert(machine.to_owned(), later);
        }
        for order in &orders {
            self.given.insert(order.id().to_owned(), order.clone());
        }
        Ok(orders)
    }
    /// The order for a phone goes in the same answer as the orders of the queue: what it leaves no room for goes back to the head of the
    /// queue, from the last, as it was. One whose call ended meanwhile is not out any more, and is dropped.
    pub fn make_room(&mut self, orders: &mut Vec<WireOrder>, phone: &WireOrder) {
        while go_together(orders.iter().chain([phone])) <= orders.len()
            && let Some(order) = orders.pop()
        {
            if self.given.remove(order.id()).is_some() {
                let waiting = self.queue.entry(order.machine_id().to_owned()).or_default();
                waiting.insert(0, order);
            }
        }
    }
    /// The last report of the machine of its phones: none when it is not a machine of the fleet or has reported nothing, a list (maybe empty)
    /// when it has.
    #[cfg(test)]
    pub fn phones_of(&self, machine: &str) -> Option<Vec<PhoneReport>> {
        self.machines.get(machine)?.phones.clone()
    }
    /// Whether something waits for the machine, or the machine is ended: what a held poll looks at.
    pub fn has_news(&self, machine: &str) -> bool {
        self.queue
            .get(machine)
            .is_some_and(|waiting| !waiting.is_empty())
            || self.machines.get(machine).is_none_or(|found| found.revoked)
    }
    /// The machine leaves: it is revoked from its own side.
    pub fn leave(&mut self, machine: &str) -> Result<()> {
        self.live(machine)?;
        self.end_machine(machine);
        Ok(())
    }
    /// The answer of a machine to an order it was given; an order is answered once, by the machine it was given to.
    pub fn reply(&mut self, machine: &str, order: &str, status: &str, data: &Value) -> Result<()> {
        self.expire_taken(std::time::Instant::now());
        self.live(machine)?;
        let given = self
            .given
            .get(order)
            .filter(|given| given.machine_id() == machine)
            .ok_or(Error::DENIED)?;
        if matches!(given, WireOrder::Phone { .. }) {
            // The answer of a machine about one of its phones: done (a capture names its picture), or refused in a word; anything else is not an
            // answer and the order waits on.
            let capture = matches!(given, WireOrder::Phone { verb, .. } if verb == "capture");
            let framed = self.frames.get(order).map_or(0, Vec::len);
            let answer = phone_answer(status, data, capture, framed).ok_or(Error::INVALID)?;
            self.finish_taken(order, &answer.0, &answer.1);
            return Ok(());
        }
        if !matches!(status, "ok" | "refused" | "unknown_order")
            || data.to_string().len() > MAX_BYTES
        {
            return Err(Error::INVALID);
        }
        self.given.remove(order);
        self.fill_call(order, data.clone());
        Ok(())
    }
    /// F64: may this machine take from the vault for the agent it names: any agent the crew binds to it, whether the ship
    /// ordered the turn or it was typed by hand in the agent's terminal. The computer names it as the server does.
    /// `at_turn`: the agent sits elsewhere now and ends a turn on this machine, by the ship's record.
    pub fn vault_ask(
        &self,
        crew: &CrewSnapshot,
        machine: &str,
        named: &str,
        at_turn: bool,
    ) -> Result<String> {
        self.at_hand(machine).map_err(|_| Error::DENIED)?;
        let agent = crew
            .members
            .iter()
            .filter(|member| member["kind"] == "agent")
            .filter(|member| member["excluded"].is_null())
            .filter_map(|member| member["id"].as_str().map(str::trim))
            .find(|agent| *agent == named && (at_turn || runs_on(crew, agent, machine).is_ok()))
            .ok_or(Error::DENIED)?;
        Ok(agent.to_owned())
    }
}

/// How many of these orders, from the first, one answer to a poll carries: each as it goes on the wire and a comma between two, within
/// `orders_room`. The one measure of what may be queued and of what is given.
pub fn go_together<'a>(orders: impl IntoIterator<Item = &'a WireOrder>) -> usize {
    let (room, mut used) = (orders_room(), 0_usize);
    orders
        .into_iter()
        .take_while(|order| {
            let size = serde_json::to_vec(order).map_or(usize::MAX, |bytes| bytes.len());
            used = used.saturating_add(usize::from(used > 0));
            used = used.saturating_add(size);
            used <= room
        })
        .count()
}

#[cfg(test)]
#[path = "../tests/fleet_tests.rs"]
mod tests;

// ---- F69 step 4e-3: an act on a phone of another machine ----

/// The most the server waits for a phone, in milliseconds, whatever the caller allows.
pub const PHONE_MOST_MS: u64 = 15_000;
/// The verbs of an order for a phone.
pub const PHONE_VERBS: [&str; 4] = ["shell", "capture", "pair", "type"];
/// The most of a command of the shell of a phone, in bytes, and of what it printed.
const COMMAND_MOST: usize = 32 * 1024;
const OUTPUT_MOST: usize = 64 * 1024;
/// The most of a text typed on a phone, in bytes.
const TEXT_MOST: usize = 4096;
/// The verb of an order `{"<verb>": args}` and its arguments, when the form is right: exactly one verb of `PHONE_VERBS`; `shell {command}` of 1 to
/// `COMMAND_MOST` bytes with no NUL; `type {text}` of 1 to `TEXT_MOST` bytes; `capture {}`; `pair {code?, address?, service?}`, each of 1 to 64 bytes. Any other field is a refusal.
pub fn check_phone_order(order: &Value) -> Option<(&'static str, Value)> {
    let mut entries = order.as_object()?.iter();
    let ((verb, args), None) = (entries.next()?, entries.next()) else {
        return None;
    };
    let verb = PHONE_VERBS
        .iter()
        .copied()
        .find(|known| *known == verb.as_str())?;
    let fields = args.as_object()?;
    let right = match verb {
        "shell" => {
            fields.len() == 1
                && fields
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| (1..=COMMAND_MOST).contains(&c.len()) && !c.contains('\0'))
        }
        "type" => {
            fields.len() == 1
                && fields
                    .get("text")
                    .and_then(Value::as_str)
                    .is_some_and(|t| (1..=TEXT_MOST).contains(&t.len()))
        }
        "pair" => {
            let known = ["code", "address", "service"];
            let short = |v: &Value| v.as_str().is_some_and(|s| (1..=64).contains(&s.len()));
            !fields.is_empty()
                && fields
                    .iter()
                    .all(|(k, v)| known.contains(&k.as_str()) && short(v))
        }
        _ => fields.is_empty(),
    };
    right.then(|| (verb, args.clone()))
}
/// What a machine says in answer to an order for a phone, in the words `finish_order` has: `done` with what a command printed, or `refused` with
/// the word of one of the refusals a machine may give (any other word is `timeout_delivered`: the order was with the machine, so it may have been done). Anything else is not an answer.
fn phone_answer(
    status: &str,
    data: &Value,
    capture: bool,
    framed: usize,
) -> Option<(String, Value)> {
    let fields = data.as_object()?;
    match status {
        // A capture names the picture that was sent (its kind and its size, the size being what the server holds); no other verb has one.
        "done" if capture => {
            let named = fields.get("frame")?.as_object()?;
            let right = fields.len() == 1
                && named.len() == 2
                && named.get("mime")?.as_str()? == "image/png"
                && named.get("size")?.as_u64()? == framed as u64
                && framed > 0;
            right.then(|| ("done".to_owned(), json!({"frame": {"mime": "image/png"}})))
        }
        "done" if fields.is_empty() => Some(("done".to_owned(), json!({}))),
        "done" if fields.len() == 1 => {
            let output = fields.get("output")?.as_str()?;
            (output.len() <= OUTPUT_MOST).then(|| ("done".to_owned(), json!({ "output": output })))
        }
        "refused" if fields.len() == 1 => {
            let word = fields.get("code")?.as_str()?;
            let code = [
                "not_connected",
                "invalid",
                "not_supported",
                "timeout",
                "timeout_delivered",
            ]
            .into_iter()
            .find(|known| *known == word)
            .unwrap_or("timeout_delivered");
            Some(("refused".to_owned(), json!({"code": code})))
        }
        _ => None,
    }
}
/// The most a picture of a capture may be, in bytes, on both sides.
pub const FRAME_MOST: usize = 8 * 1024 * 1024;
/// The most the pictures that are being collected may be together: a capture that does not fit is refused `timeout` before it is queued.
pub const FRAME_TOTAL: usize = 32 * 1024 * 1024;
/// The most of a picture in one chunk, in bytes.
pub const FRAME_CHUNK: usize = UP_CHUNK;
impl Fleet {
    /// A chunk of the picture of a capture that was given to this machine: in order from offset 0, no more than `FRAME_CHUNK` at a time and
    /// `FRAME_MOST` in all. An order that is not given to this machine is refused (403), one that is not a capture is invalid (400), a chunk that
    /// is not the next is out of order (409); nothing is kept for a chunk that is refused.
    pub fn frame_chunk(
        &mut self,
        machine: &str,
        order: &str,
        offset: u64,
        bytes: &[u8],
    ) -> Result<()> {
        self.expire_taken(std::time::Instant::now());
        self.live(machine)?;
        let given = self
            .given
            .get(order)
            .filter(|given| given.machine_id() == machine)
            .ok_or(Error::DENIED)?;
        match given {
            WireOrder::Phone { verb, .. } if verb == "capture" => {}
            WireOrder::Phone { .. } => return Err(Error::INVALID),
            _ => return Err(Error::DENIED),
        }
        let picture = self.frames.get_mut(order).ok_or(Error::DENIED)?;
        if bytes.is_empty() || bytes.len() > FRAME_CHUNK || picture.len() + bytes.len() > FRAME_MOST
        {
            return Err(Error::INVALID);
        }
        if offset != picture.len() as u64 {
            return Err(Error::OUT_OF_ORDER);
        }
        picture.extend_from_slice(bytes);
        Ok(())
    }
}
