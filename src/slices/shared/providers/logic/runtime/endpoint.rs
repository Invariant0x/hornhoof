//! Endpoint rules for OpenCode connections. Ports V2 Endpoint.Normalize and the
//! model transport: no redirects, no proxy, and the resolved address is checked
//! once and pinned, so a public endpoint can never reach a private service.
use super::filters::{Secret, wipe_string};
use axum::http::StatusCode;
use reqwest::{Client, RequestBuilder, Url, header};
use serde::{
    Deserialize, Serialize,
    de::{self, MapAccess, Visitor},
};
use serde_json::{Map, Value};
use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use tokio::net::lookup_host;

pub(super) const OPENAI_BASE: &str = "https://api.openai.com/v1";
pub(super) const GLM_BASE: &str = "https://api.z.ai/api/anthropic";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Invalid {
    Key,
    Protocol,
    Model,
    Address,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in super::super) enum Protocol {
    OpenAi,
    Anthropic,
}

impl Protocol {
    pub(in super::super) fn parse(s: &str) -> Option<Self> {
        match s {
            "openai" => Some(Self::OpenAi),
            "anthropic" => Some(Self::Anthropic),
            _ => None,
        }
    }

    /// The word a sealed point names its protocol by (what `parse` takes).
    pub(in super::super) fn name(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Kind {
    Api,
    Glm,
    CustomApi,
    LocalModel,
}

impl Kind {
    pub(in super::super) fn parse(s: &str) -> Option<Self> {
        match s {
            // Codex seam: a `codex_api` profile's endpoint is kept by the rules of `api`.
            "api" | "codex_api" => Some(Self::Api),
            "glm" => Some(Self::Glm),
            "custom_api" => Some(Self::CustomApi),
            "local_model" => Some(Self::LocalModel),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in super::super) struct Endpoint {
    pub(in super::super) model: String,
    pub(in super::super) protocol: Protocol,
    #[serde(rename = "baseUrl")]
    pub(in super::super) base_url: String,
    pub(in super::super) key: Secret,
    #[serde(skip)]
    pub(in super::super) revision: String,
    /// The name the provider is called by where it is not the person's `model`: an Ollama model in our window.
    /// Everywhere a person looks it is `model`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(in super::super) served: String,
}

impl Endpoint {
    pub(super) fn called(&self) -> &str {
        if self.served.is_empty() {
            &self.model
        } else {
            &self.served
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HostMode {
    Native,
    Container,
}

/// Detects whether the server runs inside a Linux Docker container (`/.dockerenv`).
/// Native macOS and Linux hosts keep explicit loopback targets for `local_model`.
pub(super) fn host_mode() -> HostMode {
    host_mode_for(cfg!(target_os = "linux"), super::resources().in_container())
}

pub(super) fn host_mode_for(is_linux: bool, has_dockerenv: bool) -> HostMode {
    if is_linux && has_dockerenv {
        HostMode::Container
    } else {
        HostMode::Native
    }
}

fn parse_host_ip(host: &str) -> Option<IpAddr> {
    let bare = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    bare.parse::<IpAddr>().ok()
}

fn is_exact_loopback_ip(ip: IpAddr) -> bool {
    ip == IpAddr::V4(Ipv4Addr::LOCALHOST) || ip == IpAddr::V6(Ipv6Addr::LOCALHOST)
}

/// Whether an address means the computer it is written on: no other computer reaches that program by it.
pub(in super::super) fn own_computer(raw: &str) -> bool {
    let host = Url::parse(raw)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned));
    host.is_some_and(|host| {
        host == "host.docker.internal"
            || host == "localhost"
            || parse_host_ip(&host).is_some_and(|ip| ip.is_loopback() || ip.is_unspecified())
    })
}

fn is_exact_loopback_host(host: &str) -> bool {
    host == "localhost" || parse_host_ip(host).is_some_and(is_exact_loopback_ip)
}

fn raw_host(raw: &str) -> Option<&str> {
    let (_, after_scheme) = raw.split_once("://")?;
    let authority = after_scheme.split('/').next()?;
    if let Some(rest) = authority.strip_prefix('[') {
        let end = rest.find(']')?;
        Some(&authority[..end + 2])
    } else {
        Some(authority.split(':').next().unwrap_or(authority))
    }
}

fn is_literal_loopback(raw: &str) -> bool {
    raw_host(raw)
        .is_some_and(|h| h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "[::1]")
}

/// Applies fixed provider settings and validates the endpoint.
/// Shared by public setup validation and private runtime normalization.
pub(in super::super) fn normalize(k: Kind, e: &mut Endpoint) -> Result<(), Invalid> {
    normalize_for(k, e, host_mode())
}

pub(super) fn normalize_for(k: Kind, e: &mut Endpoint, mode: HostMode) -> Result<(), Invalid> {
    match k {
        Kind::Api => {
            let base = e.base_url.trim();
            if !base.is_empty() && base != OPENAI_BASE {
                return Err(Invalid::Address);
            }
            if e.protocol != Protocol::OpenAi {
                return Err(Invalid::Protocol);
            }
            e.base_url = OPENAI_BASE.into();
            if e.model.trim().is_empty() {
                e.model = "gpt-5".into();
            }
        }
        Kind::Glm => {
            e.base_url = GLM_BASE.into();
            e.protocol = Protocol::Anthropic;
            e.model = "glm-5.3-flash".into();
        }
        Kind::CustomApi | Kind::LocalModel => {}
    }
    let local = k == Kind::LocalModel;
    let key = e.key.as_str().trim().to_string();
    if key.len() > 4096 || (!local && key.is_empty()) || !key.bytes().all(|b| b.is_ascii_graphic())
    {
        let mut key = key;
        wipe_string(&mut key);
        return Err(Invalid::Key);
    }
    let model = e.model.trim().to_string();
    if model.is_empty() || model.len() > 256 || model.chars().any(char::is_control) {
        let mut key = key;
        wipe_string(&mut key);
        return Err(Invalid::Model);
    }
    let raw = e.base_url.trim();
    if raw.len() > 2048
        || raw.contains(['?', '#', '\\', '@'])
        || raw.chars().any(char::is_whitespace)
    {
        let mut key = key;
        wipe_string(&mut key);
        return Err(Invalid::Address);
    }
    let Ok(mut url) = Url::parse(raw) else {
        let mut key = key;
        wipe_string(&mut key);
        return Err(Invalid::Address);
    };
    let Some(host) = url.host_str().filter(|h| !h.is_empty()).map(str::to_string) else {
        let mut key = key;
        wipe_string(&mut key);
        return Err(Invalid::Address);
    };
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || host.contains('%')
        || !(url.scheme() == "https" || (local && url.scheme() == "http"))
    {
        let mut key = key;
        wipe_string(&mut key);
        return Err(Invalid::Address);
    }
    let exact_loopback = is_exact_loopback_host(&host);
    let literal_loopback = exact_loopback && is_literal_loopback(raw);
    if !local && exact_loopback {
        let mut key = key;
        wipe_string(&mut key);
        return Err(Invalid::Address);
    }
    if local && exact_loopback {
        if !literal_loopback {
            let mut key = key;
            wipe_string(&mut key);
            return Err(Invalid::Address);
        }
        if mode == HostMode::Container && url.set_host(Some("host.docker.internal")).is_err() {
            let mut key = key;
            wipe_string(&mut key);
            return Err(Invalid::Address);
        }
    }
    let final_host = url.host_str().unwrap_or("");
    let allowed_native_loopback =
        local && mode == HostMode::Native && literal_loopback && is_exact_loopback_host(final_host);
    if final_host.contains('%')
        || (!allowed_native_loopback
            && parse_host_ip(final_host).is_some_and(|ip| !permitted(ip, local)))
    {
        let mut key = key;
        wipe_string(&mut key);
        return Err(Invalid::Address);
    }
    e.base_url = url.as_str().trim_end_matches('/').to_string();
    e.model = model;
    e.key = Secret::new(key);
    Ok(())
}

fn within(ip: IpAddr, cidr: &str) -> bool {
    let Some((base, bits)) = cidr.split_once('/') else {
        return false;
    };
    let (Ok(base), Ok(n)) = (base.parse::<IpAddr>(), bits.parse::<u32>()) else {
        return false;
    };
    match (ip, base) {
        (IpAddr::V4(i), IpAddr::V4(b)) if n <= 32 => {
            let m = if n == 0 { 0 } else { u32::MAX << (32 - n) };
            u32::from(i) & m == u32::from(b) & m
        }
        (IpAddr::V6(i), IpAddr::V6(b)) if n <= 128 => {
            let m = if n == 0 { 0 } else { u128::MAX << (128 - n) };
            u128::from(i) & m == u128::from(b) & m
        }
        _ => false,
    }
}

/// A public endpoint may only use global public addresses; a local one only private LAN addresses.
pub(super) fn permitted(ip: IpAddr, local: bool) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    };
    let (private, link_local, global) = match ip {
        IpAddr::V4(a) => (
            a.is_private(),
            a.is_link_local(),
            !(a.is_unspecified() || a.is_loopback() || a.is_multicast() || a.is_broadcast()),
        ),
        IpAddr::V6(a) => (
            within(ip, "fc00::/7"),
            within(ip, "fe80::/10"),
            !(a.is_unspecified() || a.is_loopback() || a.is_multicast()),
        ),
    };
    if !global || link_local || ip.is_loopback() || private != local {
        return false;
    }
    if local {
        return true;
    }
    if ip.is_ipv6() && !within(ip, "2000::/3") {
        return false;
    }
    ![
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
    ]
    .iter()
    .any(|block| within(ip, block))
}

pub(super) fn filter_resolved_addrs(
    found: impl IntoIterator<Item = SocketAddr>,
    port: u16,
    local: bool,
) -> Result<Vec<SocketAddr>, Invalid> {
    let addrs: Vec<SocketAddr> = found
        .into_iter()
        .filter(|a| permitted(a.ip(), local))
        .map(|a| SocketAddr::new(a.ip(), port))
        .collect();
    if addrs.is_empty() {
        return Err(Invalid::Address);
    }
    Ok(addrs)
}

pub(super) fn exact_loopback_addrs(port: u16) -> [SocketAddr; 2] {
    [
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
        SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
    ]
}

/// Resolves the host once, keeps only permitted addresses and pins them in the client.
pub(super) async fn client(e: &Endpoint, local: bool) -> Result<Client, Invalid> {
    client_for(e, local, host_mode()).await
}

pub(super) async fn client_for(
    e: &Endpoint,
    local: bool,
    mode: HostMode,
) -> Result<Client, Invalid> {
    let raw = e.base_url.trim();
    let url = Url::parse(raw).map_err(|_| Invalid::Address)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https" || (local && url.scheme() == "http"))
    {
        return Err(Invalid::Address);
    }
    let port = url.port_or_known_default().ok_or(Invalid::Address)?;
    let host = url
        .host_str()
        .filter(|h| !h.is_empty() && !h.contains('%'))
        .ok_or(Invalid::Address)?;
    let mut builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .https_only(!local)
        .pool_max_idle_per_host(0)
        .connect_timeout(Duration::from_secs(15))
        // No term on an answer: a network or a machine that is gone is noticed by the probes of the connection.
        .tcp_keepalive(Duration::from_secs(60));
    if let Some(ip) = parse_host_ip(host) {
        let native_loopback = local
            && mode == HostMode::Native
            && is_exact_loopback_ip(ip)
            && is_literal_loopback(raw);
        if !native_loopback && !permitted(ip, local) {
            return Err(Invalid::Address);
        }
    } else if host == "localhost" {
        if !(local && mode == HostMode::Native && is_literal_loopback(raw)) {
            return Err(Invalid::Address);
        }
        // Pin literal localhost directly to exact loopback (127.0.0.1 / ::1)
        // without trusting DNS or /etc/hosts overrides.
        let addrs = exact_loopback_addrs(port);
        builder = builder.resolve_to_addrs(host, &addrs);
    } else {
        let found = tokio::time::timeout(Duration::from_secs(10), lookup_host((host, port)))
            .await
            .map_err(|_| Invalid::Address)?
            .map_err(|_| Invalid::Address)?;
        let addrs = filter_resolved_addrs(found, port, local)?;
        builder = builder.resolve_to_addrs(host, &addrs);
    }
    builder.build().map_err(|_| Invalid::Address)
}

pub(super) fn completion_path(p: Protocol) -> &'static str {
    match p {
        Protocol::Anthropic => "v1/messages",
        Protocol::OpenAi => "chat/completions",
    }
}

pub(super) fn headers(e: &Endpoint, r: RequestBuilder) -> RequestBuilder {
    let mut r = r.header(header::CONTENT_TYPE, "application/json");
    if e.protocol == Protocol::Anthropic {
        r = r.header("anthropic-version", "2023-06-01");
    }
    if e.key.is_empty() {
        return r;
    }
    let (name, mut value) = if e.protocol == Protocol::Anthropic && e.base_url != GLM_BASE {
        ("x-api-key", e.key.as_str().to_string())
    } else {
        ("authorization", format!("Bearer {}", e.key.as_str()))
    };
    let parsed = header::HeaderValue::from_str(&value);
    wipe_string(&mut value);
    match parsed {
        Ok(mut v) => {
            v.set_sensitive(true);
            r.header(name, v)
        }
        Err(_) => r,
    }
}

struct Fields(Map<String, Value>);

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: de::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Fields;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("one JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Fields, A::Error> {
                let mut out = Map::new();
                while let Some(k) = m.next_key::<String>()? {
                    if k.is_empty() || k.trim() != k || out.contains_key(&k) {
                        return Err(de::Error::custom("invalid or duplicate key"));
                    }
                    let v = m.next_value::<Value>()?;
                    out.insert(k, v);
                }
                Ok(Fields(out))
            }
        }
        d.deserialize_map(V)
    }
}

/// Exactly one object; duplicate keys (including escaped aliases) and trailing data are errors.
pub(super) fn bounded_fields(b: &[u8]) -> Option<Map<String, Value>> {
    let mut de = serde_json::Deserializer::from_slice(b);
    let fields = Fields::deserialize(&mut de).ok()?;
    de.end().ok()?;
    Some(fields.0)
}

pub(super) fn provider_error(s: u16) -> StatusCode {
    match s {
        400 | 401 | 402 | 403 | 404 | 409 | 422 | 424 | 429 => {
            StatusCode::from_u16(s).unwrap_or(StatusCode::BAD_GATEWAY)
        }
        504 => StatusCode::GATEWAY_TIMEOUT,
        _ => StatusCode::BAD_GATEWAY,
    }
}
