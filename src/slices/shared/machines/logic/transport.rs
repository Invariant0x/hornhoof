//! Only an approved HTTPS origin plus one fixed endpoint can be contacted.
//! Resolve once, validate every answer, then pin the validated addresses in
//! the client of that origin. Never consult process proxy settings or follow redirects.
use super::{Error, Result, protocol::Envelope};
use app_platform::ports::door::{Ask, DoorPort, MAX_WITHIN, Unsent};
use reqwest::{Client, StatusCode, Url, redirect::Policy};
use std::{
    collections::HashMap,
    future::Future,
    net::{IpAddr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

pub const PATH: &str = "/api/shared/machines/inbound";
pub const LIMIT: usize = app_platform::ports::door::MAX_BODY;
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
    if host.ends_with(".test") || url.port().is_some() {
        return Err(Error::INVALID);
    }
    Ok(url)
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

async fn client(url: &Url) -> Result<Client> {
    let host = url.domain().ok_or(Error::INVALID)?;
    let port = url.port_or_known_default().ok_or(Error::INVALID)?;
    let builder = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(6))
        // A link that died is told by its probes, however long the answer is waited for; one that was silent for
        // longer is not trusted with a packet.
        .tcp_keepalive(Duration::from_secs(30))
        .pool_idle_timeout(Duration::from_secs(30));
    let answers: Vec<SocketAddr> = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .map_err(|_| Error::AWAY)?
    .map_err(|_| Error::AWAY)?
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
/// The other side answers 403 with `{"error":"revoked"}` only when it no longer knows the pair;
/// every other refusal (stale clock, replayed request, closed channel) stays an ordinary failure.
async fn is_revoked(response: &mut reqwest::Response) -> bool {
    let Ok(Some(part)) = response.chunk().await else {
        return false;
    };
    says_revoked(&part)
}
/// One packet to the door of another installation, by the platform's port: never repeated, and never by another way when it fails.
pub(super) async fn by_the_door(
    port: Arc<dyn DoorPort>,
    origin: &str,
    print: &str,
    message: &Envelope,
    timeout: u64,
) -> Result<Envelope> {
    let body = serde_json::to_vec(message).map_err(|_| Error::INVALID)?;
    let (status, answer) = port
        .send(Ask {
            origin: origin.to_owned(),
            print: print.to_owned(),
            body: body.into(),
            // The door has its own longest term.
            within: Duration::from_secs(timeout).min(MAX_WITHIN),
        })
        .await
        .map_err(|unsent| match unsent {
            Unsent::WrongKey => Error::DOOR_KEY,
            Unsent::Invalid(_) => Error::INVALID,
            Unsent::Timeout => Error::TIMEOUT,
            Unsent::Unreachable | Unsent::TooLarge => Error::UNREACHABLE,
        })?;
    // A status that is not 200 is read as the other transport reads it.
    if matches!(
        status,
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT
    ) {
        return Err(Error::TIMEOUT);
    }
    if status == StatusCode::FORBIDDEN && says_revoked(&answer) {
        return Err(Error::REVOKED);
    }
    if !status.is_success() {
        return Err(Error::UNREACHABLE);
    }
    serde_json::from_slice(&answer).map_err(|_| Error::UNREACHABLE)
}
fn says_revoked(part: &[u8]) -> bool {
    part.len() <= 256
        && serde_json::from_slice::<serde_json::Value>(part)
            .is_ok_and(|v| v["error"] == Error::REVOKED.1)
}
/// The client of an origin is kept with its open connections: a new connection for every packet costs three journeys more.
pub fn https() -> Transport {
    let kept = Arc::new(Mutex::new(HashMap::<String, Client>::new()));
    Arc::new(move |base, msg, timeout| {
        let kept = kept.clone();
        Box::pin(async move {
            let url = origin(&base)?;
            let known = kept
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&base)
                .cloned();
            let agent = match known {
                Some(agent) => agent,
                None => client(&url).await?,
            };
            let answer = carry(&agent, url, &msg, timeout).await;
            let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
            // A packet that was not carried: the next one looks the address up anew.
            if matches!(
                answer,
                Err(Error::AWAY | Error::UNREACHABLE | Error::TIMEOUT)
            ) {
                kept.remove(&base);
            } else {
                kept.insert(base, agent);
            }
            answer
        })
    })
}
pub(super) async fn carry(
    agent: &Client,
    mut url: Url,
    msg: &Envelope,
    timeout: u64,
) -> Result<Envelope> {
    url.set_path(PATH);
    let mut response = agent
        .post(url)
        .timeout(Duration::from_secs(timeout))
        .header("X-Hornhoof", "machine/1")
        .json(msg)
        .send()
        .await
        .map_err(|e| {
            if e.is_connect() {
                Error::AWAY
            } else if e.is_timeout() {
                Error::TIMEOUT
            } else {
                Error::UNREACHABLE
            }
        })?;
    // No ship answers this at the path: whoever holds the address says that no ship is there now.
    if response.status() == StatusCode::NOT_FOUND {
        return Err(Error::AWAY);
    }
    if matches!(
        response.status(),
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT
    ) {
        return Err(Error::TIMEOUT);
    }
    if response.status() == StatusCode::FORBIDDEN && is_revoked(&mut response).await {
        return Err(Error::REVOKED);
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
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricts_destinations_before_network_io() {
        for input in [
            "https://127.0.0.1",
            "https://[::1]",
            "https://mac.local",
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
