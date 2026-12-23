//! The phones of the project (V1 store.ts and binding.ts): who put a phone in, which physical phone it
//! is, whether it is lent. One installation is one project, so the records are kept in this slice's own
//! store; each record still names its project, and a record of another project is never served.
//! The serial adb calls the phone by stays here on the server.
use super::{Error, Result, adb::Adb, frames::Frames, keys::Keys};
use app_core::access::Principal;
use app_platform::storage::{SliceStore, StoreError};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

pub(super) const SLICE_ID: &str = "shared/phones";
pub(super) const PATH: &str = "state/phones.json";
/// The project of this installation: it serves exactly one.
pub(super) const LOCAL: &str = "local";
/// How many apps the person of a phone may allow an agent to start on it.
pub(super) const APPS_MAX: usize = 32;
/// The browser an agent opens an address in: it is an item of the list like any other app.
pub(super) const CHROME: &str = "com.android.chrome";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Phone {
    pub id: String,
    pub project: String,
    pub owner: String,
    pub owner_name: String,
    /// `None`: the computer this installation runs on. A paired machine (F69) names itself here.
    pub machine: Option<String>,
    /// How adb of this computer names the phone now. It is not stored (the store has the key and nothing of adb):
    /// the registry fills it in from what it has seen, and it is empty until the phone is seen.
    #[serde(skip)]
    pub serial: String,
    pub hardware_key: String,
    pub name: String,
    pub lending: bool,
    pub generation: u64,
    pub removed: bool,
    /// The packages an agent may start on this phone, the browser among them for an address; none by default. It is
    /// the phone's person who says so, and it is read at every request of an agent.
    #[serde(default)]
    pub apps: Vec<String>,
}

/// What the local adb says about one connected phone: how adb names it and which physical phone it is.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Found {
    /// `None`: a phone of the computer this installation runs on.
    pub machine: Option<String>,
    pub serial: String,
    pub hardware_key: String,
}

pub(super) type Open = Arc<dyn Fn() -> std::result::Result<SliceStore, StoreError> + Send + Sync>;

/// What the queue knows of a phone. The queue (V1 queue.ts) answers it from the second step on.
pub(super) trait Holds: Send + Sync {
    /// A session holds the phone now (starting, active or revoking).
    fn held(&self, phone: &str) -> bool;
    /// How many agents wait for it.
    fn waiting(&self, phone: &str) -> usize;
}
#[derive(Clone)]
pub(super) struct Registry {
    project: String,
    open: Open,
    pub holds: Arc<dyn Holds>,
    /// What this process has seen of how adb names the phones; one for the whole process.
    pub names: Arc<Names>,
    /// The pictures of screens that agents took, kept for their next turn; shared by the clones of the registry.
    pub frames: Arc<Frames>,
    lock: Arc<Mutex<()>>,
}

