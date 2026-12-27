use app_core::access::Principal;
use app_platform::documents::{self, Change};
use serde_json::Value;

use super::api::{INVALID, Ship, cost};

/// The crew principal the server's clock writes as: it alone moves an order on and installs it.
pub(super) const CLOCK: &str = "shipyard";

/// The captain and a crew member order the same way: one compartment at a time, paid once. What was ordered is
/// changed by nobody but the clock.
pub(super) fn save(user: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
    let crew = documents::crew_actor(user);
    if !user.owner && crew.is_none() {
        return Err("Only the project owner can run the shipyard.");
    }
    let previous = Ship::stored(old)?;
    let mut next: Ship = serde_json::from_value(value).map_err(|_| INVALID)?;
    next.validate()?;
    // The shared ledger is authoritative. Never persist a browser-supplied balance.
    next.credits = 0;
    let mut change = Change::default();
    if crew != Some(CLOCK) {
        if previous.ids != next.ids || previous.joints != next.joints {
            return Err("The ship's modules change only when the current order is finished.");
        }
        match (&previous.job, &next.job) {
            (None, Some(order)) => {
                if order.elapsed != 0.0 {
                    return Err("A new order must start from zero.");
                }
                change.cost = cost(order.id)?;
            }
            (before, after) if before == after => {}
            _ => return Err("The current order cannot be changed."),
        }
    }
    change.value = serde_json::to_value(next).map_err(|_| INVALID)?;
    Ok(change)
}

#[cfg(test)]
#[path = "../tests/order_tests.rs"]
mod tests;
