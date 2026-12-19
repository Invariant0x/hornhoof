//! Rust port of Hornhoof V1 apps/node/src/phones/adb.ts. This installation
//! only borrows the owner's existing ADB server. See SOURCE.md.
use super::{Error, Result};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Platform {
    MacOs,
    Linux,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Endpoint {
    pub program: &'static str,
    pub host: &'static str,
    pub port: &'static str,
}

impl Platform {
    pub(super) const fn current() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else {
            None
        }
    }

    pub(super) const fn host_args(self) -> [&'static str; 4] {
        match self {
            Self::MacOs => ["-H", "127.0.0.1", "-P", "5037"],
            Self::Linux => ["-H", "host.docker.internal", "-P", "5037"],
        }
    }

    const fn binaries(self) -> &'static [&'static str] {
        match self {
            Self::MacOs => &["/opt/homebrew/bin/adb", "/usr/local/bin/adb"],
            Self::Linux => &["/usr/bin/adb"],
        }
    }
}

pub(super) fn resolve_endpoint(
    platform: Platform,
    available: impl Fn(&str) -> bool,
) -> Option<Endpoint> {
    let program = platform.binaries().iter().copied().find(|p| available(p))?;
    let [_, host, _, port] = platform.host_args();
    Some(Endpoint {
        program,
        host,
        port,
    })
}

fn is_trusted_binary(path: &str) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .is_ok_and(|meta| meta.is_file() && (meta.permissions().mode() & 0o111) != 0)
    }
    #[cfg(not(unix))]
    {
        std::fs::metadata(path).is_ok_and(|meta| meta.is_file())
    }
}

#[cfg(test)]
type Mock = std::sync::Arc<dyn Fn(&[&str], &[u8]) -> Result<Vec<u8>> + Send + Sync>;

#[derive(Clone, Default)]
pub(super) struct Adb {
    #[cfg(test)]
    pub mock: Option<Mock>,
    #[cfg(test)]
    pub platform: Option<Platform>,
    #[cfg(test)]
    pub delay: Option<Duration>,
    #[cfg(test)]
    pub list_timeout: Option<Duration>,
}

fn failed(_: std::io::Error) -> Error {
    Error::Unavailable
}

impl Adb {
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
        #[cfg(test)]
        let platform = self.platform.or_else(Platform::current);
        #[cfg(not(test))]
        let platform = Platform::current();
        let platform = platform.ok_or(Error::Unavailable)?;
        let mut args_full = platform.host_args().to_vec();
        let id;
        if let Some(t) = transport {
            id = t.to_string();
            args_full.extend(["-t", &id]);
        }
        args_full.extend_from_slice(args);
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
        if cfg!(test) {
            return Err(Error::Unavailable);
        }
        let endpoint = resolve_endpoint(platform, is_trusted_binary).ok_or(Error::Unavailable)?;
        // On native macOS only borrow an already listening host ADB server so
        // spawning adb never auto-starts a daemon or reads credential folders.
        if platform == Platform::MacOs {
            match timeout(
                PROBE_TIMEOUT,
                tokio::net::TcpStream::connect(("127.0.0.1", 5037)),
            )
            .await
            {
                Ok(Ok(_)) => {}
                Ok(Err(_)) => return Err(Error::Unavailable),
                Err(_) => return Err(Error::Timeout),
            }
        }
        let mut child = Command::new(endpoint.program)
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
    async fn identity(&self, id: u64) -> Result<Identity> {
        let raw = self
            .shell(
                id,
                "getprop ro.serialno; getprop ro.product.manufacturer; getprop ro.kernel.qemu; am get-current-user",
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
}
#[derive(Clone)]
pub(super) struct Binding {
    pub device: Device,
    pub identity: Identity,
}
#[derive(Clone, PartialEq)]
pub(super) struct Identity {
    hardware: [u8; 32],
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
    let hardware = Sha256::digest(format!("android:{maker}:{serial}")).into();
    Ok(Identity { hardware, user })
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
        });
        if devices.len() > 100 {
            return Err(Error::Unavailable);
        }
    }
    Ok(devices)
}
