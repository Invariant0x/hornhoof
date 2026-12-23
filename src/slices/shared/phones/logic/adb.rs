//! Rust port of Hornhoof V1 apps/node/src/phones/adb.ts. This installation
//! only borrows the owner's existing ADB server. See SOURCE.md.
use super::{
    Error, Result,
    server::{Platform, resolve_endpoint},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

pub(super) const PNG_LIMIT: usize = 16 * 1024 * 1024;
const LIST_LIMIT: usize = 64 * 1024;
const META_LIMIT: usize = 4 * 1024;
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
const CMD_TIMEOUT: Duration = Duration::from_secs(8);
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);

fn is_trusted_binary(path: &str) -> bool {
    super::super::resources()
        .program(None, &[path])
        .is_ok_and(|found| found.is_some())
}

#[cfg(test)]
type Mock = std::sync::Arc<dyn Fn(&[&str], &[u8]) -> Result<Vec<u8>> + Send + Sync>;

#[cfg(test)]
type Hear = std::sync::Arc<dyn Fn(&[&str]) + Send + Sync>;

#[derive(Clone)]
pub(super) struct Adb {
    pub in_container: bool,
    /// The adb program to run; `None` is the platform's own, found among its trusted paths.
    pub program: Option<std::path::PathBuf>,
    /// Where the ADB server must be listening before adb is asked at all (see `run`).
    pub probe: std::net::SocketAddr,
    #[cfg(test)]
    pub mock: Option<Mock>,
    #[cfg(test)]
    pub platform: Option<Platform>,
    #[cfg(test)]
    pub delay: Option<Duration>,
    #[cfg(test)]
    pub list_timeout: Option<Duration>,
    // Set only by the one test that talks to the real adb; it hears every call.
    #[cfg(test)]
    pub real: Option<Hear>,
}

fn failed(_: std::io::Error) -> Error {
    Error::Unavailable
}

/// The ADB server of this machine: nothing else is ever probed.
const LOOPBACK_SERVER: std::net::SocketAddr =
    std::net::SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 5037);

impl Default for Adb {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Adb {
    /// The working values: the platform's own adb program and the loopback server.
    pub fn new(in_container: bool) -> Self {
        Self {
            in_container,
            program: None,
            probe: LOOPBACK_SERVER,
            #[cfg(test)]
            mock: None,
            #[cfg(test)]
            platform: None,
            #[cfg(test)]
            delay: None,
            #[cfg(test)]
            list_timeout: None,
            #[cfg(test)]
            real: None,
        }
    }

    fn platform(&self) -> Option<Platform> {
        #[cfg(test)]
        if let Some(forced) = self.platform {
            return Some(forced);
        }
        Platform::current(self.in_container)
    }

    // The adb program: a stand-in handed in by a test, else the platform's own trusted one.
    fn program(&self, platform: Platform) -> Result<std::path::PathBuf> {
        match &self.program {
            Some(program) => Ok(program.clone()),
            None => resolve_endpoint(platform, is_trusted_binary)
                .map(|endpoint| endpoint.program.into())
                .ok_or(Error::Unavailable),
        }
    }

    // On a loopback address only borrow an already listening ADB server so
    // spawning adb never auto-starts a daemon or reads credential folders.
    async fn borrow_server(&self, platform: Platform) -> Result<()> {
        if !platform.needs_loopback_probe() {
            return Ok(());
        }
        match timeout(PROBE_TIMEOUT, tokio::net::TcpStream::connect(self.probe)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(_)) => Err(Error::Unavailable),
            Err(_) => Err(Error::Timeout),
        }
    }

