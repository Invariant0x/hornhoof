//! The terminal of an agent for the dispatcher and the first officer (see `contract/operations.json`): the whole screen,
//! and words or a key into it.

use super::api::{agents, crew, minutes, watches};
use app_core::{access::Principal, clock::now_ms};
use app_platform::{
    documents::{member_named, officer_of},
    operations::{self, OperationError, text},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[cfg(test)]
#[path = "../tests/terminal_tests.rs"]
mod tests;

/// The answer of `screen` of shared/terminals; no `text` where there is no terminal and its client left no words.
#[derive(Deserialize)]
struct Screen {
    text: Option<String>,
    state: String,
    since: u64,
    why: Option<String>,
}

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    let crew = crew().ok_or(OperationError::Internal)?;
    answer(&crew, op, &input, now_ms(), &|op, input| match op {
        "may" => operations::call("shared/crew", who, "may", input, super::resources()),
        _ => operations::call("shared/terminals", who, op, input, super::resources()),
    })
}

/// `ask`: an operation of a neighbour, `may` of shared/crew or one of shared/terminals.
fn answer(
    crew: &Value,
    op: &str,
    input: &Value,
    now: u64,
    ask: &dyn Fn(&str, Value) -> Result<Value, OperationError>,
) -> Result<Value, OperationError> {
    if op == "on_watch" {
        let asks = text(&input["agent"], "agent")?;
        let dispatcher = agents(crew).any(|agent| agent["id"] == asks && watches(agent));
        return Ok(json!({ "shown": dispatcher || officer_of(crew) == Some(asks) }));
    }
    let word = ask("may", json!({ "agent": input["agent"], "act": "terminal" }))?;
    if word["allowed"] != true {
        return Ok(json!({ "refused": "It takes the captain's word, not a member's." }));
    }
    let named = text(&input["who"], "who")?;
    let agent = member_named(crew, named).filter(|member| member["kind"] == "agent");
    let Some(agent) = agent.and_then(|agent| agent["id"].as_str()) else {
        return Ok(json!({ "refused": format!("No agent aboard is called {named}.") }));
    };
    let mut seen = match op {
        "look_terminal" => ask("screen", json!({ "agent": agent }))?,
        "type_terminal" => {
            let typed = json!({ "agent": agent, "text": input["text"], "key": input["key"] });
            ask("type", typed)?
        }
        _ => return Err(OperationError::UnknownOperation),
    };
    if let Some(why) = seen["refused"]["why"].as_str() {
        return Ok(json!({ "refused": why }));
    }
    if op == "type_terminal" {
        seen = seen["screen"].take();
    }
    let screen: Screen = serde_json::from_value(seen).map_err(|_| OperationError::Internal)?;
    let stood = if screen.since > 0 {
        format!(" for {} minutes", minutes(screen.since, now))
    } else {
        String::new()
    };
    let why = screen.why.map(|why| format!(", {why}")).unwrap_or_default();
    let shown = screen.text.unwrap_or_default();
    Ok(json!({ "done": format!("{}{stood}{why}\n\n{shown}", screen.state) }))
}
