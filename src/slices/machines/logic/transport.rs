//! Only an approved HTTPS origin plus one fixed endpoint can be contacted.
//! Resolve once, validate every answer, then pin the validated addresses in
//! a fresh client. Never consult process proxy settings or follow redirects.
use super::{Error, Result, protocol::Envelope};
use reqwest::{Client, StatusCode, Url, redirect::Policy};
use std::{
    future::Future,
    net::{IpAddr, SocketAddr},
    pin::Pin,
    sync::Arc,
    time::Duration,
};

pub const PATH: &str = "/api/workspace/machines/inbound";
pub const LIMIT: usize = 512 * 1024;
type Response = Pin<Box<dyn Future<Output = Result<Envelope>> + Send>>;
pub type Transport = Arc<dyn Fn(String, Envelope, u64) -> Response + Send + Sync>;

pub fn origin(value: &str) -> Result<Url> {
    let url = Url::parse(value).map_err(|_| Error::INVALID)?;
    let host = url.domain().ok_or(Error::INVALID)?;
    if url.scheme() != "https"
        || url.origin().ascii_serialization() != value
        || host.len() > 253
        || !host.contains('.')
        || !host.split('.').all(|s| {
            !s.is_empty()
                && s.len() <= 63
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        || [
            ".local",
            ".localhost",
            ".internal",
            ".home.arpa",
            ".onion",
            ".invalid",
        ]
        .iter()
        .any(|suffix| host.ends_with(suffix))
    {
        return Err(Error::INVALID);
    }
    if (host.ends_with(".test") || url.port().is_some()) && !test_host(&url) {
        return Err(Error::INVALID);
    }
    Ok(url)
}

#[cfg(debug_assertions)]
fn test_host(url: &Url) -> bool {
    let Some(name) = url.domain().filter(|n| n.ends_with(".test")) else {
        return false;
    };
    let address = format!("{}:{}", name, url.port_or_known_default().unwrap_or(0));
    std::env::var("HORNHOOF_MACHINE_TEST_CA")
        .is_ok_and(|path| std::path::Path::new(&path).is_absolute())
        && std::env::var("HORNHOOF_MACHINE_TEST_HOSTS")
            .is_ok_and(|list| list.split(',').any(|item| item.trim() == address))
}
#[cfg(not(debug_assertions))]
fn test_host(_: &Url) -> bool {
    false
}

pub(super) fn public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(
                (a, b, c),
                (0 | 10 | 127 | 224..=255, _, _)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (192, 168, _)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
            )
        }
        IpAddr::V6(ip) => {
            let [first, second, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&first)
                && !matches!(
                    (first, second),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}

async fn client(url: &Url, seconds: u64) -> Result<Client> {
    let host = url.domain().ok_or(Error::INVALID)?;
    let port = url.port_or_known_default().ok_or(Error::INVALID)?;
    let builder = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(seconds));
    #[cfg(debug_assertions)]
    if test_host(url) {
        let path = std::env::var("HORNHOOF_MACHINE_TEST_CA").map_err(|_| Error::INVALID)?;
        let pem = std::fs::read(path).map_err(|_| Error::INVALID)?;
        let ca = reqwest::Certificate::from_pem(&pem).map_err(|_| Error::INVALID)?;
        return builder
            .tls_built_in_root_certs(false)
            .add_root_certificate(ca)
            .resolve(
                host,
                SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), port),
            )
            .build()
            .map_err(|_| Error::UNREACHABLE);
    }
    let answers: Vec<SocketAddr> = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .map_err(|_| Error::UNREACHABLE)?
    .map_err(|_| Error::UNREACHABLE)?
    .collect();
    if answers.is_empty()
        || !answers
            .iter()
            .all(|addr| public(addr.ip()) && addr.port() == port)
    {
        return Err(Error::INVALID);
    }
    builder
        .resolve_to_addrs(host, &answers)
        .build()
        .map_err(|_| Error::UNREACHABLE)
}
pub fn https() -> Transport {
    Arc::new(|base, msg, timeout| {
        Box::pin(async move {
            let mut url = origin(&base)?;
            let agent = client(&url, timeout).await?;
            url.set_path(PATH);
            let mut response = agent
                .post(url)
                .header("X-Hornhoof", "machine/1")
                .json(&msg)
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() && !e.is_connect() {
                        Error::TIMEOUT
                    } else {
                        Error::UNREACHABLE
                    }
                })?;
            if matches!(
                response.status(),
                StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT
            ) {
                return Err(Error::TIMEOUT);
            }
            if !response.status().is_success()
                || response.content_length().is_some_and(|n| n > LIMIT as u64)
            {
                return Err(Error::UNREACHABLE);
            }
            let mut bytes = Vec::new();
            while let Some(part) = response.chunk().await.map_err(|e| {
                if e.is_timeout() {
                    Error::TIMEOUT
                } else {
                    Error::UNREACHABLE
                }
            })? {
                if bytes.len() + part.len() > LIMIT {
                    return Err(Error::UNREACHABLE);
                }
                bytes.extend_from_slice(&part);
            }
            serde_json::from_slice(&bytes).map_err(|_| Error::UNREACHABLE)
        })
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricts_destinations_before_network_io() {
        for input in [
            "https://127.0.0.1",
            "https://[::1]",
            "https://0x.local",
            "http://external.example",
            "https://admin@external.example",
            "https://external.example:9000",
            "https://external.example/a",
            "https://external.example?x",
        ] {
            assert!(origin(input).is_err(), "{input}");
        }
        for address in [
            "127.0.0.1",
            "0.0.0.0",
            "172.16.4.1",
            "10.20.30.40",
            "192.168.0.4",
            "169.254.169.254",
            "100.64.0.1",
            "198.18.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "fc00::4",
            "fe80::1",
            "2002:7f00:1::",
            "2001:db8::1",
        ] {
            assert!(!public(address.parse().unwrap()), "{address}");
        }
    }
}
