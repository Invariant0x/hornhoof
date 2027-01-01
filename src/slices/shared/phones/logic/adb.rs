//! Rust port of Hornhoof V1 apps/node/src/phones/adb.ts. This installation
//! only borrows the owner's existing ADB server. See SOURCE.md.
use super::{
    Error, Result,
    server::{Platform, resolve_program},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    pin::Pin,
    process::Stdio,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt, ReadBuf},
    process::{Child, ChildStdout, Command},
    time::timeout,
};

pub(super) const PNG_LIMIT: usize = 16 * 1024 * 1024;
const LIST_LIMIT: usize = 64 * 1024;
const META_LIMIT: usize = 4 * 1024;
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
const CMD_TIMEOUT: Duration = Duration::from_secs(8);
/// A command of an agent is its own business; the time only ends one that hangs. A caller that waits less cuts it
/// sooner (an order to a machine).
const SHELL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// The shell of the phone reads the command of an agent from stdin, so that nothing of it is quoted; what it prints is
/// cut at what a reply can carry, and its exit code follows on a line of its own.
pub(super) const SHELL: &str = "exec 4>&1; code=$({ { sh 2>&1 3>&- 4>&-; echo $? >&3; } | head -c 40000 >&4 3>&-; } 3>&1); echo; echo exit $code";
const SHELL_LIMIT: usize = 64 * 1024;
/// `Type.java` of this folder, built.
const TYPER: &[u8] = include_bytes!("type.dex");
/// An apk goes over the cable and is checked by the phone: minutes, not the seconds of a command.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(300);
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
    /// The home of an ADB server of our own, for its keys; `None`: the computer's server is borrowed.
    pub own: Option<std::path::PathBuf>,
    /// The port a phone is asked at what it announces (`mdns`).
    pub asks: u16,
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
            own: None,
            asks: 5353,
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
        let platform = self
            .platform
            .or_else(|| Platform::current(self.in_container));
        #[cfg(not(test))]
        let platform = Platform::current(self.in_container);
        match platform {
            // A server of our own listens in the container, as one of a native Linux does.
            Some(Platform::LinuxDocker) if self.own.is_some() => Some(Platform::LinuxNative),
            platform => platform,
        }
    }

    // The adb program: a stand-in handed in by a test, else the platform's own trusted one.
    fn program(&self, platform: Platform) -> Result<std::path::PathBuf> {
        match &self.program {
            Some(program) => Ok(program.clone()),
            None => resolve_program(platform, is_trusted_binary)
                .map(Into::into)
                .ok_or(Error::Unavailable),
        }
    }

    // On a loopback address only borrow an already listening ADB server so
    // spawning adb never auto-starts a daemon or reads credential folders.
    async fn borrow_server(&self, platform: Platform) -> Result<()> {
        if !platform.needs_loopback_probe() {
            return Ok(());
        }
        let there = self.listening().await;
        match &self.own {
            Some(home) if there.is_err() => {
                self.start(platform, home).await?;
                self.listening().await
            }
            _ => there,
        }
    }

    async fn listening(&self) -> Result<()> {
        match timeout(PROBE_TIMEOUT, tokio::net::TcpStream::connect(self.probe)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(_)) => Err(Error::Unavailable),
            Err(_) => Err(Error::Timeout),
        }
    }

    /// Starts the ADB server of this container, which stays on after the call. It hears this container alone.
    async fn start(&self, platform: Platform, home: &std::path::Path) -> Result<()> {
        let mut start = Command::new(self.program(platform)?);
        start.env_clear().env("HOME", home);
        start.args(["-P", "5037", "start-server"]);
        let quiet = start
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match timeout(CMD_TIMEOUT, quiet.status()).await {
            Ok(Ok(status)) if status.success() => Ok(()),
            _ => Err(Error::Unavailable),
        }
    }

    /// What adb is told: where its server is, which transport, and the command.
    fn full(&self, transport: Option<u64>, args: &[&str]) -> Result<Vec<String>> {
        let platform = self.platform().ok_or(Error::Unavailable)?;
        let mut full: Vec<String> = platform.host_args().iter().map(|a| a.to_string()).collect();
        if let Some(t) = transport {
            full.extend(["-t".to_owned(), t.to_string()]);
        }
        full.extend(args.iter().map(|a| a.to_string()));
        #[cfg(test)]
        self.real
            .iter()
            .for_each(|hear| hear(&full.iter().map(String::as_str).collect::<Vec<_>>()));
        Ok(full)
    }

    /// The adb process of one call, not yet started.
    async fn command(&self, transport: Option<u64>, args: &[&str]) -> Result<Command> {
        // A test build reaches a process only through a stand-in program, or through the one test that
        // asks for the real adb (`real`); nothing else can come to the owner's adb by accident.
        #[cfg(test)]
        if self.real.is_none() && self.program.is_none() {
            return Err(Error::Unavailable);
        }
        let platform = self.platform().ok_or(Error::Unavailable)?;
        let program = self.program(platform)?;
        let full = self.full(transport, args)?;
        self.borrow_server(platform).await?;
        let mut command = Command::new(program);
        command
            .env_clear()
            .args(full)
            .kill_on_drop(true)
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        Ok(command)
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
        #[cfg(test)]
        if let Some(mock) = &self.mock {
            let delay = self.delay;
            let work = async {
                if let Some(wait) = delay {
                    tokio::time::sleep(wait).await;
                }
                let full = self.full(transport, args)?;
                mock(&full.iter().map(String::as_str).collect::<Vec<_>>(), stdin)
            };
            return timeout(limit, work).await.map_err(|_| Error::Timeout)?;
        }
        let mut child = self
            .command(transport, args)
            .await?
            .stdin(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        let mut sink = child.stdin.take().ok_or(Error::Unavailable)?;
        let stream = child.stdout.take().ok_or(Error::Unavailable)?;
        let mut bytes = Vec::new();
        let work = async {
            let send = async move {
                // An early exit (such as a refused large APK) closes stdin while stdout carries the reason.
                let ignore_broken = |err: std::io::Error| match err.kind() {
                    std::io::ErrorKind::BrokenPipe => Ok(()),
                    _ => Err(Error::Unavailable),
                };
                sink.write_all(stdin).await.or_else(ignore_broken)?;
                sink.shutdown().await.or_else(ignore_broken)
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
    /// Runs the command of an agent in the shell of the phone and gives what it printed.
    pub async fn agent_shell(&self, id: u64, command: &str) -> Result<String> {
        let args = ["shell", "-T", SHELL];
        let said = self
            .run(
                Some(id),
                &args,
                command.as_bytes(),
                SHELL_LIMIT,
                SHELL_TIMEOUT,
            )
            .await?;
        Ok(String::from_utf8_lossy(&said).into_owned())
    }
    /// Types the text into the field of the phone that has the cursor. The program goes to the phone ahead of the
    /// text, on the same stdin, and is removed when it has run; `dd` takes exactly its bytes.
    pub async fn type_text(&self, id: u64, text: &str) -> Result<String> {
        let command = format!(
            "f=/data/local/tmp/hornhoof-type-$$.dex; dd bs=1 count={} of=$f 2>/dev/null; CLASSPATH=$f app_process / Type; e=$?; rm -f $f; exit $e",
            TYPER.len()
        );
        let input = [TYPER, text.as_bytes()].concat();
        self.shell(id, &command, &input).await
    }
    /// Puts the apk on the phone, streamed into its package manager: nothing is written on this computer. Gives what
    /// the package manager said.
    pub async fn install(&self, id: u64, apk: &[u8]) -> Result<String> {
        // A refusal ends in zero too, so that its reason is read; a failure then is one of adb or the cable.
        let command = format!("cmd package install -r -S {} 2>&1 || :", apk.len());
        let args = ["shell", "-T", command.as_str()];
        let said = self
            .run(Some(id), &args, apk, SHELL_LIMIT, INSTALL_TIMEOUT)
            .await?;
        Ok(String::from_utf8_lossy(&said).into_owned())
    }
    /// The size of the screen as it is turned now.
    pub async fn screen_size(&self, id: u64) -> Result<(u32, u32)> {
        let said = self
            .shell(
                id,
                "dumpsys window displays 2>/dev/null | grep -m1 -o 'cur=[0-9]*x[0-9]*'",
                &[],
            )
            .await?;
        let size = said
            .trim()
            .strip_prefix("cur=")
            .and_then(|s| s.split_once('x'));
        size.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .filter(|&(w, h)| (4..=8192).contains(&w) && (4..=8192).contains(&h))
            .ok_or(Error::Screen)
    }
    /// The video the phone records of its own screen, at half its size, for as long as it is read. Nothing is written
    /// anywhere; dropping it kills adb.
    pub async fn video(&self, id: u64, (w, h): (u32, u32)) -> Result<Video> {
        let size = format!("{}x{}", (w / 2) & !1, (h / 2) & !1);
        let args = [
            "exec-out",
            "screenrecord",
            "--output-format=h264",
            "--size",
            &size,
            "--bit-rate",
            "3000000",
            "-",
        ];
        #[cfg(test)]
        if let Some(mock) = &self.mock {
            let full = self.full(Some(id), &args)?;
            let said = mock(&full.iter().map(String::as_str).collect::<Vec<_>>(), &[])?;
            // A stand-in that says nothing is a video that stays open.
            if said.is_empty() {
                let (open, keep) = tokio::io::duplex(1);
                std::mem::forget(keep);
                return Ok(Box::new(open));
            }
            return Ok(Box::new(std::io::Cursor::new(said)));
        }
        let mut child = self
            .command(Some(id), &args)
            .await?
            .stdin(Stdio::null())
            .spawn()
            .map_err(failed)?;
        let out = child.stdout.take().ok_or(Error::Unavailable)?;
        Ok(Box::new(Running { out, _child: child }))
    }
    // Pairing and mDNS are asked of the ADB server itself, on its socket: the server is the computer's own and new,
    // while the client beside this server may be too old to know these words.
    /// `None`: the server took the word and refused what was asked. An error: there is no server, or it does not
    /// know the word.
    async fn server(&self, service: &str, limit: Duration) -> Result<Option<String>> {
        let platform = self.platform().ok_or(Error::Unavailable)?;
        #[cfg(test)]
        if let Some(mock) = &self.mock {
            let [h, host, p, port] = platform.host_args();
            let said = mock(&[h, host, p, port, "server", service], &[])?;
            return answer(&said);
        }
        // A test build reaches no real server unless the test says where its stand-in listens.
        #[cfg(test)]
        if self.probe == LOOPBACK_SERVER {
            return Err(Error::Unavailable);
        }
        let at = match platform.needs_loopback_probe() {
            true => self.probe.to_string(),
            false => platform.host_args()[1].to_owned() + ":" + platform.host_args()[3],
        };
        let talk = async {
            let mut server = tokio::net::TcpStream::connect(at).await.map_err(failed)?;
            let asked = format!("{:04x}{service}", service.len());
            server.write_all(asked.as_bytes()).await.map_err(failed)?;
            let mut said = Vec::new();
            let mut all = server.take(LIST_LIMIT as u64);
            all.read_to_end(&mut said).await.map_err(failed)?;
            answer(&said)
        };
        timeout(limit, talk).await.map_err(|_| Error::Timeout)?
    }
    /// What phones on the network announce, as the ADB server's mDNS hears it.
    pub async fn mdns(&self) -> Result<Vec<Service>> {
        let said = self.server("host:mdns:services", LIST_TIMEOUT).await?;
        Ok(services(&said.unwrap_or_default()))
    }
    /// Pairs with the phone showing a code at `address`. `None`: the phone did not take it. `NotSeen`: no phone
    /// answers there, as the server says itself or as its silence tells (it waits longer than we do).
    pub async fn pair(&self, address: std::net::SocketAddr, code: &str) -> Result<Option<String>> {
        let service = format!("host:pair:{code}:{address}");
        let said = match self.server(&service, CMD_TIMEOUT).await {
            Err(Error::Timeout) => return Err(Error::NotSeen),
            said => said?,
        };
        match said {
            Some(said) if said.contains("Unable to start pairing client") => Err(Error::NotSeen),
            said => Ok(said.as_deref().and_then(paired_as)),
        }
    }
    /// Asks the ADB server to connect there; whether it did, the list of devices tells.
    pub async fn connect(&self, address: std::net::SocketAddr) -> Result<()> {
        let service = format!("host:connect:{address}");
        match self.server(&service, CMD_TIMEOUT).await {
            Ok(_) | Err(Error::Unavailable) => Ok(()),
            Err(err) => Err(err),
        }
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
                "getprop ro.serialno | grep . || getprop ro.boot.serialno; getprop ro.product.manufacturer; getprop ro.kernel.qemu; am get-current-user && { settings get global device_name; true; }",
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
        Ok(Binding {
            device: current,
            identity,
        })
    }
    pub async fn verify(&self, binding: &Binding) -> Result<()> {
        if self.identity(binding.device.transport).await? != binding.identity {
            return Err(Error::Changed);
        }
        Ok(())
    }
}

/// What a running adb says, and the process that ends with it.
struct Running {
    out: ChildStdout,
    _child: Child,
}
impl AsyncRead for Running {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.out).poll_read(context, buf)
    }
}
/// The video of a phone's screen, read for as long as it is wanted.
pub(super) type Video = Box<dyn AsyncRead + Send + Unpin>;
/// The answer of the ADB server: `OKAY` (more than once for some words), then the text behind four hex digits of
/// its length, or `FAIL` and why. A `FAIL` with no `OKAY` before it is a word the server does not know.
fn answer(said: &[u8]) -> Result<Option<String>> {
    let mut rest = said.strip_prefix(b"OKAY").ok_or(Error::Unavailable)?;
    while let Some(more) = rest.strip_prefix(b"OKAY") {
        rest = more;
    }
    if rest.starts_with(b"FAIL") {
        return Ok(None);
    }
    let text = rest.get(4..).ok_or(Error::Unavailable)?;
    Ok(Some(String::from_utf8_lossy(text).into_owned()))
}

/// One announcement of `adb mdns services`.
pub(super) struct Service {
    pub instance: String,
    pub kind: String,
    pub address: std::net::SocketAddr,
}
fn services(said: &str) -> Vec<Service> {
    let line = |line: &str| {
        let mut fields = line.split_ascii_whitespace();
        Some(Service {
            instance: fields.next()?.to_owned(),
            kind: fields.next()?.trim_end_matches('.').to_owned(),
            address: fields.next()?.parse().ok()?,
        })
    };
    said.lines().filter_map(line).take(100).collect()
}
/// The name the phone paired under, from "Successfully paired to HOST:PORT [guid=NAME]".
fn paired_as(said: &str) -> Option<String> {
    let after = said.split_once("Successfully paired to")?.1;
    let guid = after.split_once("[guid=")?.1.split_once(']')?.0;
    (!guid.is_empty()).then(|| guid.to_owned())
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
#[derive(Clone)]
pub(super) struct Identity {
    pub maker: String,
    pub serial: String,
    pub user: u32,
    /// The name the person gave the phone, if any.
    pub name: Option<String>,
}
/// Who the phone is does not change when it is renamed.
impl PartialEq for Identity {
    fn eq(&self, other: &Self) -> bool {
        (&self.maker, &self.serial, self.user) == (&other.maker, &other.serial, other.user)
    }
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
    let name = fields.next().and_then(own_name);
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
        name,
    })
}
/// `settings get` says `null` for a name that was never set.
fn own_name(said: &str) -> Option<String> {
    let kept = said.chars().filter(|c| !c.is_control()).take(64);
    let name = kept.collect::<String>().trim().to_owned();
    Some(name).filter(|name| !name.is_empty() && name != "null")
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
