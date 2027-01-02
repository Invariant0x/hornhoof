//! The door of the machines, this slice's side of it: the choice of the network, the key of the door, and what the door does with
//! an envelope. The listener is the platform's, reached by the port the host grants this slice; it knows nothing of what is said through it.
//!
//! The choice is the owner's, kept in the book (`Fleet.door`), off until it is made. The door's own key is a file of the private
//! folder of this slice (like `identity.pk8`, mode 0600), never in the book, an answer or a line of the journal. What comes in is
//! an envelope of `machine/1` and the fleet's commands only.
use super::{
    Error, Result,
    directory::{Directory, Shared},
    protocol::{Envelope, now},
};
use app_platform::ports::door::{Config, DoorPort, Handler, Journal, Net, OpenDoor, Refusal};
use axum::{body::Bytes, http::StatusCode};
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{future::Future, io, net::IpAddr, pin::Pin, sync::Arc};

/// The file of the key of the door, in the private folder of this slice.
const KEY_FILE: &str = "door.pk8";
/// The most connections the door has open at once.
const MAX_CONNECTIONS: usize = 32;
/// How many lines of the journal are kept in memory.
const KEPT_LINES: usize = 200;
/// The port of a door that waits to be published, when none was sent and the book has none.
const UNPUBLISHED_PORT: u16 = 47100;

/// What the owner chose: the address of an interface of this computer, the network that is let in, the port and whether it is on.
#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub enabled: bool,
    pub bind: String,
    pub cidr: String,
    pub port: u16,
}

/// What the owner sends to turn the door on or off. Off needs nothing more; on needs the interface and the network, and keeps the
/// port the book has unless another is sent.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Change {
    pub enabled: bool,
    pub bind: Option<String>,
    pub cidr: Option<String>,
    pub port: Option<u16>,
}

/// What the launcher publishes of the door, in the environment of the container: the address of the host that the port is published on, the
/// port, and whether the network that is let in is judged here (it is not on a host where the peer's address in the container is the
/// gateway's, as on Docker Desktop). Without the first two nothing is published and the door is as before: it listens on the interface the
/// owner chose.
pub const ENV_DOOR_ADDR: &str = "HORNHOOF_DOOR_ADDR";
pub const ENV_DOOR_PORT: &str = "HORNHOOF_DOOR_PORT";
pub const ENV_DOOR_FILTER: &str = "HORNHOOF_DOOR_FILTER";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Published {
    pub addr: IpAddr,
    pub port: u16,
    pub filter: bool,
}
impl Published {
    /// None when the host publishes no door; an error when it says something that is not an address, a port or `0`/`1` (a host that is
    /// wrong is not taken for one that publishes nothing).
    pub fn from_env(env: &super::client::HostEnv) -> Result<Option<Self>> {
        let (addr, port) = match (env(ENV_DOOR_ADDR), env(ENV_DOOR_PORT)) {
            (None, None) => return Ok(None),
            (Some(addr), Some(port)) => (addr, port),
            _ => return Err(Error::HOST_DOOR),
        };
        let addr: IpAddr = addr.parse().map_err(|_| Error::HOST_DOOR)?;
        let whole = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
        let port: u16 = port
            .parse()
            .ok()
            .filter(|port| whole && *port >= 1024)
            .ok_or(Error::HOST_DOOR)?;
        let filter = match env(ENV_DOOR_FILTER).as_deref() {
            None | Some("0") => false,
            Some("1") => true,
            Some(_) => return Err(Error::HOST_DOOR),
        };
        if addr.is_unspecified() {
            return Err(Error::HOST_DOOR);
        }
        Ok(Some(Self { addr, port, filter }))
    }
}
/// The address this container has towards `towards`: the local address of a UDP socket that is connected to it; no packet is sent.
pub fn container_address(towards: IpAddr) -> io::Result<IpAddr> {
    let any: IpAddr = match towards {
        IpAddr::V4(_) => std::net::Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => std::net::Ipv6Addr::UNSPECIFIED.into(),
    };
    let socket = std::net::UdpSocket::bind((any, 0))?;
    socket.connect((towards, 9))?;
    Ok(socket.local_addr()?.ip())
}
/// The network that is let in at the door of a container: the owner's own when the peer's address can be judged, otherwise the half of the
/// address space that `own` (the container's address) is in, the widest the platform's `Net` can say.
pub fn allowed_for(filter: bool, chosen: Net, own: IpAddr) -> Net {
    if filter {
        return chosen;
    }
    let upper = match own {
        IpAddr::V4(v4) => u32::from(v4) >> 31 == 1,
        IpAddr::V6(v6) => u128::from(v6) >> 127 == 1,
    };
    let half = match (own.is_ipv4(), upper) {
        (true, false) => "0.0.0.0/1",
        (true, true) => "128.0.0.0/1",
        (false, false) => "::/1",
        (false, true) => "8000::/1",
    };
    Net::parse(half).unwrap_or(chosen)
}
/// Where the chosen door is listened on: as chosen when nothing is published, at the container's own address when it is the published
/// one, nowhere when the launcher publishes another.
fn listen_place(
    chosen: (IpAddr, Net, u16),
    published: Option<Published>,
) -> Result<Option<(IpAddr, Net, u16)>> {
    let Some(published) = published else {
        return Ok(Some(chosen));
    };
    let (ip, allowed, wanted) = chosen;
    if published.addr != ip || (wanted != 0 && wanted != published.port) {
        return Ok(None);
    }
    let own = container_address(published.addr).map_err(|_| Error::HOST_DOOR)?;
    let allowed = allowed_for(published.filter, allowed, own);
    Ok(Some((own, allowed, published.port)))
}
/// The address a machine is given for a door.
fn address(bind: &str, port: u16) -> String {
    if bind.contains(':') {
        format!("https://[{bind}]:{port}")
    } else {
        format!("https://{bind}:{port}")
    }
}
fn stamped(text: String) -> String {
    format!("{} {text}", now())
}

