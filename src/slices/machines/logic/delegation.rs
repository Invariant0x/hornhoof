//! The signed peer protocol carries a smaller surface than the local API.
//! Never pass a URL, dispatch path or local session identity from the peer
//! to the implementation as an authority.
use super::{Error, Result, protocol::digest, transport};
use reqwest::Url;
use serde_json::{Value, json};
use std::net::IpAddr;
use std::sync::LazyLock;

/// The fields of a chat body and the longest request id: the contract the providers client builds its body from.
static CHAT_REQUEST: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../providers/contract/chat-request.json"))
        .expect("providers/contract/chat-request.json is valid")
});
fn chat_fields() -> Vec<&'static str> {
    CHAT_REQUEST["fields"]
        .as_array()
        .expect("chat fields")
        .iter()
        .map(|f| f.as_str().expect("chat field name"))
        .collect()
}
fn request_id_max() -> usize {
    CHAT_REQUEST["requestIdMax"]
        .as_u64()
        .expect("request id limit") as usize
}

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
fn id(s: &str, max: usize) -> bool {
    (1..=max).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
fn provider(kind: &str) -> bool {
    matches!(
        kind,
        "plan" | "claude" | "kimi" | "antigravity" | "api" | "custom_api" | "glm" | "local_model"
    )
}

fn endpoint(raw: &str, local: bool) -> Result<()> {
    let url = Url::parse(raw).map_err(|_| Error::INVALID)?;
    if raw.len() > 2048
        || raw.chars().any(char::is_whitespace)
        || raw.contains(['\\', '@', '?', '#'])
        || !(url.scheme() == "https" || local && url.scheme() == "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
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
        return if valid { Ok(()) } else { Err(Error::DENIED) };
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
        return Err(Error::DENIED);
    }
    Ok(())
}

pub(super) fn validate_add(body: &Value, allow_local: bool) -> Result<()> {
    let kind = field(body, "kind")?;
    let name = field(body, "name")?;
    if !provider(kind) || !bounded(name, 40) || name.chars().any(char::is_control) {
        return Err(Error::INVALID);
    }
    let local = kind == "local_model";
    if local && !allow_local {
        return Err(Error::DENIED);
    }
    let dynamic = local || kind == "custom_api";
    if matches!(kind, "plan" | "claude" | "kimi" | "antigravity") {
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

// Shared by chat and session attach: model is 'auto' or a concrete id,
// effort is 'auto' or low/medium/high/xhigh. Absent fields are fine.
fn model_effort(body: &Value) -> Result<()> {
    if body.get("model").is_some_and(|m| {
        m.as_str().is_none_or(|s| {
            s.len() > 256 || s.is_empty() || s.starts_with('-') || s.chars().any(char::is_control)
        })
    }) || body.get("effort").is_some()
        && !matches!(
            body["effort"].as_str(),
            Some("auto" | "low" | "medium" | "high" | "xhigh")
        )
    {
        return Err(Error::INVALID);
    }
    Ok(())
}

// Existing chat clients may omit agentId. Their fallback is still isolated
// from the installation's own standalone profile and from every other grant.
pub(super) fn validate(path: &str, body: &Value) -> Result<()> {
    match path {
        "chat" => {
            permitted(&chat_fields(), body)?;
            let message = field(body, "message")?;
            if message.trim().is_empty()
                || message.chars().count() > 24_000
                || message
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
            {
                return Err(Error::INVALID);
            }
            if let Some(text) = body.get("displayMessage")
                && !text.as_str().is_some_and(|s| bounded(s, 24_000))
            {
                return Err(Error::INVALID);
            }
            if let Some(history) = body.get("history").filter(|v| !v.is_null()) {
                let items = history
                    .as_array()
                    .filter(|a| a.len() <= 20)
                    .ok_or(Error::INVALID)?;
                let mut total = 0;
                for item in items {
                    permitted(&["role", "text"], item)?;
                    if !matches!(field(item, "role")?, "user" | "assistant") {
                        return Err(Error::INVALID);
                    }
                    let n = field(item, "text")?.chars().count();
                    total += n;
                    if n > 24_000 || total > 32_000 {
                        return Err(Error::INVALID);
                    }
                }
            }
            if body.get("language").is_some()
                && !matches!(body["language"].as_str(), Some("en" | "ru" | "pt-BR"))
            {
                return Err(Error::INVALID);
            }
            // A letter's request id (F73): the lender keys its replay by (profile, pair's alias, id).
            if let Some(id) = body.get("requestId")
                && !id.as_str().is_some_and(|s| {
                    !s.is_empty()
                        && s.chars().count() <= request_id_max()
                        && !s.chars().any(char::is_control)
                })
            {
                return Err(Error::INVALID);
            }
            // The reply schema (F72): the lender validates its depth and shape; only an object of the lender's own
            // size limit (providers/reply_schema.rs MAX_SCHEMA_BYTES) passes here.
            if let Some(schema) = body.get("responseSchema")
                && (!schema.is_object() || schema.to_string().len() > 8192)
            {
                return Err(Error::INVALID);
            }
            model_effort(body)?;
        }
        "session" => {
            let fields: &[&str] = match field(body, "action")? {
                "history" => &["action", "expectedProfile", "agentId"],
                "attach" => &[
                    "action",
                    "expectedProfile",
                    "agentId",
                    "cols",
                    "rows",
                    "takeover",
                    "model",
                    "effort",
                ],
                "read" => &[
                    "action",
                    "expectedProfile",
                    "agentId",
                    "connectionId",
                    "connection",
                    "cursor",
                ],
                "resize" => &[
                    "action",
                    "expectedProfile",
                    "agentId",
                    "connectionId",
                    "connection",
                    "cols",
                    "rows",
                ],
                "detach" => &[
                    "action",
                    "expectedProfile",
                    "agentId",
                    "connectionId",
                    "connection",
                ],
                _ => return Err(Error::DENIED),
            };
            permitted(fields, body)?;
            model_effort(body)?;
            if fields.contains(&"connectionId") {
                // Exactly one spelling of the connection, and an opaque id.
                let (a, b) = (body.get("connectionId"), body.get("connection"));
                if a.is_some() == b.is_some()
                    || !id(
                        field(
                            body,
                            if a.is_some() {
                                "connectionId"
                            } else {
                                "connection"
                            },
                        )?,
                        256,
                    )
                {
                    return Err(Error::INVALID);
                }
            }
            if fields.contains(&"cursor") && body["cursor"].as_u64().is_none_or(|n| n >= (1 << 53))
            {
                return Err(Error::INVALID);
            }
            if body.get("takeover").is_some_and(|v| !v.is_boolean()) {
                return Err(Error::INVALID);
            }
            for (key, max) in [("cols", 500), ("rows", 300)] {
                if (body["action"] == "resize" || body.get(key).is_some())
                    && !body[key].as_u64().is_some_and(|n| (1..=max).contains(&n))
                {
                    return Err(Error::INVALID);
                }
            }
        }
        _ => return Err(Error::DENIED),
    }
    if (path == "session" || body.get("agentId").is_some()) && !id(field(body, "agentId")?, 100) {
        return Err(Error::INVALID);
    }
    Ok(())
}

pub(super) fn local_id(from: &str, grant: &str, profile: &str, agent: &str) -> String {
    let key = serde_json::to_vec(&("machine/1/session", from, grant, profile, agent))
        .expect("string tuple");
    format!("peer_{}", digest(&key))
}

pub(super) fn session_response(raw: &Value, request: &Value, alias: &str) -> Result<Value> {
    let profile = field(request, "expectedProfile")?;
    let agent = field(request, "agentId")?;
    let kind = field(raw, "kind")?;
    if raw["profileId"] != profile
        || raw["agentId"] != alias
        || !(provider(kind) || kind == "codex")
    {
        return Err(Error::DENIED);
    }
    let mut out = json!({"profileId":profile,"agentId":agent,"kind":kind,"entries":[],"busy":raw["busy"]==true,"write":false});
    if request["action"] == "history" {
        let rows = raw["entries"]
            .as_array()
            .filter(|a| a.len() <= 12)
            .ok_or(Error::UNREACHABLE)?;
        let mut entries = Vec::new();
        for row in rows {
            let role = field(row, "role")?;
            let text = field(row, "text")?;
            let at = row["at"].as_u64().ok_or(Error::UNREACHABLE)?;
            if !matches!(role, "user" | "assistant") || text.len() > 24 * 1024 {
                return Err(Error::UNREACHABLE);
            }
            entries.push(json!({"role":role,"text":text,"at":at}));
        }
        out["entries"] = Value::Array(entries);
        if out.to_string().len() > 32 * 1024 {
            return Err(Error::UNREACHABLE);
        }
        return Ok(out);
    }
    if let Some(opaque) = raw.get("connection").or_else(|| raw.get("connectionId")) {
        let s = opaque
            .as_str()
            .filter(|s| id(s, 256))
            .ok_or(Error::UNREACHABLE)?;
        if let Some(expected) = request
            .get("connectionId")
            .or_else(|| request.get("connection"))
            && opaque != expected
        {
            return Err(Error::DENIED);
        }
        out["connectionId"] = json!(s);
        out["connection"] = json!(s);
    }
    // What the read-only terminal view shows about the line (the mirror's own fields, bounded).
    if let Some(state) = raw["state"].as_str().filter(|s| {
        (1..=24).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
    }) {
        out["state"] = json!(state);
    }
    for (key, max) in [("cols", 500u64), ("rows", 300), ("historyLines", 1 << 31)] {
        if let Some(n) = raw[key].as_u64().filter(|n| *n <= max) {
            out[key] = json!(n);
        }
    }
    for key in ["model", "effort"] {
        if let Some(text) = raw[key].as_str().filter(|t| bounded(t, 128)) {
            out[key] = json!(text);
        }
    }
    if let Some(cursor) = raw["cursor"].as_u64().filter(|n| *n < (1 << 53)) {
        out["cursor"] = json!(cursor)
    }
    if let Some(data) = raw["data"].as_str() {
        if data.len() > 16 * 1024 {
            return Err(Error::UNREACHABLE);
        }
        out["data"] = json!(data);
    }
    out["closed"] = json!(raw["closed"] == true);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attach(extra: Value) -> Value {
        let mut b = json!({"action":"attach","expectedProfile":"main","agentId":"mira","cols":80,"rows":24});
        b.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        b
    }

    #[test]
    fn attach_accepts_model_and_effort_and_nothing_else_new() {
        for e in ["auto", "low", "medium", "high", "xhigh"] {
            assert!(validate("session", &attach(json!({"model":"auto","effort":e}))).is_ok());
        }
        assert!(validate("session", &attach(json!({"model":"gpt-5"}))).is_ok());
        for bad in [
            json!({"effort":"max"}),
            json!({"model":"-x"}),
            json!({"model":""}),
            json!({"model":7}),
            json!({"cwd":"/"}),
        ] {
            assert!(validate("session", &attach(bad)).is_err());
        }
        let read = json!({"action":"read","expectedProfile":"main","agentId":"mira","connectionId":"v1","cursor":0,"model":"auto"});
        assert!(validate("session", &read).is_err());
    }

    /// One sample of every field of `providers/contract/chat-request.json`.
    fn client_chat() -> Value {
        json!({
            "message": "Hello",
            "displayMessage": "Hi",
            "expectedProfile": "main",
            "agentId": "mira",
            "history": [{"role":"user","text":"a"},{"role":"assistant","text":"b"}],
            "model": "sonnet",
            "effort": "high",
            "language": "en",
            "responseSchema": {"type":"object","properties":{"t":{"type":"string","maxLength":40}},"required":["t"],"additionalProperties":false},
            "requestId": "mission_ca5cfae3b7db222f",
        })
    }

    #[test]
    fn the_chat_body_with_every_contract_field_passes() {
        assert!(validate("chat", &client_chat()).is_ok());
        // client_chat() names exactly the fields of the shared contract: a field added there must get a sample here.
        let body = client_chat();
        let mut sample: Vec<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let mut contract = chat_fields();
        sample.sort_unstable();
        contract.sort_unstable();
        assert_eq!(sample, contract);
    }

    #[test]
    fn a_request_id_and_a_reply_schema_are_bounded() {
        for (key, bad) in [
            ("requestId", json!("")),
            ("requestId", json!("x".repeat(81))),
            ("requestId", json!("a\u{7}b")),
            ("requestId", json!(5)),
            ("responseSchema", json!("text")),
            ("responseSchema", json!([1])),
            (
                "responseSchema",
                json!({"type":"string","pad":"x".repeat(9000)}),
            ),
        ] {
            let mut body = client_chat();
            body[key] = bad.clone();
            assert!(validate("chat", &body).is_err(), "{key} {bad}");
        }
        let mut ok = client_chat();
        ok["requestId"] = json!("x".repeat(80));
        assert!(validate("chat", &ok).is_ok());
    }

    #[test]
    fn the_terminal_views_connection_is_spelled_either_way_but_only_one_way_at_a_time() {
        let base = json!({"expectedProfile":"main","agentId":"mira","cursor":0});
        for key in ["connection", "connectionId"] {
            let mut read = base.clone();
            read["action"] = json!("read");
            read[key] = json!("v1-abc");
            assert!(validate("session", &read).is_ok(), "{key}");
            let mut detach = json!({"action":"detach","expectedProfile":"main","agentId":"mira"});
            detach[key] = json!("v1-abc");
            assert!(validate("session", &detach).is_ok(), "{key}");
        }
        let mut both =
            json!({"action":"read","expectedProfile":"main","agentId":"mira","cursor":0});
        both["connection"] = json!("a");
        both["connectionId"] = json!("a");
        assert!(validate("session", &both).is_err());
        let none = json!({"action":"read","expectedProfile":"main","agentId":"mira","cursor":0});
        assert!(validate("session", &none).is_err());
        let mut input =
            json!({"action":"input","expectedProfile":"main","agentId":"mira","data":"x"});
        input["connection"] = json!("a");
        assert!(validate("session", &input).is_err());
    }

    #[test]
    fn the_mirrors_answer_reaches_the_pair_with_its_connection_state_and_size_and_no_write() {
        let req = json!({"action":"read","expectedProfile":"main","agentId":"mira","connection":"c1","cursor":0});
        let raw = json!({"profileId":"main","agentId":"x","kind":"claude","state":"live","connection":"c1",
            "cols":100,"rows":30,"historyLines":12,"busy":false,"write":true,"cursor":4,"data":"hi","model":"sonnet","effort":"high","secret":"no"});
        let out = session_response(&raw, &req, "x").unwrap();
        assert_eq!(out["connection"], "c1");
        assert_eq!(out["connectionId"], "c1");
        assert_eq!(out["state"], "live");
        assert_eq!(
            (out["cols"].as_u64(), out["rows"].as_u64()),
            (Some(100), Some(30))
        );
        assert_eq!(out["agentId"], "mira");
        assert_eq!(
            out["write"], false,
            "a view never reports a writable terminal"
        );
        assert!(out.get("secret").is_none());
        // Another connection than the one asked about is refused.
        let mut other = raw.clone();
        other["connection"] = json!("c2");
        assert!(session_response(&other, &req, "x").is_err());
    }

    #[test]
    fn codex_reply_kind_passes_the_filter() {
        let req = json!({"expectedProfile":"main","agentId":"mira","action":"attach"});
        let ok = json!({"profileId":"main","agentId":"x","kind":"codex"});
        assert!(session_response(&ok, &req, "x").is_ok());
        let bad = json!({"profileId":"main","agentId":"x","kind":"evil"});
        assert!(session_response(&bad, &req, "x").is_err());
    }
}
