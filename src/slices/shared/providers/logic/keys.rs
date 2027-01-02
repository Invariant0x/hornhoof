//! A subscription by a key or a local model: what `subscription.api` of the core is sent. The key goes there and
//! nowhere else. The address is checked here, since the core takes any https address and makes the requests itself.
use axum::http::StatusCode;
use reqwest::Url;
use serde_json::{Value, json};
use std::net::IpAddr;

const OPENAI: &str = "https://api.openai.com/v1";
const BAD_ADDRESS: &str = "Invalid model endpoint";
const BAD_KEY: &str = "Invalid API key";

/// Blocks no public address of a model lies in.
const SPECIAL: [&str; 13] = [
    "0.0.0.0/8",
    "100.64.0.0/10",
    "192.0.0.0/24",
    "192.0.2.0/24",
    "192.88.99.0/24",
    "198.18.0.0/15",
    "198.51.100.0/24",
    "203.0.113.0/24",
    "240.0.0.0/4",
    "2001::/23",
    "2001:db8::/32",
    "2002::/16",
    "3fff::/20",
];

fn within(ip: IpAddr, cidr: &str) -> bool {
    let Some((base, bits)) = cidr.split_once('/') else {
        return false;
    };
    let (Ok(base), Ok(n)) = (base.parse::<IpAddr>(), bits.parse::<u32>()) else {
        return false;
    };
    match (ip, base) {
        (IpAddr::V4(i), IpAddr::V4(b)) if n <= 32 => {
            let mask = u32::MAX.checked_shl(32 - n).unwrap_or(0);
            u32::from(i) & mask == u32::from(b) & mask
        }
        (IpAddr::V6(i), IpAddr::V6(b)) if n <= 128 => {
            let mask = u128::MAX.checked_shl(128 - n).unwrap_or(0);
            u128::from(i) & mask == u128::from(b) & mask
        }
        _ => false,
    }
}

/// A public endpoint may only use global public addresses; a local one only private LAN addresses.
fn permitted(ip: IpAddr, local: bool) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    };
    let (private, link_local) = match ip {
        IpAddr::V4(a) => (a.is_private(), a.is_link_local()),
        IpAddr::V6(_) => (within(ip, "fc00::/7"), within(ip, "fe80::/10")),
    };
    let broadcast = matches!(ip, IpAddr::V4(a) if a.is_broadcast());
    let nowhere = ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() || broadcast;
    if nowhere || link_local || private != local {
        return false;
    }
    let global_v6 = !ip.is_ipv6() || within(ip, "2000::/3");
    local || (global_v6 && !SPECIAL.iter().any(|block| within(ip, block)))
}

fn literal(host: &str) -> Option<IpAddr> {
    host.trim_start_matches('[').trim_end_matches(']').parse().ok()
}

/// The host as it is written, before anything reads it another way.
fn written_host(raw: &str) -> &str {
    let after = raw.split_once("://").map_or("", |(_, after)| after);
    let authority = after.split('/').next().unwrap_or_default();
    match authority.find(']') {
        Some(end) => &authority[..=end],
        None => authority.split(':').next().unwrap_or_default(),
    }
}

/// The address by its form: the host it names, or `None` where it is this computer, which only a local model may be.
fn address(raw: &str, local: bool) -> Result<Option<(String, u16)>, &'static str> {
    let marks = |c: char| "?#\\@".contains(c) || c.is_whitespace();
    if raw.len() > 2048 || raw.contains(marks) {
        return Err(BAD_ADDRESS);
    }
    let url = Url::parse(raw).map_err(|_| BAD_ADDRESS)?;
    let scheme = url.scheme() == "https" || (local && url.scheme() == "http");
    let host = url.host_str().filter(|h| scheme && !h.contains('%'));
    let host = host.ok_or(BAD_ADDRESS)?;
    if host == "localhost" || literal(host).is_some_and(|ip| ip.is_loopback()) {
        let written = written_host(raw);
        let plain = written.eq_ignore_ascii_case("localhost")
            || written == "127.0.0.1"
            || written == "[::1]";
        return match local && plain {
            true => Ok(None),
            false => Err(BAD_ADDRESS),
        };
    }
    match literal(host) {
        Some(ip) if !permitted(ip, local) => Err(BAD_ADDRESS),
        _ => Ok(Some((host.to_owned(), url.port_or_known_default().unwrap_or(443)))),
    }
}

