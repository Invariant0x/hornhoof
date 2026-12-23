//! How an agent takes from the vault. Each running line of an agent has a token of its own, told the
//! address of a listener on this computer only; it dies with the line. Every taking is a line of the log.
//! On a computer that joined a ship the listener asks the ship: the keys and the log are there.
use super::{Entry, Failure, Vault, fail, line, missing, refused, unavailable};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rand_core::{OsRng, RngCore};
use serde::Deserialize;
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

/// Opens a line: its token and the address it takes from. The listener starts with the first one.
pub(super) fn open(vault: &Arc<Vault>, agent: &str, task: Option<&str>) -> Option<Value> {
    let url = vault
        .address
        .get_or_init(|| listen(vault.clone()))
        .clone()?;
    let mut bytes = [0u8; 32];
    OsRng.try_fill_bytes(&mut bytes).ok()?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let holder = Holder {
        agent: agent.to_owned(),
        task: task.map(str::to_owned),
    };
    vault.lines.lock().ok()?.insert(token.clone(), holder);
    Some(json!({ "url": url, "token": token }))
}

pub(super) fn close(vault: &Vault, token: &str) {
    if let Ok(mut lines) = vault.lines.lock() {
        lines.remove(token);
    }
}

fn listen(vault: Arc<Vault>) -> Option<String> {
    let runtime = tokio::runtime::Handle::try_current().ok()?;
    let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?;
    socket.set_nonblocking(true).ok()?;
    let url = format!("http://{}", socket.local_addr().ok()?);
    runtime.spawn(async move {
        if let Ok(socket) = tokio::net::TcpListener::from_std(socket) {
            let _ = axum::serve(socket, app(vault)).await;
        }
    });
    Some(url)
}

fn app(vault: Arc<Vault>) -> Router {
    Router::new()
        .route("/", get(list))
        .route("/take", post(take))
        .with_state(vault)
}

fn holder(vault: &Vault, headers: &HeaderMap) -> Result<Holder, Failure> {
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "));
    let lines = vault.lines.lock().map_err(|_| unavailable())?;
    token
        .and_then(|token| lines.get(token).cloned())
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

fn reasoned(reason: &str) -> Result<String, Failure> {
    let line = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    let reason: String = line.chars().take(MAX_REASON).collect();
    if reason.is_empty() {
        return Err(refused("Назовите причину (reason)"));
    }
    Ok(reason)
}

/// The list, or with a name the taking, for an agent on another computer: the status and the body it is told there.
pub(super) fn asked(
    vault: &Vault,
    agent: &str,
    task: Option<String>,
    name: Option<&str>,
    reason: &str,
) -> Value {
    let got = match name {
        None => entries(vault),
        Some(name) => {
            reasoned(reason).and_then(|reason| taken(vault, Some(agent), task, name, &reason))
        }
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
    let reason = reasoned(&wanted.reason)?;
    let got = match (vault.ship)(
        json!({ "agent": holder.agent, "name": wanted.name, "reason": reason }),
    ) {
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
    let entry = vault.change(|book| {
        let entry = book
            .entries
            .iter()
            .find(|e| e.id == wanted || e.name.to_lowercase() == name);
        let entry = entry.ok_or_else(missing)?.clone();
        let mut taken = line(&entry.id, "taken");
        taken.agent = agent;
        taken.task = task;
        taken.reason = Some(reason.to_owned());
        book.log.push(taken);
        Ok(entry)
    })?;
    let secret = vault.opened(&entry).ok_or_else(unavailable)?;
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
