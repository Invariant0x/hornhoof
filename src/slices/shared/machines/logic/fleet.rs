//! The fleet of the company: computers that people add to give power, never a subscription.
//!
//! A person gets a code for their own computer (24 hours, one use, the book keeps only its digest); the computer that
//! uses it is the person's. Its share of cores and memory is the budget of the agents assigned to it, nobody else's.
//! An agent runs on the computer assigned to it, with the profile assigned to the agent: there is no choice of a machine,
//! no fallback, no other profile. When the machine cannot take the box the agent waits, and the reason is told.
//! The pure rules; where an agent runs is not kept here: the crew names it, and the fleet only tells whether that machine can take
//! the box. The routes that use them are in fleet_api.rs, a machine joining and the order to start a box are later steps.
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
    work::{Liveness, MachineOfMember, Refusal, machine_of_member, run_allowed},
};
use ring::{hmac, rand::SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
};

/// How long a code for joining lives, in seconds.
pub const CODE_LIFETIME: u64 = 86_400;
/// The share of a computer that may be given, in percent, both ends allowed.
pub const SHARE_MIN: u8 = 10;
pub const SHARE_MAX: u8 = 100;
/// The most orders that wait for one machine, and the most a box prints or a reply carries at a time (bytes).
const MAX_WAITING: usize = 64;
pub const MAX_BYTES: usize = 64 * 1024;
/// The most a request of the model, and its answer, are (bytes).
pub const MODEL_MOST: usize = 2 * 1024 * 1024;
/// Why a box is stopped.
const STOP_REASONS: [&str; 3] = ["done", "revoked", "machine_disconnected"];

/// The work of an agent, as against a question about a machine: what has no limit of time and may be stopped.
pub fn is_turn(order: &WireOrder) -> bool {
    match order {
        WireOrder::Call { .. } => true,
        WireOrder::Provider { path, .. } => path == "chat",
        _ => false,
    }
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Fleet {
    /// The one active code of a person, by the person's id: only its digest and its end.
    pub codes: BTreeMap<String, JoinCode>,
    pub machines: BTreeMap<String, FleetMachine>,
    /// The boxes running now, by box id; they do not outlive the process.
    #[serde(skip)]
    pub boxes: BTreeMap<String, Booking>,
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
    /// The agents whose turns each machine named at its last poll since this server started: it runs them, whatever
    /// this server still knows of them.
    #[serde(skip)]
    pub held: BTreeMap<String, Vec<String>>,
    /// The tag of the token of a box for the model gateway (HMAC under the key of this process), by box id: the token itself is only in
    /// the order to the machine, never here.
    #[serde(skip)]
    pub tokens: BTreeMap<String, Vec<u8>>,
    /// The ids of the files the work slice put into the letter of a call, by the session of that call, in memory only.
    #[serde(skip)]
    pub call_files: BTreeMap<String, Vec<String>>,
    /// The calls for agents on machines, by order id: the proxy waits on its slot, the reply of the machine fills it.
    #[serde(skip)]
    pub calls: BTreeMap<String, CallSlot>,
    /// The requests of the model that are still coming in parts, and the answers that are still being taken, by the session or box and the id the
    /// machine gave the request. Behind `Arc`, so that a change of the book does not copy megabytes.
    #[serde(skip)]
    pub asks: BTreeMap<(String, String), Arc<Vec<u8>>>,
    #[serde(skip)]
    pub answers: BTreeMap<(String, String), Arc<Vec<u8>>>,
    /// The requests the gateway is being asked now: the room for the answer of each is held, and the same one is not asked again.
    #[serde(skip)]
    pub pending: BTreeSet<(String, String)>,
    /// The gateways that are still to be heard, by the same key: each asked once, by a task of its own.
    #[serde(skip)]
    pub asking: BTreeMap<(String, String), super::model::Gateway>,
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
/// What an agent's work runs on, as the work slice tells (`fleet_lane`): the kind of line, the protocol of its point and the model, put in the order of
/// a call as they were told.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Lane {
    pub kind: String,
    pub protocol: String,
    pub model: Option<String>,
}
/// The runtime of the work slice cannot be asked yet (the operation is not connected): the proxy says so, it does not guess.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoRuntime;
/// Why no lane was given: the work slice cannot be asked or answered what is not an answer (`Runtime`), the profile's limit is spent (`Limit`),
/// the letter carries a file, which a machine is not sent (`Attachments`), its number was given to another letter (`Mismatch`), what became of
/// an earlier try of it is not known (`Unknown`), or that it began cannot be written down (`Unavailable`). The texts are the work slice's words
/// for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoLane {
    Runtime,
    Limit,
    Attachments(String),
    Mismatch(String),
    Unknown(String),
    Unavailable,
}
/// What the work slice tells of an agent that can work on a machine: its lane, and, for a letter with files, the letter to send in the place
/// of the person's. The lane goes to the machine with the order; the ids of the files stay here.
#[derive(Clone, Debug, PartialEq)]
pub struct Laned {
    pub lane: Lane,
    pub letter: Option<Letter>,
}
impl From<Lane> for Laned {
    fn from(lane: Lane) -> Self {
        Self { lane, letter: None }
    }
}
/// The whole text to send, with the files the work slice put into it, and their ids.
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    pub message: String,
    pub files: Vec<String>,
}
/// The number of a letter and the task it is of, as `fleet_lane` and `fleet_done` are told them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LetterId {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}
/// What the work slice tells of a letter for an agent: the lane it goes in, or the reply it already has.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Lane(Laned),
    Reply(String),
}
impl From<Lane> for Told {
    fn from(lane: Lane) -> Self {
        Self::Lane(lane.into())
    }
}
/// Where the work slice is told how a numbered letter ended (`fleet_done` of `shared/providers`): `{agent, request: {id, task?}, reply?}`;
/// it answers `{kept}`. The application asks the operation; the tests give their own.
#[derive(Clone)]
pub struct LetterDone(pub std::sync::Arc<AskGateway>);
/// What the lane of an agent is, asked of the work slice on behalf of the person who asks, for the letter with this text (`None` without
/// one) and this number (`None` without one). The answer `None` is a profile that cannot work on a machine (it needs a sign-in), `NoLane` when
/// there is no lane to give. The application asks `fleet_lane` of `shared/providers`; the tests give their own.
#[derive(Clone)]
pub struct LaneOf(pub std::sync::Arc<AskLane>);
/// The question itself: who asks, the agent, the text of the letter and its number.
pub type AskLane = dyn Fn(
        &Principal,
        &str,
        Option<&str>,
        Option<&LetterId>,
    ) -> std::result::Result<Option<Told>, NoLane>
    + Send
    + Sync;
