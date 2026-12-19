//! Provider delegation is local policy, separate from signed presence.
//! Only designated profiles and read-only per-grant sessions are delegated.
use super::{
    Error, Result,
    delegation::{self, field, permitted},
    directory::{Directory, Peer},
    protocol::{digest, now},
};
use app_platform::ports::{Caller, Port};
use axum::http::Method;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub struct Attempt {
    peer: String,
    grant: String,
    profile: String,
    ticket: String,
    expires: u64,
}
type Reply = Result<(u16, Value)>;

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
            | ("rates" | "models", true)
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
async fn invoke(port: &Port, path: &str, body: Option<Value>) -> Result<Value> {
    // A question about the catalogue or a profile's limits is a read; everything else changes something.
    let method = if matches!(
        (path, body.is_some()),
        ("profiles", false) | ("rates" | "models", true)
    ) {
        Method::GET
    } else {
        Method::POST
    };
    let (status, data) = port
        .call("workspace/providers", method, path, Caller::Delegated, body)
        .await
        .map_err(|_| Error::UNREACHABLE)?;
    let status = status.as_u16();
    if !(200..=299).contains(&status) {
        return Err(Error::provider(status));
    }
    Ok(data)
}
pub async fn catalog(port: &Port) -> Result<Value> {
    let catalog = invoke(port, "profiles", None).await?;
    if !catalog["profiles"].is_array() {
        return Err(Error::UNREACHABLE);
    }
    Ok(catalog)
}

pub fn profiles(catalog: &Value, approved: Option<&BTreeSet<String>>) -> Value {
    let list: Vec<_> = catalog["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| {
            p["id"]
                .as_str()
                .is_some_and(|id| approved.is_none_or(|allowed| allowed.contains(id)))
        })
        .map(|p| fields(p, &["id", "name", "kind", "calls", "limit", "week"]))
        .collect();
    let active = catalog["active"]
        .as_str()
        .filter(|id| list.iter().any(|p| p["id"] == *id))
        .unwrap_or("");
    json!({"active":active,"profiles":list})
}
fn delegated_profiles(catalog: &Value, peer: &Peer) -> Value {
    let mut reply = profiles(catalog, Some(&peer.profiles));
    if let Some(selected) = peer.selected.as_deref().filter(|id| {
        !id.is_empty()
            && peer.profiles.contains(*id)
            && reply["profiles"]
                .as_array()
                .is_some_and(|list| list.iter().any(|p| p["id"] == *id))
    }) {
        reply["active"] = json!(selected);
    }
    reply["allowNew"] = json!(peer.allow_new);
    reply["allowLocalModels"] = json!(peer.allow_new && peer.allow_local_models);
    reply
}
fn allowed<'a>(profiles: &BTreeSet<String>, body: &'a Value, key: &str) -> Result<&'a str> {
    let profile = field(body, key)?;
    if !profiles.contains(profile) {
        return Err(Error::DENIED);
    }
    Ok(profile)
}

impl Directory {
    pub async fn cancel_login(&self, port: &Port, peer: &str, grant: &str) {
        let mut current = self.auth.lock().await;
        if let Some(a) = current
            .as_ref()
            .filter(|a| a.peer == peer && a.grant == grant)
        {
            let _ = invoke(
                port,
                "cancel",
                Some(json!({"expectedProfile":a.profile,"attempt":a.ticket})),
            )
            .await;
            *current = None;
        }
    }

