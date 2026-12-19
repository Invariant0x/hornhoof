use super::{
    Failure, Result,
    relay::Running,
    vault::{Binding, random},
};
use app_core::access::Publication;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, DirBuilder, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    sync::mpsc,
    time::timeout,
};

const CA: &str = if cfg!(target_os = "macos") {
    "/etc/ssl/cert.pem"
} else {
    "/etc/ssl/certs/ca-certificates.crt"
};

/// Where the service and the relay are. Always hornhoof.org, except in a debug build, which may be
/// pointed at a loopback stand by `HORNHOOF_LINK_TEST_API` (the registry URL, plain http) and
/// `HORNHOOF_LINK_TEST_FRPS` (`host:port` of the relay); a release build never reads them.
pub struct Endpoint {
    pub api: String,
    pub host: String,
    pub port: u16,
    pub secure: bool,
}

const API: &str = "https://hornhoof.org/api/v1/bindings";

/// `None`: a stand was asked for but is not a loopback address, so nothing is reached at all.
pub fn endpoint() -> Option<Endpoint> {
    #[cfg(debug_assertions)]
    {
        let (api, frps) = (
            env::var("HORNHOOF_LINK_TEST_API"),
            env::var("HORNHOOF_LINK_TEST_FRPS"),
        );
        if api.is_ok() || frps.is_ok() {
            return stand(&api.ok()?, &frps.ok()?);
        }
    }
    Some(Endpoint {
        api: API.to_owned(),
        host: "hornhoof.org".to_owned(),
        port: 443,
        secure: true,
    })
}

#[cfg(debug_assertions)]
fn loopback(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

#[cfg(debug_assertions)]
pub fn stand(api: &str, frps: &str) -> Option<Endpoint> {
    let url = reqwest::Url::parse(api).ok()?;
    let (host, port) = frps.rsplit_once(':')?;
    let port: u16 = port.parse().ok()?;
    (url.scheme() == "http"
        && url.host_str().is_some_and(|h| loopback(h) || h == "[::1]")
        && url.username().is_empty()
        && url.password().is_none()
        && loopback(host)
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"[]:.".contains(&b)))
    .then(|| Endpoint {
        api: api.trim_end_matches('/').to_owned(),
        host: host.to_owned(),
        port,
        secure: false,
    })
}

pub fn available(binary: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Some(endpoint) = endpoint() else {
            return false;
        };
        binary.is_absolute()
            && (!endpoint.secure || Path::new(CA).is_file())
            && fs::metadata(binary)
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = binary;
        false
    }
}

const PREFIX: &str = "hh-link-";
const SUFFIX: &str = ".toml";

/// Where the client's settings (with the key) live while it starts: an owner-only directory in the
/// private data, never the shared temporary directory.
fn run_dir() -> Result<PathBuf> {
    let base = env::var_os("HORNHOOF_PRIVATE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    let dir = base.join("public-link-run");
    private_dir(&dir)?;
    Ok(dir)
}

fn private_dir(dir: &Path) -> Result<()> {
    if let Ok(meta) = fs::symlink_metadata(dir) {
        if !meta.is_dir() {
            return Err(Failure::LOCAL);
        }
    } else {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|_| Failure::LOCAL)?;
    }
    if !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return Err(Failure::LOCAL);
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|_| Failure::LOCAL)
}

/// Removes what an earlier run left behind (the server stopped while a client was starting), in the
/// private directory and in the shared temporary directory where older versions wrote it. Only plain
/// files of that name that belong to this user.
pub fn sweep_leftovers() {
    let Ok(dir) = run_dir() else { return };
    let Ok(own) = fs::metadata(&dir).map(|m| m.uid()) else {
        return;
    };
    sweep(&dir, own);
    sweep(&env::temp_dir(), own);
}

pub fn sweep(dir: &Path, owner: u32) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with(PREFIX) && name.ends_with(SUFFIX)) {
            continue;
        }
        let path = entry.path();
        if fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.uid() == owner) {
            let _ = fs::remove_file(&path);
        }
    }
}

pub struct Config(PathBuf);

impl Drop for Config {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Config {
    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn create(binding: &Binding, port: u16) -> Result<Self> {
        Self::create_in(&run_dir()?, binding, port)
    }