/// What the model gateway of the work slice is asked (`relay_model` of `shared/providers`) on behalf of a machine: `{agent, request}`;
/// it answers `{status, contentType, body}` whole. The application asks the operation; the tests give their own.
#[derive(Clone)]
pub struct ModelRelay(pub std::sync::Arc<AskGateway>);
/// The question itself: who asks and what is asked of the gateway.
pub type AskGateway =
    dyn Fn(&Principal, Value) -> std::result::Result<Value, NoRuntime> + Send + Sync;
/// The ship's vault (`agent` of `shared/vault`): the status and the body it answers an agent with.
#[derive(Clone)]
pub struct ShipVault(pub std::sync::Arc<dyn Fn(Value) -> Value + Send + Sync>);
/// A call for an agent on a machine: waiting for the machine's reply, or answered (the word of the reply and its data).
#[derive(Clone, Debug, PartialEq)]
pub enum CallSlot {
    Waiting {
        machine: String,
        session: String,
        task: Option<String>,
    },
    Answered {
        session: String,
        task: Option<String>,
        status: String,
        data: Value,
    },
}
impl CallSlot {
    /// The task the call works on, while the call lives.
    fn task(&self) -> Option<&str> {
        match self {
            Self::Waiting { task, .. } | Self::Answered { task, .. } => task.as_deref(),
        }
    }
}
/// What the proxy finds when it looks at the slot of its call.
#[derive(Clone, Debug, PartialEq)]
pub enum CallState {
    Waiting,
    Answered {
        status: String,
        data: Value,
    },
    /// The slot is gone: the machine was ended while the call waited.
    Gone,
}
/// What a call was when it was finished.
pub enum Ended {
    /// Its order still waited in the queue: the machine never had it.
    Queued,
    /// Its slot had the answer: the machine's, or the refusal the server wrote in its place.
    Answered(Value),
    /// The machine had the order and had not answered.
    Given,
    /// There was no such call: the machine was ended.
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
/// What the crew is told of a machine of the fleet: whose it is, its name, and whether it was ended.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub owner: String,
    pub name: String,
    pub revoked: bool,
}
/// One machine of the fleet as the crew lists it for the owner of the project.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub revoked: bool,
}
#[derive(Clone)]
pub struct Booking {
    pub machine: String,
    pub agent: String,
    pub need: Need,
}
/// What a box needs: whole or fractional cores, and megabytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Need {
    pub cores: f64,
    pub memory_mb: f64,
}
/// What a machine gives all the boxes of its agents together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub cores: f64,
    pub memory_mb: f64,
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub id: String,
    /// The profile assigned to the agent: it pays, on any machine.
    pub profile_id: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitReason {
    Unassigned,
    /// The member is not an agent (a person).
    NotAnAgent,
    /// The crew names a machine that is not in the fleet (an earlier pair).
    NotInFleet,
    Offline,
    Revoked,
    Cores,
    Memory,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    /// The crew names no machine: the agent runs on this installation, outside the budget of the fleet.
    Local {
        profile_id: String,
    },
    Run {
        machine_id: String,
        profile_id: String,
    },
    Wait {
        reason: WaitReason,
    },
}
/// The order to start a box, as it goes to a machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub machine_id: String,
    pub box_id: String,
    pub agent_id: String,
}
/// A machine as it knows itself: its id and the agents assigned to it.
pub struct Me {
    pub id: String,
    pub agents: BTreeSet<String>,
}

/// Room is counted in fractions of a core and of a megabyte: sums of those can differ from the exact sum by less than this.
const SLACK: f64 = 1e-9;

/// How much of what a machine gives is taken, in whole percent rounded down, never above 100: a machine that gives nothing is 0 while
/// nothing is booked on it and 100 when something is.
pub fn used_percent(given: f64, taken: f64) -> u8 {
    if given <= 0.0 {
        return if taken > 0.0 { 100 } else { 0 };
    }
    ((taken * 100.0 / given + SLACK).floor()).clamp(0.0, 100.0) as u8
}

/// The budget of a machine: its share of the cores and of the memory.
pub fn budget(machine: &FleetMachine) -> Budget {
    Budget {
        cores: f64::from(machine.cores) * f64::from(machine.cpu_percent) / 100.0,
        memory_mb: machine.memory_mb as f64 * f64::from(machine.ram_percent) / 100.0,
    }
}
/// What a machine takes of an order: only one for itself, only for an agent assigned to it.
pub fn accept(order: &Order, me: &Me) -> Result<()> {
    if order.machine_id == me.id && me.agents.contains(&order.agent_id) {
        Ok(())
    } else {
        Err(Error::DENIED)
    }
}

