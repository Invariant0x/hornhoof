//! The picture of a phone's screen that an agent took, kept for the next turn of the same agent and task (F70-AGENT-PATH,
//! P3): in memory only, one for an agent and task, the newest, and given once. It is nowhere else: not in the book of the
//! agent's requests, not in what it is told, not in a log, not on disk. The registry ends it where a phone is stopped,
//! moved or added again, and whoever takes it checks the rest.
use super::{
    agent::{Who, gate},
    session::Bridge,
};
use app_platform::documents::CrewSnapshot;
use std::sync::Mutex;

/// How long a picture may wait for the next turn, in milliseconds.
const FRESH_MS: u64 = 2 * 60 * 1000;
/// How many pictures are kept at most: the oldest are forgotten.
const SLOTS_MAX: usize = 64;

/// A picture and what it was taken under.
pub(super) struct Slot {
    pub agent: String,
    pub task: String,
    pub phone: String,
    pub key: String,
    pub png: Vec<u8>,
    /// When it was taken (the clock of the queue) and the pause counter then.
    pub at: u64,
    pub pause: u64,
}
#[derive(Default)]
pub(super) struct Frames {
    slots: Mutex<Vec<Slot>>,
}
impl Frames {
    fn slots(&self) -> std::sync::MutexGuard<'_, Vec<Slot>> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Keeps the picture in the place of the one the agent has for the task.
    pub fn put(&self, slot: Slot) {
        let mut slots = self.slots();
        slots.retain(|s| !(s.agent == slot.agent && s.task == slot.task));
        slots.push(slot);
        if slots.len() > SLOTS_MAX {
            slots.remove(0);
        }
    }
    /// The picture of the agent for the task, which is gone from here once it is taken.
    pub fn take(&self, agent: &str, task: &str) -> Option<Slot> {
        let mut slots = self.slots();
        let at = slots
            .iter()
            .position(|s| s.agent == agent && s.task == task)?;
        Some(slots.remove(at))
    }
    /// The pictures of this phone end: it was stopped, it moved, or it was added again.
    pub fn forget(&self, phone: &str) {
        self.slots().retain(|s| s.phone != phone);
    }
}

/// The picture of the screen the agent took in an earlier turn, once, to the next turn of the same agent and task: `None`
/// when there is none or any check fails (which one is not told). The picture is taken out first, so that it is gone
/// whatever the answer; then the checks of a request (pause, the crew, the turn and its task), the phone (still of this
/// project, lent, the same one; a move to another machine has already ended it), the pause counter and how long it has
/// waited.
pub(super) async fn take(
    bridge: &Bridge,
    crew: Option<&CrewSnapshot>,
    who: &Who,
) -> Option<Vec<u8>> {
    let registry = &bridge.queue.registry;
    let slot = registry.frames.take(&who.agent, &who.task)?;
    gate(bridge, crew, who).ok()?;
    let phone = registry.get(&slot.phone).ok()?;
    let same = phone.hardware_key == slot.key && phone.lending;
    let fresh = bridge.queue.now().saturating_sub(slot.at) <= FRESH_MS;
    (same && fresh && slot.pause == bridge.pause.epoch()).then_some(slot.png)
}
