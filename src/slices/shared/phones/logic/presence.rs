//! Whether a phone is there (V1 presence.ts). ready: its computer is online and adb of that computer lists it ready.
//! not_connected: adb answered and does not list it ready; the problem says why (adb server not answering, unauthorized,
//! offline, not listed). computer_offline: the machine of a phone plugged into another computer is not online. A phone of
//! another machine is there by what its machine reports of its key (F69); two machines that report it are a conflict.
//!
//! The lending asks about a phone through `Ask`, and the bridge answers from the last list of adb it took (every look at
//! the phones of the panel takes one) and from the reports of the machines; nothing in the lending reaches adb.
use super::{
    adb::Device,
    fleet::{Fleet, Sight, Standing},
    lending::{Machine, Work},
    registry::Phone,
    session::Bridge,
};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Problem {
    AdbDown,
    Unauthorized,
    Offline,
    NotListed,
    /// adb lists a phone this process has no name for, and this phone has none: it was not added since the start.
    Unrecognized,
    /// Two machines of the project report the same phone at once.
    Conflict,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Connection {
    Ready,
    NotConnected,
    ComputerOffline,
    Conflict,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Link {
    pub connection: Connection,
    pub problem: Option<Problem>,
}
impl Link {
    const READY: Self = Self {
        connection: Connection::Ready,
        problem: None,
    };
}
impl Connection {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::NotConnected => "not_connected",
            Self::ComputerOffline => "computer_offline",
            Self::Conflict => "conflict",
        }
    }
}
impl Problem {
    pub const ALL: [Self; 6] = [
        Self::AdbDown,
        Self::Unauthorized,
        Self::Offline,
        Self::NotListed,
        Self::Unrecognized,
        Self::Conflict,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::AdbDown => "adb_down",
            Self::Unauthorized => "unauthorized",
            Self::Offline => "offline",
            Self::NotListed => "not_listed",
            Self::Unrecognized => "unrecognized",
            Self::Conflict => "conflict",
        }
    }
    /// What an agent is refused with (V1 store.ts NOT_THERE).
    pub fn code(self) -> &'static str {
        match self {
            Self::AdbDown => "phone_adb_down",
            Self::Unauthorized => "phone_unauthorized",
            Self::Offline => "phone_adb_offline",
            Self::NotListed => "phone_not_connected",
            Self::Unrecognized => "phone_unrecognized",
            Self::Conflict => "phone_conflict",
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::AdbDown => {
                "The phone's computer does not answer on its adb server right now. It looks for it again by itself, and the phone comes back once it answers. Try again in a moment."
            }
            Self::Unauthorized => {
                "The phone asks its owner to allow USB debugging. The owner needs to unlock the phone and tap Allow on its screen; it comes back by itself after that."
            }
            Self::Offline => {
                "The computer lists the phone but it does not answer, and trying to reconnect it did not help. The owner needs to plug it in again and unlock it."
            }
            Self::NotListed => {
                "The phone is not connected to its computer: adb there does not list it. Plug it in by USB, or turn on Wireless debugging on it and add it again with its address."
            }
            Self::Unrecognized => {
                "The computer lists a phone that it cannot tell from the others since it was restarted. Add the phone again (its owner does that), and it is this one again."
            }
            Self::Conflict => {
                "Two computers of the project report this phone at once, so it takes no orders until only one of them does."
            }
        }
    }
}

/// What adb of this computer says now: its devices, or that its server did not answer.
#[derive(Clone)]
pub(super) struct Listing {
    pub devices: Vec<Device>,
    pub down: bool,
    /// A device is listed ready that no phone of this process is known by: nobody added it since the start.
    pub unnamed: bool,
}