impl Directory {
    /// A line of the journal of the door. Only what the caller gives: never the key, a code or a token.
    pub(super) fn door_note(&self, line: String) {
        eprintln!("machine-door: {line}");
        if let Ok(mut lines) = self.journal.lock() {
            if lines.len() >= KEPT_LINES {
                lines.pop_front();
            }
            lines.push_back(line);
        }
    }
    /// The lines the door wrote, the last ones: the time, the machine, the command and the code of the answer, and nothing else.
    #[cfg(test)]
    pub fn door_journal(&self) -> Vec<String> {
        self.journal
            .lock()
            .map(|lines| lines.iter().cloned().collect())
            .unwrap_or_default()
    }
    /// The key of the door: a small file of this slice's folder that only its owner can read, made on first use and never changed.
    /// Any other file at that name is not used.
    fn door_key(&self, port: &dyn DoorPort) -> Result<Vec<u8>> {
        let bytes = match self.own.stat(KEY_FILE) {
            Ok(file) if file.is_file() && file.len <= 256 && file.mode & 0o077 == 0 => {
                self.own.read(KEY_FILE)?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let made = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                    .map_err(|_| Error::STORAGE)?;
                self.own.write_new(KEY_FILE, made.as_ref(), 0o600)?;
                made.as_ref().to_vec()
            }
            _ => return Err(Error::STORAGE),
        };
        port.fingerprint(&bytes).map_err(|_| Error::STORAGE)?;
        Ok(bytes)
    }
    /// When the door is on, the address a machine is given and the print of the key it must pin: from the book, never from a request.
    pub(super) fn door_address(&self) -> Result<Option<(String, String)>> {
        let choice = self.read(|book| book.fleet.door.clone())?;
        if !choice.enabled {
            return Ok(None);
        }
        let port = self.door_port()?;
        let print = port
            .fingerprint(&self.door_key(port.as_ref())?)
            .map_err(|_| Error::STORAGE)?;
        Ok(Some((address(&choice.bind, choice.port), print)))
    }
    /// Whether the door is listening now: chosen and not listening is a door that waits for the next opening of the application, when the
    /// launcher publishes it as chosen.
    pub fn door_listening(&self) -> bool {
        self.listening.load(std::sync::atomic::Ordering::Relaxed)
    }
    /// What the owner is told of the door: `{"enabled":false}` when it is off; when it is on also `bind`, `cidr`, `port`, `origin`
    /// (`https://<bind>:<port>`, the address a machine is given), `fingerprint` (the SHA-256 of the key of the door) and `listening`.
    pub fn door_state(&self) -> Result<Value> {
        let choice = self.read(|book| book.fleet.door.clone())?;
        Ok(match self.door_address()? {
            None => json!({"enabled": false}),
            Some((origin, fingerprint)) => json!({
                "enabled": true, "bind": choice.bind, "cidr": choice.cidr, "port": choice.port,
                "origin": origin, "fingerprint": fingerprint, "listening": self.door_listening()
            }),
        })
    }
    /// Turns the door on or off as chosen, starts or stops the listener, and keeps the choice in the book. A door that cannot be
    /// started does not change the choice in the book; a port that is busy is 409, not another port.
    pub(super) async fn set_door(self: &Arc<Self>, change: Change) -> Result<Value> {
        let mut running = self.door.lock().await;
        if !change.enabled {
            if let Some(handle) = running.take() {
                handle.stop().await;
            }
            self.listening
                .store(false, std::sync::atomic::Ordering::Relaxed);
            self.update(|book| {
                book.fleet.door.enabled = false;
                Ok(())
            })?;
            self.door_note(stamped("the door is off".into()));
            return Ok(json!({"enabled": false}));
        }
        let door = self.door_port()?;
        let (Some(bind), Some(cidr)) = (change.bind, change.cidr) else {
            return Err(Error::INVALID);
        };
        let ip: IpAddr = bind.parse().map_err(|_| Error::INVALID)?;
        let allowed = Net::parse(&cidr)
            .filter(Net::inside_private)
            .ok_or(Error::INVALID)?;
        // The interface is in the network that is let in: a door nobody on that network could reach is a mistake, not a choice.
        if ip.is_unspecified() || !allowed.contains(ip) {
            self.door_note(stamped(
                "the interface is not in the network that is let in".into(),
            ));
            return Err(Error::INVALID);
        }
        // No machine is sent to a port below 1024: such a door would be one nobody can join.
        if change.port.is_some_and(|asked| (1..1024).contains(&asked)) {
            return Err(Error::INVALID);
        }
        // What the launcher publishes, when it does: the door is then where it published it, at the container's own address.
        let env = self.host_env();
        let published = Published::from_env(&env)?;
        // A new installation: the launcher says what the computer has and publishes no door yet. From inside the container the door
        // cannot listen on the address of the computer, so the choice is kept for the launcher to publish at the next opening.
        let unpublished = published.is_none() && env(super::client::ENV_CPUS).is_some();
        if unpublished && ip.to_canonical().is_loopback() {
            self.door_note(stamped(
                "an address of this computer alone cannot be published".into(),
            ));
            return Err(Error::INVALID);
        }
        let wanted = self.wanted_port(change.port, published, unpublished)?;
        let key = self.door_key(door.as_ref())?;
        if let Some(handle) = running.take() {
            handle.stop().await;
        }
        self.listening
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let place = if unpublished {
            None
        } else {
            listen_place((ip, allowed, wanted), published)?
        };
        let Some((listen_on, listen_net, listen_port)) = place else {
            return self.keep_waiting(Choice {
                enabled: true,
                bind: ip.to_string(),
                cidr,
                port: wanted,
            });
        };
        // A port that is asked for, or that the book has, is that port or none: a busy one is told, never swapped for another. A free
        // one is chosen only when none was asked for and the book has none.
        let started = self.listen(&door, key, listen_on, listen_net, listen_port);
        let handle = match started.await {
            Ok(handle) => handle,
            Err(error) => {
                return Err(if error == Refusal::PortInUse {
                    Error::PORT_BUSY
                } else {
                    Error::INVALID
                });
            }
        };
        let port = handle.port();
        self.update(|book| {
            book.fleet.door = Choice {
                enabled: true,
                bind: ip.to_string(),
                cidr,
                port,
            };
            Ok(())
        })?;
        *running = Some(handle);
        self.listening
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.door_note(stamped(format!("the door is on, port {port}")));
        self.door_state()
    }
    /// The port sent; without one the published port; without that the book's, and for a door that waits to be published, when the
    /// book has none either, the usual one. There, 0 is a port that was not sent.
    fn wanted_port(
        &self,
        sent: Option<u16>,
        published: Option<Published>,
        unpublished: bool,
    ) -> Result<u16> {
        Ok(match (sent, published) {
            (Some(port), _) if !(unpublished && port == 0) => port,
            (_, Some(published)) => published.port,
            _ => match self.read(|book| book.fleet.door.port)? {
                0 if unpublished => UNPUBLISHED_PORT,
                kept => kept,
            },
        })
    }
    /// The choice is kept and not listened on: the launcher publishes the door as chosen when the application is next opened.
    fn keep_waiting(&self, choice: Choice) -> Result<Value> {
        self.update(|book| {
            book.fleet.door = choice;
            Ok(())
        })?;
        self.door_note(stamped(
            "the door waits for the next opening of the application".into(),
        ));
        self.door_state()
    }
    /// The listener: its handler and its journal reach this directory by a weak link, so a door does not keep the slice alive.
    async fn listen(
        self: &Arc<Self>,
        door: &Arc<dyn DoorPort>,
        key: Vec<u8>,
        bind: IpAddr,
        allowed: Net,
        port: u16,
    ) -> std::result::Result<Box<dyn OpenDoor>, Refusal> {
        let (for_handler, for_journal) = (Arc::downgrade(self), Arc::downgrade(self));
        let handler: Handler = Arc::new(
            move |body: Bytes| -> Pin<Box<dyn Future<Output = (StatusCode, Bytes)> + Send>> {
                let weak = for_handler.clone();
                Box::pin(async move {
                    match weak.upgrade() {
                        Some(dir) => dir.door_handle(body).await,
                        None => (StatusCode::SERVICE_UNAVAILABLE, Bytes::new()),
                    }
                })
            },
        );
        let journal: Journal = Arc::new(move |line: String| {
            if let Some(dir) = for_journal.upgrade() {
                dir.door_note(line);
            }
        });
        door.start(
            Config {
                bind,
                allowed,
                port,
                max_conns: MAX_CONNECTIONS,
                key,
                journal,
            },
            handler,
        )
        .await
    }
    /// What the door does with the body of a request: the answer is a signed receipt (HTTP 200) for anything of the fleet that was
    /// signed and in its window, whatever the receipt says; an error of the envelope itself, or a command that is none, is the
    /// HTTP status alone. The address of the project is the one in the book, never one a machine says.
    pub async fn door_handle(&self, body: Bytes) -> (StatusCode, Bytes) {
        let origin = match self.read(|book| {
            let door = &book.fleet.door;
            door.enabled.then(|| address(&door.bind, door.port))
        }) {
            Ok(Some(origin)) => origin,
            _ => return self.refused("-", "closed", Error::DENIED),
        };
        let Ok(wire) = serde_json::from_slice::<Envelope>(&body) else {
            return self.refused("-", "envelope", Error::INVALID);
        };
        let (from, packet) = match self.verify(wire, &origin) {
            Ok(checked) => checked,
            Err(error) => return self.refused("-", "envelope", error),
        };
        let what = packet.command.name();
        match self.fleet_answer(from.clone(), packet, &origin).await {
            Ok((status, receipt)) => {
                self.door_note(stamped(format!("{from} {what} {status}")));
                match serde_json::to_vec(&receipt) {
                    Ok(bytes) => (StatusCode::OK, Bytes::from(bytes)),
                    Err(_) => self.refused(&from, what, Error::STORAGE),
                }
            }
            Err(error) => self.refused(&from, what, error),
        }
    }
    /// The HTTP status alone, with the name of the error, and a line for it.
    fn refused(&self, machine: &str, what: &str, error: Error) -> (StatusCode, Bytes) {
        self.door_note(stamped(format!("{machine} {what} {}", error.0.as_u16())));
        let status = error.0;
        (
            status,
            Bytes::from(serde_json::to_vec(&error.message()).unwrap_or_default()),
        )
    }
}

