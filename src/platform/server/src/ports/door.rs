//! The door of the machines as a slice holds it: types and traits, no implementation. The one implementation is the
//! platform's and is reached only through `Resources::door()`, which a slice has when the host granted it the port.

use axum::{body::Bytes, http::StatusCode};
use std::{
    future::Future,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    pin::Pin,
    sync::Arc,
    time::Duration,
};

/// The most a request body may carry, in bytes: taken by a door and sent by a machine.
/// A letter or an answer ([`crate::TEXT_BYTES`]) with what goes around it: the copy shown, the latest turns,
/// JSON escapes and the signed envelope in base64.
pub const MAX_BODY: usize = crate::BODY_BYTES;
/// The most the answer to [`DoorPort::send`] may carry, in bytes.
pub const MAX_ANSWER: usize = MAX_BODY;
/// The longest [`Ask::within`]: above the wait of a machine for a model.
pub const MAX_WITHIN: Duration = Duration::from_secs(300);

/// The blocks a private network must lie in: RFC 1918, unique local addresses, loopback.
const PRIVATE: [(IpAddr, u8); 6] = [
    (IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)), 8),
    (IpAddr::V4(Ipv4Addr::new(172, 16, 0, 0)), 12),
    (IpAddr::V4(Ipv4Addr::new(192, 168, 0, 0)), 16),
    (IpAddr::V4(Ipv4Addr::new(127, 0, 0, 0)), 8),
    (IpAddr::V6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0)), 7),
    (IpAddr::V6(Ipv6Addr::LOCALHOST), 128),
];

/// A network: an address and the length of its prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Net {
    addr: IpAddr,
    prefix: u8,
}
/// The address as a number and the width of its family.
fn bits(ip: IpAddr) -> (u128, u8) {
    match ip {
        IpAddr::V4(v4) => (u128::from(u32::from(v4)), 32),
        IpAddr::V6(v6) => (u128::from(v6), 128),
    }
}
impl Net {
    /// `10.0.0.0/8`, `fd00::/8`: the address and a prefix that fits it, with no host bits set and not `/0`; nothing else.
    pub fn parse(text: &str) -> Option<Self> {
        let (addr, prefix) = text.split_once('/')?;
        if prefix.is_empty() || prefix.len() > 3 || !prefix.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let addr: IpAddr = addr.parse().ok()?;
        let prefix: u8 = prefix.parse().ok()?;
        let (value, width) = bits(addr);
        if prefix == 0 || prefix > width || value & ((1u128 << (width - prefix)) - 1) != 0 {
            return None;
        }
        Some(Self { addr, prefix })
    }
    /// An IPv4 peer that a dual-stack socket tells as an IPv6 address is judged as the IPv4 address it carries.
    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
            v4 => v4,
        };
        let ((mine, width), (theirs, other)) = (bits(self.addr), bits(ip));
        let shift = u32::from(width - self.prefix);
        width == other && mine >> shift == theirs >> shift
    }
    /// The whole network lies in RFC 1918 (10/8, 172.16/12, 192.168/16), in a unique local range (fc00::/7) or in loopback.
    pub fn inside_private(&self) -> bool {
        PRIVATE.iter().any(|&(addr, prefix)| {
            self.prefix >= prefix && Self { addr, prefix }.contains(self.addr)
        })
    }
}

/// Where the door writes its lines.
pub type Journal = Arc<dyn Fn(String) + Send + Sync>;

/// What the caller gives the door to be started.
pub struct Config {
    /// The address of an interface of this computer: not `0.0.0.0` and not `::`.
    pub bind: IpAddr,
    /// The peers that are let in: a connection from anywhere else is closed before TLS.
    pub allowed: Net,
    /// 0: any free port; see [`OpenDoor::port`].
    pub port: u16,
    /// The most connections open at once; one more is closed at once.
    pub max_conns: usize,
    /// The Ed25519 key of the door, PKCS#8.
    pub key: Vec<u8>,
    /// Where the door writes what it has to say, one line at a time: the time, the answer given and nothing of what was asked.
    pub journal: Journal,
}

/// The body of a request in, the status and the body of the answer out.
pub type Handler =
    Arc<dyn Fn(Bytes) -> Pin<Box<dyn Future<Output = (StatusCode, Bytes)> + Send>> + Send + Sync>;

/// A future of the port, boxed so that the traits can be held as values.
pub type Later<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Why a door was not started or a key has no print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The port asked for is taken by something else: said as it is, never changed for another.
    PortInUse,
    Invalid(&'static str),
}