/// How a phone of this computer is there, by what adb of this computer lists.
pub(super) fn link(phone: &Phone, listing: &Listing) -> Link {
    let problem = if listing.down {
        Problem::AdbDown
    } else {
        let listed = listing.devices.iter().find(|d| d.serial == phone.serial);
        match listed.map(|d| d.status) {
            Some("device") => return Link::READY,
            Some("unauthorized") => Problem::Unauthorized,
            Some("offline") => Problem::Offline,
            None if phone.serial.is_empty() && listing.unnamed => Problem::Unrecognized,
            _ => Problem::NotListed,
        }
    };
    Link {
        connection: Connection::NotConnected,
        problem: Some(problem),
    }
}

/// How a phone of another machine is there: its machine must be online, and exactly one machine must report its key (two
/// are a conflict that takes no orders; none is a phone adb of its machine does not list).
pub(super) fn remote(phone: &Phone, sight: &Sight) -> Link {
    let Some(machine) = phone.machine.as_deref() else {
        return Link::READY;
    };
    let away = Link {
        connection: Connection::ComputerOffline,
        problem: None,
    };
    let trouble = |connection, problem| Link {
        connection,
        problem: Some(problem),
    };
    if sight.state(machine) != Machine::Online {
        return away;
    }
    match sight.reporting(&phone.hardware_key).as_slice() {
        [] => trouble(Connection::NotConnected, Problem::NotListed),
        [(_, reported)] => match reported.standing {
            Standing::Device => Link::READY,
            Standing::Unauthorized => trouble(Connection::NotConnected, Problem::Unauthorized),
            Standing::Offline | Standing::Unpaired => {
                trouble(Connection::NotConnected, Problem::Offline)
            }
        },
        _ => trouble(Connection::Conflict, Problem::Conflict),
    }
}

/// The model of the phone and how it is plugged in ("usb" or "wifi"), as its adb or its machine tells.
pub(super) fn kind(
    phone: &Phone,
    listing: &Listing,
    sight: &Sight,
) -> (Option<String>, Option<&'static str>) {
    if phone.machine.is_some() {
        let first = sight.reporting(&phone.hardware_key).into_iter().next();
        return first.map_or((None, None), |(_, r)| (r.model, Some(r.transport.name())));
    }
    let listed = listing.devices.iter().find(|d| d.serial == phone.serial);
    listed.map_or((None, None), |d| {
        (
            d.model.clone(),
            Some(if d.wireless { "wifi" } else { "usb" }),
        )
    })
}

/// How the lending asks whether a phone is there, once the bridge has said how to answer it; before that nothing says a
/// phone is away.
#[derive(Default)]
pub(super) struct Ask(Mutex<Option<Latest>>);
impl Ask {
    pub fn set(&self, links: Latest) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(links);
    }
    pub fn link(&self, phone: &Phone) -> Link {
        let asked = self.0.lock().unwrap_or_else(|e| e.into_inner());
        asked
            .as_ref()
            .map_or(Link::READY, |links| links.link(phone))
    }
}

/// The last list of adb the bridge took, shared with whoever answers for it; nothing before the first look.
pub(super) type Seen = Arc<Mutex<Option<Listing>>>;
/// A phone of another machine is answered by the reports of the machines and what the owner of the work says of its
/// machine.
pub(super) struct Latest {
    pub seen: Seen,
    pub fleet: Arc<dyn Fleet>,
    pub work: Arc<dyn Work>,
}
impl Latest {
    /// The answers of this bridge: what its adb last listed, the machines it hears from and the owner of the work.
    pub fn of(bridge: &Bridge) -> Self {
        Self {
            seen: bridge.seen.clone(),
            fleet: bridge.fleet.clone(),
            work: bridge.lending.work(),
        }
    }
    fn link(&self, phone: &Phone) -> Link {
        if phone.machine.is_some() {
            return remote(phone, &Sight::new(&*self.fleet, &*self.work));
        }
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.as_ref()
            .map_or(Link::READY, |listing| link(phone, listing))
    }
}

impl Bridge {
    /// How the phone is there, by what adb lists and, for a phone of another machine, by that machine.
    pub(super) fn link(&self, phone: &Phone, listing: &Listing, sight: &Sight) -> Link {
        if phone.machine.is_some() {
            return remote(phone, sight);
        }
        link(phone, listing)
    }
}
