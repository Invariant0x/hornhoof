//! A phone asked itself for the port of its wireless debugging: one mDNS question sent to its own address, which a
//! server behind Docker's bridge can do where it hears no announcement. The answer comes from the network: every length
//! is checked, a pointer only leads back, and only the address asked is listened to.
use super::{adb::Service, registry::CONNECT_SERVICE};
use std::{net::SocketAddr, time::Duration};
use tokio::{net::UdpSocket, time::timeout};

/// UDP loses packets; a phone answers in a fraction of the wait.
const TRIES: usize = 3;
const WAIT: Duration = Duration::from_millis(500);
const SRV: usize = 33;

/// What the phone at this address says it can be connected at; nothing when it does not answer.
pub(super) async fn ask(at: SocketAddr) -> Vec<Service> {
    // A test build asks no phone of the real network: a stand-in has a port of its own.
    if cfg!(test) && at.port() == 5353 {
        return Vec::new();
    }
    let mut question = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in CONNECT_SERVICE.split('.').chain(["local"]) {
        question.push(label.len() as u8);
        question.extend(label.as_bytes());
    }
    // The end of the name, type PTR, class IN.
    question.extend([0, 0, 12, 0, 1]);
    let any = if at.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let Ok(socket) = UdpSocket::bind(any).await else {
        return Vec::new();
    };
    // A connected socket takes datagrams of this address alone.
    if socket.connect(at).await.is_err() {
        return Vec::new();
    }
    let mut said = [0; 4096];
    for _ in 0..TRIES {
        if socket.send(&question).await.is_err() {
            break;
        }
        if let Ok(Ok(length)) = timeout(WAIT, socket.recv(&mut said)).await {
            let heard = services(&said[..length], at).unwrap_or_default();
            if !heard.is_empty() {
                return heard;
            }
        }
    }
    Vec::new()
}

fn number(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at + 2)?;
    Some(usize::from(u16::from_be_bytes(bytes.try_into().ok()?)))
}
/// The labels of the name at `at`, and where what follows it starts.
fn name(data: &[u8], mut at: usize) -> Option<(Vec<&[u8]>, usize)> {
    let mut labels = Vec::new();
    let mut after = None;
    loop {
        match usize::from(*data.get(at)?) {
            0 => return Some((labels, after.unwrap_or(at + 1))),
            length @ 1..=63 if labels.len() < 8 => {
                labels.push(data.get(at + 1..at + 1 + length)?);
                at += 1 + length;
            }
            192.. => {
                let back = number(data, at)? & 0x3fff;
                if back >= at {
                    return None;
                }
                after.get_or_insert(at + 2);
                at = back;
            }
            _ => return None,
        }
    }
}
/// The SRV records of the service in an answer, each at the address that was asked; `None`: not a whole answer.
fn services(data: &[u8], asked: SocketAddr) -> Option<Vec<Service>> {
    if data.get(2)? & 0x80 == 0 {
        return None;
    }
    let mut at = 12;
    for _ in 0..number(data, 4)? {
        at = name(data, at)?.1 + 4;
    }
    let records = number(data, 6)? + number(data, 8)? + number(data, 10)?;
    let mut heard = Vec::new();
    for _ in 0..records {
        let (owner, fixed) = name(data, at)?;
        let (kind, length) = (number(data, fixed)?, number(data, fixed + 8)?);
        let body = data.get(fixed + 10..fixed + 10 + length)?;
        at = fixed + 10 + length;
        let [instance, service @ ..] = owner.as_slice() else {
            continue;
        };
        let expected = CONNECT_SERVICE.split('.').chain(["local"]);
        let ours = service.len() == 3
            && service
                .iter()
                .zip(expected)
                .all(|(label, word)| label.eq_ignore_ascii_case(word.as_bytes()));
        if kind != SRV || !ours {
            continue;
        }
        let port = u16::try_from(number(body, 4)?).ok()?;
        if port != 0 {
            heard.push(Service {
                instance: String::from_utf8_lossy(instance).into_owned(),
                kind: CONNECT_SERVICE.to_owned(),
                address: SocketAddr::new(asked.ip(), port),
            });
        }
    }
    Some(heard)
}
