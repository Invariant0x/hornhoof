//! What the machines of the project tell this slice and take from it, answered at once (`fleet_state`, `project_key`,
//! the orders, as a turn is told of), and what the worker of the line settles after a snapshot: where the phones are now. A plain look at the phones never writes.
use super::{
    adb::Adb, fleet::Sight, lending::Lending, lines, machines::Linked, orders, session::Bridge,
};
use app_platform::operations::OperationError;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

impl Bridge {
    /// A bridge of the server, joined to the machines: how a machine is, is read from the same snapshot as its
    /// reports.
    pub fn joined(adb: Adb) -> Self {
        let mut bridge = Self::new(adb);
        let linked = Linked::default();
        bridge.lending = Lending::local_over(Arc::new(linked.clone()));
        bridge.registry = bridge.lending.registry.clone();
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
    if op == "line" || op == "line_end" {
        return lines::told(bridge, op, input);
    }
    Err(OperationError::UnknownOperation)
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
    let work = bridge.lending.work();
    follow(bridge, &Sight::new(&*bridge.fleet, &*work));
    json!({})
}

/// A phone that exactly one machine reports, and not the one it is recorded on, is plugged in there now: the record
/// follows it (the same phone, its machine is a current attribute).
/// Two machines reporting it are not followed, they are a conflict.
fn follow(bridge: &Bridge, sight: &Sight) {
    let Ok(phones) = bridge.registry.list() else {
        return;
    };
    for phone in phones.iter().filter(|p| p.machine.is_some()) {
        let at = sight.reporting(&phone.hardware_key);
        if let [(_, reported)] = at.as_slice()
            && let Some(mark) = &reported.serial_mark
            && phone.serial_mark.as_ref() != Some(mark)
        {
            let _ = bridge.registry.mark(&phone.id, mark.clone());
        }
        if let [(machine, _)] = at.as_slice()
            && phone.machine.as_deref() != Some(machine.as_str())
        {
            // A record that cannot be written now is followed after the next report.
            let _ = bridge.registry.attach(&phone.id, Some(machine));
        }
    }
}
