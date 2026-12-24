//! How an agent takes from the vault. Each running line of an agent has a token of its own, told the
//! address of a listener on this computer only; it dies with the line. Every taking is a line of the log.
//! On a computer that joined a ship the listener asks the ship: the keys and the log are there.
use super::{Entry, Failure, Vault, fail, line, missing, refused, unavailable};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// The reason is all the agent writes into the log: one line of at most so many characters.
const MAX_REASON: usize = 200;

/// Whose line a token is.
#[derive(Clone)]
pub(super) struct Holder {
    agent: String,
    task: Option<String>,
}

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

/// Opens a line: its token and the address it takes from.
pub(super) fn open(vault: &Arc<Vault>, agent: &str, task: Option<&str>) -> Option<Value> {
    let holder = Holder {
        agent: agent.to_owned(),
        task: task.map(str::to_owned),
    };
    vault.lines.open(holder, || app(vault.clone()))
}

pub(super) fn close(vault: &Vault, token: &str) {
    vault.lines.close(token);
}

fn app(vault: Arc<Vault>) -> Router {
    Router::new()
        .route("/", get(list))
        .route("/take", post(take))
        .route("/notes", get(read_notes).post(save_notes))
        .with_state(vault)
}

fn holder(vault: &Vault, headers: &HeaderMap) -> Result<Holder, Failure> {
    let found = vault.lines.holder(headers);
    found
        .map(|(holder, _)| holder)
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "Токен этой линии не действует"))
}

async fn list(State(vault): State<Arc<Vault>>, headers: HeaderMap) -> Result<Json<Value>, Failure> {
    let holder = holder(&vault, &headers)?;
    if let Some(answer) = (vault.ship)(json!({ "agent": holder.agent })) {
        return told(answer.await).map(Json);
    }
    entries(&vault).map(Json)
}

fn entries(vault: &Vault) -> Result<Value, Failure> {
    let entries: Vec<Value> = vault.book()?.entries.iter().map(Entry::shown).collect();
    Ok(json!({ "entries": entries }))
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
        reason if reason.is_empty() => "причина не названа".to_owned(),
        reason => reason,
    }
}

/// F99: the agent's own notes, one text in a file of its own.
#[derive(Default, Serialize, Deserialize)]
struct Notes {
    /// When it was written: a later reset of the agent's memory forgets it.
    at: u64,
    text: String,
}

/// Small enough to cross from a joined computer in one command, however it is escaped.
const MAX_NOTES: usize = 32 * 1024;

/// The notes read, or with a text rewritten whole. Nothing of it goes into the log of keys.
fn noted(vault: &Vault, agent: &str, text: Option<&str>) -> Result<String, Failure> {
    let file = format!("vault/notes/{agent}.json");
    if let Some(text) = text {
        if text.len() > MAX_NOTES {
            return Err(refused("Заметки длиннее 32 КБ"));
        }
        let at = app_core::clock::now_ms();
        let notes = Notes {
            at,
            text: text.to_owned(),
        };
        let kept = vault.store.write_json(&file, &notes);
        return kept.map(|()| notes.text).map_err(|_| unavailable());
    }
    let notes = vault.store.read_json::<Notes>(&file);
    let notes = notes.map_err(|_| unavailable())?.unwrap_or_default();
    let forgotten = notes.at < app_core::exclusion::memory_reset_at(agent);
    Ok(if forgotten { String::new() } else { notes.text })
}

/// The same for a line of this computer: on one that joined a ship they are kept there.
async fn notes(vault: &Arc<Vault>, agent: String, text: Option<String>) -> Result<String, Failure> {
    let wanted = text.clone().map_or(Value::Bool(true), Value::String);
    if let Some(answer) = (vault.ship)(json!({ "agent": agent, "notes": wanted })) {
        let body = told(answer.await)?;
        // A ship that knows no notes answers with its list of keys: that is no saving.
        return body["text"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(unavailable);
    }
    let vault = vault.clone();
    tokio::task::spawn_blocking(move || noted(&vault, &agent, text.as_deref()))
        .await
        .map_err(|_| unavailable())?
}

async fn read_notes(
    State(vault): State<Arc<Vault>>,
    headers: HeaderMap,
) -> Result<String, Failure> {
    let holder = holder(&vault, &headers)?;
    notes(&vault, holder.agent, None).await
}

async fn save_notes(
    State(vault): State<Arc<Vault>>,
    headers: HeaderMap,
    text: String,
) -> Result<(), Failure> {
    let holder = holder(&vault, &headers)?;
    notes(&vault, holder.agent, Some(text)).await?;
    Ok(())
}

/// The list, or with a name the taking, for an agent on another computer: the status and the body it is told there.
pub(super) fn asked(
    vault: &Vault,
    agent: &str,
    task: Option<String>,
    name: Option<&str>,
    reason: &str,
    notes: Option<&Value>,
) -> Value {
    let got = match (notes, name) {
        (Some(notes), _) => noted(vault, agent, notes.as_str()).map(|text| json!({ "text": text })),
        (None, None) => entries(vault),
        (None, Some(name)) => taken(vault, Some(agent), task, name, &reasoned(reason)),
    };
    match got {
        Ok(body) => json!({ "status": 200, "body": body }),
        Err((status, Json(body))) => json!({ "status": status.as_u16(), "body": body }),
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

/// The member's name as the crew has it now, so the log still reads after they are gone.
fn member(id: &str) -> String {
    app_platform::documents::read_records(&["shared/crew"])
        .and_then(|records| {
            let members = records.values.get("shared/crew")?["members"].as_array()?;
            let member = members.iter().find(|m| m["id"] == id)?;
            member["name"].as_str().map(str::to_owned)
        })
        .unwrap_or_else(|| id.to_owned())
}

#[cfg(test)]
#[path = "../tests/lines.rs"]
mod tests;