    // Neither host nor executable nor a serial number comes from a request.
    // The only device selector ever passed to ADB is a checked transport ID.
    async fn run(
        &self,
        transport: Option<u64>,
        args: &[&str],
        stdin: &[u8],
        cap: usize,
        limit: Duration,
    ) -> Result<Vec<u8>> {
        let platform = self.platform().ok_or(Error::Unavailable)?;
        let mut args_full = platform.host_args().to_vec();
        let id;
        if let Some(t) = transport {
            id = t.to_string();
            args_full.extend(["-t", &id]);
        }
        args_full.extend_from_slice(args);
        #[cfg(test)]
        self.real.iter().for_each(|hear| hear(&args_full));
        #[cfg(test)]
        if let Some(mock) = &self.mock {
            let delay = self.delay;
            let work = async {
                if let Some(wait) = delay {
                    tokio::time::sleep(wait).await;
                }
                mock(&args_full, stdin)
            };
            return timeout(limit, work).await.map_err(|_| Error::Timeout)?;
        }
        // A test build reaches a process only through a stand-in program, or through the one test that
        // asks for the real adb (`real`); nothing else can come to the owner's adb by accident.
        #[cfg(test)]
        if self.real.is_none() && self.program.is_none() {
            return Err(Error::Unavailable);
        }
        let program = self.program(platform)?;
        self.borrow_server(platform).await?;
        let mut child = Command::new(program)
            .env_clear()
            .args(args_full)
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(failed)?;
        let mut sink = child.stdin.take().ok_or(Error::Unavailable)?;
        let stream = child.stdout.take().ok_or(Error::Unavailable)?;
        let mut bytes = Vec::new();
        let work = async {
            let send = async move {
                sink.write_all(stdin).await.map_err(failed)?;
                sink.shutdown().await.map_err(failed)
            };
            let read = async {
                stream
                    .take(cap as u64 + 1)
                    .read_to_end(&mut bytes)
                    .await
                    .map_err(failed)?;
                if bytes.len() > cap {
                    return Err(Error::Unavailable);
                }
                Ok(())
            };
            let wait = async { child.wait().await.map_err(failed) };
            let (_, _, status) = tokio::try_join!(send, read, wait)?;
            if !status.success() {
                return Err(Error::Unavailable);
            }
            Ok(bytes)
        };
        timeout(limit, work).await.map_err(|_| Error::Timeout)?
    }

    pub async fn list(&self, salt: &[u8; 32]) -> Result<Vec<Device>> {
        #[cfg(test)]
        let limit = self.list_timeout.unwrap_or(LIST_TIMEOUT);
        #[cfg(not(test))]
        let limit = LIST_TIMEOUT;
        let data = self
            .run(None, &["devices", "-l"], &[], LIST_LIMIT, limit)
            .await?;
        parse_devices(&data, salt)
    }
    pub async fn shell(&self, id: u64, command: &str, input: &[u8]) -> Result<String> {
        let data = self
            .run(
                Some(id),
                &["shell", "-T", command],
                input,
                META_LIMIT,
                CMD_TIMEOUT,
            )
            .await?;
        String::from_utf8(data).map_err(|_| Error::Unavailable)
    }
    pub async fn image(&self, id: u64) -> Result<Vec<u8>> {
        self.run(
            Some(id),
            &["exec-out", "screencap", "-p"],
            &[],
            PNG_LIMIT,
            CMD_TIMEOUT,
        )
        .await
    }
    /// Who the phone on this transport is, from the phone itself: maker, hardware serial, Android user.
    pub async fn identity(&self, id: u64) -> Result<Identity> {
        let raw = self
            .shell(
                id,
                "getprop ro.serialno | grep . || getprop ro.boot.serialno; getprop ro.product.manufacturer; getprop ro.kernel.qemu; am get-current-user",
                &[],
            )
            .await
            .map_err(|err| match err {
                Error::Timeout => Error::Timeout,
                _ => Error::Changed,
            })?;
        identity(&raw)
    }
    pub async fn bind_device(&self, current: Device) -> Result<Binding> {
        let identity = self.identity(current.transport).await?;
        let binding = Binding {
            device: current,
            identity,
        };
        self.verify(&binding).await?;
        Ok(binding)
    }
    pub async fn verify(&self, binding: &Binding) -> Result<()> {
        if self.identity(binding.device.transport).await? != binding.identity {
            return Err(Error::Changed);
        }
        Ok(())
    }
}

