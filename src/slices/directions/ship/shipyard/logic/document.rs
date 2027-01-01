use app_core::access::Principal;
use app_platform::documents::{self, Change};
use serde_json::Value;

use super::api::{INVALID, SOCKET, Ship, mounted};

/// The crew principal the server's clock writes as: it alone moves an order on and installs it.
pub(super) const CLOCK: &str = "shipyard";

/// The captain and a crew member order the same way: one compartment at a time, paid once. What was ordered is
/// changed by nobody but the clock.
pub(super) fn save(user: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
    if app_core::pause::is_paused() {
        return Err("The ship is paused.");
    }
    if let Some(id) = documents::crew_actor(user)
        && (app_core::exclusion::is_excluded(id) || app_core::ship_crew::lost_ids().contains(id))
        && (id != CLOCK || old["job"].is_null())
    {
        return Err("This crew member is no longer aboard.");
    }
    save_for(user, old, value, mounted())
}

fn save_for(
    user: &Principal,
    old: &Value,
    value: Value,
    mounted: bool,
) -> Result<Change, &'static str> {
    let crew = documents::crew_actor(user);
    if !user.owner && crew.is_none() {
        return Err("Only the project owner can run the shipyard.");
    }
    let mut previous = Ship::stored(old)?;
    let mut next: Ship = serde_json::from_value(value).map_err(|_| INVALID)?;
    let mut change = Change::default();
    if previous.items != next.items {
        change.cost = next.item_charge(&previous)?;
    }
    next.validate()?;
    // The shared ledger is authoritative. Never persist a browser-supplied balance.
    next.credits = 0;
    // A clock tick cannot add an unpaid room. Even a crew member with that
    // name must go through the normal price check when placing a new order.
    if is_clock_step(crew, &previous, &next) {
        if !advances(&mut previous, &next) {
            return Err(INVALID);
        }
    } else {
        if previous.ids != next.ids || previous.joints != next.joints {
            return Err("The ship's modules change only when the current order is finished.");
        }
        match (&previous.job, &next.job) {
            (None, Some(order)) => {
                if order.elapsed != 0.0 {
                    return Err("A new order must start from zero.");
                }
                if previous.spine(mounted) != order.joint.fitted() {
                    return Err(SOCKET);
                }
                if !order.joint.fitted() {
                    super::operations::placeable(&next, &order.joint)?;
                }
                change.cost = order.joint.price()?;
            }
            (before, after) if before == after => {}
            _ => return Err("The current order cannot be changed."),
        }
    }
    change.value = serde_json::to_value(next).map_err(|_| INVALID)?;
    Ok(change)
}

fn is_clock_step(actor: Option<&str>, before: &Ship, after: &Ship) -> bool {
    actor == Some(CLOCK) && before.job.is_some() && before.job != after.job
}

fn advances(before: &mut Ship, after: &Ship) -> bool {
    let Some(mut job) = before.job.take() else {
        return false;
    };
    if let Some(next) = &after.job {
        if next.elapsed <= job.elapsed {
            return false;
        }
        job.elapsed = next.elapsed;
        if job != *next {
            return false;
        }
    } else {
        before.ids.push(job.id);
        before.joints.push(job.joint);
    }
    before.ids == after.ids && before.joints == after.joints && before.items == after.items
}

#[cfg(test)]
#[path = "../tests/order_tests.rs"]
mod tests;