    pub async fn dispatch(
        &self,
        port: &Port,
        from: &str,
        grant: &str,
        path: &str,
        body: Option<Value>,
    ) -> Reply {
        if !safe_path(path, body.is_some()) {
            return Err(Error::DENIED);
        }
        let peer = self.approved(from, grant)?;
        let body = body.unwrap_or(Value::Null);
        if body.to_string().len() > 65536 {
            return Err(Error::INVALID);
        }
        let output = match path {
            "profiles" => {
                let result = match body.get("action").and_then(Value::as_str) {
                    None if body.is_null() => catalog(port).await?,
                    Some("select") => {
                        permitted(&["action", "id"], &body)?;
                        let id = allowed(&peer.profiles, &body, "id")?.to_owned();
                        let next = invoke(port, "profiles", Some(body)).await?;
                        if field(&next, "active")? != id
                            || !next["profiles"]
                                .as_array()
                                .is_some_and(|rows| rows.iter().any(|p| p["id"] == id))
                        {
                            return Err(Error::DENIED);
                        }
                        self.update(|book| {
                            let target = book
                                .peers
                                .get_mut(from)
                                .filter(|p| p.grant == grant && p.profiles.contains(&id))
                                .ok_or(Error::DENIED)?;
                            target.selected = Some(id.clone());
                            Ok(())
                        })?;
                        next
                    }
                    Some("add") if peer.allow_new => {
                        delegation::validate_add(&body, peer.allow_local_models)?;
                        let requested = field(&body, "kind")?.to_owned();
                        let previous = catalog(port).await?;
                        let current = self.approved(from, grant)?;
                        if !current.allow_new
                            || (requested == "local_model" && !current.allow_local_models)
                        {
                            return Err(Error::DENIED);
                        }
                        let next = invoke(port, "profiles", Some(body)).await?;
                        let id = field(&next, "active")?;
                        if !id.starts_with('p')
                            || id.len() < 2
                            || id.len() > 40
                            || !id[1..].bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
                            || previous["profiles"]
                                .as_array()
                                .is_none_or(|rows| rows.iter().any(|p| p["id"] == id))
                            || !next["profiles"].as_array().is_some_and(|rows| {
                                rows.iter().any(|p| p["id"] == id && p["kind"] == requested)
                            })
                        {
                            return Err(Error::DENIED);
                        }
                        self.update(|book| {
                            let target = book
                                .peers
                                .get_mut(from)
                                .filter(|p| {
                                    p.grant == grant
                                        && p.allow_new
                                        && (requested != "local_model" || p.allow_local_models)
                                })
                                .ok_or(Error::DENIED)?;
                            target.profiles.insert(id.to_string());
                            target.selected = Some(id.to_string());
                            Ok(())
                        })?;
                        next
                    }
                    _ => return Err(Error::DENIED),
                };
                delegated_profiles(&result, &self.approved(from, grant)?)
            }
            "rates" => {
                permitted(&["expectedProfile"], &body)?;
                allowed(&peer.profiles, &body, "expectedProfile")?;
                let data = invoke(port, path, Some(body)).await?;
                let mut result = fields(&data, &["available", "status"]);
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
            "models" => {
                permitted(&["expectedProfile"], &body)?;
                allowed(&peer.profiles, &body, "expectedProfile")?;
                models(&invoke(port, path, Some(body)).await?)?
            }
            "chat" | "session" => {
                let profile = allowed(&peer.profiles, &body, "expectedProfile")?;
                delegation::validate(path, &body)?;
                let original = body["agentId"].as_str().unwrap_or("standalone");
                let alias = delegation::local_id(from, grant, profile, original);
                let mut private = body.clone();
                private["agentId"] = json!(alias);
                if private.to_string().len() > 65536 {
                    return Err(Error::provider(413));
                }
                let answer = invoke(port, path, Some(private)).await?;
                if path == "chat" {
                    json!({"reply":field(&answer,"reply")?})
                } else {
                    delegation::session_response(&answer, &body, &alias)?
                }
            }
            "login" | "login/check" | "login/code" | "cancel" => {
                let mut pending = self.auth.try_lock().map_err(|_| Error::CONFLICT)?;
                if pending.as_ref().is_some_and(|a| a.expires <= now()) {
                    *pending = None
                }
                let profile = allowed(&peer.profiles, &body, "expectedProfile")?;
                let attempt = field(&body, "attempt")?;
                if !(16..=64).contains(&attempt.len())
                    || !attempt
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
                {
                    return Err(Error::INVALID);
                }
                let ticket = digest(format!("{from}/{grant}/{attempt}").as_bytes());
                let matches = pending.as_ref().is_some_and(|a| {
                    a.peer == from && a.grant == grant && a.profile == profile && a.ticket == ticket
                });
                if !matches && (path != "login" || pending.is_some()) {
                    return Err(Error::DENIED);
                }
                let mut payload = json!({"expectedProfile":profile,"attempt":ticket});
                if path == "login/code" {
                    permitted(&["expectedProfile", "attempt", "code"], &body)?;
                    let code = field(&body, "code")?;
                    if code.len() > 2048 {
                        return Err(Error::INVALID);
                    }
                    payload["code"] = json!(code);
                } else {
                    permitted(&["expectedProfile", "attempt"], &body)?
                }
                let login = invoke(port, path, Some(payload)).await?;
                match field(&login, "status")? {
                    "waiting" if path == "login" || path == "login/check" => {
                        if !matches {
                            *pending = Some(Attempt {
                                peer: from.into(),
                                grant: grant.into(),
                                profile: profile.into(),
                                ticket,
                                expires: now() + 600,
                            })
                        }
                        fields(&login, &["status", "method", "url", "code", "submitted"])
                    }
                    "submitted" if path == "login/code" => json!({"status":"submitted"}),
                    "offline" | "connected" | "failed" => {
                        *pending = None;
                        fields(&login, &["status"])
                    }
                    _ => return Err(Error::UNREACHABLE),
                }
            }
            _ => return Err(Error::DENIED),
        };
        self.approved(from, grant)?;
        Ok((200, output))
    }
}
