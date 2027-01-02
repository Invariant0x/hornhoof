//! The phones of the project (V1 store.ts and binding.ts): who put a phone in, which physical phone it
//! is, whether it is lent. One installation is one project, so the records are kept in this slice's own
//! store; each record still names its project, and a record of another project is never served.
//! The serial adb calls the phone by, and its address, stay here on the server.
use super::{
    Error, Result,
    adb::{Device, Identity},
    session::Bridge,
};
use app_core::access::Principal;
use app_platform::storage::{SliceStore, StoreError};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard},
};

pub(super) const SLICE_ID: &str = "shared/phones";
pub(super) const PATH: &str = "state/phones.json";
/// The project of this installation: it serves exactly one.
pub(super) const LOCAL: &str = "local";
/// What a phone with wireless debugging announces on the network: that it can be connected, or that it shows a code.
pub(super) const CONNECT_SERVICE: &str = "_adb-tls-connect._tcp";
pub(super) const PAIRING_SERVICE: &str = "_adb-tls-pairing._tcp";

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
    /// The keyed mark of its hardware serial, which is in the name it announces over Wi-Fi: how a phone that is off
    /// line is known among those announced. Missing until the phone was seen connected once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_mark: Option<String>,
    /// The address it was last connected at over Wi-Fi, without the port: the port changes, and the phone is asked
    /// for it there (`nearby::back`). It goes to nobody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<IpAddr>,
    pub name: String,
    pub lending: bool,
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

/// Whether an agent holds the phone, as the registry asks it.
pub(super) trait Holds: Send + Sync {
    fn held(&self, phone: &str) -> bool;
}
#[derive(Clone)]
pub(super) struct Registry {
    project: String,
    open: Open,
    pub holds: Arc<dyn Holds>,
    /// What this process has seen of how adb names the phones; one for the whole process.
    pub names: Arc<Names>,
    lock: Arc<Mutex<()>>,
}

