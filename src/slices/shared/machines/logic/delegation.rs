//! The signed peer protocol carries a smaller surface than the local API.
//! Never pass a URL, dispatch path or local session identity from the peer
//! to the implementation as an authority.
use super::{Error, Result, protocol::digest, transport};
use reqwest::Url;
use serde_json::Value;
use std::net::IpAddr;

pub(super) fn permitted(keys: &[&str], body: &Value) -> Result<()> {
    if body
        .as_object()
        .is_some_and(|m| m.keys().all(|k| keys.contains(&k.as_str())))
    {
        Ok(())
    } else {
        Err(Error::DENIED)
    }
}
pub(super) fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(Error::INVALID)
}

fn hidden(c: char) -> bool {
    (c.is_control() && !matches!(c, '\t' | '\n'))
        || matches!(c,
        '\u{ad}'|'\u{61c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|
        '\u{2060}'..='\u{206f}'|'\u{feff}'|'\u{fff9}'..='\u{fffb}'|'\u{e0000}'..='\u{e007f}')
}
fn bounded(s: &str, n: usize) -> bool {
    !s.trim().is_empty() && s.chars().count() <= n && !s.chars().any(hidden)
}
/// The kinds of profile another computer can use.
pub(super) fn provider(kind: &str) -> bool {
    matches!(
        kind,
        "plan"
            | "claude"
            | "kimi"
            | "antigravity"
            | "grok"
            | "api"
            | "custom_api"
            | "glm"
            | "local_model"
    )
}

fn endpoint(raw: &str, local: bool) -> Result<()> {
    let url = Url::parse(raw).map_err(|_| Error::INVALID)?;
    if raw.len() > 2048
        || raw.chars().any(char::is_whitespace)
        || raw.contains(['\\', '@', '?', '#'])
        || !(url.scheme() == "https" || local && url.scheme() == "http")
        || url.port() == Some(0)
    {
        return Err(Error::INVALID);
    }
    let host = url.host_str().ok_or(Error::INVALID)?;
    let literal = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = literal.parse::<IpAddr>() {
        let valid = if local {
            match ip {
                IpAddr::V4(v) => v.is_private() || v == std::net::Ipv4Addr::LOCALHOST,
                IpAddr::V6(v) => v.is_unique_local() || v.is_loopback(),
            }
        } else {
            transport::public(ip)
        };
        return if valid { Ok(()) } else { Err(Error::INVALID) };
    }
    if host.len() > 253
        || !host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(Error::INVALID);
    }
    // The worker resolves and pins the dialled address, rejecting redirects
    // and DNS answers outside the permitted public/private network.
    if host == "metadata.google.internal"
        || (!local
            && (!host.contains('.')
                || [
                    ".local",
                    ".localhost",
                    ".internal",
                    ".home.arpa",
                    ".lan",
                    ".onion",
                ]
                .iter()
                .any(|s| host.ends_with(s))))
    {
        return Err(Error::INVALID);
    }
    Ok(())
}

pub(super) fn validate_add(body: &Value) -> Result<()> {
    let kind = field(body, "kind")?;
    let name = field(body, "name")?;
    if !provider(kind) || !bounded(name, 40) || name.chars().any(char::is_control) {
        return Err(Error::INVALID);
    }
    let local = kind == "local_model";
    let dynamic = local || kind == "custom_api";
    if matches!(kind, "plan" | "claude" | "kimi" | "antigravity" | "grok") {
        return permitted(&["action", "name", "kind"], body);
    }
    permitted(
        if dynamic {
            &[
                "action", "name", "kind", "key", "protocol", "model", "baseUrl",
            ]
        } else {
            &["action", "name", "kind", "key"]
        },
        body,
    )?;
    let key = match body.get("key") {
        None if local => "",
        Some(Value::String(key)) => key,
        _ => return Err(Error::INVALID),
    };
    if key.len() > 4096 || (!local && key.is_empty()) || !key.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(Error::INVALID);
    }
    if dynamic {
        let model = field(body, "model")?;
        if !matches!(field(body, "protocol")?, "openai" | "anthropic")
            || model.len() > 256
            || model.trim().is_empty()
            || model.chars().any(char::is_control)
        {
            return Err(Error::INVALID);
        }
        endpoint(field(body, "baseUrl")?, local)?;
    }
    Ok(())
}

/// The agent's subscription, when the crew has it enabled.
pub(super) fn subscription_of<'a>(
    crew: &'a app_platform::documents::CrewSnapshot,
    agent: &str,
) -> Option<&'a Value> {
    let member = crew
        .members
        .iter()
        .find(|m| m["kind"] == "agent" && m["id"].as_str().map(str::trim) == Some(agent))?;
    let assigned = member["subscriptionId"].as_str()?.trim();
    crew.subscriptions
        .iter()
        .find(|s| s["enabled"] == true && s["id"].as_str().map(str::trim) == Some(assigned))
}

/// The one name under which an agent of the server `from` works on this computer, whatever it is asked for and
/// on whichever profile: this computer's own agent of the same id is another.
pub(super) fn local_id(from: &str, agent: &str) -> String {
    format!("{}{agent}", lent_prefix(from))
}

/// What every such name of the server `from` begins with, so that it is read both ways.
pub(super) fn lent_prefix(from: &str) -> String {
    format!("peer_{}_", &digest(from.as_bytes())[..16])
}