/// How soon a door that could not be opened is tried again.
const RETRY: std::time::Duration =
    std::time::Duration::from_millis(if cfg!(test) { 100 } else { 30_000 });

/// From the start of the server on: a door that the book says is on and that does not listen is turned on again, on the port it
/// had. While it cannot be (the port is still held, the network is not up yet, the owner's change of port failed) the choice stays,
/// with a line in the journal, and it is tried again.
pub(super) fn resume(dir: &Shared) {
    let dir = dir.clone();
    tokio::spawn(async move {
        // Without the port there is no door to turn on.
        if dir.door_port().is_err() {
            return;
        }
        let mut told = false;
        loop {
            // A book that cannot be read says nothing of the choice: it is read again.
            if let Ok(chosen) = dir.read(|book| book.fleet.door.clone())
                && chosen.enabled
                && !dir.door_listening()
            {
                let change = Change {
                    enabled: true,
                    bind: Some(chosen.bind),
                    cidr: Some(chosen.cidr),
                    port: Some(chosen.port),
                };
                match dir.set_door(change).await {
                    // Taken and not listening: the door waits for the next opening of the application.
                    Ok(_) if !dir.door_listening() => return,
                    Ok(_) => told = false,
                    Err(_) if !told => {
                        told = true;
                        dir.door_note(stamped("the door could not be turned on again".into()));
                    }
                    Err(_) => {}
                }
            }
            tokio::time::sleep(RETRY).await;
        }
    });
}
