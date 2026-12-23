use super::super::{Access, Dir};
use super::{
    Failure, Result,
    relay::Running,
    vault::{Binding, random},
};
use app_core::access::Publication;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    io::ErrorKind,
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

/// Where the service and the relay are: hornhoof.org. A loopback stand is something a test hands in
/// ([`stand`]); the process environment never chooses one (PORT: test switches are not granted).
pub struct Endpoint {
    pub api: String,
    pub host: String,
    pub port: u16,
    pub secure: bool,
}

const API: &str = "https://hornhoof.org/api/v1/bindings";

pub fn endpoint() -> Endpoint {
    Endpoint {
        api: API.to_owned(),
        host: "hornhoof.org".to_owned(),
        port: 443,
        secure: true,
    }
}

#[cfg(test)]
fn loopback(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// A loopback stand for a test: `None` unless both the registry and the relay are on this machine.
#[cfg(test)]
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

/// The frpc client, when it can run: `HORNHOOF_FRPC_PATH` when set, else `/usr/local/bin/frpc`; an absolute
/// executable file only, and with the system's CA bundle for the TLS relay. An empty `HORNHOOF_FRPC_PATH`
/// turns the client off.
pub fn client(granted: Access) -> Option<PathBuf> {
    let set = granted.env_os("HORNHOOF_FRPC_PATH").ok().flatten();
    let binary = chosen(set.as_deref(), || {
        granted
            .program(Some("HORNHOOF_FRPC_PATH"), &["/usr/local/bin/frpc"])
            .ok()
            .flatten()
    })
    .filter(|binary| binary.is_absolute())?;
    (!endpoint().secure || granted.installed(Path::new(CA))).then_some(binary)
}

/// The platform reads an empty variable as unset (and would then take the default); for this slice an empty
/// `HORNHOOF_FRPC_PATH` is an explicit "no client", so the default is not even looked for.
pub fn chosen(set: Option<&OsStr>, find: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    match set {
        Some(value) if value.is_empty() => None,
        _ => find(),
    }
}

const PREFIX: &str = "hh-link-";
const SUFFIX: &str = ".toml";
const RUN: &str = "public-link-run";

/// Where the client's settings (with the key) live while it starts: an owner-only folder in the
/// private data (the `private` grant), never the shared temporary directory. Without a private
/// folder configured, the slice's own private scratch folder.
fn run_dir(granted: Access) -> Result<Dir> {
    match granted.dir("private") {
        Ok(private) => run_in(&private),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            granted.scratch("run").map_err(|_| Failure::LOCAL)
        }
        Err(_) => Err(Failure::LOCAL),
    }
}

/// The run folder inside `parent`, made if missing, owner-only. A link or a file in its place is refused.
pub fn run_in(parent: &Dir) -> Result<Dir> {
    let run = parent.sub_create(RUN, 0o700).map_err(|_| Failure::LOCAL)?;
    parent.set_mode(RUN, 0o700).map_err(|_| Failure::LOCAL)?;
    Ok(run)
}

/// Removes what an earlier run left behind (the server stopped while a client was starting), in the
/// run folder and in the slice's own scratch folder. Only plain files of that name that belong to this
/// user.
pub fn sweep_leftovers(granted: Access) {
    let Ok(run) = run_dir(granted) else { return };
    let Ok(own) = run.stat("").map(|meta| meta.uid) else {
        return;
    };
    sweep(&run, own);
    if let Ok(scratch) = granted.scratch("run") {
        sweep(&scratch, own);
    }
}

pub fn sweep(dir: &Dir, owner: u32) {
    let Ok(entries) = dir.list("") else {
        return;
    };
    for entry in entries {
        let name = entry.name.to_string_lossy();
        if !(name.starts_with(PREFIX) && name.ends_with(SUFFIX)) {
            continue;
        }
        if dir
            .stat(&entry.name)
            .is_ok_and(|meta| meta.is_file() && meta.uid == owner)
        {
            let _ = dir.remove_file(&entry.name);
        }
    }
}

/// The client's settings while it starts; the file is removed when this is dropped.
pub struct Config {
    dir: Dir,
    name: String,
    path: PathBuf,
}

impl Drop for Config {
    fn drop(&mut self) {
        let _ = self.dir.remove_file(&self.name);
    }
}

impl Config {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn create_in(dir: Dir, endpoint: &Endpoint, binding: &Binding, port: u16) -> Result<Self> {
        if !binding.valid() || port == 0 {
            return Err(Failure::LOCAL);
        }
        let name = &binding.name;
        let tag = format!("{:x}", Sha256::digest(name.as_bytes()));
        let client = format!("{name}-{}-link", &tag[..8]);
        let file = format!(
            "{PREFIX}{}{SUFFIX}",
            URL_SAFE_NO_PAD.encode(random::<18>()?)
        );
        let transport = if endpoint.secure {
            format!(
                "transport.protocol = \"wss\"\ntransport.tls.enable = true\ntransport.tls.trustedCaFile = \"{CA}\""
            )
        } else {
            "transport.protocol = \"tcp\"\ntransport.tls.enable = false".to_owned()
        };
        // The only destination is the restricted loopback listener supplied
        // by the host. Names and relay keys have already been validated.
        let text = format!(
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
localPort = {port}
"#,
            endpoint.host, endpoint.port, binding.key
        );
        // Owner-only, and only if the name is free; the content appears complete.
        dir.write_new(&file, text.as_bytes(), 0o600)
            .map_err(|_| Failure::LOCAL)?;
        let path = dir.join(&file).map_err(|_| Failure::LOCAL)?;
        Ok(Self {
            dir,
            name: file,
            path,
        })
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

pub async fn open(granted: Access, binding: &Binding, publication: Publication) -> Result<Running> {
    let Some(binary) = client(granted) else {
        return Err(Failure::CLIENT);
    };
    let wait = Duration::from_secs(12);
    open_with(
        &binary,
        run_dir(granted)?,
        &endpoint(),
        binding,
        publication,
        wait,
    )
    .await
}

/// `open` with everything it takes from outside handed in: the client program, the folder for its settings, where
/// the relay is, and how long the client has to say the proxy runs. The seam of the tests, which hand in a stand-in
/// client program and a loopback endpoint.
pub async fn open_with(
    binary: &Path,
    dir: Dir,
    endpoint: &Endpoint,
    binding: &Binding,
    publication: Publication,
    wait: Duration,
) -> Result<Running> {
    let config = Config::create_in(dir, endpoint, binding, publication.port)?;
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
        event=timeout(wait,signals.recv())=>matches!(event,Ok(Some(Signal::Ready))),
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
