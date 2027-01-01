//! The terminal of an agent for the dispatcher, without a view: the whole screen as text, and words or a key into it.
use app_core::pause;
use serde_json::{Value, json};

use super::{
    declare::{core_refusal, inspect, refusal, seat},
    view,
    ways::Ways,
};

/// The inspected frame of an agent of the crew. None: the core does not know it yet.
fn frame(ways: &Ways, agent: &str) -> Result<Option<Value>, Value> {
    seat(ways, agent)?;
    match (ways.core)("terminal.inspect", json!({ "agent_id": agent })) {
        Ok(frame) => Ok(Some(frame)),
        Err(refused) if refused.code == "not_found" => Ok(None),
        Err(refused) => Err(core_refusal(refused)),
    }
}

/// Operation `screen`: `{text?, state, since, why?}`. The core has hidden what is secret; it goes into no log.
pub(crate) fn screen(ways: &Ways, agent: &str) -> Result<Value, Value> {
    let Some(frame) = frame(ways, agent)? else {
        return Ok(json!({ "state": "shut", "since": 0 }));
    };
    let state = frame["state"].as_str().unwrap_or_default();
    let (state, why) = view::words(state, frame["reason"].as_str());
    let since = (ways.standing)(agent).map_or(0, |standing| standing.since);
    let mut said = json!({ "state": state, "since": since });
    if let Some(why) = why {
        said["why"] = json!(why);
    }
    if !frame["session_id"].is_null() {
        said["text"] = frame["screen"].clone();
    }
    Ok(said)
}

/// The field of `terminal.input` that presses a key of the tool.
fn pressed(key: &str) -> Option<(&'static str, String)> {
    let named = match key {
        "Enter" => "enter",
        "Esc" => "escape",
        "Tab" => "tab",
        "Up" => "up",
        "Down" => "down",
        "Left" => "left",
        "Right" => "right",
        "Ctrl+C" => "ctrl_c",
        "Space" => return Some(("text", " ".to_owned())),
        digit if digit.len() == 1 && digit.bytes().all(|b| b.is_ascii_digit()) => {
            return Some(("text", digit.to_owned()));
        }
        _ => return None,
    };
    Some(("key", named.to_owned()))
}

/// Operation `type`: the words, then the key, then `{screen}` as it is after that. A paused ship types nothing: the
/// core lets a turn that runs finish, and its calls still come.
pub(crate) fn typed(ways: &Ways, agent: &str, input: &Value) -> Result<Value, Value> {
    if pause::is_paused() {
        return Err(refusal("paused", "Work is paused"));
    }
    let words = input["text"].as_str().filter(|text| !text.is_empty());
    let mut steps: Vec<(&str, String)> = words
        .map(|text| ("text", text.to_owned()))
        .into_iter()
        .collect();
    if let Some(key) = input["key"].as_str() {
        steps.push(pressed(key).ok_or_else(|| refusal("key", "there is no such key"))?);
    }
    frame(ways, agent)?;
    // One gesture after the other: words and Enter in one write are a paste to a program, which sends nothing.
    for (field, value) in steps {
        press(ways, agent, field, &value)?;
    }
    Ok(json!({ "screen": screen(ways, agent)? }))
}

/// One input against the screen as it is now; again while the core says that it took nothing.
fn press(ways: &Ways, agent: &str, field: &str, value: &str) -> Result<(), Value> {
    let mut tried = 1;
    loop {
        let frame = inspect(ways, agent)?;
        if frame["session_id"].is_null() {
            return Err(refusal("shut", "the agent's terminal is shut"));
        }
        let mut body = json!({ "agent_id": agent, "session_id": frame["session_id"],
            "screen_id": frame["screen_id"] });
        body[field] = json!(value);
        match (ways.core)("terminal.input", body) {
            Ok(_) => return Ok(()),
            Err(refused) if matches!(refused.code.as_str(), "busy" | "stale_screen") && tried < 20 => {
                tried += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(refused) => return Err(core_refusal(refused)),
        }
    }
}

#[cfg(test)]
#[path = "../tests/screen_tests.rs"]
mod tests;
