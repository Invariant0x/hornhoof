//! The screen a person controls, as the queue of agents asks about it: is this phone, by the serial adb calls it, held
//! on a person's screen now? The queue holds no copy of the bridge's lease; it holds this one question. The bridge
//! makes the answer, so nothing refers back: Bridge -> Queue -> Watch -> Screens <- Screen, and the Screen reads only
//! the slot of the bridge's screen (an Arc of its own) and the pause, never the Bridge or the Queue.
use super::{
    registry::Phone,
    session::{Lease, PauseGate, Slot},
};
use std::sync::{Arc, Mutex};

pub(super) trait Screens: Send + Sync {
    /// A person's live screen is on the phone of this computer that adb calls `serial`.
    fn held(&self, serial: &str) -> bool;
}
pub(super) struct Screen {
    slot: Slot,
    pause: PauseGate,
}
impl Screen {
    pub fn new(slot: Slot, pause: PauseGate) -> Self {
        Self { slot, pause }
    }
}
impl Screens for Screen {
    fn held(&self, serial: &str) -> bool {
        let slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let live = |lease: &Arc<Lease>| lease.is_held(&self.pause) && lease.on(serial);
        slot.as_ref().is_some_and(live)
    }
}

/// The question, once the bridge has told the queue how to ask it.
#[derive(Default)]
pub(super) struct Watch(Mutex<Option<Arc<dyn Screens>>>);
impl Watch {
    pub fn set(&self, screens: Arc<dyn Screens>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(screens);
    }
    /// A person's screen holds the phone: it is on this computer and its serial is on that screen.
    pub fn holds(&self, phone: &Phone) -> bool {
        let asked = self.0.lock().unwrap_or_else(|e| e.into_inner());
        phone.machine.is_none() && asked.as_ref().is_some_and(|s| s.held(&phone.serial))
    }
}
