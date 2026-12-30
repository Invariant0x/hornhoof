//! One explicit tool call, one person's own deed, through the existing ship process.
use super::super::{model::Catalog, service};
use super::{Link, Result, current, physical_id, port};
use app_core::{access::Principal, exclusion, pause, ship_crew};
use app_platform::{documents, operations::OperationError, ports::call};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    sync::mpsc::{SyncSender, sync_channel},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio_tungstenite::tungstenite::Message;

pub(super) const LIMIT: Duration = Duration::from_secs(5);
const LIFE: u64 = 1;

fn epoch(agent: &str) -> u64 {
    exclusion::memory_reset_at(agent).max(1)
}

pub(super) fn binding(agent: &str) -> Value {
    json!({
        "user": agent, "incarnation": LIFE,
        "audience": {"epoch": epoch(agent)}, "rights": ["pursue"]
    })
}

// Protocol numbers must be safe integers in the child, also after a restart.
pub(super) fn sequence(previous: u64) -> Result<u64> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "clock")?
        .as_micros();
    let next = now.max(u128::from(previous) + 1);
    if next >= 1 << 53 {
        return Err("clock");
    }
    Ok(next as u64)
}

pub(super) struct Request {
    agent: String,
    revision: u64,
    epoch: u64,
    pause: u64,
    expires: Instant,
    pub(super) step: Option<String>,
    pub(super) reply: SyncSender<Result<Value>>,
}

impl Request {
    pub(super) fn current(&self) -> bool {
        let saved = documents::read_records(&["shared/crew"]);
        let revision = saved
            .as_ref()
            .and_then(|r| r.revisions.get("shared/crew"))
            .copied();
        self.valid(revision)
            && !exclusion::is_excluded(&self.agent)
            && !ship_crew::lost_ids().contains(&self.agent)
    }

    fn valid(&self, revision: Option<u64>) -> bool {
        revision == Some(self.revision)
            && !pause::paused_since(self.pause)
            && self.epoch == epoch(&self.agent)
            && Instant::now() < self.expires
    }

    pub(super) fn envelope(&self, ship: &str, sequence: u64, id: &str) -> Value {
        let mut frame = json!({
            "v":1, "kind":"sense", "id":id, "ship":ship,
            "person":physical_id(&self.agent), "life":LIFE, "epoch":self.epoch
        });
        if let Some(step) = &self.step {
            frame["kind"] = json!("act");
            frame["sequence"] = json!(sequence);
            frame["do"] = json!([step]);
        }
        frame
    }

    // The private pipe addresses exactly one body. Even the view client
    // cannot ask it for a person's memory or the contents of a room.
    pub(super) fn report(&self, body: &Value, installed: &Value) -> Result<Value> {
        let report = own_observation(body, &physical_id(&self.agent))?;
        with_map(report, installed)
    }

    // A read-only viewer, never the helm. Nothing from its general snapshot
    // passes to the caller, including the other occupants of the same room.
    pub(super) async fn position(&self, link: &Link, installed: &Value) -> Result<Value> {
        let mut view = port::open(link, false)
            .await
            .map_err(|_| "The ship is unavailable.")?;
        let query = json!({"kind":"tell", "what":"doing","id":1});
        view.send(Message::Text(query.to_string().into()))
            .await
            .map_err(|_| "No answer from the ship.")?;
        while let Some(Ok(frame)) = view.next().await {
            let Message::Text(text) = frame else { continue };
            let data: Value =
                serde_json::from_str(&text).map_err(|_| "Unreadable ship response.")?;
            if data["kind"] == "answer" && data["id"] == 1 {
                if !self.current() {
                    return Err("This request is no longer current.");
                }
                let rows = data["value"].as_array().ok_or("No crew aboard.")?;
                return with_map(own_position(rows, &physical_id(&self.agent))?, installed);
            }
        }
        Err("No answer from the ship.")
    }
}

fn with_map(mut report: Value, installed: &Value) -> Result<Value> {
    let shared = service::shared();
    let guard = shared.lock().map_err(|_| "Room names unavailable.")?;
    report["map"] = layout(installed, &guard.ctx.catalog);
    Ok(report)
}

fn own_observation(body: &Value, person: &str) -> Result<Value> {
    let mut report = own_position(std::slice::from_ref(body), person)?;
    for key in [
        "posture", "holds", "on", "at", "know", "can", "offered", "poses", "gaits",
    ] {
        if let Some(value) = body.get(key) {
            report[key] = value.clone();
        }
    }
    Ok(report)
}

fn own_position(rows: &[Value], person: &str) -> Result<Value> {
    let row = rows
        .iter()
        .find(|r| r["id"] == person)
        .ok_or("You are not aboard.")?;
    let room = row["room"].as_u64().ok_or("No room is known.")?;
    let action = row["action"].as_str().ok_or("No activity is known.")?;
    Ok(json!({"room":room,"action":action}))
}