/// One request of a machine to the door of another installation.
pub struct Ask {
    /// `https://<IP>:<port>` and nothing more; a private address or this computer, a port from 1024.
    pub origin: String,
    /// The SHA-256 of the SubjectPublicKeyInfo of the door's key, 64 lower-case hex: what [`DoorPort::fingerprint`] gives.
    pub print: String,
    pub body: Bytes,
    /// The term of the whole request, above zero and at most [`MAX_WITHIN`].
    pub within: Duration,
}

/// Why a request got no answer. After `Unreachable`, `Timeout` and `TooLarge` the door may have had the request; only
/// after `Invalid` and `WrongKey` has it certainly not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsent {
    /// The origin, the print, the body or the term will not do; no connection was made.
    Invalid(&'static str),
    /// No connection or TLS (for any reason but the key) within 6 s, or the connection broke.
    Unreachable,
    /// The key of the door is not the one named; the body was not sent.
    WrongKey,
    /// [`Ask::within`] ran out, at whatever stage.
    Timeout,
    /// The answer is longer than [`MAX_ANSWER`].
    TooLarge,
}

pub trait DoorPort: Send + Sync {
    /// Starts listening: see [`Config`].
    fn start(
        &self,
        config: Config,
        handler: Handler,
    ) -> Later<'_, Result<Box<dyn OpenDoor>, Refusal>>;
    /// The SHA-256 of the SubjectPublicKeyInfo of the key (Ed25519, PKCS#8) in lower case hex: what a machine pins.
    fn fingerprint(&self, key: &[u8]) -> Result<String, Refusal>;
    /// One `POST /machine` to a door whose key is known, never repeated; an answer of any status is an answer.
    fn send(&self, ask: Ask) -> Later<'_, Result<(StatusCode, Bytes), Unsent>>;
}

/// A door that is listening. Losing it without [`OpenDoor::stop`] closes it all the same.
pub trait OpenDoor: Send + Sync {
    fn port(&self) -> u16;
    /// Stops listening and drops every connection; when it returns the port is closed.
    fn stop(self: Box<Self>) -> Later<'static, ()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(text: &str) -> Net {
        Net::parse(text).unwrap_or_else(|| panic!("{text} is a network"))
    }

    #[test]
    fn a_network_is_an_address_with_a_prefix_that_fits_and_the_private_ones_are_told_from_the_rest()
    {
        for good in [
            "10.0.0.0/8",
            "192.168.1.0/24",
            "127.0.0.0/8",
            "fd00::/8",
            "::1/128",
            "8.8.8.0/24",
        ] {
            assert!(Net::parse(good).is_some(), "{good}");
        }
        for bad in [
            "",
            "10.0.0.0",
            "10.0.0.0/33",
            "10.0.0.1/8",
            "0.0.0.0/0",
            "::/0",
            "x/8",
            "10.0.0.0/-1",
            "fd00::/129",
            "10.0.0.0/8/8",
            " 10.0.0.0/8",
        ] {
            assert!(Net::parse(bad).is_none(), "{bad:?}");
        }
        let lan = net("192.168.1.0/24");
        assert!(lan.contains("192.168.1.77".parse().unwrap()));
        assert!(!lan.contains("192.168.2.1".parse().unwrap()));
        assert!(!lan.contains("fd00::1".parse().unwrap()));
        // A dual-stack socket tells an IPv4 peer as an IPv6 address: it is judged as the IPv4 address it carries.
        assert!(lan.contains("::ffff:192.168.1.5".parse().unwrap()));
        assert!(!lan.contains("::ffff:192.168.2.5".parse().unwrap()));
        for private in [
            "10.0.0.0/8",
            "10.1.0.0/16",
            "172.16.0.0/12",
            "172.31.0.0/16",
            "192.168.0.0/16",
            "127.0.0.0/8",
            "fd00::/8",
            "fc00::/7",
            "::1/128",
        ] {
            assert!(net(private).inside_private(), "{private}");
        }
        for public in [
            "8.8.8.0/24",
            "172.32.0.0/16",
            "172.0.0.0/8",
            "10.0.0.0/7",
            "192.168.0.0/15",
            "100.64.0.0/10",
            "169.254.0.0/16",
            "0.0.0.0/1",
            "fe80::/10",
            "2001:db8::/32",
        ] {
            assert!(!net(public).inside_private(), "{public}");
        }
    }
}
