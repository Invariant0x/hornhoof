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
                "chat" | "outcome" | "session" | "login" | "login/check" | "login/code" | "cancel",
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
                .filter(|e| app_core::EFFORTS.contains(e))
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
        .map(|p| fields(p, &["id", "name", "kind", "account", "mail", "plan"]))
        .collect();
    let active = catalog["active"]
        .as_str()
        .filter(|id| list.iter().any(|p| p["id"] == *id))
        .unwrap_or("");
    json!({"active":active,"profiles":list})
}

/// A chat or session of the server `from` as this computer runs it: the computer's own name for the agent, and what
/// goes to providers.
fn lent(from: &str, path: &str, body: &Value) -> Result<(String, Value)> {
    field(body, "expectedProfile")?;
    delegation::validate(path, body)?;
    let alias = delegation::local_id(from, field(body, "agentId")?);
    let mut private = body.clone();
    private["agentId"] = json!(alias);
    // F91: the ship's task is worked on here in a copy of that task.
    if body.get("taskId").is_some() {
        private["taskTurn"] = json!("work");
        private["received"] = json!(true);
    }
    Ok((alias, private))
}

/// The limited local port and reply fields that the server of this fleet is answered from.
async fn profile_request(port: &Port, from: &str, path: &str, body: Value) -> Result<Value> {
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
            let (alias, private) = lent(from, path, &body)?;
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
                delegation::session_response(&answer, &body, &alias)?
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
            let (_, private) = lent(server, "chat", &body)?;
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
        if path == "program" {
            return program_here(server, body).await;
        }
        if path == "profiles" {
            // F98: a sign-in goes out and comes in as it is; nothing of it is written down on the way.
            let keys: Option<&[&str]> = match body["action"].as_str() {
                Some("take") => Some(&["action", "id", "agent"]),
                Some("drop" | "spent") => Some(&["action", "id"]),
                Some("add-spent") => Some(&["action", "id", "spent"]),
                // `limit` is what a 2.0.24 sends with a moved sign-in; nothing reads it.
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
                    "add" => delegation::validate_add(&body)?,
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
                    "reason",
                    "method",
                    "url",
                    "code",
                    "submitted",
                    "client",
                    "version",
                ],
            ));
        }
        if path == "outcome" {
            // Read only: what this computer knows of a turn it ran. Nothing is ever sent by it.
            only(&["agent", "profile", "request", "turn", "letter"])?;
            let (profile, agent) = (field(&body, "profile")?, field(&body, "agent")?);
            // A letter that was at work while this computer was updated ran under the former name.
            let lent = [
                delegation::local_id(server, agent),
                delegation::former_id(server, profile, agent),
            ];
            return tokio::task::spawn_blocking(move || own_outcome(lent, body))
                .await
                .map_err(|_| Error::UNREACHABLE)?;
        }
        profile_request(&port, server, path, body).await
    }
}

/// A turn on this computer's own sign-in ran under the name lent to the agent here, one on the server's
/// subscription under the agent's own.
fn own_outcome(lent: [String; 2], mut body: Value) -> Result<Value> {
    let own = body["agent"].clone();
    let mut told = json!({ "outcome": "unknown" });
    let [now, former] = lent;
    for agent in [json!(now), json!(former), own] {
        body["agent"] = agent;
        let who = app_platform::documents::crew_principal("machines", "machines");
        told = app_platform::operations::call(
            "shared/providers",
            &who,
            "turn_outcome",
            body.clone(),
            super::super::resources(),
        )
        .map_err(|_| Error::UNREACHABLE)?;
        if told["outcome"] != "unknown" {
            break;
        }
    }
    Ok(told)
}

/// What the server asks of the core's program of this computer, or of providers about a turn on it.
async fn program_here(from: &str, mut body: Value) -> Result<Value> {
    lend_names(from, &mut body);
    if let Some(asked) = body.get("request") {
        let program = app_platform::aicore::ship().ok_or(Error::RUNTIME_NOT_READY)?;
        let (method, path) = program_request(asked).ok_or(Error::INVALID)?;
        let sent = Some(&asked["body"]).filter(|sent| !sent.is_null());
        let told = program.request(method, path, sent).await;
        let (status, said) = told.map_err(|_| Error::UNREACHABLE)?;
        return Ok(json!({ "status": status.as_u16(), "body": said }));
    }
    let told = tokio::task::spawn_blocking(move || {
        let (operation, input) = body.as_object()?.iter().next()?;
        let agent = input["agent"].as_str()?;
        let who = app_platform::documents::crew_principal(agent, agent);
        let resources = super::super::resources();
        if !["declare", "turn_ended"].contains(&operation.as_str()) {
            return None;
        }
        app_platform::operations::call(
            "shared/providers",
            &who,
            operation,
            input.clone(),
            resources,
        )
        .ok()
    });
    told.await.ok().flatten().ok_or(Error::INVALID)
}

/// Every place where the server names an agent to the program or to providers here gets that agent's name on
/// this computer. What comes back names turns alone.
fn lend_names(from: &str, body: &mut Value) {
    // `agent` or `agent:task`.
    let lent = |name: &str| {
        let (agent, rest) = name.split_at(name.find([':', '/']).unwrap_or(name.len()));
        format!("{}{rest}", delegation::local_id(from, agent))
    };
    for place in ["/request/body/agent", "/declare/agent", "/turn_ended/agent"] {
        if let Some(named) = body.pointer_mut(place)
            && let Some(name) = named.as_str()
        {
            *named = json!(lent(name));
        }
    }
    if let Some(path) = body.pointer_mut("/request/path")
        && let Some(name) = path.as_str().and_then(|p| p.strip_prefix("agents/"))
    {
        *path = json!(format!("agents/{}", lent(name)));
    }
}

/// A request of the program's protocol that another computer's ship may make: about agents, turns and events.
fn program_request(asked: &Value) -> Option<(Method, &str)> {
    let method = match asked["method"].as_str()? {
        "GET" => Method::GET,
        "PUT" => Method::PUT,
        "POST" => Method::POST,
        _ => return None,
    };
    let path = asked["path"].as_str()?;
    let kind = path.split(['/', '?']).next()?;
    let ours = matches!(kind, "agents" | "turns" | "events") && !path.contains("..");
    ours.then_some((method, path))
}

#[cfg(test)]
#[path = "../tests/refusal_tests.rs"]
mod refusal_tests;
