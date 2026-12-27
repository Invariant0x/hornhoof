//! What the crew asks of the shipyard (see `contract/operations.json`): what can be built now, and an order by the
//! same record, price and rules as the captain's.

#[path = "dock.rs"]
mod dock;

use super::api::{Joint, Order, RECORD, RULES, Ship, cost};
use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};
use std::cell::Cell;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "offers" => {
            let records = documents::read_records(&[RECORD]).ok_or(OperationError::Internal)?;
            let stored = records.values.get(RECORD).unwrap_or(&Value::Null);
            offers(stored, records.credits).map_err(|_| OperationError::Internal)
        }
        "build" => {
            let id = input["compartment"]
                .as_u64()
                .and_then(|id| u8::try_from(id).ok())
                .ok_or(OperationError::Invalid("compartment"))?;
            let joint = match &input["joint"] {
                Value::Null => None,
                other => Some(other.as_str().ok_or(OperationError::Invalid("joint"))?),
            };
            let refusal = Cell::new(None);
            let written = documents::commit_as(RECORD, who, |old| {
                order(old, id, joint)
                    .map_err(|why| refusal.set(Some(why)))
                    .ok()
            });
            let refused = |message: &str| json!({ "outcome": "refused", "message": message });
            Ok(match (written, refusal.get()) {
                (_, Some(why)) => refused(why),
                (Err((_, message)), None) => refused(&message),
                (Ok(_), None) => {
                    json!({ "outcome": "written", "compartment": id, "seconds": RULES.duration / 1000 })
                }
            })
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// The compartments that could be ordered now: a free place for them and materials enough.
fn offers(stored: &Value, materials: u32) -> Result<Value, &'static str> {
    let ship = Ship::stored(stored)?;
    let mut offers = vec![];
    let building = ship.job.as_ref().map(|job| {
        let left = (job.duration as f64 - job.elapsed).max(0.0) / 1000.0;
        json!({ "compartment": job.id, "seconds": left.ceil() as u64 })
    });
    if building.is_none() {
        let hull = dock::Hull::of(&ship.joints)?;
        for id in dock::order() {
            let price = cost(id)?;
            if hull.has(id) || price > materials {
                continue;
            }
            let joints: Vec<Value> = hull
                .fits(id)
                .iter()
                .map(|fit| json!({ "joint": fit.joint.parent, "beside": fit.beside }))
                .collect();
            if !joints.is_empty() {
                offers.push(json!({ "compartment": id, "price": price, "joints": joints }));
            }
        }
    }
    Ok(json!({ "materials": materials, "building": building, "offers": offers }))
}

/// The record with a new order for this compartment, at the named place or the first that fits.
fn order(old: &Value, id: u8, parent: Option<&str>) -> Result<Value, &'static str> {
    let mut ship = Ship::stored(old)?;
    if ship.job.is_some() {
        return Err("A compartment is already being built.");
    }
    if cost(id).is_err() {
        return Err("There is no such compartment.");
    }
    let hull = dock::Hull::of(&ship.joints)?;
    if hull.has(id) {
        return Err("That compartment is already aboard.");
    }
    let joint: Joint = hull
        .fits(id)
        .into_iter()
        .map(|fit| fit.joint)
        .find(|joint| parent.is_none_or(|p| p == joint.parent))
        .ok_or("That compartment does not fit there.")?;
    ship.job = Some(Order {
        id,
        elapsed: 0.0,
        duration: RULES.duration,
        joint,
        _started_at: None,
    });
    serde_json::to_value(ship).map_err(|_| "The order could not be written.")
}

#[cfg(test)]
#[path = "../tests/operations_tests.rs"]
mod tests;
