//! What the world is given by the ship (who is aboard, their work, the furniture) and what it asks of it.

use std::{collections::BTreeSet, sync::Arc};

use app_core::access::Principal;
use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{
    Failure, failure,
    model::{Alarm, Catalog, Context, Effect, Member, Placement, Work, progression},
};

const DECOR: &str = "directions/ship/decor";
const YARD: &str = "directions/ship/shipyard";
const INBOX: &str = "shared/inbox";
const LETTER: &str = "A moment of your own: no work and no letter waits. \
Spend it as you like: act aboard, say something to a colleague with the {\"action\":\"direct\"} block, \
both, or nothing. Words outside a block are heard by nobody.";

/// Calls an operation of another slice on behalf of a principal.
pub type Calls = Arc<dyn Fn(&str, &Principal, &str, Value) -> Result<Value, Failure> + Send + Sync>;

pub fn live_calls() -> Calls {
    Arc::new(|owner, who, op, input| {
        let from = super::super::resources();
        let answer = match owner {
            DECOR => app_platform::operations::call(DECOR, who, op, input, from),
            YARD => app_platform::operations::call(YARD, who, op, input, from),
            _ => app_platform::operations::call(INBOX, who, op, input, from),
        };
        answer.map_err(|e| {
            let status = match e {
                app_platform::operations::OperationError::Forbidden => StatusCode::FORBIDDEN,
                app_platform::operations::OperationError::Invalid(_) => StatusCode::BAD_REQUEST,
                _ => StatusCode::SERVICE_UNAVAILABLE,
            };
            failure(status, "The ship did not answer")
        })
    })
}

/// The world's own account for its letters.
fn world() -> Principal {
    app_platform::documents::crew_principal("world", "World")
}

pub fn call(calls: &Calls, effect: &Effect) -> Result<Value, Failure> {
    let crew = app_platform::documents::crew_principal;
    match effect {
        Effect::Move { who, name, to, .. } => calls(
            DECOR,
            &crew(who, name),
            "crew_move",
            json!({ "code": to.code, "room": to.room, "x": to.x, "y": to.y, "turn": to.turn }),
        ),
        Effect::Build {
            who,
            name,
            room,
            joint,
        } => {
            let mut order = json!({ "compartment": room });
            match joint {
                Value::Null => {}
                Value::String(joint) => order["joint"] = joint.as_str().into(),
                other => order["joint"] = other.to_string().into(),
            }
            calls(YARD, &crew(who, name), "build", order)
        }
        Effect::Send { who, id } => calls(
            INBOX,
            &world(),
            "send",
            json!({ "agent": who, "id": id, "text": LETTER }),
        ),
        Effect::Check { who, id } => calls(
            INBOX,
            &world(),
            "answer",
            json!({ "agent": who, "requestIds": [id] }),
        )
        .map(|a| a["answers"][0].clone()),
    }
}

/// What the ship could build now, and the movable pieces of the compartments somebody is in, as a person is
/// told them. What another slice does not answer is left out.
pub fn surroundings(calls: &Calls, ctx: &mut Context, rooms: BTreeSet<u8>) {
    let who = world();
    if let Ok(yard) = calls(YARD, &who, "offers", json!({})) {
        ctx.offers = offers_words(&yard, &ctx.catalog);
    }
    for room in rooms {
        if let Ok(answer) = calls(DECOR, &who, "pieces", json!({ "room": room })) {
            ctx.furniture.insert(room, furniture_words(&answer));
        }
    }
}

fn offers_words(yard: &Value, catalog: &Catalog) -> String {
    let offers: Vec<String> = yard["offers"]
        .as_array()
        .into_iter()
        .flatten()
        .take(3)
        .filter_map(|o| {
            let id = u8::try_from(o["compartment"].as_u64()?).ok()?;
            let joint = o["joints"][0]["joint"].as_str()?;
            let name = catalog.room_name(id);
            let purpose = catalog.rooms.get(&id).map(|r| r.purpose.as_str());
            let purpose = purpose.unwrap_or_default();
            Some(format!(
                "{name}: {purpose} (compartment {id}, joint {joint}, price {})",
                o["price"]
            ))
        })
        .collect();
    if offers.is_empty() {
        return String::new();
    }
    format!(
        "With {} materials the ship could build: {}. ",
        yard["materials"],
        offers.join("; ")
    )
}

fn furniture_words(answer: &Value) -> String {
    let pieces: Vec<String> = answer["pieces"]
        .as_array()
        .into_iter()
        .flatten()
        .take(4)
        .map(|p| {
            let name = p["name"].as_str().unwrap_or("piece");
            let by = match p["captain"] == true {
                true => ", placed by the captain",
                false => "",
            };
            format!(
                "{name} [{}] at {},{} turn {}{by}",
                p["code"], p["x"], p["y"], p["turn"]
            )
        })
        .collect();
    if pieces.is_empty() {
        return String::new();
    }
    let free = &answer["free"][0];
    let free = if free.is_array() {
        format!(
            "; free floor x {}..{}, y {}..{}",
            free[0], free[2], free[1], free[3]
        )
    } else {
        String::new()
    };
    format!("You may move: {}{free}. ", pieces.join(", "))
}

/// Only AI employees have a body aboard. Human membership stays in the workspace.
pub fn context_from(
    values: &dyn Fn(&str) -> Option<Value>,
    modules: BTreeSet<u8>,
    catalog: Arc<Catalog>,
) -> Context {
    let mut ctx = Context::new(catalog);
    ctx.modules = modules;
    ctx.lost = app_core::ship_crew::lost_ids();
    ctx.sailed_km = app_core::ship_crew::summary().map_or(0, |s| s.distance_covered_km);
    if let Some(crew) = values("shared/crew") {
        for m in crew["members"].as_array().into_iter().flatten() {
            let (Some(id), Some(name)) = (m["id"].as_str(), m["name"].as_str()) else {
                continue;
            };
            if m.get("excluded").is_some_and(Value::is_object) {
                ctx.lost.insert(id.to_owned());
                ctx.members.retain(|x| x.id != id);
                continue;
            }
            if m["kind"] != "agent"
                || ctx.lost.contains(id)
                || ctx.members.iter().any(|x| x.id == id)
            {
                continue;
            }
            ctx.members.push(Member {
                id: id.into(),
                name: name.into(),
            });
        }
    }
    if let Some(work) = values("shared/assignments") {
        ctx.board = progression::extract_board(&work);
        for item in work["items"].as_array().into_iter().flatten() {
            let (Some(id), "active") = (item["id"].as_str(), item["status"].as_str().unwrap_or(""))
            else {
                continue;
            };
            let title = item["title"].as_str().unwrap_or_default();
            for owner in item["ownerIds"].as_array().into_iter().flatten() {
                if let Some(owner) = owner.as_str() {
                    ctx.work.entry(owner.to_owned()).or_insert_with(|| Work {
                        id: id.to_owned(),
                        title: title.to_owned(),
                    });
                }
            }
        }
    }
    if let Some(decor) = values(DECOR) {
        for entry in decor["items"].as_array().into_iter().flatten() {
            if let Ok(p) = serde_json::from_value::<Placement>(entry.clone()) {
                ctx.layout.push(p);
            }
        }
    }
    ctx.alarm = app_core::alarm::current().map(|e| Alarm {
        id: e.id,
        rooms: e.rooms,
        safe: e.safe,
        reason: e.reason,
        by: e.by,
    });
    ctx.settle()
}