impl Registry {
    pub fn new(project: &str, open: Open, holds: Arc<dyn Holds>) -> Self {
        Self {
            project: project.to_owned(),
            open,
            holds,
            names: Arc::default(),
            lock: Arc::default(),
        }
    }
    /// The record of this phone: by its key, else the one that adb now names by the same serial on the same machine.
    fn index_of(&self, book: &Book, found: &Found) -> Option<usize> {
        let mine = |p: &Phone| p.project == self.project;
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
            .find(|p| p.id == id)
            .ok_or(Error::Unknown)?;
        if phone.project != self.project {
            return Err(Error::NotAllowed);
        }
        Ok(phone)
    }
    /// The person puts the phone adb lists into the project. One physical phone is one record: the same phone again
    /// is that record, on another cable it moves there unless a session holds it.
    pub fn register(&self, who: &Principal, found: Found, name: &str) -> Result<Phone> {
        let ip = found.serial.parse::<SocketAddr>().ok().map(|at| at.ip());
        self.with(|book| {
            let name = name_in(book, &self.project, name, None)?;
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
                    serial_mark: None,
                    ip,
                    name,
                    lending: true,
                };
                book.phones.push(phone.clone());
                return Ok(phone);
            };
            let phone = &mut book.phones[index];
            if phone.hardware_key != found.hardware_key {
                return Err(Error::PhoneBusy);
            }
            phone.ip = ip.or(phone.ip);
            // Added again by its owner: the same record. A process that has just started has no name for it yet, and
            // it gets the one adb lists it by now; the name of the phone stays.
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
            Ok(self.named(phone.clone()))
        })
    }
    /// The phone is plugged into this machine now (`None`: this computer): the machine of the record changes, the
    /// record stays the same.
    pub fn attach(&self, id: &str, machine: Option<&str>) -> Result<Phone> {
        self.with(|book| {
            let phone = self.at(book, id)?;
            phone.machine = machine.map(str::to_owned);
            Ok(self.named(phone.clone()))
        })
    }
    /// Keeps the mark of the serial of a phone, once it is known.
    pub fn mark(&self, id: &str, serial_mark: String) -> Result<()> {
        self.with(|book| {
            self.at(book, id)?.serial_mark = Some(serial_mark);
            Ok(())
        })
    }
    /// The phones of this project.
    pub fn list(&self) -> Result<Vec<Phone>> {
        let store = (self.open)().map_err(|_| Error::Unavailable)?;
        Ok(read(&store)?
            .phones
            .into_iter()
            .filter(|p| p.project == self.project)
            .map(|p| self.named(p))
            .collect())
    }
    /// One phone of this project: another project's is refused, an unknown one is not found.
    pub fn get(&self, id: &str) -> Result<Phone> {
        let store = (self.open)().map_err(|_| Error::Unavailable)?;
        self.at(&mut read(&store)?, id)
            .map(|p| self.named(p.clone()))
    }
    pub fn rename(&self, id: &str, name: &str) -> Result<Phone> {
        self.with(|book| {
            let name = name_in(book, &self.project, name, Some(id))?;
            let phone = self.at(book, id)?;
            phone.name = name;
            Ok(self.named(phone.clone()))
        })
    }
    /// The record goes; the same phone can be added again.
    pub fn remove(&self, id: &str) -> Result<()> {
        self.with(|book| {
            self.at(book, id)?;
            book.phones.retain(|p| p.id != id);
            Ok(())
        })
    }
    /// Stop (`lending` false) and Resume, by a team member.
    pub fn set_lending(&self, id: &str, lending: bool) -> Result<Phone> {
        self.with(|book| {
            let phone = self.at(book, id)?;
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
    app_platform::ports::linking::hex(&bytes)
}

/// The connected device as the registry will keep it, along with what the phone says of itself.
pub(super) async fn identify(bridge: &Bridge, device: &Device) -> Result<(Found, Identity)> {
    let who = bridge.adb.identity(device.transport).await?;
    let hardware_key = bridge.keys.key(&who.maker, &who.serial)?;
    let found = Found {
        machine: None,
        serial: device.serial.clone(),
        hardware_key,
    };
    Ok((found, who))
}

/// The phone `adb` lists as connected under this id of the client, as the registry will keep it: its serial and its
/// physical key, read from the phone itself.
pub(super) async fn found(bridge: &Bridge, device: &str) -> Result<Found> {
    let current = bridge
        .adb
        .list(&bridge.salt)
        .await?
        .into_iter()
        .find(|d| d.id == device && d.status == "device")
        .ok_or(Error::Changed)?;
    Ok(identify(bridge, &current).await?.0)
}

/// The name a phone gets for what was asked: 1 to 100 characters, with the first free number after it when another
/// phone of the project (`own` is the one being named) is called so already.
fn name_in(book: &Book, project: &str, asked: &str, own: Option<&str>) -> Result<String> {
    let name = asked.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(Error::Invalid);
    }
    let taken = |n: &str| {
        let mut others = book
            .phones
            .iter()
            .filter(|p| p.project == project && Some(p.id.as_str()) != own);
        others.any(|p| p.name == n)
    };
    let mut free = name.to_owned();
    for number in 2.. {
        if !taken(&free) {
            break;
        }
        free = format!("{name} \u{b7} {number}");
    }
    Ok(free)
}

/// How adb of this computer names the phones, by their key: in memory, none of it stored. A phone is named so when a
/// person adds it (the only time a phone is asked who it is); a process that has just started knows no names, and a
/// phone is away until it is added again.
#[derive(Default)]
pub(super) struct Names(Mutex<Seen>);
#[derive(Default)]
struct Seen {
    serials: HashMap<String, String>,
    /// Serials of adb that were already asked who they are, and the key each answered with.
    asked: HashMap<String, String>,
    /// The name each of those phones calls itself.
    own: HashMap<String, String>,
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
        let mut seen = self.seen();
        seen.serials.clear();
        seen.asked.clear();
        seen.own.clear();
    }
    /// The key of the phone adb names so, when it was asked.
    pub fn asked(&self, serial: &str) -> Option<String> {
        let key = self.seen().asked.get(serial).cloned();
        key.filter(|key| !key.is_empty())
    }
    pub fn was_asked(&self, serial: &str) -> bool {
        self.seen().asked.contains_key(serial)
    }
    pub fn ask(&self, serial: &str, key: &str, name: Option<String>) {
        let mut seen = self.seen();
        seen.asked.insert(serial.to_owned(), key.to_owned());
        match name {
            Some(name) => seen.own.insert(serial.to_owned(), name),
            None => seen.own.remove(serial),
        };
    }
    /// The name the phone adb names so calls itself.
    pub fn own_name(&self, serial: &str) -> Option<String> {
        self.seen().own.get(serial).cloned()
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
