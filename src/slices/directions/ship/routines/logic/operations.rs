//! What a person aboard does by their own tool (see `contract/operations.json`): taken at once, by the rules of
//! the world.

use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};

use super::api::{aboard, model::decision, service, ship};

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "can_walk" => {
            Ok(json!({"shown": aboard::enabled() && active(who, &input).is_some()}))
        }
        "go_aboard" if aboard::enabled() => {
            let revision = active(who, &input).ok_or(OperationError::Forbidden)?;
            aboard::walk::ask(who, &input, revision)
        }
        "go_aboard" => Err(OperationError::Forbidden),
        "has_shipyard" => Ok(json!({"shown": active(who, &input).is_some()})),
        "shipyard" if active(who, &input).is_some() => order(&ship::live_calls(), who, input),
        "shipyard" => Err(OperationError::Forbidden),
        "has_orders" => Ok(json!({"shown": !aboard::enabled() && app_core::character::game()})),
        "act_aboard" if app_core::character::game() => act(input),
        "act_aboard" => Err(OperationError::Forbidden),
        _ => Err(OperationError::UnknownOperation),
    }
}

// Listing and execution both check the current roster, never a cached decision
// of the body simulation. The platform supplied both the principal and agent.
fn active(who: &Principal, input: &Value) -> Option<u64> {
    let epoch = app_core::pause::epoch();
    if !aboard::ready() || app_core::pause::is_paused() {
        return None;
    }
    let saved = documents::read_records(&["shared/crew"])?;
    let crew = saved.values.get("shared/crew")?;
    if !eligible(who, input, crew) || app_core::pause::paused_since(epoch) {
        return None;
    }
    saved.revisions.get("shared/crew").copied()
}

fn eligible(who: &Principal, input: &Value, crew: &Value) -> bool {
    let Some(agent) = documents::crew_actor(who) else {
        return false;
    };
    crew["gameMode"] != false
        && !who.owner
        && input["agent"] == agent
        && !app_core::exclusion::is_excluded(agent)
        && ship::members(crew, &mut app_core::ship_crew::lost_ids())
            .iter()
            .any(|member| member.id == agent)
}

// Only the yard owns geometry, inventory, pricing and the order transaction.
fn order(calls: &ship::Calls, who: &Principal, input: Value) -> Result<Value, OperationError> {
    let Value::Object(mut fields) = input else {
        return Err(OperationError::Invalid("arguments"));
    };
    fields.remove("agent");
    let operation = fields.remove("operation").unwrap_or_default();
    let op = operation
        .as_str()
        .ok_or(OperationError::Invalid("operation"))?;
    let allowed: &[&str] = match op {
        "offers" | "item_offers" => &[],
        "build" => &["compartment", "joint"],
        "place_item" => &["id", "kind", "room", "x", "y", "turn", "relocate"],
        _ => return Err(OperationError::Invalid("operation")),
    };
    if fields
        .get("joint")
        .is_some_and(|joint| !joint.is_string() && !joint.is_object())
    {
        return Err(OperationError::Invalid("joint"));
    }
    if fields.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(OperationError::Invalid("arguments"));
    }
    let mut answer =
        calls(ship::YARD, who, op, Value::Object(fields)).map_err(|(status, _)| match status {
            axum::http::StatusCode::FORBIDDEN => OperationError::Forbidden,
            axum::http::StatusCode::BAD_REQUEST => OperationError::Invalid("arguments"),
            _ => OperationError::Internal,
        })?;
    if answer["outcome"] == "refused" {
        return Ok(json!({"refused":answer["message"]}));
    }
    if op == "offers"
        && let Some(offers) = answer.get_mut("offers").and_then(Value::as_array_mut)
    {
        let shared = service::shared();
        let guard = shared.lock().map_err(|_| OperationError::Internal)?;
        ship::name_offers(offers, &guard.ctx.catalog);
    }
    Ok(json!({"done":answer.to_string()}))
}

fn act(input: Value) -> Result<Value, OperationError> {
    if aboard::enabled() {
        return Ok(json!({"refused":"This ship has no active mind connection."}));
    }
    let who = input["agent"]
        .as_str()
        .ok_or(OperationError::Invalid("agent"))?;
    let decided = decision::read(&input).ok_or(OperationError::Invalid("steps"))?;
    let shared = service::shared();
    // With nothing to decide they only look, and what they have begun goes on.
    if decided == decision::Decided::default() {
        let guard = shared.lock().map_err(|_| OperationError::Internal)?;
        return Ok(match guard.scene(who) {
            Some(scene) => json!({ "done": scene }),
            None => json!({ "refused": "You are not aboard." }),
        });
    }
    let acted = shared
        .lock()
        .map_err(|_| OperationError::Internal)?
        .act(who, decided);
    let effects = match acted {
        Ok(effects) => effects,
        Err(why) => return Ok(json!({ "refused": why })),
    };
    service::dispatch(&shared, effects);
    let guard = shared.lock().map_err(|_| OperationError::Internal)?;
    Ok(match guard.told(who) {
        "" => json!({ "done": "Begun." }),
        told => json!({ "done": told }),
    })
}

#[cfg(test)]
#[path = "../tests/yard_tools.rs"]
mod tests;
