//! What the machines of the project tell this slice and take from it, answered at once (`fleet_state`, `project_key`,
//! the orders, as a turn is told of), and what the worker of the line settles after a snapshot: where the phones are now,
//! who held what, who is next. A plain look at the phones never writes.
use super::{
    adb::Adb,
    fleet::Sight,
    machines::{Joined, Linked},
    orders,
    queue::Queue,
    session::Bridge,
    turns::Turns,
};
use app_platform::operations::OperationError;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

impl Bridge {
    /// A bridge of the server, joined to the machines: what the queue is told of a machine is read from the same
    /// snapshot as their reports.
    pub fn joined(adb: Adb) -> Self {
        let (mut bridge, turns) = (Self::new(adb), Arc::new(Turns::default()));
        let linked = Linked::default();
        bridge.queue = Queue::local_over(Arc::new(Joined::new(turns.clone(), linked.clone())));
        bridge.turns = Some(turns);
        bridge.registry = bridge.queue.registry.clone();
        bridge.join(linked);
        bridge
    }
    /// This bridge is joined to the machines through `linked`: what they tell it, and the orders they take from it.
    pub fn join(&mut self, linked: Linked) {
        self.fleet = Arc::new(linked.clone());
        self.linked = Some(linked);
        self.connect();
    }
    /// The machines this person owns, as the last snapshot says; none when the machines are not joined.
    #[cfg(test)]
    pub fn owned_by(&self, person: &str) -> Vec<String> {
        self.linked
            .as_ref()
            .map_or_else(Vec::new, |l| l.owned_by(person))
    }
}

/// An operation that is answered at once, on the caller's thread, past the line: memory only.
pub(super) fn at_once(bridge: &Bridge, op: &str, input: Value) -> Result<Value, OperationError> {
    if op == "project_key" {
        return project_key(bridge, input);
    }
    if op == "take_order" || op == "finish_order" {
        return orders::told(bridge, op, input);
    }
    if op == "fleet_state" {
        let linked = bridge.linked.as_ref().ok_or(OperationError::Internal)?;
        return linked.told(input);
    }
    let turns = bridge.turns.as_ref().ok_or(OperationError::Internal)?;
    turns.told(op, input)
}

/// `project_key {key: string|null}`: the key of the project the keys of phones are made with, as machines keeps it
/// (base64url, 32 bytes). Another key, or none, makes what was known of which phone of adb is which wrong: forgotten.
fn project_key(bridge: &Bridge, input: Value) -> Result<Value, OperationError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Told {
        // Named or refused: `null` is said, never left out.
        #[serde(deserialize_with = "Option::deserialize")]
        key: Option<String>,
    }
    // No error says what was given: the key is never in a message.
    let bad = || OperationError::Invalid("the key of the project");
    let Told { key } = serde_json::from_value(input).map_err(|_| bad())?;
    let key = match key {
        Some(text) => {
            let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| bad())?;
            Some(<[u8; 32]>::try_from(bytes).map_err(|_| bad())?)
        }
        None => None,
    };
    if bridge.keys.give(key) {
        bridge.registry.names.forget_all();
    }
    Ok(json!({}))
}

/// `fleet_moved`, the job the worker is given after a snapshot: the phones that moved are followed and settled. It
/// writes, so it is not done on the caller's thread.
pub(super) fn moved(bridge: &Bridge) -> Value {
    let work = bridge.queue.work();
    follow(bridge, &Sight::new(&*bridge.fleet, &*work));
    json!({})
}

/// A phone that exactly one machine reports, and not the one it is recorded on, is plugged in there now: the record
/// follows it (the same phone, its machine is a current attribute) and what ran under the old machine is fenced off.
/// Two machines reporting it are not followed, they are a conflict.
fn follow(bridge: &Bridge, sight: &Sight) {
    let Ok(phones) = bridge.registry.list() else {
        return;
    };
    for phone in phones.iter().filter(|p| p.machine.is_some()) {
        let at = sight.reporting(&phone.hardware_key);
        if let [(machine, _)] = at.as_slice()
            && phone.machine.as_deref() != Some(machine.as_str())
            && bridge.registry.attach(&phone.id, machine).is_ok()
        {
            // Moved: what was given out under the old machine is over at once, and the next in line has the phone.
            let _ = bridge.queue.refresh(&phone.id);
        }
    }
}