impl Registry {
    pub fn new(project: &str, open: Open, holds: Arc<dyn Holds>) -> Self {
        Self {
            project: project.to_owned(),
            open,
            holds,
            names: Arc::default(),
            frames: Arc::default(),
            lock: Arc::default(),
        }
    }
    /// The project this registry serves.
    pub fn project(&self) -> &str {
        &self.project
    }
    /// Starts a new generation of the phone: whatever ran under the old one is fenced off. Returns the new one.
    pub fn bump(&self, id: &str) -> Result<u64> {
        self.with(|book| {
            let phone = self.at(book, id)?;
            phone.generation += 1;
            Ok(phone.generation)
        })
    }
    /// The record of this phone: by its key, else the one that adb now names by the same serial on the same machine.
    fn index_of(&self, book: &Book, found: &Found) -> Option<usize> {
        let mine = |p: &Phone| !p.removed && p.project == self.project;
        let by_key = |p: &Phone| mine(p) && p.hardware_key == found.hardware_key;
        let by_name = |p: &Phone| {
            mine(p)
                && !found.serial.is_empty()
                && p.machine == found.machine
                && self.names.serial(&p.hardware_key) == found.serial
        };
        let phones = &book.phones;
        phones
            .iter()
            .position(by_key)
            .or_else(|| phones.iter().position(by_name))
    }
    /// The phone with how adb of this computer names it, as far as this process has seen.
    fn named(&self, mut phone: Phone) -> Phone {
        if phone.machine.is_none() {
            phone.serial = self.names.serial(&phone.hardware_key);
        }
        phone
    }
    /// Reads the book, lets `change` work on it and keeps it only when `change` succeeds. One change at a time.
    fn with<T>(&self, change: impl FnOnce(&mut Book) -> Result<T>) -> Result<T> {
        let _one = self.lock.lock().map_err(|_| Error::Unavailable)?;
        let store = (self.open)().map_err(|_| Error::Unavailable)?;
        let mut book = read(&store)?;
        let done = change(&mut book)?;
        store
            .write_json(PATH, &book)
            .map_err(|_| Error::Unavailable)?;
        Ok(done)
    }
    fn at<'a>(&self, book: &'a mut Book, id: &str) -> Result<&'a mut Phone> {
        let phone = book
            .phones
            .iter_mut()
            .find(|p| p.id == id && !p.removed)
            .ok_or(Error::Unknown)?;
        if phone.project != self.project {
            return Err(Error::NotAllowed);
        }
        Ok(phone)
    }
    /// The person puts the phone adb lists into the project. One physical phone is one record: the same phone again
    /// is that record, on another cable it moves there unless a session holds it, and another person's phone is not
    /// taken over.
    pub fn register(&self, who: &Principal, found: Found, name: &str) -> Result<Phone> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(Error::Invalid);
        }
        self.with(|book| {
            let index = self.index_of(book, &found);
            let Some(index) = index else {
                if found.machine.is_none() {
                    self.names.note(&found.hardware_key, &found.serial);
                }
                let phone = Phone {
                    id: random_id(),
                    project: self.project.clone(),
                    owner: who.id.clone(),
                    owner_name: who.name.clone(),
                    machine: found.machine,
                    serial: found.serial,
                    hardware_key: found.hardware_key,
                    name: name.to_owned(),
                    lending: true,
                    generation: 0,
                    removed: false,
                    apps: Vec::new(),
                };
                book.phones.push(phone.clone());
                return Ok(phone);
            };
            let phone = &mut book.phones[index];
            if phone.hardware_key != found.hardware_key {
                return Err(Error::PhoneBusy);
            }
            self.frames.forget(&phone.id);
            // Added again by its owner: the same record. A process that has just started has no name for it yet, and
            // it gets the one adb lists it by now; the name of the phone and its generation stay.
            let known = self.names.serial(&phone.hardware_key);
            if phone.machine == found.machine && (known == found.serial || known.is_empty()) {
                if found.machine.is_none() {
                    self.names.note(&phone.hardware_key, &found.serial);
                }
                return Ok(self.named(phone.clone()));
            }
            if self.holds.held(&phone.id) {
                return Err(Error::PhoneBusy);
            }
            phone.machine = found.machine;
            if phone.machine.is_none() {
                self.names.note(&phone.hardware_key, &found.serial);
            }
            phone.name = name.to_owned();
            phone.generation += 1;
            Ok(self.named(phone.clone()))
        })
    }
    /// The phone is plugged into this machine now: the machine of the record changes (the record stays the same), and
    /// what ran under the machine it was on is fenced off by a new generation.
    pub fn attach(&self, id: &str, machine: &str) -> Result<Phone> {
        self.with(|book| {
            let phone = self.at(book, id)?;
            if phone.machine.as_deref() != Some(machine) {
                phone.machine = Some(machine.to_owned());
                phone.generation += 1;
                self.frames.forget(id);
            }
            Ok(self.named(phone.clone()))
        })
    }
    /// A person's screen is on the phone adb of this computer calls `serial`: what agents took of it ends.
    pub fn screen_opened(&self, serial: &str) {
        let phones = self.list().unwrap_or_default();
        let here = |p: &&Phone| p.machine.is_none() && p.serial == serial;
        phones
            .iter()
            .filter(here)
            .for_each(|p| self.frames.forget(&p.id));
    }
    /// The phones of this project.
    pub fn list(&self) -> Result<Vec<Phone>> {
        let store = (self.open)().map_err(|_| Error::Unavailable)?;
        Ok(read(&store)?
            .phones
            .into_iter()
            .filter(|p| !p.removed && p.project == self.project)
            .map(|p| self.named(p))
            .collect())
    }
    /// One phone of this project: another project's is refused, an unknown one is not found.
    pub fn get(&self, id: &str) -> Result<Phone> {
        let store = (self.open)().map_err(|_| Error::Unavailable)?;
        self.at(&mut read(&store)?, id)
            .map(|p| self.named(p.clone()))
    }
    /// The person of the phone says which apps an agent may start on it: at most `APPS_MAX` packages of the rules of
    /// V1, a repeat is one. It takes effect at the next request of an agent.
    pub fn set_apps(&self, _who: &Principal, id: &str, apps: &[String]) -> Result<Phone> {
        let mut kept: Vec<String> = Vec::new();
        for app in apps {
            if !super::launch::package(app) {
                return Err(Error::Invalid);
            }
            if !kept.contains(app) {
                kept.push(app.clone());
            }
        }
        if apps.len() > APPS_MAX {
            return Err(Error::Invalid);
        }
        self.with(|book| {
            let phone = self.at(book, id)?;
            phone.apps = kept;
            Ok(self.named(phone.clone()))
        })
    }
    /// Stop (`lending` false) and Resume, by a team member. Stop starts a new generation, so what ran
    /// before it is fenced off; Resume only lends again.
    pub fn set_lending(&self, _who: &Principal, id: &str, lending: bool) -> Result<Phone> {
        self.with(|book| {
            let phone = self.at(book, id)?;
            if !lending {
                phone.generation += 1;
                self.frames.forget(id);
            }
            phone.lending = lending;
            Ok(self.named(phone.clone()))
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Book {
    phones: Vec<Phone>,
}
fn read(store: &SliceStore) -> Result<Book> {
    Ok(store
        .read_json::<Book>(PATH)
        .map_err(|_| Error::Unavailable)?
        .unwrap_or_default())
}
fn random_id() -> String {
    let mut bytes = [0_u8; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The phone `adb` lists as connected under this id of the client, as the registry will keep it: its serial and its
/// physical key, read from the phone itself.
pub(super) async fn found(
    adb: &Adb,
    salt: &[u8; 32],
    keys: &dyn Keys,
    device: &str,
) -> Result<Found> {
    let current = adb
        .list(salt)
        .await?
        .into_iter()
        .find(|d| d.id == device && d.status == "device")
        .ok_or(Error::Changed)?;
    let binding = adb.bind_device(current).await?;
    let (maker, serial) = (&binding.identity.maker, &binding.identity.serial);
    let hardware_key = keys.key_async(maker, serial).await?;
    Ok(Found {
        machine: None,
        serial: binding.device.serial.clone(),
        hardware_key,
    })
}

/// How adb of this computer names the phones, by their key: in memory, none of it stored. A phone is named so when a
/// person adds it (the only time a phone is asked who it is); a process that has just started knows no names, and a
/// phone is away until it is added again.
#[derive(Default)]
pub(super) struct Names(Mutex<Seen>);
#[derive(Default)]
struct Seen {
    serials: HashMap<String, String>,
}
impl Names {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// How adb names the phone with this key; empty when it was not seen.
    pub fn serial(&self, key: &str) -> String {
        self.seen().serials.get(key).cloned().unwrap_or_default()
    }
    /// Nothing is known of how adb names any phone: the keys are other now.
    pub fn forget_all(&self) {
        self.seen().serials.clear();
    }
    /// Whether adb names some phone of this process so.
    pub fn knows(&self, serial: &str) -> bool {
        self.seen().serials.values().any(|v| v == serial)
    }
    /// The phone with this key is named so now; no other key keeps that name.
    pub fn note(&self, key: &str, serial: &str) {
        let mut seen = self.seen();
        seen.serials.retain(|k, v| k == key || v != serial);
        seen.serials.insert(key.to_owned(), serial.to_owned());
    }
}
