use super::{
    Error, Result,
    fleet::Fleet,
    protocol::{
        self, Command, Envelope, Identity, Packet, REPLY, REQUEST, Receipt, WINDOW, nonce, now,
    },
    transport::{self, Transport},
};
use app_platform::storage::{SliceStore, Store};
use app_platform::work::Liveness;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

const SLICE_ID: &str = "shared/machines";
const PATH: &str = "links.json";
pub type Shared = Arc<Directory>;

pub struct Directory {
    pub identity: Identity,
    store: SliceStore,
    book: Mutex<Book>,
    send: Transport,
    /// How long the server holds a poll of a machine with nothing to say, in milliseconds.
    poll_hold: std::sync::atomic::AtomicU64,
    /// How long the proxy waits for the reply of a machine to a call, in milliseconds.
    call_wait: std::sync::atomic::AtomicU64,
    /// How long it waits for a turn of an agent, in milliseconds: 0 is no limit, as it is outside the tests.
    turn_wait: std::sync::atomic::AtomicU64,
    /// How long a request of the model is held for the gateway before the machine is told to ask again, in milliseconds.
    model_hold: std::sync::atomic::AtomicU64,
    /// The turns this machine has in hand, by order: the agent, and the way to break it off.
    pub(super) held: Mutex<BTreeMap<String, (String, tokio::task::AbortHandle)>>,
    /// F96: whether the server leaves now for a new version.
    leaves: Mutex<fn() -> bool>,
    /// F101: whether a person is still of the project.
    members: Mutex<fn(&str) -> bool>,
    /// F96: whether the ship's last answer to a hello named its version.
    pub(super) ship_named: std::sync::atomic::AtomicBool,
    /// Where the crew is read from when an order or an answer of a machine must agree with it.
    crew: Mutex<super::CrewSource>,
    /// The private folder of this slice: the key of the door of the machines is a file of it.
    pub(super) own: super::super::Dir,
    /// The door of the machines while it is listening; one change of it at a time.
    pub(super) door: tokio::sync::Mutex<Option<Box<dyn app_platform::ports::door::OpenDoor>>>,
    /// The platform's door, when the host granted this slice the port.
    door_port: Mutex<Option<Arc<dyn app_platform::ports::door::DoorPort>>>,
    /// Whether the door is listening now (see `door_listening`).
    pub(super) listening: std::sync::atomic::AtomicBool,
    /// Where the bundle of a task comes from (task-copies), and the exports the sessions hold now.
    bundles: Mutex<super::copies::BundleSource>,
    pub(super) exports: Mutex<super::copies::Exports>,
    /// The port of this installation to the other slices (`worker.port()`), for the calls this machine does; none until the boot gives it.
    port: Mutex<Option<app_platform::ports::Port>>,
    /// The copies of tasks this machine works in.
    workspace: Mutex<Arc<dyn super::machine::Workspace>>,
    /// What task-copies does with a package, and the packages being received now, by session.
    keeper: Mutex<Arc<dyn super::package::Keeper>>,
    tasks: Mutex<super::received::Tasks>,
    /// The phones slice, as it is asked.
    neighbour: Mutex<super::neighbour::Neighbour>,
    /// F104: `carry` of computer-access; what the ship said last on a joined computer, and whether it is being carried.
    carry: Mutex<super::access::Carry>,
    pub(super) carried: Mutex<Option<serde_json::Value>>,
    pub(super) carrying: std::sync::atomic::AtomicBool,
    /// The key of the project that phones last took (`Some(None)`: that there is none); held while phones is asked.
    pub(super) key_taken: tokio::sync::Mutex<Option<Option<String>>>,
    /// What does an act on a phone of this installation.
    acts: Mutex<super::acts::Acts>,
    /// The phones plugged into this computer, as its own phones slice tells them.
    locals: Mutex<super::acts::Locals>,
    pub(super) packages: Mutex<std::collections::BTreeMap<String, super::package::Package>>,
    /// The model gateway of the work slice, asked for the machines.
    relay: Mutex<super::fleet::ModelRelay>,
    vault: Mutex<super::fleet::ShipVault>,
    /// The numbered letters under way, as (agent, number), in memory only.
    pub(super) letters: Mutex<std::collections::BTreeSet<(String, String)>>,
    /// Where the work slice is told how a numbered letter ended.
    done: Mutex<super::fleet::LetterDone>,
    /// The environment the host gave this process, as the slice's grant lets it be read: the door is published by it.
    host_env: Mutex<super::client::HostEnv>,
    /// The last lines of the journal of the door.
    pub(super) journal: Mutex<std::collections::VecDeque<String>>,
}
/// How long a poll of a machine is held when there is nothing for it. The door of the machines closes a connection that has done
/// nothing for 330 s: the hold must stay well under it.
pub const POLL_HOLD: Duration = Duration::from_secs(20);
/// The longest a request of the model is held: under the term of the machine's request (`PEER_SECS`).
const MODEL_HOLD: Duration = Duration::from_secs(app_core::deadlines::PEER_SECS - 30);
/// How long the proxy waits for the reply of a machine to a question that is not the work of an agent.
pub const CALL_WAIT: Duration = Duration::from_secs(app_core::deadlines::PEER_SECS);

