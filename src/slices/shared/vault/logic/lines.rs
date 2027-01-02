//! Taking from the vault: by the agent's tool, and for git over the ship's listener of the lines, with the token of
//! the agent's own line. Every taking is a line of the log.
//! On a computer that joined a ship the listener asks the ship: the keys and the log are there.
use super::{Failure, Vault, Written, fail, line, missing, unavailable};
use app_platform::access::lines::Holder;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// The reason is all the agent writes into the log: one line of at most so many characters.
const MAX_REASON: usize = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    name: String,
    #[serde(default)]
    reason: String,
    /// The answer as git's credential helper reads it.
    #[serde(default)]
    git: bool,
}

pub(super) fn app(vault: Arc<Vault>) -> Router {
    Router::new()
        .route("/take", post(take))
        .with_state(vault)
}

fn holder(vault: &Vault, headers: &HeaderMap) -> Result<Holder, Failure> {
    let found = vault.lines.holder(headers);
    found
        .map(|(holder, _)| holder)
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "This line's token is not valid"))
}

/// The ship's answer, its refusal in its words.
fn told((status, body): (u16, Value)) -> Result<Value, Failure> {
    match StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY) {
        StatusCode::OK => Ok(body),
        refused => Err((refused, Json(body))),
    }
}

/// The reason of the log: the agent's line, or that none was named.
fn reasoned(reason: &str) -> String {
    let line = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.chars().take(MAX_REASON).collect::<String>() {
        reason if reason.is_empty() => "no reason given".to_owned(),
        reason => reason,
    }
}

/// The taking for an agent on another computer: the status and the body it is told there.
pub(super) fn asked(
    vault: &Vault,
    agent: &str,
    task: Option<String>,
    name: &str,
    reason: &str,
) -> Value {
    match taken(vault, Some(agent), task, name, &reasoned(reason)) {
        Ok(body) => json!({ "status": 200, "body": body }),
        Err((status, Json(body))) => json!({ "status": status.as_u16(), "body": body }),
    }
}

/// The tool `save_key`: under what name it is saved, never the key; or why not. A new entry, or with `of` the one
/// kept, changed as the page changes it: what is not given stays.
pub(super) fn saved(vault: &Vault, agent: &str, input: &Value) -> Value {
    let word = |key: &str| input[key].as_str().unwrap_or_default().to_owned();
    let written = Written {
        name: word("name"),
        site: word("site"),
        login: word("login"),
        secret: word("secret"),
    };
    let of = word("of");
    let saved = match of.as_str() {
        "" => vault.add(written, Some(member(agent))),
        of => changed(vault, agent, of, written),
    };
    match saved {
        Ok(added) => {
            let name = added["name"].as_str().unwrap_or_default();
            json!({ "done": format!("Saved in the vault as \"{name}\".") })
        }
        Err((_, Json(why))) => json!({ "refused": why["error"] }),
    }
}

fn changed(vault: &Vault, agent: &str, of: &str, given: Written) -> Result<Value, Failure> {
    let id = super::id_of(vault, of).ok_or_else(super::missing)?;
    let entries = vault.book()?.entries;
    let kept = entries.into_iter().find(|e| e.id == id);
    let kept = kept.ok_or_else(super::missing)?;
    let or = |new: String, old: String| if new.trim().is_empty() { old } else { new };
    let written = Written {
        name: or(given.name, kept.name),
        site: or(given.site, kept.site),
        login: or(given.login, kept.login),
        secret: given.secret,
    };
    vault.replace(&id, written, Some(member(agent)))
}

/// The tool `take_key`: the key in words, or why not.
pub(super) fn tool(vault: &Vault, agent: &str, name: &str, reason: &str) -> Value {
    match taken(vault, Some(agent), None, name, &reasoned(reason)) {
        Ok(got) => {
            let login = got["login"].as_str().filter(|login| !login.is_empty());
            let login = login.map_or_else(String::new, |login| format!("login: {login}\n"));
            json!({ "done": format!("{login}{}", got["secret"].as_str().unwrap_or_default()) })
        }
        Err((_, Json(why))) => json!({ "refused": why["error"] }),
    }
}

async fn take(
    State(vault): State<Arc<Vault>>,
    headers: HeaderMap,
    Json(wanted): Json<Wanted>,
) -> Result<Response, Failure> {
    let holder = holder(&vault, &headers)?;
    let reason = reasoned(&wanted.reason);
    let got =
        match (vault.ship)(json!({ "agent": holder.agent, "name": wanted.name, "reason": reason }))
        {
            Some(answer) => told(answer.await)?,
            None => taken(
                &vault,
                Some(&holder.agent),
                holder.task,
                &wanted.name,
                &reason,
            )?,
        };
    if !wanted.git {
        return Ok(Json(got).into_response());
    }
    let login = got["login"].as_str().filter(|login| !login.is_empty());
    let secret = got["secret"].as_str().unwrap_or_default().trim_end();
    Ok(format!(
        "username={}\npassword={secret}\n",
        login.unwrap_or("x-access-token")
    )
    .into_response())
}

/// The secret of the entry of that id or name, only once the log says who took it and what for.
pub(super) fn taken(
    vault: &Vault,
    agent: Option<&str>,
    task: Option<String>,
    wanted: &str,
    reason: &str,
) -> Result<Value, Failure> {
    let name = wanted.trim().to_lowercase();
    let agent = agent.map(member);
    let (entry, secret) = vault.change(|book| {
        let entry = book
            .entries
            .iter()
            .find(|e| e.id == wanted || e.name.to_lowercase() == name);
        let entry = entry.ok_or_else(missing)?.clone();
        // Opened before the line: a key that cannot be given is not written as taken.
        let secret = vault.opened(&entry).ok_or_else(unavailable)?;
        let mut taken = line(&entry.id, "taken");
        taken.agent = agent;
        taken.task = task;
        taken.reason = Some(reason.to_owned());
        book.log.push(taken);
        Ok((entry, secret))
    })?;
    Ok(json!({ "name": entry.name, "login": entry.login, "secret": secret }))
}

/// A key the owner chose for git: a line end pasted after it is no part of it.
pub(super) fn for_owner(vault: &Vault, entry: &str, reason: &str) -> Option<Value> {
    let mut got = taken(vault, None, None, entry, reason).ok()?;
    got["secret"] = json!(got["secret"].as_str()?.trim_end());
    Some(got)
}

/// The member's name as the crew has it now, so the log still reads after they are gone.
fn member(id: &str) -> String {
    app_platform::documents::stored_member_name("shared/crew", id)
}

#[cfg(test)]
#[path = "../tests/lines.rs"]
mod tests;
