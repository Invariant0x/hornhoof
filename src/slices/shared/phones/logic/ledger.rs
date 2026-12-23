//! What is held and what waits, in memory: one place in a phone's line or one session on it. It never calls out while
//! it is locked, so the registry may ask it at any time.
use super::{
    queue::{Reason, Status},
    registry::{Holds, Phone},
    work::{Machine, Turn},
};
use rand_core::{OsRng, RngCore};
use std::sync::Mutex;

/// One place in a phone's line or one session on it. A finished one stays, so its agent can still ask what became of it.
#[derive(Clone)]
pub(super) struct Session {
    pub id: String,
    pub phone: String,
    /// How adb names the phone and where it is plugged in, as it was when the session was asked for.
    pub serial: String,
    pub machine: Option<String>,
    pub agent: String,
    pub turn: String,
    pub task: String,
    pub status: Status,
    pub generation: u64,
    pub lease_until: u64,
    pub order: u64,
    pub reason: Option<Reason>,
}
impl Session {
    pub fn live(&self) -> bool {
        matches!(self.status, Status::Queued | Status::Active)
    }
    pub fn holds(&self) -> bool {
        self.status == Status::Active
    }
    pub fn end(&mut self, status: Status, reason: Reason) {
        self.status = status;
        self.reason = Some(reason);
    }
}
#[derive(Default)]
pub(super) struct Book {
    pub list: Vec<Session>,
    pub next: u64,
}
/// What is held and what waits. It never calls out while it is locked, so the registry may ask it at any time.
#[derive(Default)]
pub(super) struct Ledger {
    book: Mutex<Book>,
}
impl Ledger {
    pub fn with<R>(&self, work: impl FnOnce(&mut Book) -> R) -> R {
        work(&mut self.book.lock().unwrap_or_else(|e| e.into_inner()))
    }
}
impl Ledger {
    /// A pause: every session and place in the line ends.
    pub fn end_all(&self, reason: Reason) {
        self.with(|b| {
            for s in b.list.iter_mut().filter(|s| s.live()) {
                let status = end_of(s);
                s.end(status, reason);
            }
        });
    }
    /// An agent's session holds the phone of this computer that adb calls `serial`.
    pub fn holding(&self, serial: &str) -> bool {
        self.with(|b| {
            b.list
                .iter()
                .any(|s| s.holds() && s.machine.is_none() && s.serial == serial)
        })
    }
    /// The session is given the phone (Active, under that generation, until the lease) or put back in line (Queued, with
    /// none: its place is its `order`, which is not touched).
    pub fn place(&self, id: &str, status: Status, generation: u64, lease_until: u64) {
        self.with(|b| {
            if let Some(s) = b.list.iter_mut().find(|s| s.id == id) {
                (s.status, s.generation, s.lease_until) = (status, generation, lease_until);
            }
        });
    }
}
impl Holds for Ledger {
    fn held(&self, phone: &str) -> bool {
        self.with(|b| b.list.iter().any(|s| s.phone == phone && s.holds()))
    }
    fn waiting(&self, phone: &str) -> usize {
        self.with(|b| {
            b.list
                .iter()
                .filter(|s| s.phone == phone && s.status == Status::Queued)
                .count()
        })
    }
}

/// A place in line is cancelled, a session that was held ends.
pub fn end_of(session: &Session) -> Status {
    if session.holds() {
        Status::Ended
    } else {
        Status::Cancelled
    }
}
pub fn rand_id() -> u128 {
    let mut bytes = [0_u8; 16];
    OsRng.fill_bytes(&mut bytes);
    u128::from_be_bytes(bytes)
}

/// A holder whose phone has a new generation: stopped when the person stopped it, otherwise lost.
fn moved(phone: &Phone) -> (Status, Reason) {
    let why = if phone.lending {
        Reason::Lost
    } else {
        Reason::Stopped
    };
    (Status::Ended, why)
}
/// What became of a session that was live: the machine of its phone, its lease or its turn.
pub fn verdict(
    session: &Session,
    phone: &Phone,
    machine: Machine,
    turn: &Turn,
    now: u64,
) -> Option<(Status, Reason)> {
    match (session.holds(), machine, turn) {
        (true, Machine::Revoked, _) => Some((Status::Ended, Reason::MachineRevoked)),
        (true, Machine::Offline, _) => Some((Status::Ended, Reason::ComputerOffline)),
        (true, _, _) if session.lease_until <= now => Some((Status::Ended, Reason::Lost)),
        // The phone has a new generation (it moved to another machine, was added again, was stopped): what was given
        // out under the old one is over at once, whoever asks next.
        (true, _, _) if session.generation != phone.generation => Some(moved(phone)),
        (false, Machine::Revoked, _) => Some((Status::Cancelled, Reason::MachineRevoked)),
        (_, _, Turn::Cancelled) => Some((end_of(session), Reason::Cancelled)),
        (_, _, Turn::Over) => Some((end_of(session), Reason::Lost)),
        _ => None,
    }
}