/// A name must lead to an address the endpoint may have.
async fn reaches(raw: &str, local: bool) -> Result<(), &'static str> {
    let Some((host, port)) = address(raw, local)? else {
        return Ok(());
    };
    if literal(&host).is_some() {
        return Ok(());
    }
    let found = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|_| BAD_ADDRESS)?;
    let mut found = found.map(|a| a.ip()).peekable();
    match found.peek().is_some() && found.all(|ip| permitted(ip, local)) {
        true => Ok(()),
        false => Err(BAD_ADDRESS),
    }
}

/// A server in a container reaches a model of this computer by Docker's name for it: the core takes the address
/// as it is.
fn from_inside(url: &str, contained: bool) -> String {
    let own = |u: &Url| {
        let host = u.host_str().unwrap_or_default();
        host == "localhost" || literal(host).is_some_and(|ip| ip.is_loopback())
    };
    let Some(mut there) = Url::parse(url).ok().filter(|u| contained && own(u)) else {
        return url.to_owned();
    };
    match there.set_host(Some("host.docker.internal")) {
        Ok(()) => there.as_str().trim_end_matches('/').to_owned(),
        Err(_) => url.to_owned(),
    }
}

/// What `subscription.api` is sent for the form of the page, the profile aside.
pub(super) async fn request(kind: &str, body: &Value) -> Result<Value, (StatusCode, &'static str)> {
    let bad = |why| (StatusCode::BAD_REQUEST, why);
    let key = match body.get("key") {
        None | Some(Value::Null) => "",
        Some(Value::String(key)) => key.trim(),
        _ => return Err(bad(BAD_KEY)),
    };
    let local = kind == "local_model";
    let graphic = key.bytes().all(|b| b.is_ascii_graphic());
    if key.len() > 4096 || (!local && key.is_empty()) || !graphic {
        return Err(bad(BAD_KEY));
    }
    let typed = ["protocol", "baseUrl", "model"].iter().any(|k| body.get(*k).is_some());
    let mut sent = match kind {
        "api" | "glm" | "codex_api" if typed => return Err(bad("Fixed provider settings")),
        "codex_api" => json!({ "provider": "openai" }),
        "api" => json!({ "provider": "custom", "endpoint": OPENAI, "model": "gpt-5" }),
        "glm" => json!({ "provider": "glm", "model": "glm-5.3-flash" }),
        _ => {
            let protocol = body["protocol"].as_str();
            let Some(protocol @ ("openai" | "anthropic")) = protocol else {
                return Err(bad("Invalid protocol"));
            };
            let model = body["model"].as_str().map(str::trim).unwrap_or_default();
            if model.is_empty() || model.len() > 256 || model.chars().any(char::is_control) {
                return Err(bad("Invalid model"));
            }
            let url = body["baseUrl"].as_str().map(str::trim).unwrap_or_default();
            reaches(url, local).await.map_err(bad)?;
            let provider = if local { "local" } else { "custom" };
            let contained = local && super::super::resources().in_container();
            let endpoint = from_inside(url, contained);
            json!({ "provider": provider, "endpoint": endpoint, "model": model, "protocol": protocol })
        }
    };
    if !key.is_empty() {
        sent["api_key"] = json!(key);
    }
    Ok(sent)
}

#[cfg(test)]
#[path = "../tests/keys_tests.rs"]
mod tests;
