//! What of this installation's providers the server of its fleet is given: the subscriptions of this container, and sessions under a name of
//! their own.
use super::{
    Error, Result,
    delegation::{self, field, permitted},
    directory::Directory,
};
use app_platform::ports::{Caller, Port};
use axum::http::Method;
use serde_json::{Value, json};

fn fields(body: &Value, keys: &[&str]) -> Value {
    let mut out = json!({});
    for key in keys {
        if let Some(v) = body.get(*key).filter(|v| !v.is_object() && !v.is_array()) {
            out[*key] = v.clone()
        }
    }
    out
}

pub fn safe_path(path: &str, post: bool) -> bool {
    matches!(
        (path, post),
        ("profiles", _)
            | ("rates" | "tokens" | "models", true)
            | (
                "chat" | "session" | "login" | "login/check" | "login/code" | "cancel",
                true
            )
    )
}
fn short(v: &Value, max: usize) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control))
}
fn rate_groups(data: &Value) -> Option<Value> {
    let rows = data.get("groups")?.as_array()?;
    Some(Value::Array(
        rows.iter()
            .filter_map(|group| {
                let name = short(&group["name"], 64)?;
                let windows = group["windows"].as_array()?;
                Some(json!({"name":name,"windows":windows.iter().take(16)
                    .map(|w| fields(w, &["minutes", "percent", "reset"])).collect::<Vec<_>>()}))
            })
            .take(16)
            .collect(),
    ))
}
/// The spent tokens of a subscription: the four periods by their names, numbers only.
fn tokens(data: &Value) -> Value {
    let mut out = fields(data, &["available", "counting", "unread"]);
    for period in ["today", "week", "month", "all"] {
        if let Some(sums) = data.get(period) {
            out[period] = fields(sums, &["input", "output", "cacheRead", "cacheWrite"]);
        }
    }
    out
}
fn models(data: &Value) -> Result<Value> {
    let rows = data["models"].as_array().ok_or(Error::UNREACHABLE)?;
    let list: Vec<_> = rows
        .iter()
        .filter_map(|m| {
            let efforts: Vec<_> = m["efforts"]
                .as_array()?
                .iter()
                .filter_map(|e| short(e, 32))
                .filter(|e| matches!(*e, "low" | "medium" | "high" | "xhigh"))
                .take(16)
                .collect();
            Some(
                json!({"id":short(&m["id"], 128)?,"name":short(&m["name"], 128)?,
                "efforts":efforts,"default":m["default"].as_bool()?}),
            )
        })
        .take(120)
        .collect();
    Ok(json!({"models":list}))
}
pub(super) async fn invoke(port: &Port, path: &str, body: Option<Value>) -> Result<Value> {
    // A question about the catalogue or a profile's limits is a read; everything else changes something.
    let method = if matches!(
        (path, body.is_some()),
        ("profiles", false) | ("rates" | "tokens" | "models", true)
    ) {
        Method::GET
    } else {
        Method::POST
    };
    let (status, data) = port
        .call("shared/providers", method, path, Caller::Delegated, body)
        .await
        .map_err(|_| Error::UNREACHABLE)?;
    let status = status.as_u16();
    if !(200..=299).contains(&status) {
        // A refusal of keystrokes keeps its code: the terminal words it as at home.
        if path == "session"
            && let Some(code) = data["error"].as_str()
            && let Some(refused) = Error::keystrokes(status, code)
        {
            return Err(refused);
        }
        return Err(refusal(status, &data));
    }
    Ok(data)
}
/// Providers' refusal in the words a server passes on: what passes by itself or is the owner's to do stays told.
fn refusal(status: u16, data: &Value) -> Error {
    match data["code"].as_str() {
        Some("busy") => Error::LETTER_RUNNING,
        Some("outcome_unknown") => Error::OUTCOME_UNKNOWN,
        Some("local-address") => Error::LOCAL_ADDRESS,
        Some("no-connection") => Error::NO_CONNECTION,
        Some("key-refused") => Error::KEY_REFUSED,
        Some(code) if code.starts_with("client_update_") => Error::NOT_FETCHED,
        _ if data["error"] == "owner_action_required" => Error::owner_action(data["kind"].as_str()),
        _ => Error::provider(status),
    }
}
pub async fn catalog(port: &Port) -> Result<Value> {
    let catalog = invoke(port, "profiles", None).await?;
    if !catalog["profiles"].is_array() {
        return Err(Error::UNREACHABLE);
    }
    Ok(catalog)
}

