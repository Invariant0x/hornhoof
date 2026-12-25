//! What the scene and the Life panel are given (`contract/world.ts`).

use serde_json::{Value, json};

use super::{Context, Person, State};

fn person(cx: &Context, p: &Person) -> Value {
    let mut out = json!({
        "id": p.id, "name": p.name, "traits": p.traits, "biography": p.biography,
        "progress": p.progress, "room": p.room, "at": p.at, "facing": p.facing,
        "pose": p.pose, "doing": p.doing, "with": p.with, "held": p.hold,
    });
    let work = cx
        .work
        .get(&p.id)
        .map(|w| json!({ "id": w.id, "title": w.title }));
    for (key, value) in [
        ("place", p.place.as_ref().map(|v| json!(v))),
        ("holding", p.holding.as_ref().map(|v| json!(v))),
        ("manner", p.manner.as_ref().map(|v| json!(v))),
        ("work", work),
        ("step", p.step.as_ref().map(|s| json!(s))),
    ] {
        if let Some(value) = value {
            out[key] = value;
        }
    }
    out
}

pub fn snapshot(st: &State, cx: &Context, paused: bool) -> Value {
    let places: Vec<Value> = cx
        .places
        .iter()
        .map(|p| {
            let mut out = json!({
                "id": p.id, "room": p.room, "kind": p.kind, "at": p.at, "approach": p.approach,
            });
            if let Some(facing) = p.facing {
                out["facing"] = json!(facing);
            }
            if !p.slots.is_empty() {
                out["slots"] = json!(p.slots);
            }
            out
        })
        .collect();
    let things: Vec<Value> = st
        .things
        .iter()
        .map(|t| {
            let mut out = json!({ "id": t.id, "kind": t.kind, "at": t.at });
            if let Some(owner) = &t.owner {
                out["owner"] = json!(owner);
            }
            if let Some(state) = &t.state {
                out["state"] = json!(state);
            }
            out
        })
        .collect();
    // What "put back" needs stays with the server; the browser gets its number.
    let events: Vec<Value> = st
        .events
        .iter()
        .map(|e| {
            let mut out = json!(e);
            if let Some(undo) = out.as_object_mut().and_then(|o| o.remove("undo")) {
                out["params"]["id"] = undo["id"].clone();
            }
            out
        })
        .collect();
    let mut out = json!({
        "revision": st.revision, "seconds": st.t, "paused": paused, "alive": st.alive,
        "people": st.people.iter().filter(|p| p.absent_since.is_none()).map(|p| person(cx, p)).collect::<Vec<_>>(),
        "things": things, "places": places, "events": events,
    });
    if let Some(a) = &st.alarm {
        out["alarm"] = json!({
            "id": a.id, "rooms": a.rooms, "safe": a.safe, "reason": a.reason, "by": a.by,
        });
        if a.safe.is_none() {
            out["alarm"].as_object_mut().map(|o| o.remove("safe"));
        }
    }
    out
}
