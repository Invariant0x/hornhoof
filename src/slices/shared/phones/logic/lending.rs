//! Who holds a phone, in memory. The holder is the agent, whichever of its lines asks, for as long as it needs: the
//! phone is free again when the agent releases it, when a person stops lending it, or when the agent is removed from
//! the crew. Nothing runs out by time and nobody waits in line; a restart of the server frees every phone. A person
//! may open the screen of a held phone and press on it: that refuses nobody.
use super::{
    Error, Result,
    presence::{Ask, Links},
    registry::{Holds, LOCAL, Open, Phone, Registry, SLICE_ID},
};
use app_platform::storage::Store;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

/// A machine of the project that a phone is plugged into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Machine {
    Online,
    /// It does not answer now; it may come back.
    Offline,
    /// It was removed from the project; it does not come back.
    Revoked,
}
/// What is known of the machines. The computer this installation runs on is never asked about.
pub(super) trait Work: Send + Sync {
    fn machine(&self, machine: &str) -> Machine;
}
/// The machines are not joined: none answers.
struct Nothing;
impl Work for Nothing {
    fn machine(&self, _: &str) -> Machine {
        Machine::Offline
    }
}

/// The agent that holds each phone. It never calls out while it is locked, so the registry may ask it at any time.
#[derive(Default)]
pub(super) struct Book(Mutex<HashMap<String, String>>);
impl Book {
    fn map(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Who holds the phone; an agent removed from the crew holds nothing.
    fn holder(&self, phone: &str) -> Option<String> {
        let mut map = self.map();
        if map
            .get(phone)
            .is_some_and(|agent| app_core::exclusion::is_excluded(agent))
        {
            map.remove(phone);
        }
        map.get(phone).cloned()
    }
}
impl Holds for Book {
    fn held(&self, phone: &str) -> bool {
        self.holder(phone).is_some()
    }
}

#[derive(Clone)]
pub(super) struct Lending {
    /// The registry of this project; it asks the book whether a phone is held.
    pub registry: Registry,
    book: Arc<Book>,
    work: Arc<dyn Work>,
    /// How a phone of this computer is there, as the bridge last saw it.
    links: Arc<Ask>,
}
impl Lending {
    pub fn new(project: &str, open: Open, work: Arc<dyn Work>) -> Self {
        let book = Arc::new(Book::default());
        Self {
            registry: Registry::new(project, open, book.clone()),
            book,
            work,
            links: Arc::default(),
        }
    }
    /// The lending of this installation, over its own store, with no machines joined.
    pub fn local() -> Self {
        Self::local_over(Arc::new(Nothing))
    }
    /// The same over these machines.
    pub fn local_over(work: Arc<dyn Work>) -> Self {
        let open: Open = Arc::new(|| Store::configured().for_slice(SLICE_ID));
        Self::new(LOCAL, open, work)
    }
    /// The bridge says how to ask whether a phone of this computer is there.
    pub fn watch_links(&self, links: Arc<dyn Links>) {
        self.links.set(links);
    }
    /// The phone is the agent's from now on, or why not. Taking what the agent already holds changes nothing.
    pub fn take(&self, agent: &str, phone: &str) -> Result<Phone> {
        let record = self.registry.get(phone)?;
        if !record.lending {
            return Err(Error::Stopped);
        }
        if let Some(machine) = record.machine.as_deref()
            && self.work.machine(machine) != Machine::Online
        {
            return Err(Error::Unavailable);
        }
        let link = self.links.link(&record);
        if let Some(problem) = link.problem {
            return Err(Error::NotThere(problem));
        }
        if link.connection != super::presence::Connection::Ready {
            return Err(Error::Unavailable);
        }
        // One removed from the crew is forgotten first.
        self.book.holder(phone);
        {
            let mut map = self.book.map();
            let holder = map
                .entry(phone.to_owned())
                .or_insert_with(|| agent.to_owned());
            if *holder != *agent {
                return Err(Error::PhoneBusy);
            }
        }
        // Looked at again: a person's Stop may have come between the first look and the taking.
        if !self.registry.get(phone)?.lending {
            self.release(phone, agent);
            return Err(Error::Stopped);
        }
        Ok(record)
    }
    /// The agent gives the phone back; another's stays where it is.
    pub fn release(&self, phone: &str, agent: &str) {
        let mut map = self.book.map();
        if map.get(phone).is_some_and(|holder| holder == agent) {
            map.remove(phone);
        }
    }
    /// The phone's person stopped it: nobody holds it.
    pub fn stop(&self, phone: &str) {
        self.book.map().remove(phone);
    }
    pub fn holder(&self, phone: &str) -> Option<String> {
        self.book.holder(phone)
    }
    pub fn has(&self, phone: &str, agent: &str) -> bool {
        self.holder(phone).is_some_and(|holder| holder == agent)
    }
    /// What is known of the machines.
    pub fn work(&self) -> Arc<dyn Work> {
        self.work.clone()
    }
}
