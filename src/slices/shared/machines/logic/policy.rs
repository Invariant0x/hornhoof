//! What of this installation's providers the server of its fleet is given: the subscriptions of this container.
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
            | ("login" | "login/check" | "login/code" | "cancel", true)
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
        return Err(refusal(status, &data));
    }
    Ok(data)
}
/// Providers' refusal in the words a server passes on: what passes by itself or is the owner's to do stays told.
fn refusal(status: u16, data: &Value) -> Error {
    match data["code"].as_str() {
        Some(code) if code.starts_with("client_update_") => Error::NOT_FETCHED,
        _ if data["error"] == "owner_action_required" => Error::owner_action(data["kind"].as_str()),
        Some("busy") => Error::LETTER_RUNNING,
        Some("sign-in-stays") => Error::SIGN_IN_STAYS,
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

/// The limited local port and reply fields that the server of this fleet is answered from.
async fn profile_request(port: &Port, path: &str, body: Value) -> Result<Value> {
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
        _ => return Err(Error::DENIED),
    })
}

impl Directory {
    /// The server of the fleet is the owner of this container's subscriptions: what its screen does goes to the same port,
    /// signing in included, as it is typed. Nothing of it is written down here.
    pub(super) async fn fleet_provider(
        &self,
        _server: &str,
        path: &str,
        body: Value,
    ) -> Result<Value> {
        // A refusal of an order served here is `invalid`: `denied` is what an earlier version says of a word it does
        // not know, and the server tells the owner to update on it.
        let only = |keys: &[&str]| permitted(keys, &body).map_err(|_| Error::INVALID);
        let port = self.port().ok_or(Error::RUNTIME_NOT_READY)?;
        // F98: what a sign-in is carried in goes back as providers said it.
        if path == "profiles" && matches!(body["action"].as_str(), Some("take" | "put")) {
            only(&["action", "id", "last", "name", "kind", "package"])?;
            return invoke(&port, path, Some(body)).await;
        }
        if path == "profiles" {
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
            if let Some(window) = next["window"].as_u64() {
                reply["window"] = json!(window);
            }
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
        profile_request(&port, path, body).await
    }
}
