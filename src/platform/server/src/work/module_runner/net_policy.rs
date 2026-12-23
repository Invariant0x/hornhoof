use super::limits::MAX_WEB_URL_BYTES;
use reqwest::Url;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const BLOCKED_EXACT_HOSTS: &[&str] = &[
    "localhost",
    "metadata.google.internal",
    "metadata.goog",
    "instance-data",
];

const BLOCKED_HOST_SUFFIXES: &[&str] = &[
    ".localhost",
    ".local",
    ".localdomain",
    ".internal",
    ".home.arpa",
    ".lan",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TargetHost {
    Domain(String),
    Ip(IpAddr),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ValidatedTarget {
    pub url: Url,
    pub host: TargetHost,
    pub port: u16,
}

/// Validates a raw URL string against scheme, userinfo, port, length, control-character,
/// hostname, and RFC 6890 public IP rules.
pub(crate) fn validate_url(raw: &str) -> Result<ValidatedTarget, String> {
    if raw.is_empty() || raw.len() > MAX_WEB_URL_BYTES {
        return Err("URL пуст или превышает допустимый размер (2048 байт)".into());
    }
    if raw.bytes().any(|b| b.is_ascii_control()) {
        return Err("URL содержит недопустимые управляющие символы".into());
    }
    if has_trailing_dot_ip(raw) {
        return Err("Некорректный формат IP-адреса в URL".into());
    }
    let url = Url::parse(raw).map_err(|_| "Некорректный URL".to_owned())?;
    validate_parsed_url(url)
}

fn has_trailing_dot_ip(raw: &str) -> bool {
    let Some((_, after_scheme)) = raw.split_once("://") else {
        return false;
    };
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, rest)| rest);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split_once(']').map_or("", |(v6, _)| v6)
    } else {
        host_port.split_once(':').map_or(host_port, |(h, _)| h)
    };
    host.ends_with('.') && host.trim_end_matches('.').parse::<IpAddr>().is_ok()
}

pub(crate) fn validate_parsed_url(url: Url) -> Result<ValidatedTarget, String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Разрешены только HTTP и HTTPS URL".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URL с учётными данными запрещён".into());
    }
    let port = url
        .port_or_known_default()
        .filter(|&p| p != 0)
        .ok_or_else(|| "URL должен указывать корректный ненулевой порт".to_owned())?;

    let raw_host = url
        .host_str()
        .ok_or_else(|| "URL должен содержать имя хоста".to_owned())?;
    let host = classify_host(raw_host)?;

    Ok(ValidatedTarget { url, host, port })
}

fn classify_host(raw_host: &str) -> Result<TargetHost, String> {
    if let Some(v6_text) = raw_host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let ip = v6_text
            .parse::<Ipv6Addr>()
            .map_err(|_| "Некорректный IPv6-адрес в URL".to_owned())?;
        if !is_public_ipv6(ip) {
            return Err("Доступ к локальному или служебному IPv6-адресу запрещён".into());
        }
        return Ok(TargetHost::Ip(IpAddr::V6(ip)));
    }
    if let Ok(ip) = raw_host.parse::<Ipv4Addr>() {
        if !is_public_ipv4(ip) {
            return Err("Доступ к локальному или служебному IPv4-адресу запрещён".into());
        }
        return Ok(TargetHost::Ip(IpAddr::V4(ip)));
    }
    let normalized = normalize_domain(raw_host);
    validate_domain(&normalized)?;
    if normalized.parse::<IpAddr>().is_ok() {
        return Err("Некорректный формат IP-адреса в URL".into());
    }
    Ok(TargetHost::Domain(normalized))
}

pub(crate) fn normalize_domain(domain: &str) -> String {
    domain.trim_end_matches('.').to_ascii_lowercase()
}

fn validate_domain(host: &str) -> Result<(), String> {
    if host.is_empty() {
        return Err("URL должен содержать непустое имя хоста".into());
    }
    if BLOCKED_EXACT_HOSTS.contains(&host)
        || BLOCKED_HOST_SUFFIXES.iter().any(|s| host.ends_with(s))
    {
        return Err("Доступ к локальному или внутреннему хосту запрещён".into());
    }
    Ok(())
}

pub(crate) fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_ipv4(v4),
        IpAddr::V6(v6) => is_public_ipv6(v6),
    }
}

const BLOCKED_IPV4_CIDRS: &[([u8; 4], u8)] = &[
    ([0, 0, 0, 0], 8),
    ([10, 0, 0, 0], 8),
    ([100, 64, 0, 0], 10),
    ([127, 0, 0, 0], 8),
    ([169, 254, 0, 0], 16),
    ([172, 16, 0, 0], 12),
    ([192, 0, 0, 0], 24),
    ([192, 0, 2, 0], 24),
    ([192, 88, 99, 0], 24),
    ([192, 168, 0, 0], 16),
    ([198, 18, 0, 0], 15),
    ([198, 51, 100, 0], 24),
    ([203, 0, 113, 0], 24),
    ([224, 0, 0, 0], 4),
    ([240, 0, 0, 0], 4),
];

const RESERVED_GLOBAL_IPV6_CIDRS: &[([u16; 8], u8)] = &[
    ([0x2001, 0x0000, 0, 0, 0, 0, 0, 0], 32), // Teredo
    ([0x2001, 0x0002, 0, 0, 0, 0, 0, 0], 48), // Benchmarking
    ([0x2001, 0x0010, 0, 0, 0, 0, 0, 0], 28), // ORCHID
    ([0x2001, 0x0020, 0, 0, 0, 0, 0, 0], 28), // ORCHIDv2
    ([0x2001, 0x0db8, 0, 0, 0, 0, 0, 0], 32), // Documentation
    ([0x2002, 0x0000, 0, 0, 0, 0, 0, 0], 16), // 6to4
    ([0x3fff, 0x0000, 0, 0, 0, 0, 0, 0], 20), // Documentation
];

fn ipv4_in_cidr(ip: Ipv4Addr, net: [u8; 4], prefix: u8) -> bool {
    let mask = u32::MAX << (32 - prefix);
    (u32::from(ip) & mask) == (u32::from(Ipv4Addr::from(net)) & mask)
}

fn ipv6_in_cidr(ip: Ipv6Addr, net: [u16; 8], prefix: u8) -> bool {
    let mask = u128::MAX << (128 - prefix);
    (u128::from(ip) & mask) == (u128::from(Ipv6Addr::from(net)) & mask)
}

/// Checks whether an IPv4 address is globally routable (excludes all RFC 6890 special ranges).
pub(crate) fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    !BLOCKED_IPV4_CIDRS
        .iter()
        .any(|&(net, prefix)| ipv4_in_cidr(ip, net, prefix))
}

/// Checks whether an IPv6 address is globally routable unicast (or NAT64 wrapping a public IPv4).
pub(crate) fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    if ipv6_in_cidr(ip, [0x0064, 0xff9b, 0, 0, 0, 0, 0, 0], 96) {
        let s = ip.segments();
        let embedded = Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8);
        return is_public_ipv4(embedded);
    }
    if !ipv6_in_cidr(ip, [0x2000, 0, 0, 0, 0, 0, 0, 0], 3) {
        return false;
    }
    !RESERVED_GLOBAL_IPV6_CIDRS
        .iter()
        .any(|&(net, prefix)| ipv6_in_cidr(ip, net, prefix))
}
