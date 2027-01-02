//! What a person who is not the captain saves of the crew: their own subscriptions, on their own computers, and
//! where the agents on them work. Everything else their screen sends is not taken, and the record's own rule
//! (`document::save`) is asked of the result as of any other.
use app_core::access::{Access, Delegated, Principal};
use axum::{Extension, Json, Router, extract::DefaultBodyLimit, http::StatusCode, routing::put};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Failure, KEY, fail};

/// What says where an agent works.
const BOUND: [&str; 4] = ["subscriptionId", "machineId", "model", "effort"];

pub(super) fn router() -> Router {
    Router::new()
        .route("/own", put(save))
        .layer(DefaultBodyLimit::max(app_platform::BODY_BYTES))
}

/// The row of a person, once: who has one keeps it. `true` when it was added.
pub(in super::super) fn write_in(members: &mut Vec<Value>, user: &Principal) -> bool {
    let new = !members.iter().any(|m| m["id"] == user.id.as_str());
    if new {
        members.push(json!({"id": user.id, "kind": "human", "name": user.name, "role": "Member"}));
    }
    new
}

/// The record as `user` leaves it who sends `sent`. `computers` are theirs by the fleet, as `(id, name)`.
fn own(old: &Value, sent: &Value, user: &Principal, computers: &[(String, String)]) -> Value {
    let list = |crew: &Value, key: &str| crew[key].as_array().cloned().unwrap_or_default();
    let theirs = |row: &Value| row["ownerId"] == user.id.as_str();
    let mut members = list(old, "members");
    // One who joined before the record held people from the start writes their own row.
    write_in(&mut members, user);
    let mut machines = list(old, "machines");
    for (id, name) in computers {
        match machines.iter_mut().find(|m| m["id"] == id.as_str()) {
            Some(machine) => machine["ownerId"] = json!(user.id),
            None => machines.push(
                json!({"id": id, "name": name, "platform": "Docker", "online": true, "ownerId": user.id}),
            ),
        }
    }
    let before = list(old, "subscriptions");
    let told = list(sent, "subscriptions");
    let mut subscriptions: Vec<Value> = before
        .iter()
        .filter_map(|row| match theirs(row) {
            true => told.iter().find(|s| theirs(s) && s["id"] == row["id"]),
            false => Some(row),
        })
        .cloned()
        .collect();
    let had = |id: &Value| before.iter().any(|s| theirs(s) && s["id"] == *id);
    subscriptions.extend(told.iter().filter(|s| theirs(s) && !had(&s["id"])).cloned());
    let sent_members = list(sent, "members");
    for agent in members
        .iter_mut()
        .filter(|m| m["kind"] == "agent" && had(&m["subscriptionId"]))
    {
        let Some(wanted) = sent_members.iter().find(|m| m["id"] == agent["id"]) else {
            continue;
        };
        // An agent of theirs goes to another of their subscriptions or to none, never onto somebody else's.
        let to = &wanted["subscriptionId"];
        if !(to.is_null() || subscriptions.iter().any(|s| theirs(s) && s["id"] == *to)) {
            continue;
        }
        if let Some(row) = agent.as_object_mut() {
            for key in BOUND {
                match wanted.get(key).filter(|value| !value.is_null()) {
                    Some(value) => row.insert(key.to_owned(), value.clone()),
                    None => row.remove(key),
                };
            }
        }
    }
    let mut next = old.clone();
    next["members"] = Value::Array(members);
    next["machines"] = Value::Array(machines);
    // As on the captain's screen: a hire goes with its subscription to the sign-in it has now, and one that waits
    // on a subscription taken away has nothing to be hired onto.
    for hire in next["hiring"].as_array_mut().into_iter().flatten() {
        let on = &hire["person"]["subscriptionId"];
        if had(on) {
            match subscriptions.iter().find(|s| s["id"] == *on) {
                Some(row) => hire["profileId"] = row["profileId"].clone(),
                None => hire["unfit"] = json!(true),
            }
        }
    }
    next["subscriptions"] = Value::Array(subscriptions);
    next
}

/// The computers of the fleet that are this person's now.
fn computers_of(user: &Principal) -> Result<Vec<(String, String)>, Failure> {
    let listed = app_platform::operations::call(
        "shared/machines",
        user,
        "fleet_machines",
        json!({}),
        super::super::resources(),
    )
    .map_err(|_| {
        fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "The computers cannot be read",
        )
    })?;
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    Ok(listed
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["owner"] == user.id.as_str() && m["revoked"] != true)
        .map(|m| (text(m, "id"), text(m, "name")))
        .collect())
}

fn stale() -> Failure {
    fail(StatusCode::CONFLICT, "Someone else has updated the data.")
}

/// Writes what `user` sends over the record their screen has `seen`: one written since then is not written over.
pub(super) fn commit_own(
    user: &Principal,
    sent: &Value,
    computers: &[(String, String)],
    seen: Option<&Value>,
) -> Result<Option<u64>, Failure> {
    // The record is written by the server for them: `own` has already taken only what is theirs.
    let writer = Principal {
        owner: true,
        ..user.clone()
    };
    let moved = std::cell::Cell::new(false);
    let written = app_platform::documents::commit_as(KEY, &writer, |old| {
        let mut as_read = old.clone();
        super::super::document::officer::mark(&mut as_read);
        moved.set(Some(&as_read) != seen);
        (!moved.get()).then(|| own(old, sent, user, computers))
    })
    .map_err(|(status, why)| fail(status, &why))?;
    if moved.get() {
        return Err(stale());
    }
    Ok(written)
}

/// What the screen's document client sends and reads back, as at `/state`.
#[derive(Deserialize)]
struct Sent {
    revision: u64,
    value: Value,
}

async fn save(
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
    Json(sent): Json<Sent>,
) -> Result<Json<Value>, Failure> {
    let user = access
        .user
        .filter(|_| delegated.is_none())
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "Sign in to the project"))?;
    let unread = || fail(StatusCode::SERVICE_UNAVAILABLE, "The crew cannot be read");
    let read = || app_platform::documents::read_records(&[KEY]).ok_or_else(unread);
    let seen = read()?;
    if seen.revisions.get(KEY).copied().unwrap_or(0) != sent.revision {
        return Err(stale());
    }
    let computers = computers_of(&user)?;
    let written = commit_own(&user, &sent.value, &computers, seen.values.get(KEY))?;
    let now = read()?;
    Ok(Json(json!({
        "revision": written.unwrap_or(sent.revision),
        "credits": now.credits,
        "value": now.values.get(KEY),
    })))
}

#[cfg(test)]
#[path = "../tests/own_tests.rs"]
mod tests;
