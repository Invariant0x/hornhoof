//! The tools of the agents over the computers with full access: which there are, and one command on one of them,
//! from its start to its end.
use super::hub::{Ask, Holder, PIECE, Said};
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

/// The computers an agent can work on, by name and system.
pub(super) fn computers(all: &[Value]) -> Value {
    let with: Vec<Value> = all
        .iter()
        .filter(|c| c["state"] == "on")
        .map(|c| json!({ "name": c["name"], "os": c["os"] }))
        .collect();
    json!({ "done": Value::from(with).to_string() })
}

/// One command. `ship` does one thing asked of the computers; `lay` and `fetch` are the agent's files
/// (`ports::agent_files`). Blocks until the command ends; a call broken off ends it.
pub(super) fn run(
    input: &Value,
    ship: impl Fn(&Holder, Ask) -> Said,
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
    let who = Holder {
        agent: agent.to_owned(),
    };
    let start = Ask::Run {
        computer: computer.to_owned(),
        command: command.to_owned(),
        stdin: given.is_some(),
        raw: kept.is_some(),
    };
    let (status, body) = ship(&who, start);
    let Some(id) = body["id"].as_str().filter(|_| status == 200) else {
        return refused(body["error"].clone());
    };
    if let Some(given) = given
        && let Err(why) = send(&ship, &who, id, &given)
    {
        return refused(why);
    }
    let mut out = Vec::new();
    let mut cut = false;
    let code = loop {
        if broken() {
            ship(&who, Ask::Stop { id: id.to_owned() });
            return refused("The call was broken off; the command is stopped.");
        }
        let (status, body) = ship(&who, Ask::Read { id: id.to_owned() });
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
            ship(&who, Ask::Stop { id: id.to_owned() });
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
        if quiet {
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

/// The input of the command, in pieces.
fn send(
    ship: &impl Fn(&Holder, Ask) -> Said,
    who: &Holder,
    id: &str,
    given: &[u8],
) -> Result<(), Value> {
    let mut left = given;
    loop {
        let (piece, rest) = left.split_at(left.len().min(PIECE));
        let ask = Ask::In {
            id: id.to_owned(),
            data: STANDARD.encode(piece),
            more: !rest.is_empty(),
        };
        match ship(who, ask) {
            // The computer takes it no faster.
            (429, _) => sleep(Duration::from_millis(100)),
            // The command ended without the rest: how is read.
            (410, _) => return Ok(()),
            (200, _) if rest.is_empty() => return Ok(()),
            (200, _) => left = rest,
            (_, body) => return Err(body["error"].clone()),
        }
    }
}