#[derive(Clone, Serialize)]
pub(super) struct Device {
    pub id: String,
    pub model: Option<String>,
    pub status: &'static str,
    pub wireless: bool,
    #[serde(skip)]
    pub transport: u64,
    /// How adb names the phone. It stays on the server and never goes to the client.
    #[serde(skip)]
    pub serial: String,
}
#[derive(Clone)]
pub(super) struct Binding {
    pub device: Device,
    pub identity: Identity,
}
/// What the phone says it is. The registry's key is made from the maker and the hardware serial by the keys of the
/// project (`Keys`); they stay on the server and are never shown.
#[derive(Clone, PartialEq)]
pub(super) struct Identity {
    pub maker: String,
    pub serial: String,
    pub user: u32,
}

fn valid_serial(s: &str) -> bool {
    s.len() <= 200
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

// PhoneSerial and physical-device checks adapted from V1. A serial and the
// manufacturer fingerprint stay server-side. Pairing a different Android user
// on the same device also ends the current control session.
fn identity(raw: &str) -> Result<Identity> {
    let mut fields = raw.lines().map(str::trim);
    let serial = fields.next().unwrap_or("");
    let maker = fields.next().unwrap_or("").to_lowercase();
    let emulated = fields.next().ok_or(Error::Unverified)?;
    let user = fields
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .ok_or(Error::Unverified)?;
    if !valid_serial(serial)
        || serial.len() < 4
        || matches!(serial.to_lowercase().as_str(), "unknown" | "null" | "none")
        || !(1..=100).contains(&maker.chars().count())
        || !maker
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-".contains(c))
        || !matches!(emulated, "" | "0")
        || fields.next().is_some()
    {
        return Err(Error::Unverified);
    }
    Ok(Identity {
        maker,
        serial: serial.to_owned(),
        user,
    })
}

fn parse_devices(data: &[u8], salt: &[u8; 32]) -> Result<Vec<Device>> {
    let result = std::str::from_utf8(data).map_err(|_| Error::Unavailable)?;
    if !result
        .lines()
        .any(|line| line.trim() == "List of devices attached")
    {
        return Err(Error::Unavailable);
    }
    let mut devices = Vec::new();
    for line in result.lines() {
        let mut fields = line.split_ascii_whitespace();
        let (Some(serial), Some(state)) = (fields.next(), fields.next()) else {
            continue;
        };
        if serial.len() > 260
            || serial.starts_with("emulator-")
            || !(valid_serial(serial) || serial.parse::<std::net::SocketAddr>().is_ok())
        {
            continue;
        }
        let mut status = match state {
            "device" => "device",
            "unauthorized" => "unauthorized",
            "offline" => "offline",
            "no" | "authorizing" | "connecting" => "unverified",
            _ => continue,
        };
        let mut transport = None;
        let mut model = None;
        for field in fields {
            if let Some(value) = field.strip_prefix("transport_id:") {
                if transport.is_some() {
                    return Err(Error::Unverified);
                }
                transport = value.parse::<u64>().ok().filter(|&v| v > 0);
            } else if let Some(value) = field.strip_prefix("model:")
                && value.len() <= 100
                && valid_serial(value)
            {
                model = Some(value.replace('_', " "));
            }
        }
        let transport = transport.unwrap_or_default();
        if transport == 0 && status == "device" {
            status = "unverified";
        }
        if transport != 0 && devices.iter().any(|d: &Device| d.transport == transport) {
            return Err(Error::Unverified);
        }
        let mut hash = Sha256::new();
        hash.update(salt);
        hash.update(transport.to_be_bytes());
        hash.update(serial);
        let id = format!("{:x}", hash.finalize());
        let wireless = serial.contains(':')
            || serial.contains("._adb-tls-")
            || serial.contains("._adb.")
            || serial.ends_with("._tcp")
            || serial.ends_with("._tcp.");
        devices.push(Device {
            id,
            model,
            status,
            wireless,
            transport,
            serial: serial.to_owned(),
        });
        if devices.len() > 100 {
            return Err(Error::Unavailable);
        }
    }
    Ok(devices)
}