/// The book of an installation that had pairs by a link also has `remotes` and `peers`: they are not read and go with the next write.
#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Book {
    /// The computers people add to the fleet of the company (logic/fleet.rs); a book written before it has none.
    #[serde(default)]
    pub fleet: Fleet,
    /// What this installation kept of joining the fleet of another (logic/client.rs); none until it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<super::client::Client>,
    /// F101: the ship put this computer out and nothing of its is left here: the host clears the installation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left: bool,
    /// F98: copies of a sign-in still to be taken off a computer, as (computer, profile); `local` is the ship.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leftovers: Vec<(String, String)>,
    /// F97: where what such a copy spent goes, as `computer/profile` of the copy to (computer, profile).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub heirs: std::collections::BTreeMap<String, (String, String)>,
}

/// The server a machine of the fleet speaks to.
pub struct Remote {
    pub origin: String,
    /// The print of the key of its door, when it is spoken to through the door.
    pub print: Option<String>,
}

pub fn online(seen: u64) -> bool {
    let stamp = now();
    seen > 0 && seen <= stamp && stamp - seen <= WINDOW
}

impl Directory {
    /// `own` is the slice's own private folder (grant `identity`, `<private>/machines`): the store of the links
    /// is opened on the private folder above it, so both name the same place.
    pub fn open(own: &super::super::Dir, send: Transport) -> Result<Shared> {
        let private = own.path().parent().ok_or(Error::STORAGE)?;
        let store = Store::open_private_slice(SLICE_ID, private, 8 * 1024 * 1024)
            .map_err(|_| Error::STORAGE)?;
        if store.data_dir() != own.path() {
            return Err(Error::STORAGE);
        }
        let identity = Identity::load(own)?;
        let book: Book = store.read_json(PATH)?.unwrap_or_default();
        Ok(Arc::new(Self {
            identity,
            store,
            book: Mutex::new(book),
            send,
            poll_hold: std::sync::atomic::AtomicU64::new(POLL_HOLD.as_millis() as u64),
            call_wait: std::sync::atomic::AtomicU64::new(CALL_WAIT.as_millis() as u64),
            turn_wait: std::sync::atomic::AtomicU64::new(0),
            model_hold: std::sync::atomic::AtomicU64::new(MODEL_HOLD.as_millis() as u64),
            held: Mutex::default(),
            leaves: Mutex::new(app_platform::ports::update::leave),
            ship_named: Default::default(),
            members: Mutex::new(super::received::belongs),
            crew: Mutex::new(super::CrewSource::platform()),
            own: own.try_clone().map_err(|_| Error::STORAGE)?,
            door: tokio::sync::Mutex::new(None),
            door_port: Mutex::new(super::super::resources().door().ok()),
            listening: std::sync::atomic::AtomicBool::new(false),
            bundles: Mutex::new(super::task_copies_source()),
            exports: Mutex::new(Default::default()),
            port: Mutex::new(None),
            workspace: Mutex::new(Arc::new(super::machine::NoWorkspace)),
            keeper: Mutex::new(super::task_copies_keeper()),
            tasks: Mutex::new(Default::default()),
            neighbour: Mutex::new(super::neighbour::phones_slice()),
            carry: Mutex::new(super::access::access_slice()),
            carried: Mutex::default(),
            carrying: Default::default(),
            key_taken: tokio::sync::Mutex::new(None),
            acts: Mutex::new(super::acts::phones_acts()),
            locals: Mutex::new(super::acts::phones_locals()),
            packages: Mutex::new(Default::default()),
            relay: Mutex::new(super::work_slice_relay()),
            vault: Mutex::new(super::vault_slice()),
            letters: Mutex::new(Default::default()),
            done: Mutex::new(super::work_slice_done()),
            host_env: Mutex::new(std::sync::Arc::new(|name| {
                super::super::resources().env(name).ok().flatten()
            })),
            journal: Mutex::new(std::collections::VecDeque::new()),
        }))
    }
    pub(super) fn crew(&self) -> Result<super::CrewSource> {
        Ok(self.crew.lock().map_err(|_| Error::STORAGE)?.clone())
    }
    /// For tests: the crew the server reads is this one.
    #[cfg(test)]
    pub(super) fn set_crew(&self, source: super::CrewSource) {
        *self.crew.lock().unwrap() = source;
    }
    /// For tests: the platform's door is this one, or there is none.
    #[cfg(test)]
    pub(super) fn set_door_port(&self, port: Option<Arc<dyn app_platform::ports::door::DoorPort>>) {
        *self.door_port.lock().unwrap() = port;
    }
    /// The platform's door: the one way to listen as a door and to speak to one.
    pub(super) fn door_port(&self) -> Result<Arc<dyn app_platform::ports::door::DoorPort>> {
        self.door_port
            .lock()
            .map_err(|_| Error::STORAGE)?
            .clone()
            .ok_or(Error::DOOR_NOT_CONNECTED)
    }
    /// The port of this installation, when the boot has given it.
    pub(super) fn port(&self) -> Option<app_platform::ports::Port> {
        self.port.lock().ok().and_then(|port| port.clone())
    }
    pub(super) fn set_port(&self, port: app_platform::ports::Port) {
        if let Ok(mut held) = self.port.lock() {
            *held = Some(port);
        }
    }
    /// The copies of tasks this machine works in.
    pub(super) fn workspace(&self) -> Arc<dyn super::machine::Workspace> {
        self.workspace
            .lock()
            .map(|workspace| workspace.clone())
            .unwrap_or_else(|_| Arc::new(super::machine::NoWorkspace))
    }
    /// For tests, and for the host when it has a workspace to give.
    #[cfg(test)]
    pub(super) fn set_workspace(&self, workspace: Arc<dyn super::machine::Workspace>) {
        *self.workspace.lock().unwrap() = workspace;
    }
    /// The phones plugged into this computer.
    pub(super) fn locals(&self) -> super::acts::Locals {
        self.locals
            .lock()
            .map(|locals| locals.clone())
            .unwrap_or_else(|_| super::acts::no_locals())
    }
    /// For tests: the phones of this computer are these.
    #[cfg(test)]
    pub(super) fn set_locals(&self, locals: super::acts::Locals) {
        *self.locals.lock().unwrap() = locals;
    }
    /// What does an act on a phone of this installation.
    pub(super) fn acts(&self) -> super::acts::Acts {
        self.acts
            .lock()
            .map(|acts| acts.clone())
            .unwrap_or_else(|_| super::acts::phones_acts())
    }
    /// For tests: acts on phones are done by this.
    #[cfg(test)]
    pub(super) fn set_acts(&self, acts: super::acts::Acts) {
        *self.acts.lock().unwrap() = acts;
    }
    pub(super) fn neighbour(&self) -> super::neighbour::Neighbour {
        self.neighbour
            .lock()
            .map(|neighbour| neighbour.clone())
            .unwrap_or_else(|_| super::neighbour::phones_slice())
    }
    /// For tests: phones is asked through this.
    #[cfg(test)]
    pub(super) fn set_neighbour(&self, neighbour: super::neighbour::Neighbour) {
        *self.neighbour.lock().unwrap() = neighbour;
    }
    /// F104: how computer-access is asked to carry.
    pub(super) fn carry(&self) -> super::access::Carry {
        self.carry
            .lock()
            .map(|carry| carry.clone())
            .unwrap_or_else(|_| super::access::access_slice())
    }
    /// For tests: computer-access is asked through this.
    #[cfg(test)]
    pub(super) fn set_carry(&self, carry: super::access::Carry) {
        *self.carry.lock().unwrap() = carry;
    }
    /// What task-copies does with a package.
    pub(super) fn keeper(&self) -> Arc<dyn super::package::Keeper> {
        self.keeper
            .lock()
            .map(|keeper| keeper.clone())
            .unwrap_or_else(|_| super::task_copies_keeper())
    }
    /// For tests: packages go to this keeper.
    #[cfg(test)]
    pub(super) fn set_keeper(&self, keeper: Arc<dyn super::package::Keeper>) {
        *self.keeper.lock().unwrap() = keeper;
    }
    /// F91: how task-copies is asked about tasks.
    pub(super) fn tasks(&self) -> super::received::Tasks {
        self.tasks.lock().map(|tasks| *tasks).unwrap_or_default()
    }
    /// For tests: tasks are answered by these.
    #[cfg(test)]
    pub(super) fn set_tasks(&self, tasks: super::received::Tasks) {
        *self.tasks.lock().unwrap() = tasks;
    }
    /// Where the bundle of a task comes from.
    pub(super) fn bundles(&self) -> super::copies::BundleSource {
        self.bundles
            .lock()
            .map(|source| source.clone())
            .unwrap_or_else(|_| super::task_copies_source())
    }
    /// For tests: the bundles come from this source.
    #[cfg(test)]
    pub(super) fn set_bundles(&self, source: super::copies::BundleSource) {
        *self.bundles.lock().unwrap() = source;
    }
    /// The model gateway of the work slice.
    pub(super) fn relay(&self) -> super::fleet::ModelRelay {
        self.relay
            .lock()
            .map(|relay| relay.clone())
            .unwrap_or_else(|_| super::work_slice_relay())
    }
    /// The ship's vault.
    pub(super) fn vault(&self) -> super::fleet::ShipVault {
        self.vault
            .lock()
            .map(|vault| vault.clone())
            .unwrap_or_else(|_| super::vault_slice())
    }
    /// For tests: the ship's vault is this one.
    #[cfg(test)]
    pub(super) fn set_vault(&self, vault: super::fleet::ShipVault) {
        *self.vault.lock().unwrap() = vault;
    }
    /// For tests: the model gateway is this one.
    #[cfg(test)]
    pub(super) fn set_relay(&self, relay: super::fleet::ModelRelay) {
        *self.relay.lock().unwrap() = relay;
    }
    /// Where the end of a numbered letter is told.
    pub(super) fn done(&self) -> super::fleet::LetterDone {
        self.done
            .lock()
            .map(|done| done.clone())
            .unwrap_or_else(|_| super::work_slice_done())
    }
    /// For tests: the end of a letter is told to this.
    #[cfg(test)]
    pub(super) fn set_done(&self, done: super::fleet::LetterDone) {
        *self.done.lock().unwrap() = done;
    }
    /// The environment of the host, as the grant gives it.
    pub(super) fn host_env(&self) -> super::client::HostEnv {
        self.host_env
            .lock()
            .map(|env| env.clone())
            .unwrap_or_else(|_| std::sync::Arc::new(|_| None))
    }
    /// For tests: the environment is this one.
    #[cfg(test)]
    pub(super) fn set_host_env(&self, env: super::client::HostEnv) {
        *self.host_env.lock().unwrap() = env;
    }
    pub(super) fn belongs(&self, person: &str) -> bool {
        self.members.lock().is_ok_and(|belongs| belongs(person))
    }
    #[cfg(test)]
    pub fn set_members(&self, belongs: fn(&str) -> bool) {
        *self.members.lock().unwrap() = belongs;
    }
    pub(super) fn leaves(&self) -> bool {
        self.leaves.lock().is_ok_and(|leaves| leaves())
    }
    #[cfg(test)]
    pub fn set_leaves(&self, leaves: fn() -> bool) {
        *self.leaves.lock().unwrap() = leaves;
    }
    pub fn poll_hold(&self) -> Duration {
        Duration::from_millis(self.poll_hold.load(std::sync::atomic::Ordering::Relaxed))
    }
    /// For tests: a poll with nothing for it is not held for twenty seconds.
    #[cfg(test)]
    pub fn set_poll_hold(&self, hold: Duration) {
        self.poll_hold.store(
            hold.as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    /// How long the proxy waits for the reply of a machine to a call.
    pub fn call_wait(&self) -> Duration {
        Duration::from_millis(self.call_wait.load(std::sync::atomic::Ordering::Relaxed))
    }
    /// How long the proxy waits for a turn of an agent: `None` outside the tests, a turn is not ended by a clock.
    pub fn turn_wait(&self) -> Option<Duration> {
        let wait = self.turn_wait.load(std::sync::atomic::Ordering::Relaxed);
        (wait > 0).then(|| Duration::from_millis(wait))
    }
    /// How long a request of the model waits for the gateway before the machine is told to ask again.
    pub fn model_hold(&self) -> Duration {
        Duration::from_millis(self.model_hold.load(std::sync::atomic::Ordering::Relaxed))
    }
    #[cfg(test)]
    pub fn set_model_hold(&self, wait: Duration) {
        self.model_hold.store(
            wait.as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    /// For tests: the proxy does not wait for the reply of a machine for as long as a chat may take.
    #[cfg(test)]
    pub fn set_call_wait(&self, wait: Duration) {
        self.turn_wait.store(
            wait.as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        self.call_wait.store(
            wait.as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    /// For tests: a turn's term alone, where a question and the start of a turn keep the call's.
    #[cfg(test)]
    pub fn set_turn_wait(&self, wait: Duration) {
        self.turn_wait.store(
            wait.as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    /// What the fleet knows of a machine now (read only); none when it is not a machine of the fleet.
    pub fn fleet_liveness(&self, id: &str) -> Result<Option<Liveness>> {
        self.read(|book| book.fleet.liveness_of(id))
    }
    /// Whether the machine still runs a turn of the agent (read only).
    pub fn holds_turn(&self, machine: &str, agent: &str) -> Result<Option<bool>> {
        self.read(|book| book.fleet.holds_turn(machine, agent))
    }
    /// Every machine of the fleet as the crew may list it (read only).
    pub fn fleet_machines(&self) -> Result<Vec<super::fleet::Listing>> {
        self.read(|book| book.fleet.listed())
    }
    pub fn read<T>(&self, read: impl FnOnce(&Book) -> T) -> Result<T> {
        let book = self.book.lock().map_err(|_| Error::STORAGE)?;
        Ok(read(&book))
    }
    /// Changes what the book does not keep: ONLY for the fields that are `serde(skip)` (queue, given, tokens, calls, replay, phones, the
    /// number of the picture). Nothing is written, so it cannot fail for the disk, which is what an ending call needs; and a field that is
    /// kept, changed here, is lost at the next restart.
    pub fn forget<T>(&self, op: impl FnOnce(&mut Book) -> T) -> Option<T> {
        self.book.lock().ok().map(|mut book| op(&mut book))
    }
    /// The joined client as the file says now: another process of this installation reads what the server has written since it opened.
    pub(super) fn kept_client(&self) -> Result<Option<super::client::Client>> {
        let book: Option<Book> = self.store.read_json(PATH).map_err(|_| Error::STORAGE)?;
        Ok(book.and_then(|book| book.client))
    }
    pub fn update<T>(&self, op: impl FnOnce(&mut Book) -> Result<T>) -> Result<T> {
        let mut current = self.book.lock().map_err(|_| Error::STORAGE)?;
        let mut next = current.clone();
        let result = op(&mut next)?;
        // A hello or a poll mostly changes only what is not kept (`serde(skip)`). The same book written again
        // would make each of them wait for the disk under the lock all the others need: on a disk busy with a
        // download that is minutes, and the ship takes its computers for gone.
        let kept = |book: &Book| serde_json::to_vec(book).map_err(|_| Error::STORAGE);
        if kept(&next)? != kept(&current)? {
            self.store
                .write_json(PATH, &next)
                .map_err(|_| Error::STORAGE)?;
        }
        *current = next;
        Ok(result)
    }
    pub async fn exchange(&self, id: &str, target: &Remote, cmd: Command) -> Result<Receipt> {
        let timeout = match &cmd {
            // The server holds a poll with nothing for it for POLL_HOLD before it answers: the wait is that and some room, not 8 s.
            Command::Poll { .. } => POLL_HOLD.as_secs() + 10,
            // The server waits on a model, a phone or a repository for as long as they take: let go of sooner, what
            // they have done is lost.
            Command::Model { .. }
            | Command::Answer { .. }
            | Command::Vault { .. }
            | Command::Fetch { .. }
            | Command::Package { .. }
            | Command::Farewell { .. } => app_core::deadlines::PEER_SECS,
            _ => 8,
        };
        let nonce = nonce()?;
        let packet = Packet {
            to: id.to_owned(),
            origin: target.origin.clone(),
            grant: String::new(),
            nonce: nonce.clone(),
            issued: now(),
            command: cmd,
        };
        let message = self.identity.sign(REQUEST, &packet)?;
        // A print says the other side is a door of this network: it is spoken to by the platform's port and by nothing else.
        let response = match &target.print {
            None => (self.send)(target.origin.clone(), message, timeout).await?,
            Some(print) => {
                let port = self.door_port()?;
                transport::by_the_door(port, &target.origin, print, &message, timeout).await?
            }
        };
        let (_, receipt) = response.verify::<Receipt>(REPLY, Some(id))?;
        if receipt.to != self.identity.id || receipt.nonce != nonce {
            return Err(Error::DENIED);
        }
        Ok(receipt)
    }
    /// `exchange` for a command of a call: a server whose window of packets of this machine is full (429 `limit`) is waited for a second and
    /// asked again with a new packet, while the call is `living` and not for longer than a window lasts.
    pub async fn exchange_waiting(
        &self,
        id: &str,
        target: &Remote,
        living: impl Fn() -> bool,
        command: impl Fn() -> Command,
    ) -> Result<Receipt> {
        let mut tries = 0;
        loop {
            let receipt = self.exchange(id, target, command()).await?;
            tries += 1;
            let full = receipt.status == 429 && receipt.data["error"] == "limit";
            if !full || tries > 2 * WINDOW || !living() {
                return Ok(receipt);
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    }
    pub fn verify(&self, wire: Envelope, origin: &str) -> Result<(String, Packet)> {
        let (id, packet) = wire.verify::<Packet>(REQUEST, None)?;
        if self.identity.id == id
            || packet.to != self.identity.id
            || packet.origin != origin
            || packet.nonce.len() != 43
            || packet.issued.abs_diff(protocol::now()) > WINDOW
        {
            return Err(Error::DENIED);
        }
        Ok((id, packet))
    }
}