pub fn profiles(catalog: &Value) -> Value {
    let list: Vec<_> = catalog["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        // Only the kinds another computer can use: a profile of any other kind (codex_api) is neither offered nor listed.
        .filter(|p| p["kind"].as_str().is_some_and(delegation::provider))
        .map(|p| {
            fields(
                p,
                &[
                    "id", "name", "kind", "calls", "limit", "week", "account", "mail", "plan",
                ],
            )
        })
        .collect();
    let active = catalog["active"]
        .as_str()
        .filter(|id| list.iter().any(|p| p["id"] == *id))
        .unwrap_or("");
    json!({"active":active,"profiles":list})
}

/// The limited local port and reply fields that the server of this fleet is answered from.
/// A lent chat or session as this computer runs it: the body without `runtime`, the computer's own name
/// for the agent, and what goes to providers.
fn lent(from: &str, grant: &str, path: &str, body: Value) -> Result<(Value, String, Value)> {
    // `runtime` is the word of our own client of a machine of the fleet, at home: what a peer writes there is not forwarded.
    let body = delegation::without_runtime(body);
    let profile = field(&body, "expectedProfile")?;
    // F91: a computer of the fleet runs its own ship's task in a copy of that task; a borrowed
    // subscription's computer never does.
    let ships = grant == delegation::FLEET;
    delegation::validate_for(path, &body, ships)?;
    let original = body["agentId"].as_str().unwrap_or("standalone");
    let alias = delegation::local_id(from, grant, profile, original);
    let mut private = delegation::lent_body(&body, &alias);
    if ships && body.get("taskId").is_some() {
        private["taskId"] = body["taskId"].clone();
        private["taskTurn"] = json!("work");
        private["received"] = json!(true);
    }
    Ok((body, alias, private))
}

async fn profile_request(
    port: &Port,
    from: &str,
    grant: &str,
    path: &str,
    body: Value,
) -> Result<Value> {
    Ok(match path {
        "rates" => {
            permitted(&["expectedProfile"], &body)?;
            field(&body, "expectedProfile")?;
            let data = invoke(port, path, Some(body)).await?;
            let mut result = fields(&data, &["available", "status", "spent"]);
            if let Some(groups) = rate_groups(&data) {
                result["groups"] = groups;
            }
            if let Some(windows) = data.get("windows").and_then(Value::as_array) {
                result["windows"] = Value::Array(
                    windows
                        .iter()
                        .map(|entry| fields(entry, &["minutes", "percent", "reset"]))
                        .collect(),
                );
            }
            result
        }
        "tokens" => {
            permitted(&["expectedProfile", "since"], &body)?;
            field(&body, "expectedProfile")?;
            tokens(&invoke(port, path, Some(body)).await?)
        }
        "models" => {
            permitted(&["expectedProfile"], &body)?;
            field(&body, "expectedProfile")?;
            models(&invoke(port, path, Some(body)).await?)?
        }
        "chat" | "session" => {
            let (body, alias, private) = lent(from, grant, path, body)?;
            let answer = invoke(port, path, Some(private)).await?;
            if path == "chat" {
                json!({"reply":field(&answer,"reply")?})
            } else if body["action"] == "facts" {
                fields(
                    &answer,
                    &[
                        "model",
                        "effort",
                        "modelSource",
                        "effortSource",
                        "via",
                        "confirmedAt",
                    ],
                )
            } else if body["action"] == "screen" {
                fields(&answer, &["question", "screen"])
            } else if body["action"] == "press" {
                json!({"pressed":answer["pressed"] == true})
            } else if body["action"] == "input" {
                json!({"accepted":answer["accepted"].as_u64(),"seq":answer["seq"].as_u64()})
            } else {
                let mut view = delegation::session_response(&answer, &body, &alias)?;
                if grant == delegation::FLEET {
                    view["write"] = json!(answer["write"] == true);
                }
                view
            }
        }
        _ => return Err(Error::DENIED),
    })
}

/// What the ship is told of a task's turn that did not run: providers' code, and its `reason`.
fn turn_refusal(status: u16, data: &Value) -> Value {
    let mut told = refusal(status, data).message();
    if let Some(reason) = data["reason"].as_str().filter(|r| r.len() <= 64) {
        told["reason"] = json!(reason);
    }
    told
}

impl Directory {
    /// F91: the turn of an order with a task. A refusal keeps providers' own word (`reason`), so the ship
    /// can say why the turn did not run.
    pub(super) async fn ship_turn(&self, server: &str, body: Value) -> (u16, Value) {
        let asked = async {
            let port = self.port().ok_or(Error::RUNTIME_NOT_READY)?;
            field(&body, "agentId")?;
            let (_, _, private) = lent(server, delegation::FLEET, "chat", body)?;
            port.call(
                "shared/providers",
                Method::POST,
                "chat",
                Caller::Delegated,
                Some(private),
            )
            .await
            .map_err(|_| Error::UNREACHABLE)
        };
        match asked.await {
            Ok((status, data)) if status.is_success() => match field(&data, "reply") {
                Ok(reply) => (200, json!({ "reply": reply })),
                Err(error) => (error.0.as_u16(), error.message()),
            },
            Ok((status, data)) => {
                let told = turn_refusal(status.as_u16(), &data);
                // Nothing to tell the person by: the cause stays in this computer's log.
                if told == json!({"error": "provider"}) {
                    // Hidden first: a cut could leave the tail of a key.
                    let said = data["error"].as_str().unwrap_or_default();
                    let said: String = app_core::secrets::hide(said, "***")
                        .chars()
                        .take(200)
                        .collect();
                    self.client_note(&format!("providers refused a turn: {status} {said}"));
                }
                (status.as_u16(), told)
            }
            Err(error) => (error.0.as_u16(), error.message()),
        }
    }

    /// The server of the fleet is the owner of this container's subscriptions: what its screen does goes to the same port,
    /// signing in included, as it is typed. Nothing of it is written down here.
    pub(super) async fn fleet_provider(
        &self,
        server: &str,
        path: &str,
        body: Value,
    ) -> Result<Value> {
        let port = self.port().ok_or(Error::RUNTIME_NOT_READY)?;
        // A refusal of an order served here is `invalid`: `denied` is what an earlier version says of a word it does
        // not know, and the server tells the owner to update on it.
        let only = |keys: &[&str]| permitted(keys, &body).map_err(|_| Error::INVALID);
        if path == "profiles" {
            // F98: a sign-in goes out and comes in as it is; nothing of it is written down on the way.
            let keys: Option<&[&str]> = match body["action"].as_str() {
                Some("take" | "drop" | "spent") => Some(&["action", "id"]),
                Some("add-spent") => Some(&["action", "id", "spent"]),
                Some("put") => {
                    Some(&["action", "id", "kind", "name", "limit", "files", "settings"])
                }
                _ => None,
            };
            if let Some(keys) = keys {
                only(keys)?;
                return invoke(&port, path, Some(body)).await;
            }
            let next = if body.is_null() {
                catalog(&port).await?
            } else {
                match field(&body, "action")? {
                    "add" => delegation::validate_add(&body, true)?,
                    "delete" | "sign-out" => only(&["action", "id"])?,
                    _ => return Err(Error::INVALID),
                }
                invoke(&port, path, Some(body)).await?
            };
            let mut reply = profiles(&next);
            reply["allowNew"] = json!(true);
            return Ok(reply);
        }
        if matches!(path, "login" | "login/check" | "login/code" | "cancel") {
            let code: &[&str] = if path == "login/code" { &["code"] } else { &[] };
            only(&[&["expectedProfile", "attempt"], code].concat())?;
            let data = invoke(&port, path, Some(body)).await?;
            return Ok(fields(
                &data,
                &[
                    "status",
                    "method",
                    "url",
                    "code",
                    "submitted",
                    "client",
                    "version",
                ],
            ));
        }
        if matches!(path, "chat" | "session") {
            field(&body, "agentId")?;
        }
        profile_request(&port, server, delegation::FLEET, path, body).await
    }
}

#[cfg(test)]
#[path = "../tests/refusal_tests.rs"]
mod refusal_tests;