// The scene has acknowledged this plan. Cabin 1 belongs to the package itself.
// Project a fixed set of public fields; no item, personal fact or work site
// comes from the ship's general snapshot or the yard's private records.
fn layout(installed: &Value, catalog: &Catalog) -> Value {
    use std::collections::{BTreeMap, BTreeSet};
    let mut rooms = BTreeMap::from([(1_u8, catalog.center(1))]);
    let number = |n: &Value| u8::try_from(n.as_u64()?).ok();
    for room in installed["rooms"].as_array().into_iter().flatten() {
        if let (Some(id), Some(x), Some(y)) =
            (number(&room["id"]), room["x"].as_f64(), room["y"].as_f64())
        {
            rooms.insert(id, [x, y]);
        }
    }
    let mut links = BTreeMap::<u8, BTreeSet<u8>>::new();
    for link in installed["links"].as_array().into_iter().flatten() {
        if let (Some(a), Some(b)) = (number(&link["a"]), number(&link["b"]))
            && a != b
            && rooms.contains_key(&a)
            && rooms.contains_key(&b)
        {
            links.entry(a).or_default().insert(b);
            links.entry(b).or_default().insert(a);
        }
    }
    Value::Array(rooms.into_iter().map(|(id,center)| {
        let name = match id {
            0 => "Central passage".into(),
            28 => "Cargo hold".into(),
            29 => "Port passage".into(),
            30 => "Starboard passage".into(),
            31 | 33 => "Forward crossing".into(),
            32 | 34 => "Aft crossing".into(),
            _ => catalog.room_name(id),
        };
        let mut row=json!({"id":id,"name":name,"center":center,"neighbours":links.remove(&id).unwrap_or_default()});
        // The centre and the four short crossings connect named stops.
        if !matches!(id, 0 | 31..=34) {
            row["destination"]=json!(format!("room-{id}"));
        }
        row
    }).collect())
}

pub(super) fn accepted(receipt: &Value) -> Result<Value> {
    if receipt["ok"] == true {
        return Ok(json!({"accepted":true}));
    }
    Err(match receipt["why"].as_str() {
        Some("late") => "This action is no longer current.",
        Some("forbidden") => "This action is unavailable.",
        Some("unreadable") => "The ship could not read this action.",
        _ => "No receipt from the ship.",
    })
}

fn step(input: &Value) -> std::result::Result<Option<String>, OperationError> {
    let fields = input
        .as_object()
        .ok_or(OperationError::Invalid("arguments"))?;
    if fields
        .keys()
        .any(|k| !matches!(k.as_str(), "to" | "action" | "agent" | "via"))
    {
        return Err(OperationError::Invalid("arguments"));
    }
    let action = match fields.get("action") {
        None if !fields.contains_key("to") && !fields.contains_key("via") => return Ok(None),
        None => "go",
        Some(action) => action.as_str().ok_or(OperationError::Invalid("action"))?,
    };
    let mut command = match action {
        "rise" | "drink" | "stop" | "stay" if !fields.contains_key("to") => action.to_owned(),
        "go" | "pose" | "look" | "sit" | "lie" | "take" | "give" | "put" => {
            let id = fields
                .get("to")
                .and_then(Value::as_str)
                .filter(|s| {
                    (1..=96).contains(&s.len())
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
                })
                .ok_or(OperationError::Invalid("to"))?;
            format!("{action} {id}")
        }
        _ => return Err(OperationError::Invalid("action")),
    };
    if let Some(via) = fields.get("via") {
        let name = via
            .as_str()
            .filter(|s| {
                matches!(action, "go" | "pose" | "take" | "put" | "drink")
                    && (1..=48).contains(&s.len())
                    && s.bytes()
                        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
            })
            .ok_or(OperationError::Invalid("via"))?;
        command.push_str(&format!(" (via {name})"));
    }
    Ok(Some(command))
}

pub(crate) fn ask(
    who: &Principal,
    input: &Value,
    revision: u64,
) -> std::result::Result<Value, OperationError> {
    let agent = documents::crew_actor(who).ok_or(OperationError::Forbidden)?;
    if who.owner || input["agent"] != agent || call::broken() {
        return Err(OperationError::Forbidden);
    }
    let step = step(input)?;
    let link = current().map_err(|_| OperationError::Forbidden)?;
    let (reply, receive) = sync_channel(1);
    let request = Request {
        agent: agent.to_owned(),
        revision,
        pause: pause::epoch(),
        epoch: epoch(agent),
        expires: Instant::now() + LIMIT,
        step,
        reply,
    };
    if link.steps.try_send(request).is_err() {
        return Ok(json!({"refused":"The ship is busy."}));
    }
    // The platform calls tools on a blocking worker. A missing receipt is
    // inconclusive and never starts an automatic second attempt.
    let answer = receive
        .recv_timeout(LIMIT)
        .unwrap_or(Err("No receipt from the ship."));
    if call::broken() || !current().is_ok_and(|latest| link.steps.same_channel(&latest.steps)) {
        return Err(OperationError::Forbidden);
    }
    Ok(match answer {
        Ok(value) => json!({"done":value.to_string()}),
        Err(why) => json!({"refused":why}),
    })
}

#[cfg(test)]
#[path = "../tests/walk_tests.rs"]
mod tests;