/// The agents of the crew by the machine the crew names for them: only agents, only machines they are bound to.
pub fn agents_by_machine(crew: &CrewSnapshot) -> BTreeMap<String, BTreeSet<String>> {
    let mut by_machine: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for id in crew
        .members
        .iter()
        .filter_map(|member| member.get("id").and_then(Value::as_str))
    {
        if let MachineOfMember::Machine(machine) = machine_of_member(crew, id) {
            by_machine.entry(machine).or_default().insert(id.to_owned());
        }
    }
    by_machine
}
/// What the fleet knows of a machine now, in the words of the contract of the platform.
fn liveness(machine: &FleetMachine) -> Liveness {
    if machine.revoked {
        Liveness::Revoked
    } else if !online(machine.seen) {
        Liveness::Offline
    } else {
        Liveness::Online
    }
}
fn reason_of(refusal: Refusal) -> WaitReason {
    match refusal {
        Refusal::Offline => WaitReason::Offline,
        Refusal::Revoked => WaitReason::Revoked,
        Refusal::NotAnAgent => WaitReason::NotAnAgent,
        // Not reached here: the machine asked about is the one the crew names for the agent.
        Refusal::Unbound | Refusal::Foreign => WaitReason::Unassigned,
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
    /// A code is used once; the machine it gives is the machine of the person who issued it.
    pub fn redeem(&mut self, code: &str, join: Join) -> Result<FleetMachine> {
        let wanted = digest(code.as_bytes());
        let now = now();
        let person = self
            .codes
            .iter()
            .find(|(_, held)| {
                held.digest == wanted && held.expires > now && held.origin == join.origin
            })
            .map(|(person, _)| person.clone())
            .ok_or(Error::DENIED)?;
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
        if self.machines.contains_key(&join.machine) {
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
            phones: None,
            seen: now,
            version: None,
        };
        self.codes.remove(&person);
        self.machines.insert(machine.id.clone(), machine.clone());
        Ok(machine)
    }
    /// Where the box of an agent would run: on its machine, or a wait with the reason. Never on another machine.
    pub fn place(&self, crew: &CrewSnapshot, agent: &Agent, need: Need) -> Placement {
        self.place_without(crew, agent, need, None)
    }
    /// `place`, and when it runs the box is booked on the machine.
    pub fn reserve(
        &mut self,
        crew: &CrewSnapshot,
        box_id: &str,
        agent: &Agent,
        need: Need,
    ) -> Placement {
        let placement = self.place_without(crew, agent, need, Some(box_id));
        if let Placement::Run { machine_id, .. } = &placement {
            self.boxes.insert(
                box_id.to_owned(),
                Booking {
                    machine: machine_id.clone(),
                    agent: agent.id.clone(),
                    need,
                },
            );
        }
        placement
    }
    /// The box stopped: its booking is released.
    pub fn release(&mut self, box_id: &str) {
        self.boxes.remove(box_id);
        self.tokens.remove(box_id);
        self.drop_model(box_id);
    }
    /// What the boxes booked on a machine need together, a box left out when it is the one being placed (it is not counted against itself).
    pub fn taken_on(&self, machine: &str, except: Option<&str>) -> Need {
        let mut sum = Need {
            cores: 0.0,
            memory_mb: 0.0,
        };
        for (id, booked) in &self.boxes {
            if booked.machine == machine && except != Some(id.as_str()) {
                sum.cores += booked.need.cores;
                sum.memory_mb += booked.need.memory_mb;
            }
        }
        sum
    }
    /// What the fleet knows of a machine now; none for an id that is not a machine of the fleet.
    pub fn liveness_of(&self, machine: &str) -> Option<Liveness> {
        self.machines.get(machine).map(liveness)
    }
    pub fn boxes_on(&self, machine: &str) -> usize {
        self.boxes.values().filter(|b| b.machine == machine).count()
    }
    /// The order to start a booked box, only for the machine its agent is assigned to.
    pub fn order_for(&self, crew: &CrewSnapshot, machine: &str, box_id: &str) -> Result<Order> {
        let booked = self.boxes.get(box_id).ok_or(Error::INVALID)?;
        let named =
            machine_of_member(crew, &booked.agent) == MachineOfMember::Machine(machine.to_owned());
        if booked.machine != machine || !named {
            return Err(Error::DENIED);
        }
        Ok(Order {
            machine_id: machine.to_owned(),
            box_id: box_id.to_owned(),
            agent_id: booked.agent.clone(),
        })
    }
    /// Any team member can disconnect a machine; its boxes are released. The crew still names it for its agents,
    /// so that they wait with the reason «revoked» and nothing moves them to another machine.
    pub fn revoke(&mut self, _by: &Principal, machine: &str) -> Result<()> {
        if !self.machines.contains_key(machine) {
            return Err(Error::INVALID);
        }
        self.end_machine(machine);
        Ok(())
    }
    /// A machine that is ended has no boxes, no orders waiting or given, and its boxes' tokens are void.
    fn end_machine(&mut self, machine: &str) {
        if let Some(target) = self.machines.get_mut(machine) {
            target.revoked = true;
        }
        let ended: Vec<String> = self
            .boxes
            .iter()
            .filter(|(_, booked)| booked.machine == machine)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ended {
            self.release(&id);
        }
        self.queue.remove(machine);
        // Before the orders go: what was out on its phones is told to phones.
        self.end_taken(machine);
        self.given.retain(|_, order| order.machine_id() != machine);
        // The calls that waited on it are over: their slots go, and the proxy that waits on one finds it gone.
        let over: Vec<String> = self
            .calls
            .iter()
            .filter(
                |(_, slot)| matches!(slot, CallSlot::Waiting { machine: on, .. } if on == machine),
            )
            .map(|(order, _)| order.clone())
            .collect();
        for order in over {
            self.finish_call(&order);
        }
    }
    /// May one more call be queued for this machine: none of the same task is alive, and fewer than `MAX_WAITING` orders wait.
    pub fn room_for(&self, machine: &str, task: Option<&str>) -> Result<()> {
        // One live call for a task: the copy of a task is worked on by one session at a time.
        if let Some(task) = task
            && self.calls.values().any(|slot| slot.task() == Some(task))
        {
            return Err(Error::TASK_BUSY);
        }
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
        task: Option<String>,
    ) -> Result<String> {
        match self.liveness_of(machine) {
            Some(Liveness::Online) => (),
            Some(Liveness::Offline) => return Err(Error::MACHINE_OFFLINE),
            Some(Liveness::Revoked) => return Err(Error::REVOKED),
            None => return Err(Error::DENIED),
        }
        self.room_for(machine, task.as_deref())?;
        let order = nonce()?;
        // Only a call with a task has a session of its own: its package and its work go by it.
        let (mut session, mut token) = (None, None);
        if task.is_some() {
            let (name, secret) = (nonce()?, nonce()?);
            self.tokens.insert(name.clone(), token_tag(&secret)?);
            (session, token) = (Some(name), Some(secret));
        }
        let queued = self.enqueue(WireOrder::Provider {
            order: order.clone(),
            machine_id: machine.to_owned(),
            path: path.to_owned(),
            body,
            session: session.clone(),
            token,
        });
        if let Err(refusal) = queued {
            if let Some(session) = &session {
                self.tokens.remove(session);
            }
            return Err(refusal);
        }
        self.calls.insert(
            order.clone(),
            CallSlot::Waiting {
                machine: machine.to_owned(),
                session: session.unwrap_or_else(|| order.clone()),
                task,
            },
        );
        Ok(order)
    }

    /// The work of an agent, as an order for the machine the crew names for it: only while that machine is online and the agent is its own.
    /// The session and its token are made here; the book keeps a tag of the token, the order carries the token itself. Returns the id of the
    /// order, which the proxy waits on.
    pub fn queue_call(
        &mut self,
        crew: &CrewSnapshot,
        machine: &str,
        agent: &str,
        task: Option<String>,
        lane: Lane,
        request: Value,
    ) -> Result<String> {
        let live = self
            .machines
            .get(machine)
            .map(liveness)
            .ok_or(Error::DENIED)?;
        run_allowed(
            crew,
            agent,
            &MachineOfMember::Machine(machine.to_owned()),
            |_| live,
        )
        .map_err(|refusal| match refusal {
            Refusal::Revoked => Error::REVOKED,
            Refusal::Offline => Error::MACHINE_OFFLINE,
            _ => Error::DENIED,
        })?;
        self.room_for(machine, task.as_deref())?;
        let (order, session, token) = (nonce()?, nonce()?, nonce()?);
        self.tokens.insert(session.clone(), token_tag(&token)?);
        let queued = self.enqueue(WireOrder::Call {
            order: order.clone(),
            machine_id: machine.to_owned(),
            agent: agent.to_owned(),
            task: task.clone(),
            session: session.clone(),
            token,
            lane,
            request,
        });
        if let Err(refusal) = queued {
            self.tokens.remove(&session);
            return Err(refusal);
        }
        self.calls.insert(
            order.clone(),
            CallSlot::Waiting {
                machine: machine.to_owned(),
                session,
                task,
            },
        );
        Ok(order)
    }
    /// A reply that carries more than a reply may (MAX_BYTES) ends its call at once: the caller is told 502 with `word`, the order is no
    /// longer given, and the machine is refused by the caller of this. Only for a call that was given to this machine, of an agent that is
    /// still its own; any other order is not the business of this and stays as it was.
    pub fn refuse_call(
        &mut self,
        crew: &CrewSnapshot,
        machine: &str,
        order: &str,
        status: u16,
        word: &str,
    ) -> Result<()> {
        self.live(machine)?;
        let given = self
            .given
            .get(order)
            .filter(|given| given.machine_id() == machine)
            .ok_or(Error::DENIED)?;
        let WireOrder::Call { agent, .. } = given else {
            return Err(Error::INVALID);
        };
        run_allowed(
            crew,
            agent,
            &MachineOfMember::Machine(machine.to_owned()),
            |_| Liveness::Online,
        )
        .map_err(|_| Error::DENIED)?;
        self.given.remove(order);
        self.fill_call(
            order,
            "refused",
            serde_json::json!({"status": status, "body": {"error": word}}),
        );
        Ok(())
    }
    /// The slot of a call that waits takes the answer; a slot that is not there (the call is over) takes nothing.
    fn fill_call(&mut self, order: &str, status: &str, data: Value) {
        if let Some(slot) = self.calls.get_mut(order)
            && let CallSlot::Waiting { session, task, .. } = slot.clone()
        {
            *slot = CallSlot::Answered {
                session,
                task,
                status: status.to_owned(),
                data,
            };
        }
    }
    /// The turns given to this machine that it no longer names are lost (it was started again, or the order never reached it): the
    /// call ends as one whose outcome is not known. Asked before the next orders are given, so none given just now is lost by it.
    pub fn lose_unheld(&mut self, machine: &str, holds: &[super::protocol::Held]) {
        let lost: Vec<String> = self
            .given
            .iter()
            .filter(|(id, order)| {
                order.machine_id() == machine
                    && is_turn(order)
                    && !holds.iter().any(|held| held.order == **id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in lost {
            self.given.remove(&id);
            self.fill_call(
                &id,
                "refused",
                serde_json::json!({"status": 409, "body": {"error": "outcome_unknown", "code": "outcome_unknown"}}),
            );
        }
    }
    /// The session of a call that has a slot: what a session holds besides its token (an export) is let go by that id when its call ends.
    pub fn session_of(&self, order: &str) -> Option<String> {
        match self.calls.get(order) {
            Some(CallSlot::Waiting { session, .. } | CallSlot::Answered { session, .. }) => {
                Some(session.clone())
            }
            None => None,
        }
    }
    /// What the slot of a call says now.
    pub fn call_state(&self, order: &str) -> CallState {
        match self.calls.get(order) {
            None => CallState::Gone,
            Some(CallSlot::Waiting { .. }) => CallState::Waiting,
            Some(CallSlot::Answered { status, data, .. }) => CallState::Answered {
                status: status.clone(),
                data: data.clone(),
            },
        }
    }
    /// Whether no poll of its machine has taken the order yet.
    pub fn is_queued(&self, order: &str) -> bool {
        self.queue.values().flatten().any(|o| o.id() == order)
    }
    /// The call is over, answered or not: nothing of it is left, neither its slot, nor its order (waiting or given), nor the tag of its token.
    /// What it was is told: looked at here, so that no poll takes the order in between.
    pub fn finish_call(&mut self, order: &str) -> Ended {
        let mut queued = false;
        for waiting in self.queue.values_mut() {
            let before = waiting.len();
            waiting.retain(|queued| queued.id() != order);
            queued |= waiting.len() < before;
        }
        self.given.remove(order);
        let (session, ended) = match self.calls.remove(order) {
            None => return Ended::Gone,
            Some(CallSlot::Answered { session, data, .. }) => (session, Ended::Answered(data)),
            Some(CallSlot::Waiting { session, .. }) if queued => (session, Ended::Queued),
            Some(CallSlot::Waiting { session, .. }) => (session, Ended::Given),
        };
        self.tokens.remove(&session);
        self.call_files.remove(&session);
        self.drop_model(&session);
        ended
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
    /// A machine of the fleet, ended or not; none for any other id.
    pub fn found(&self, machine: &str) -> Option<Found> {
        self.machines.get(machine).map(|found| Found {
            owner: found.owner_id.clone(),
            name: found.name.clone(),
            revoked: found.revoked,
        })
    }
    /// A machine of the fleet that may act now: it is known and not revoked.
    /// Whether the machine still runs a turn of the agent: `None` while it has not polled since this server started.
    /// A computer that is no machine of the fleet, or an ended one, runs nothing for it.
    pub fn holds_turn(&self, machine: &str, agent: &str) -> Option<bool> {
        if self.live(machine).is_err() {
            return Some(false);
        }
        self.held
            .get(machine)
            .map(|agents| agents.iter().any(|held| held == agent))
    }
    fn live(&self, machine: &str) -> Result<&FleetMachine> {
        let found = self.machines.get(machine).ok_or(Error::DENIED)?;
        if found.revoked {
            return Err(Error::REVOKED);
        }
        Ok(found)
    }
    /// The box of this machine, for an agent the crew binds to it: anything else, an unknown box included, is a refusal.
    fn bound(&self, crew: &CrewSnapshot, machine: &str, box_id: &str) -> Result<Order> {
        self.live(machine)?;
        self.order_for(crew, machine, box_id)
            .map_err(|_| Error::DENIED)
    }
    fn enqueue(&mut self, order: WireOrder) -> Result<()> {
        // What one answer cannot carry even alone is never queued: the head of a queue can always be taken.
        if go_together([&order]) == 0 {
            return Err(Error::TOO_LARGE);
        }
        let waiting = self.queue.entry(order.machine_id().to_owned()).or_default();
        if waiting.len() >= MAX_WAITING {
            return Err(Error::LIMIT);
        }
        waiting.push(order);
        Ok(())
    }

    /// The placement, not counting the booking of `own_box` (the box that asks again must not wait for itself).
    fn place_without(
        &self,
        crew: &CrewSnapshot,
        agent: &Agent,
        need: Need,
        own_box: Option<&str>,
    ) -> Placement {
        let wait = |reason| Placement::Wait { reason };
        let id = match machine_of_member(crew, &agent.id) {
            MachineOfMember::Unbound => return wait(WaitReason::Unassigned),
            MachineOfMember::NotAnAgent => return wait(WaitReason::NotAnAgent),
            MachineOfMember::Local => {
                return Placement::Local {
                    profile_id: agent.profile_id.clone(),
                };
            }
            MachineOfMember::Machine(id) => id,
        };
        let Some(machine) = self.machines.get(&id) else {
            return wait(WaitReason::NotInFleet);
        };
        // The one rule of where an agent may run, with what the fleet knows of the machine now.
        let here = MachineOfMember::Machine(id);
        if let Err(refusal) = run_allowed(crew, &agent.id, &here, |_| liveness(machine)) {
            return wait(reason_of(refusal));
        }
        let room = budget(machine);
        let booked = self.taken_on(&machine.id, own_box);
        if booked.cores + need.cores > room.cores + SLACK {
            return wait(WaitReason::Cores);
        }
        if booked.memory_mb + need.memory_mb > room.memory_mb + SLACK {
            return wait(WaitReason::Memory);
        }
        Placement::Run {
            machine_id: machine.id.clone(),
            profile_id: agent.profile_id.clone(),
        }
    }
}

/// The key the tags of box tokens are made under: of this process only (the tags are not kept anywhere), never told.
static TOKEN_KEY: OnceLock<hmac::Key> = OnceLock::new();
fn token_key() -> Result<&'static hmac::Key> {
    if let Some(key) = TOKEN_KEY.get() {
        return Ok(key);
    }
    let made =
        hmac::Key::generate(hmac::HMAC_SHA256, &SystemRandom::new()).map_err(|_| Error::STORAGE)?;
    Ok(TOKEN_KEY.get_or_init(|| made))
}
pub(super) fn token_tag(token: &str) -> Result<Vec<u8>> {
    Ok(hmac::sign(token_key()?, token.as_bytes()).as_ref().to_vec())
}
/// Is this token the one the tag was made of: compared in constant time; an empty one never is.
pub(super) fn tag_holds(token: &str, tag: &[u8]) -> Result<bool> {
    Ok(!token.is_empty() && hmac::verify(token_key()?, token.as_bytes(), tag).is_ok())
}

/// What a box needs to start besides its room.
#[derive(Clone, Debug)]
pub struct StartSpec {
    pub generation: u64,
    pub image: String,
    pub bundle: String,
    pub gateway_token: String,
}
/// An order as it goes to a machine in the answer to its poll. `machine_id` and `agent` are in every one: the machine checks them.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all_fields = "camelCase")]
pub enum WireOrder {
    #[serde(rename = "box.start")]
    BoxStart {
        order: String,
        machine_id: String,
        #[serde(rename = "box")]
        box_id: String,
        agent: String,
        generation: u64,
        cpus: f64,
        memory_bytes: u64,
        image: String,
        bundle: String,
        gateway_token: String,
    },
    #[serde(rename = "box.stop")]
    BoxStop {
        order: String,
        machine_id: String,
        #[serde(rename = "box")]
        box_id: String,
        agent: String,
        reason: String,
    },
    #[serde(rename = "box.status")]
    BoxStatus {
        order: String,
        machine_id: String,
        #[serde(rename = "box")]
        box_id: String,
        agent: String,
    },
    /// The work of an agent on this machine: `session` and `token` are of this call (the machine asks the model by them), `request` is the
    /// body of the chat as the work slice made it, `lane` what it runs on, `task` the task whose copy it works on, when it has one.
    #[serde(rename = "call")]
    Call {
        order: String,
        machine_id: String,
        agent: String,
        task: Option<String>,
        session: String,
        token: String,
        lane: Lane,
        request: Value,
    },
    /// A request to a subscription on the joined computer, carried only in memory.
    #[serde(rename = "provider")]
    Provider {
        order: String,
        machine_id: String,
        path: String,
        body: Value,
        /// F91: a turn on a task with code: the session and its token the machine takes the task's copy and
        /// hands the work in with.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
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
            Self::BoxStart { order, .. }
            | Self::BoxStop { order, .. }
            | Self::BoxStatus { order, .. }
            | Self::Call { order, .. }
            | Self::Provider { order, .. }
            | Self::Phone { order, .. } => order,
        }
    }
    pub fn machine_id(&self) -> &str {
        match self {
            Self::BoxStart { machine_id, .. }
            | Self::BoxStop { machine_id, .. }
            | Self::BoxStatus { machine_id, .. }
            | Self::Call { machine_id, .. }
            | Self::Provider { machine_id, .. }
            | Self::Phone { machine_id, .. } => machine_id,
        }
    }
    pub fn box_id(&self) -> &str {
        match self {
            Self::BoxStart { box_id, .. }
            | Self::BoxStop { box_id, .. }
            | Self::BoxStatus { box_id, .. } => box_id,
            // A call has no box: its session stands where a box is read, and a phone order's own id.
            Self::Call { session, .. } => session,
            Self::Provider { order, .. } | Self::Phone { order, .. } => order,
        }
    }
    /// The order as the machine's own check (`accept`) reads it.
    pub fn order(&self) -> Order {
        let (machine_id, box_id, agent_id): (&str, &str, &str) = match self {
            Self::BoxStart {
                machine_id,
                box_id,
                agent,
                ..
            }
            | Self::BoxStop {
                machine_id,
                box_id,
                agent,
                ..
            }
            | Self::BoxStatus {
                machine_id,
                box_id,
                agent,
                ..
            }
            | Self::Call {
                machine_id,
                session: box_id,
                agent,
                ..
            } => (machine_id, box_id, agent),
            Self::Provider {
                machine_id,
                order,
                body,
                ..
            } => (
                machine_id.as_str(),
                order.as_str(),
                body["agentId"].as_str().unwrap_or_default(),
            ),
            // No box and no agent: the order is of the machine and of one of its phones.
            Self::Phone {
                machine_id,
                order,
                hardware_key,
                ..
            } => (machine_id, order, hardware_key),
        };
        Order {
            machine_id: machine_id.to_owned(),
            box_id: box_id.to_owned(),
            agent_id: agent_id.to_owned(),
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
pub const PHONE_STATUSES: [&str; 3] = ["device", "unauthorized", "offline"];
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
    /// A computer uses its code: it becomes the machine of the person who issued it, and is told the key of the project. The key is made
    /// only for a join that is taken.
    pub fn join(&mut self, code: &str, join: Join) -> Result<Joined> {
        let machine = self.redeem(code, join)?;
        let project_key = self.ensure_project_key()?;
        Ok(Joined {
            machine,
            project_key,
        })
    }
    /// A packet of a machine of the fleet: the machine is known and not revoked, the nonce was not used in the window (at most 8192 kept, so
    /// that a call that goes in parts fits it).
    pub fn admit(&mut self, machine: &str, nonce: &str, issued: u64) -> Result<()> {
        self.live(machine)?;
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
        found.seen = now();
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
            found.seen = now();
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
    /// Start a box: booked and ordered on the machine the crew names for its agent, or told why it waits.
    pub fn start_box(
        &mut self,
        crew: &CrewSnapshot,
        box_id: &str,
        agent: &Agent,
        need: Need,
        spec: StartSpec,
    ) -> Placement {
        let before = self.boxes.get(box_id).map(|booked| booked.machine.clone());
        let placement = self.reserve(crew, box_id, agent, need);
        let Placement::Run { machine_id, .. } = &placement else {
            return placement;
        };
        if before.as_deref() == Some(machine_id.as_str()) {
            return placement;
        }
        // The crew moved the agent: what waited on the machine before is not for it any more.
        if let Some(old) = before
            && let Some(waiting) = self.queue.get_mut(&old)
        {
            waiting.retain(|order| order.box_id() != box_id);
        }
        let ordered = nonce().and_then(|order| {
            self.tokens
                .insert(box_id.to_owned(), token_tag(&spec.gateway_token)?);
            self.enqueue(WireOrder::BoxStart {
                order,
                machine_id: machine_id.clone(),
                box_id: box_id.to_owned(),
                agent: agent.id.clone(),
                generation: spec.generation,
                cpus: need.cores,
                memory_bytes: (need.memory_mb * 1_048_576.0) as u64,
                image: spec.image,
                bundle: spec.bundle,
                gateway_token: spec.gateway_token,
            })
        });
        if ordered.is_err() {
            self.release(box_id);
            return Placement::Wait {
                reason: WaitReason::Unassigned,
            };
        }
        placement
    }
    /// The machine and the agent of a booked box, if the crew still names that machine for the agent.
    fn booked_on(&self, crew: &CrewSnapshot, box_id: &str) -> Result<Order> {
        let booked = self.boxes.get(box_id).ok_or(Error::INVALID)?;
        self.order_for(crew, &booked.machine, box_id)
    }
    /// Stop a booked box: the order goes to its machine, and only if the crew still names that machine for its agent.
    pub fn stop_box(&mut self, crew: &CrewSnapshot, box_id: &str, reason: &str) -> Result<String> {
        if !STOP_REASONS.contains(&reason) {
            return Err(Error::INVALID);
        }
        let Order {
            machine_id,
            box_id,
            agent_id,
        } = self.booked_on(crew, box_id)?;
        let order = nonce()?;
        self.enqueue(WireOrder::BoxStop {
            order: order.clone(),
            machine_id,
            box_id,
            agent: agent_id,
            reason: reason.to_owned(),
        })?;
        Ok(order)
    }
    /// Ask a machine how a booked box is, by the same rule.
    pub fn status_box(&mut self, crew: &CrewSnapshot, box_id: &str) -> Result<String> {
        let Order {
            machine_id,
            box_id,
            agent_id,
        } = self.booked_on(crew, box_id)?;
        let order = nonce()?;
        self.enqueue(WireOrder::BoxStatus {
            order: order.clone(),
            machine_id,
            box_id,
            agent: agent_id,
        })?;
        Ok(order)
    }
    /// The answer of a machine to an order it was given. A box that is not booked on this machine for an agent the crew binds to it
    /// is refused before anything is done; an order is answered once, by the machine it was given to.
    pub fn reply(
        &mut self,
        crew: &CrewSnapshot,
        machine: &str,
        order: &str,
        status: &str,
        data: &Value,
    ) -> Result<()> {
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
        if let WireOrder::Provider { path, body, .. } = given {
            if matches!(path.as_str(), "chat" | "session") {
                let agent = super::delegation::field(body, "agentId")?;
                if !super::uses_node_profile(crew, machine, agent, body, Liveness::Online)? {
                    return Err(Error::DENIED);
                }
            }
            if !matches!(status, "ok" | "refused" | "unknown_order")
                || data.to_string().len() > MAX_BYTES
            {
                return Err(Error::INVALID);
            }
            self.given.remove(order);
            self.fill_call(order, status, data.clone());
            return Ok(());
        }
        let stops = matches!(given, WireOrder::BoxStop { .. });
        let box_id = given.box_id().to_owned();
        // A call has no box: its agent must still be the machine's own, and its answer goes to the slot the proxy waits on.
        let call_of = match given {
            WireOrder::Call { agent, .. } => Some(agent.clone()),
            _ => None,
        };
        match &call_of {
            Some(agent) => {
                run_allowed(
                    crew,
                    agent,
                    &MachineOfMember::Machine(machine.to_owned()),
                    |_| Liveness::Online,
                )
                .map_err(|_| Error::DENIED)?;
            }
            None => {
                self.bound(crew, machine, &box_id)?;
            }
        }
        let word = !status.is_empty()
            && status.len() <= 24
            && status.bytes().all(|c| c.is_ascii_lowercase() || c == b'_');
        if !word || data.to_string().len() > MAX_BYTES {
            return Err(Error::INVALID);
        }
        self.given.remove(order);
        if call_of.is_some() {
            self.fill_call(order, status, data.clone());
            return Ok(());
        }
        if stops && status == "ok" {
            self.release(&box_id);
        }
        Ok(())
    }
    /// May this output go on: from the machine the box is booked on, for an agent the crew binds to it, at most 64 KiB at a time. Nothing
    /// is kept: the door answers «output-not-connected» to a passed output until the work slice reads it (step 4).
    pub fn output(
        &self,
        crew: &CrewSnapshot,
        machine: &str,
        box_id: &str,
        data: &str,
    ) -> Result<()> {
        self.bound(crew, machine, box_id)?;
        if data.len() > MAX_BYTES {
            return Err(Error::INVALID);
        }
        Ok(())
    }
    /// May this machine ask the model with this id and token, and for which agent: the session of a call it was given (its agent must still be the
    /// machine's own, and the machine online) or its own box (as `model_gate`), with the token of it. The profile is never one the machine names:
    /// the work slice finds it by the agent in this server's crew.
    pub fn model_ask(
        &self,
        crew: &CrewSnapshot,
        machine: &str,
        id: &str,
        token: &str,
    ) -> Result<String> {
        match self.find_call(machine, id) {
            Some((agent, _)) => {
                self.check_call(crew, machine, &agent, id, token)?;
                Ok(agent)
            }
            None => {
                self.model_gate(crew, machine, id, token)?;
                Ok(self.boxes.get(id).ok_or(Error::DENIED)?.agent.clone())
            }
        }
    }
    /// F64: may this machine take from the vault for the agent it names: while it has a turn of that agent from this server, and the agent
    /// sits on it. Returns the server's id of the agent and, for the log, the task of the call. A turn on the machine's own profile runs
    /// there under the machine's name for the agent (`fleet_provider`), made of this server's id `server`, the profile and the agent.
    pub fn vault_ask(
        &self,
        crew: &CrewSnapshot,
        server: &str,
        machine: &str,
        named: &str,
    ) -> Result<(String, Option<String>)> {
        let (agent, task) = self
            .given
            .values()
            .filter(|order| order.machine_id() == machine)
            .find_map(|order| match order {
                WireOrder::Call { agent, task, .. } if agent == named => {
                    Some((agent.clone(), task.clone()))
                }
                WireOrder::Provider { path, body, .. } if path == "chat" => {
                    let agent = body["agentId"].as_str()?;
                    let profile = body["expectedProfile"].as_str()?;
                    let there = super::delegation::local_id(server, super::delegation::FLEET, profile, agent);
                    (there == named).then(|| (agent.to_owned(), None))
                }
                _ => None,
            })
            .ok_or(Error::DENIED)?;
        let found = self.machines.get(machine).ok_or(Error::DENIED)?;
        run_allowed(
            crew,
            &agent,
            &MachineOfMember::Machine(machine.to_owned()),
            |_| liveness(found),
        )
        .map_err(|_| Error::DENIED)?;
        Ok((agent, task))
    }
    /// The agent and the task of the call that was given to this machine under this session id, while it lives.
    fn find_call(&self, machine: &str, session: &str) -> Option<(String, Option<String>)> {
        self.given.values().find_map(|order| match order {
            WireOrder::Call {
                machine_id,
                session: id,
                agent,
                task,
                ..
            } if machine_id == machine && id == session => Some((agent.clone(), task.clone())),
            WireOrder::Provider {
                machine_id,
                session: Some(id),
                body,
                ..
            } if machine_id == machine && id == session => Some((
                body["agentId"].as_str()?.to_owned(),
                body["taskId"].as_str().map(str::to_owned),
            )),
            _ => None,
        })
    }
    /// A call of this machine may be spoken for: its agent is still the machine's own, the machine live, and the token the one of the session.
    fn check_call(
        &self,
        crew: &CrewSnapshot,
        machine: &str,
        agent: &str,
        session: &str,
        token: &str,
    ) -> Result<()> {
        let found = self.machines.get(machine).ok_or(Error::DENIED)?;
        run_allowed(
            crew,
            agent,
            &MachineOfMember::Machine(machine.to_owned()),
            |_| liveness(found),
        )
        .map_err(|_| Error::DENIED)?;
        self.token_holds(session, token)
    }
    /// May this machine fetch or send a package with this session and token, and for which agent and task: the call given to it, its agent still its own, the
    /// token held by its tag. A call that has no task has no bundle.
    pub fn call_task(
        &self,
        crew: &CrewSnapshot,
        machine: &str,
        session: &str,
        token: &str,
    ) -> Result<(String, String)> {
        let (agent, task) = self.find_call(machine, session).ok_or(Error::DENIED)?;
        self.check_call(crew, machine, &agent, session, token)?;
        Ok((agent, task.ok_or(Error::NO_TASK)?))
    }
    /// Does this token hold for this id (a box, or the session of a call): the tag the book keeps, and only that.
    fn token_holds(&self, id: &str, token: &str) -> Result<()> {
        let held = self.tokens.get(id).ok_or(Error::DENIED)?;
        if !tag_holds(token, held)? {
            return Err(Error::DENIED);
        }
        Ok(())
    }
    /// May this machine use the model gateway for this box: its own box, of an agent the crew binds to it, with the box's token.
    pub fn model_gate(
        &self,
        crew: &CrewSnapshot,
        machine: &str,
        box_id: &str,
        token: &str,
    ) -> Result<()> {
        self.bound(crew, machine, box_id)?;
        self.token_holds(box_id, token)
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
pub const PHONE_VERBS: [&str; 7] = ["tap", "swipe", "key", "text", "app", "url", "capture"];
/// The verb of an order `{"<verb>": args}` and its arguments, when the form is right: exactly one verb of `PHONE_VERBS`; `tap {x, y}` and
/// `swipe {x1, y1, x2, y2}` whole numbers 0..=10000; `key {key: back|home}`; `text {text}` of 1..=512 printable ASCII bytes; `app {package}` of
/// at most 200 bytes, dotted words of two at least, each beginning with a letter; `url {url}` an http or https address of at most 2048 bytes
/// without a space, a control byte or a backslash; `capture {}`. Any other field is a refusal.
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
    // The arguments are exactly these names: a missing one or one more is a refusal.
    let only = |names: &[&str]| {
        fields.len() == names.len() && names.iter().all(|name| fields.contains_key(*name))
    };
    let whole = |name: &str| {
        fields
            .get(name)
            .and_then(Value::as_u64)
            .is_some_and(|n| n <= 10_000)
    };
    let text = |name: &str| fields.get(name).and_then(Value::as_str);
    let right = match verb {
        "tap" => only(&["x", "y"]) && whole("x") && whole("y"),
        "swipe" => {
            only(&["x1", "y1", "x2", "y2"]) && ["x1", "y1", "x2", "y2"].into_iter().all(whole)
        }
        "key" => only(&["key"]) && matches!(text("key"), Some("back" | "home")),
        "text" => {
            only(&["text"])
                && text("text").is_some_and(|text| {
                    (1..=512).contains(&text.len())
                        && text.bytes().all(|b| (b' '..=b'~').contains(&b))
                })
        }
        "app" => only(&["package"]) && text("package").is_some_and(is_package),
        "url" => only(&["url"]) && text("url").is_some_and(is_address),
        _ => fields.is_empty(),
    };
    right.then(|| (verb, args.clone()))
}
/// A package of an app: at most 200 bytes, dotted words (two at least) that begin with a letter and have letters, digits and underscores.
fn is_package(name: &str) -> bool {
    let word = |part: &str| {
        let mut chars = part.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    name.len() <= 200 && name.split('.').count() >= 2 && name.split('.').all(word)
}
/// An address to open: at most 2048 bytes with no space, control byte, DEL or backslash, `http://` or `https://` (any case), and a host before the
/// first `/`, `?` or `#`, without an `@`. (The phone's own slice reads it again, narrowly; this is the shape the server lets through.)
fn is_address(text: &str) -> bool {
    if text.len() > 2048 || text.bytes().any(|b| b <= b' ' || b == 0x7f || b == b'\\') {
        return false;
    }
    let lower = text.get(..8).unwrap_or(text).to_ascii_lowercase();
    let Some(scheme) = ["https://", "http://"]
        .into_iter()
        .find(|scheme| lower.starts_with(scheme))
    else {
        return false;
    };
    let rest = &text[scheme.len()..];
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    !authority.is_empty() && !authority.contains('@')
}
/// What a machine says in answer to an order for a phone, in the words `finish_order` has: `done` with nothing in it, or `refused` with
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
    /// The picture collected for an order, as it is now.
    #[cfg(test)]
    pub fn frame_of(&self, order: &str) -> Option<Vec<u8>> {
        self.frames.get(order).cloned()
    }
}
