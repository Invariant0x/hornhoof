//! The tools of the agents over the computers with full access: which there are, and one command on one of them,
//! from its start to its end.
use super::hub::{Ask, PIECE, Said};
use app_platform::ports::agent_files::{Laid, Taken};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{thread::sleep, time::Duration};

/// The most of a command's output that is told; more is what `output` is for.
const TOLD: usize = 8 * 1024;
/// The largest file laid at an agent's computer (the core's limit).
const FILE: usize = 20 << 20;
const CUT: &str = "[The beginning is cut off; `output` lays the whole as a file.]\n";

fn refused(words: impl Into<Value>) -> Value {
    json!({ "refused": words.into() })
}

/// The project's computers, by name and system, and whether an agent can work on each. One no name was heard
/// of cannot be named in a command and is left out.
pub(super) fn computers(all: &[Value]) -> Value {
    let named: Vec<Value> = all
        .iter()
        .filter(|c| c["name"].as_str().is_some_and(|name| !name.is_empty()))
        .map(|c| {
            let access = match c["state"].as_str() {
                Some("asked") => "waiting",
                other => other.unwrap_or("off"),
            };
            json!({ "name": c["name"], "os": c["os"], "access": access })
        })
        .collect();
    json!({ "done": Value::from(named).to_string() })
}

/// One command. `ship` does one thing asked of the computers; `lay` and `fetch` are the agent's files
/// (`ports::agent_files`). Blocks until the command ends; a call broken off ends it.
pub(super) fn run(
    input: &Value,
    ship: impl Fn(&str, Ask) -> Said,
    lay: impl Fn(&str, &str, &[u8]) -> Laid,
    fetch: impl Fn(&str, &str) -> Taken,
    broken: impl Fn() -> bool,
) -> Value {
    let word = |key: &str| input[key].as_str().filter(|w| !w.is_empty());
    let (Some(agent), Some(computer), Some(command)) =
        (word("agent"), word("computer"), word("command"))
    else {
        return refused("It takes a computer and a command.");
    };
    let given = match word("input") {
        Some(path) => match fetch(agent, path) {
            Ok((_, bytes)) => Some(bytes),
            Err(words) => return refused(words),
        },
        None => None,
    };
    let kept = word("output");
    let start = Ask::Run {
        computer: computer.to_owned(),
        command: command.to_owned(),
        stdin: given.is_some(),
        raw: kept.is_some(),
    };
    let (status, body) = ship(agent, start);
    let Some(id) = body["id"].as_str().filter(|_| status == 200) else {
        return refused(body["error"].clone());
    };
    let mut left = given.as_deref();
    let mut out = Vec::new();
    let mut cut = false;
    let code = loop {
        if broken() {
            ship(agent, Ask::Stop { id: id.to_owned() });
            return refused("The call was broken off; the command is stopped.");
        }
        let pushed = match push(&ship, agent, id, &mut left) {
            Ok(pushed) => pushed,
            Err(why) => return refused(why),
        };
        let (status, body) = ship(agent, Ask::Read { id: id.to_owned() });
        if status != 200 {
            return refused(body["error"].clone());
        }
        let data = body["data"].as_str().and_then(|d| STANDARD.decode(d).ok());
        let data = data.unwrap_or_default();
        let quiet = data.is_empty();
        out.extend(data);
        if kept.is_none() {
            let over = out.len().saturating_sub(TOLD);
            cut |= over > 0;
            out.drain(..over);
        } else if out.len() > FILE {
            // Held no further than it could be laid: the rest would only fill the ship's memory.
            ship(agent, Ask::Stop { id: id.to_owned() });
            return refused(
                "The output is larger than 20 MB, the most that can be laid at your computer.",
            );
        }
        if body["done"] == true {
            match body["code"].as_i64() {
                Some(code) => break code,
                None => return refused(body["error"].clone()),
            }
        }
        if quiet && !pushed {
            sleep(Duration::from_millis(150));
        }
    };
    let text = String::from_utf8_lossy(&out);
    match kept {
        None => {
            let first = if cut { CUT } else { "" };
            json!({ "done": format!("{first}{text}\nexit {code}") })
        }
        Some(_) if code != 0 => refused(format!("The command ended with exit {code}.")),
        Some(name) => match lay(agent, name, &out) {
            Ok(path) => json!({ "done": path }),
            Err(words) => refused(words),
        },
    }
}

/// Sends one piece of command input and returns whether the hub accepted it.
fn push(
    ship: &impl Fn(&str, Ask) -> Said,
    agent: &str,
    id: &str,
    left: &mut Option<&[u8]>,
) -> Result<bool, Value> {
    let Some(bytes) = *left else {
        return Ok(false);
    };
    let (piece, rest) = bytes.split_at(bytes.len().min(PIECE));
    let ask = Ask::In {
        id: id.to_owned(),
        data: STANDARD.encode(piece),
        more: !rest.is_empty(),
    };
    match ship(agent, ask) {
        // The computer takes it no faster.
        (429, _) => Ok(false),
        // The command ended without the rest: how is read.
        (410, _) => {
            *left = None;
            Ok(false)
        }
        (200, _) => {
            *left = (!rest.is_empty()).then_some(rest);
            Ok(true)
        }
        (_, body) => Err(body["error"].clone()),
    }
}