    pub fn create_in(dir: &Path, binding: &Binding, port: u16) -> Result<Self> {
        if !binding.valid() || port == 0 {
            return Err(Failure::LOCAL);
        }
        let name = &binding.name;
        let tag = format!("{:x}", Sha256::digest(name.as_bytes()));
        let client = format!("{name}-{}-link", &tag[..8]);
        private_dir(dir)?;
        let file = dir.join(format!(
            "{PREFIX}{}{SUFFIX}",
            URL_SAFE_NO_PAD.encode(random::<18>()?)
        ));
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options.open(&file).map_err(|_| Failure::LOCAL)?;
        let private = Config(file);
        let endpoint = endpoint().ok_or(Failure::LOCAL)?;
        let transport = if endpoint.secure {
            format!(
                "transport.protocol = \"wss\"\ntransport.tls.enable = true\ntransport.tls.trustedCaFile = \"{CA}\""
            )
        } else {
            "transport.protocol = \"tcp\"\ntransport.tls.enable = false".to_owned()
        };
        // The only destination is the restricted loopback listener supplied
        // by the host. Names and relay keys have already been validated.
        writeln!(
            out,
            r#"serverAddr = "{}"
serverPort = {}
loginFailExit = true
clientID = "{client}"
log.to = "console"
log.level = "info"
{transport}
transport.heartbeatInterval = -1
transport.tcpMuxKeepaliveInterval = 10
metadatas.name = "{name}"
metadatas.key = "{}"
metadatas.client = "{client}"
[[proxies]]
name = "{name}"
type = "http"
subdomain = "{name}"
localIP = "127.0.0.1"
localPort = {port}"#,
            endpoint.host, endpoint.port, binding.key
        )
        .map_err(|_| Failure::LOCAL)?;
        Ok(private)
    }
}

// Consume output privately. Never forward client diagnostics to server logs,
// HTTP responses or the browser. Merely starting a process is not readiness.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Ready,
    Failed,
}

pub async fn observe(mut output: impl AsyncRead + Unpin, tx: mpsc::Sender<Signal>) {
    let mut buf = [0u8; 2048];
    let mut line = Vec::with_capacity(512);
    let mut notified = false;
    while let Ok(count) = output.read(&mut buf).await {
        if count == 0 {
            break;
        }
        for byte in &buf[..count] {
            if *byte == b'\n' {
                let string = String::from_utf8_lossy(&line);
                if string.contains("start proxy success") && !notified {
                    notified = true;
                    let _ = tx.send(Signal::Ready).await;
                } else if [
                    "login to server failed",
                    "start error:",
                    "start proxy error",
                    "control connection closed",
                    "try to reconnect",
                ]
                .iter()
                .any(|msg| string.contains(msg))
                {
                    let _ = tx.send(Signal::Failed).await;
                    return;
                }
                line.clear();
            } else if line.len() < 4096 {
                line.push(*byte)
            }
        }
    }
}

pub async fn open(binary: &Path, binding: &Binding, publication: Publication) -> Result<Running> {
    if !available(binary) {
        return Err(Failure::CLIENT);
    }
    let config = Config::create(binding, publication.port)?;
    let mut child = Command::new(binary)
        .arg("-c")
        .arg(config.path())
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| Failure::START)?;
    let (tx, mut signals) = mpsc::channel(4);
    tokio::spawn(observe(
        child.stdout.take().ok_or(Failure::START)?,
        tx.clone(),
    ));
    tokio::spawn(observe(child.stderr.take().ok_or(Failure::START)?, tx));
    let ready = tokio::select! {
        _=child.wait()=>false,
        event=timeout(Duration::from_secs(12),signals.recv())=>matches!(event,Ok(Some(Signal::Ready))),
    };
    drop(config);
    if !ready || !matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill().await;
        return Err(Failure::START);
    }
    Ok(Running::monitor(
        publication,
        binding.url(),
        move |mut stop| async move {
            let mut by_itself = true;
            loop {
                tokio::select! {
                    _=&mut stop=>{ by_itself = false; break },
                    _=child.wait()=>return true,
                    signal=signals.recv()=>if signal!=Some(Signal::Ready){break},
                }
            }
            let _ = child.kill().await;
            by_itself
        },
    ))
}
