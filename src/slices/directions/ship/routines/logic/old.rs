//! A state file of the simulation of needs, read into the world. People keep character, biography, memory and
//! position; things keep identity and place; needs, relations and goods are gone with the simulation.

use serde_json::{Value, json};

use super::State;

/// The old file kept floats as exact bit patterns in strings.
const EXACT: &str = "\u{1}f64:";

fn thaw(v: &mut Value) {
    match v {
        Value::String(s) => {
            if let Some(bits) = s
                .strip_prefix(EXACT)
                .and_then(|h| u64::from_str_radix(h, 16).ok())
                && let Some(n) = serde_json::Number::from_f64(f64::from_bits(bits))
            {
                *v = Value::Number(n);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(thaw),
        Value::Object(o) => o.values_mut().for_each(thaw),
        _ => {}
    }
}

pub fn is_old(v: &Value) -> bool {
    v.get("items").is_some()
}

fn person(old: &Value) -> Value {
    let seat = old["seat"].as_str();
    let asleep = old["activity"] == "sleep";
    let pose = match seat {
        _ if asleep => "lie",
        Some(_) => "sit",
        None => "stand",
    };
    json!({
        "id": old["id"], "name": old["name"], "traits": old["traits"], "room": old["room"],
        "at": old["pos"], "pose": pose,
        "place": seat.map_or_else(|| old["at_surface"].clone(), |s| json!(s)),
        "holding": old["holding"], "hold": old["hold"], "absent_since": old["absent_since"],
        "biography": old["biography"], "progress": old["progress"], "nudged": true,
    })
}

fn thing(old: &Value) -> Value {
    let at = match old["at"]["surface"].as_str() {
        Some(place) => json!({ "place": place, "slot": old["at"]["slot"] }),
        None => old["at"].clone(),
    };
    let state = old["state"]
        .as_str()
        .filter(|s| ["full", "dirty"].contains(s));
    json!({
        "id": old["id"], "kind": old["kind"], "owner": old["owner"], "state": state, "at": at,
        "claim": old["claim"],
    })
}

pub fn read(mut old: Value) -> Result<State, String> {
    thaw(&mut old);
    let list = |key: &str, one: fn(&Value) -> Value| {
        Value::Array(old[key].as_array().into_iter().flatten().map(one).collect())
    };
    let mut new = old.clone();
    new["people"] = list("people", person);
    new["things"] = list("items", thing);
    new["alive"] = old["initiative"].clone();
    new["events"] = json!([]);
    serde_json::from_value(new).map_err(|e| e.to_string())
}
