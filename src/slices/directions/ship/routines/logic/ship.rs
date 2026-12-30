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
pub const YARD: &str = "directions/ship/shipyard";
const INBOX: &str = "shared/inbox";
const LETTER: &str = "A moment of your own: no work and no letter waits. \
act_aboard without steps shows where you are, with them does something there.";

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
            beside,
        } => {
            let me = crew(who, name);
            let mut order = json!({ "compartment": room });
            if let Some(beside) = beside {
                let yard = calls(YARD, &me, "offers", json!({}))?;
                let offers = yard["offers"].as_array().into_iter().flatten();
                // What is not offered at all the yard refuses in its own words.
                if let Some(offer) = { offers }.find(|o| o["compartment"] == *room) {
                    let mut joints = offer["joints"].as_array().into_iter().flatten();
                    let Some(at) = joints.find(|j| j["beside"] == *beside) else {
                        let why = "It does not fit beside that compartment.";
                        return Ok(json!({ "outcome": "refused", "message": why }));
                    };
                    order["joint"] = at["joint"].clone();
                }
            }
            calls(YARD, &me, "build", order)
        }
        Effect::Send { who, id } => {
            // The next moment waits until the one before has been read.
            let unread = calls(
                INBOX,
                &world(),
                "unread",
                json!({ "from": "world", "to": who }),
            )?;
            if unread["unread"] == true {
                return Ok(Value::Null);
            }
            calls(
                INBOX,
                &world(),
                "send",
                json!({ "to": who, "id": id, "text": LETTER }),
            )
        }
    }
}

/// What the ship could build now, and the movable pieces of the compartments somebody is in, as a person is
/// told them. What another slice does not answer is left out.
pub fn surroundings(calls: &Calls, ctx: &mut Context, rooms: BTreeSet<u8>) {
    let who = world();
    if let Ok(yard) = calls(YARD, &who, "offers", json!({})) {
        ctx.offers = offers_words(&yard, ctx);
        ctx.building = compartment(&yard["building"]["compartment"]);
    }
    for room in rooms {
        if let Ok(answer) = calls(DECOR, &who, "pieces", json!({ "room": room })) {
            ctx.furniture.insert(room, furniture_words(&answer));
        }
    }
}

fn compartment(id: &Value) -> Option<u8> {
    id.as_u64().and_then(|id| u8::try_from(id).ok())
}

/// The yard quotes numeric IDs. Its catalogue gives each specialisation a name.
pub fn name_offers(offers: &mut [Value], catalog: &Catalog) {
    for offer in offers {
        if let Some(id) = compartment(&offer["compartment"]) {
            offer["name"] = catalog.room_name(id).into();
        }
    }
}

/// Everything that can be ordered now, by the compartments it can go next to, and after it what cannot yet,
/// too dear or with no place to join it: a room in neither list and not aboard is no room of this ship. Nothing while one is being built.
fn offers_words(yard: &Value, ctx: &Context) -> String {
    if !yard["building"].is_null() {
        return String::new();
    }
    let catalog = &ctx.catalog;
    let name = |id: &Value| compartment(id).map(|id| catalog.room_name(id));
    let mut offered = BTreeSet::new();
    let mut groups: Vec<(String, Vec<String>)> = vec![];
    for offer in yard["offers"].as_array().into_iter().flatten() {
        let Some(id) = compartment(&offer["compartment"]) else {
            continue;
        };
        offered.insert(id);
        let joints = offer["joints"].as_array().into_iter().flatten();
        let beside: BTreeSet<String> = joints.filter_map(|j| name(&j["beside"])).collect();
        let beside = Vec::from_iter(beside).join(" or ");
        let room = format!("{} {}", catalog.room_name(id), offer["price"]);
        match groups.iter_mut().find(|g| g.0 == beside) {
            Some(group) => group.1.push(room),
            None => groups.push((beside, vec![room])),
        }
    }
    let later: Vec<String> = catalog
        .rooms
        .keys()
        .filter(|room| !ctx.built(**room) && !offered.contains(room))
        .map(|room| catalog.room_name(*room))
        .collect();
    let groups: Vec<String> = groups
        .into_iter()
        .map(|(beside, rooms)| format!("beside {beside}: {}", rooms.join(", ")))
        .collect();
    let mut said = Vec::new();
    if !groups.is_empty() {
        let groups = groups.join("; ");
        said.push(format!("could build (with the price), {groups}"));
    }
    if !later.is_empty() {
        said.push(format!("not yet: {}", later.join(", ")));
    }
    if said.is_empty() {
        return String::new();
    }
    format!(
        "You have {} materials; {}. ",
        yard["materials"],
        said.join("; ")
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

/// The package and its tools recognise the same roster. An exclusion wins
/// even when two records of a person are present during an upgrade.
pub fn members(crew: &Value, lost: &mut BTreeSet<String>) -> Vec<Member> {
    let mut members: Vec<Member> = Vec::new();
    for m in crew["members"].as_array().into_iter().flatten() {
        let (Some(id), Some(name)) = (m["id"].as_str(), m["name"].as_str()) else {
            continue;
        };
        if m.get("excluded").is_some_and(Value::is_object) {
            lost.insert(id.to_owned());
            members.retain(|x| x.id != id);
            continue;
        }
        if m["kind"] != "agent" || lost.contains(id) || members.iter().any(|x| x.id == id) {
            continue;
        }
        members.push(Member {
            id: id.into(),
            name: name.into(),
        });
    }
    members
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
    ctx.aimless = values("shared/goals").is_none_or(|goal| goal["confirmed"] != true);
    if let Some(crew) = values("shared/crew") {
        ctx.members = members(&crew, &mut ctx.lost);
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
