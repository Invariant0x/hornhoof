//! Files between the ship and an agent's disk, which the core keeps: what a tool of the ship lays there or takes from
//! there (`ports::agent_files`), and a file of the chat dropped on the terminal page.
use app_core::access::Principal;
use app_platform::ports::{
    agent_files::{Laid, Taken},
    incoming,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::{
    declare::{core_refusal, refusal, seat},
    ways::Ways,
};

/// What the core says of a file over the 20 MB it carries at once.
const TOO_LARGE: &str = "too_large";
/// The most bytes of a file's name.
const NAME: usize = 200;

/// One part of a path as the core takes it.
fn plain(name: &str) -> String {
    let safe = |c: char| {
        if c.is_control() || "/\\:".contains(c) {
            '_'
        } else {
            c
        }
    };
    let name: String = name.chars().map(safe).collect();
    let from = name.len().saturating_sub(NAME);
    let from = (from..=name.len()).find(|at| name.is_char_boundary(*at));
    let name = &name[from.unwrap_or_default()..];
    // The core keeps these names for itself.
    let own = ["aicore_start.md", "aicore_tools.md", ".kimi", ".agents"];
    match name {
        "" | "." | ".." => "file".to_owned(),
        name if own.contains(&name.to_ascii_lowercase().as_str()) => format!("_{name}"),
        name => name.to_owned(),
    }
}

/// Lays a file beside the agent's work: its path there, from the folder the agent works in.
fn put(ways: &Ways, agent: &str, name: &str, bytes: &[u8]) -> Result<String, Value> {
    seat(ways, agent)?;
    let body =
        json!({ "agent_id": agent, "name": plain(name), "data_base64": STANDARD.encode(bytes) });
    let said = (ways.core)("workspace.write", body).map_err(core_refusal)?;
    let path = said["path"].as_str().map(str::to_owned);
    path.ok_or_else(|| refusal("file", "the file could not be laid beside the agent's work"))
}

/// `agent_files::lay`.
pub(crate) fn lay(ways: &Ways, agent: &str, name: &str, bytes: &[u8]) -> Laid {
    put(ways, agent, name, bytes).map_err(|refused| {
        eprintln!("terminals: a file is not laid: {}", refused["code"]);
        match refused["code"].as_str() {
            Some(TOO_LARGE) => {
                "The file is larger than 20 MB, the most that can be laid at your computer."
            }
            _ => "The file could not be laid at your computer.",
        }
    })
}

/// `agent_files::fetch`: the name and the bytes of a file on the agent's disk, by the path the agent names.
pub(crate) fn fetch(ways: &Ways, agent: &str, path: &str) -> Taken {
    const NONE: &str = "There is no file at that path that can be taken.";
    const NOT_NOW: &str = "The file cannot be taken from your computer now. Try again later.";
    seat(ways, agent).map_err(|_| NOT_NOW)?;
    let path = path.strip_prefix("./").unwrap_or(path);
    let body = json!({ "agent_id": agent, "path": path });
    let said =
        (ways.core)("workspace.read", body).map_err(|refused| match refused.code.as_str() {
            TOO_LARGE => {
                "The file is larger than 20 MB, the most that can be taken from your computer."
            }
            "not_found" | "invalid_request" => NONE,
            _ => NOT_NOW,
        })?;
    let bytes = said["data_base64"]
        .as_str()
        .and_then(|data| STANDARD.decode(data).ok());
    let name = path.rsplit('/').next().unwrap_or(path).to_owned();
    Ok((name, bytes.ok_or(NOT_NOW)?))
}

/// A file of the chat with the agent, named by its line, laid beside the agent's work: its path there.
pub(crate) fn dropped(
    ways: &Ways,
    person: &Principal,
    agent: &str,
    line: &str,
) -> Result<String, Value> {
    let lost = || refusal("file", "the file is not in this talk");
    let (id, ..) = incoming::file_of(line).ok_or_else(lost)?;
    let (name, bytes) = (ways.carry)(person, agent, id).ok_or_else(lost)?;
    put(ways, agent, &name, &bytes)
}

#[cfg(test)]
#[path = "../tests/files_tests.rs"]
mod tests;
