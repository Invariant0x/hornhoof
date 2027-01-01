//! What the crew asks of the shipyard (see `contract/operations.json`): what can be built now, and an order by the
//! same record, price and rules as the captain's.

#[path = "dock.rs"]
mod dock;

use super::api::{Item, Joint, Order, RECORD, RULES, SOCKET, Ship, cost, mounted};
use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};
use std::cell::Cell;

/// Check every fitted joint including the one being built. Project only the finished ones below.
pub(super) fn verify_spine(ship: &Ship) -> Result<(), &'static str> {
    let pending = ship.job.iter().map(|job| &job.joint);
    let deck = dock::Deck::of(ship.joints.iter().chain(pending))?;
    ship.check_items(|id| deck.floor(id))
}

pub(super) fn placeable(ship: &Ship, joint: &Joint) -> Result<(), &'static str> {
    let mut next = ship.joints.clone();
    next.push(joint.clone());
    dock::installed(&next).map(|_| ())
}

fn installed_plan(ship: &Ship, mounted: bool) -> Result<Value, &'static str> {
    if ship.spine(mounted) {
        return Ok(dock::Deck::of(&ship.joints)?.installed(&ship.items));
    }
    dock::installed(&ship.joints)
}

enum Sites<'a> {
    Classic(&'a Ship, dock::Hull),
    Fitted(dock::Deck<'a>),
}

impl<'a> Sites<'a> {
    fn of(ship: &'a Ship, mounted: bool) -> Result<Self, &'static str> {
        if ship.spine(mounted) {
            Ok(Self::Fitted(dock::Deck::of(&ship.joints)?))
        } else {
            Ok(Self::Classic(ship, dock::Hull::of(&ship.joints)?))
        }
    }

    fn fits(&self, id: u8) -> Vec<dock::Fit> {
        match self {
            Self::Classic(ship, hull) => hull
                .fits(id)
                .into_iter()
                .filter(|fit| placeable(ship, &fit.joint).is_ok())
                .collect(),
            Self::Fitted(deck) => deck.fits(id),
        }
    }
}

fn item_offers(ship: &Ship, materials: u32) -> Result<Value, &'static str> {
    let rooms = if ship.spine(false) {
        dock::Deck::of(&ship.joints)?.rooms().collect()
    } else {
        Vec::new()
    };
    Ok(ship.stock(materials, rooms))
}

fn read(op: &str) -> Result<Value, OperationError> {
    let records = documents::read_records(&[RECORD]).ok_or(OperationError::Internal)?;
    let stored = records.values.get(RECORD).unwrap_or(&Value::Null);
    if op == "offers" {
        return offers(stored, records.credits, mounted()).map_err(|_| OperationError::Internal);
    }
    let ship = Ship::stored(stored).map_err(|_| OperationError::Invalid("ship"))?;
    ship.validate()
        .map_err(|_| OperationError::Invalid("ship"))?;
    let result = if op == "item_offers" {
        item_offers(&ship, records.credits)
    } else {
        installed_plan(&ship, mounted())
    };
    result.map_err(|_| OperationError::Invalid("joints"))
}

fn write(
    who: &Principal,
    edit: impl Fn(&Value) -> Result<Option<Value>, &'static str>,
    success: Value,
) -> Value {
    let epoch = app_core::pause::epoch();
    let refusal = Cell::new(None);
    let written = documents::commit_as(RECORD, who, |old| {
        if app_core::pause::paused_since(epoch) {
            refusal.set(Some("The ship was paused."));
            return None;
        }
        edit(old).unwrap_or_else(|why| {
            refusal.set(Some(why));
            None
        })
    });
    let refused = |message: &str| json!({ "outcome": "refused", "message": message });
    match (written, refusal.get()) {
        (_, Some(why)) => refused(why),
        (Err((_, message)), None) => refused(&message),
        (Ok(None), None) => json!({ "outcome": "unchanged", "id": success["id"] }),
        (Ok(Some(_)), None) => success,
    }
}

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    if !who.owner && documents::crew_actor(who).is_none() {
        return Err(OperationError::Forbidden);
    }
    match op {
        "installed_plan" | "offers" | "item_offers" => read(op),
        "place_item" => {
            let mut input = input;
            let relocate = match input.as_object_mut().and_then(|v| v.remove("relocate")) {
                Some(Value::Bool(value)) => value,
                None => false,
                _ => return Err(OperationError::Invalid("relocate")),
            };
            let item: Item =
                serde_json::from_value(input).map_err(|_| OperationError::Invalid("item"))?;
            let success = json!({ "outcome":"written", "id":item.id });
            Ok(write(
                who,
                |old| Ship::stored(old)?.with_item(&item, relocate),
                success,
            ))
        }
        "build" => {
            let id = input["compartment"]
                .as_u64()
                .and_then(|id| u8::try_from(id).ok())
                .ok_or(OperationError::Invalid("compartment"))?;
            let joint = &input["joint"];
            if !matches!(joint, Value::Null | Value::String(_) | Value::Object(_)) {
                return Err(OperationError::Invalid("joint"));
            }
            let success = json!({ "outcome": "written", "compartment": id, "seconds": RULES.duration / 1000 });
            Ok(write(
                who,
                |old| order(old, id, joint, mounted()).map(Some),
                success,
            ))
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// The compartments that could be ordered now: a free place for them and materials enough.
fn offers(stored: &Value, materials: u32, mounted: bool) -> Result<Value, &'static str> {
    let ship = Ship::stored(stored)?;
    ship.validate()?;
    let mut offers = vec![];
    let building = ship.job.as_ref().map(|job| {
        let left = (job.duration as f64 - job.elapsed).max(0.0) / 1000.0;
        json!({ "compartment": job.id, "seconds": left.ceil() as u64 })
    });
    if building.is_none() {
        let hull = Sites::of(&ship, mounted)?;
        for id in dock::order() {
            if ship.ids.contains(&id) || cost(id)? > materials {
                continue;
            }
            let fits = hull.fits(id);
            let Some(first) = fits.first() else { continue };
            let price = first.joint.price()?;
            if price > materials {
                continue;
            }
            let joints: Vec<Value> = fits
                .iter()
                .map(|fit| {
                    let joint = if fit.joint.fitted() {
                        json!(fit.joint)
                    } else {
                        json!(fit.joint.parent)
                    };
                    json!({ "joint": joint, "beside": fit.beside })
                })
                .collect();
            offers.push(json!({ "compartment": id, "price": price, "joints": joints }));
        }
    }
    let mut result = json!({ "materials": materials, "building": building, "offers": offers });
    if ship.spine(mounted) {
        result["fitting"] = dock::Deck::fitting();
    }
    Ok(result)
}

/// Only a door name or an omitted joint asks us to find a place. An exact request never moves.
fn requested(ship: &Ship, id: u8, choice: &Value, mounted: bool) -> Result<Joint, &'static str> {
    let parent = match choice {
        Value::Null => None,
        Value::String(key) => Some(key.as_str()),
        Value::Object(_) if ship.spine(mounted) => {
            let joint: Joint = serde_json::from_value(choice.clone()).map_err(|_| SOCKET)?;
            return joint.fitted().then_some(joint).ok_or(SOCKET);
        }
        _ => return Err(SOCKET),
    };
    Sites::of(ship, mounted)?
        .fits(id)
        .into_iter()
        .map(|fit| fit.joint)
        .find(|joint| parent.is_none_or(|p| p == joint.parent))
        .ok_or("That compartment does not fit there.")
}

fn order(old: &Value, id: u8, choice: &Value, mounted: bool) -> Result<Value, &'static str> {
    let mut ship = Ship::stored(old)?;
    if ship.job.is_some() {
        return Err("A compartment is already being built.");
    }
    if cost(id).is_err() {
        return Err("There is no such compartment.");
    }
    if ship.ids.contains(&id) {
        return Err("That compartment is already aboard.");
    }
    let joint = requested(&ship, id, choice, mounted)?;
    ship.job = Some(Order {
        id,
        elapsed: 0.0,
        duration: RULES.duration,
        joint,
        _started_at: None,
    });
    ship.validate()?;
    serde_json::to_value(ship).map_err(|_| "The order could not be written.")
}

#[cfg(test)]
#[path = "../tests/operations_tests.rs"]
mod tests;
