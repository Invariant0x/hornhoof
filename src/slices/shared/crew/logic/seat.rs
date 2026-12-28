//! What binds an agent of the crew, and on which machine it works. The platform asks this and keeps no rule of
//! its own.
use app_platform::{
    documents::CrewSnapshot,
    facts::{Seat, SeatSubscription},
    work::{clean_line, is_hex64, valid_id, valid_profile_id},
};
use serde_json::Value;

/// A name, a role, a subscription that can bind, and one machine the two agree on.
pub(super) fn seat(crew: &CrewSnapshot, member: &Value) -> Option<Seat> {
    let line = |key: &str| {
        let text = member.get(key).and_then(Value::as_str).map(clean_line);
        text.filter(|s| !s.is_empty())
    };
    let name = line("name")?;
    let role = line("role")?;
    let wanted = member
        .get("subscriptionId")
        .and_then(Value::as_str)
        .and_then(valid_id)?;
    // Of the subscriptions of one id, the first that can bind: enabled and readable.
    let (subscription, named) = crew
        .subscriptions
        .iter()
        .filter(|s| s.get("enabled").and_then(Value::as_bool) == Some(true))
        .filter_map(subscription_of)
        .find(|(s, _)| s.id == wanted)?;
    // Beside a subscription of this installation a computer the agent names is left of an assignment of an earlier
    // version and is not read.
    let machine_id = match named.and_then(Value::as_str).map(str::trim) {
        Some("local") => None,
        _ => agreed_machine(parse_machine_id(named).ok()?, member.get("machineId")).ok()?,
    };
    // The one the permissions are bound to need not be enabled.
    let bound = member
        .get("boundSubscriptionId")
        .and_then(Value::as_str)
        .and_then(|id| crew.subscriptions.iter().find(|s| s["id"] == id))
        .and_then(subscription_of)
        .map(|(s, _)| s);
    Some(Seat {
        name,
        role,
        machine_id,
        subscription,
        bound,
    })
}

/// A subscription with a valid id and profile and a `machineId` that can be read, and that `machineId` as written.
fn subscription_of(sub: &Value) -> Option<(SeatSubscription, Option<&Value>)> {
    let id = sub.get("id").and_then(Value::as_str).and_then(valid_id)?;
    let profile_id = sub
        .get("profileId")
        .and_then(Value::as_str)
        .and_then(valid_profile_id)?;
    parse_machine_id(sub.get("machineId")).ok()?;
    let text = |key: &str| {
        let value = sub.get(key).and_then(Value::as_str).map(str::trim);
        value.unwrap_or("").to_owned()
    };
    let subscription = SeatSubscription {
        id: id.to_owned(),
        profile_id: profile_id.to_owned(),
        provider: text("provider"),
        owner_id: text("ownerId"),
    };
    Some((subscription, sub.get("machineId")))
}

fn parse_machine_id(value: Option<&Value>) -> Result<Option<&str>, ()> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed == "local" {
                Ok(None)
            } else if is_hex64(trimmed) {
                Ok(Some(trimmed))
            } else {
                Err(())
            }
        }
        Some(_) => Err(()),
    }
}

/// The machine the subscription and the agent agree on: the one named, none when neither names one, an error when a
/// `machineId` cannot be read or the two name different machines.
fn agreed_machine(
    subscription: Option<&str>,
    member: Option<&Value>,
) -> Result<Option<String>, ()> {
    match (subscription, parse_machine_id(member)?) {
        (Some(a), Some(b)) if a != b => Err(()),
        (Some(a), _) | (None, Some(a)) => Ok(Some(a.to_owned())),
        (None, None) => Ok(None),
    }
}

#[cfg(test)]
#[path = "../tests/seat_tests.rs"]
mod tests;
