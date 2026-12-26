//! The door of machines: the one port a container publishes outside loopback, when the owner of the
//! installation decided so. The decision is the owner's, made on the page of the installation; the
//! container tells it (`app-server machines door`) and this module only checks it and carries it into
//! the arguments of `docker run`. Management stays on `127.0.0.1` whatever is decided.
use crate::docker::{self, Docker, HostInfo};
use serde_json::Value;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, TcpListener};

const APP: &str = "/app/app-server";
const ADDR_ENV: &str = "HORNHOOF_DOOR_ADDR";
const PORT_ENV: &str = "HORNHOOF_DOOR_PORT";
const FILTER_ENV: &str = "HORNHOOF_DOOR_FILTER";

/// The place and the port of the door on the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Door {
    pub addr: IpAddr,
    pub port: u16,
}

/// What the container says of the decision of its owner.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// No answer that can be read: nothing is changed.
    Unknown,
    Closed,
    Open(Door),
}

/// What a new container is made with, as to the door.
#[derive(Debug, PartialEq, Eq)]
pub enum Want {
    /// As the container is now (an update, new limits).
    Keep,
    Close,
    Open(Door),
}

/// What a look at the decision came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Unchanged,
    Applied,
    /// Not applied, and why: one line for the person. The command that looked goes on as it was.
    Declined(String),
}

/// Reads the answer of `machines door`: one line `{"door":{"addr":…,"port":…}}` or `{"door":null}`.
pub fn parse_decision(stdout: &str) -> Decision {
    let line = stdout.trim();
    if line.contains('\n') {
        return Decision::Unknown;
    }
    let Ok(Value::Object(said)) = serde_json::from_str::<Value>(line) else {
        return Decision::Unknown;
    };
    match (said.len(), said.get("door")) {
        (1, Some(Value::Null)) => Decision::Closed,
        (1, Some(wanted)) => door_of(wanted).map_or(Decision::Unknown, Decision::Open),
        _ => Decision::Unknown,
    }
}

fn door_of(wanted: &Value) -> Option<Door> {
    let place = wanted.as_object().filter(|o| o.len() == 2)?;
    Some(Door {
        addr: place.get("addr")?.as_str()?.parse().ok()?,
        port: u16::try_from(place.get("port")?.as_u64()?).ok()?,
    })
}

/// A door is on a private address of this computer's networks, not on all of them, at a port that is not
/// a system one.
pub fn check(door: &Door) -> Result<(), String> {
    let private = match door.addr {
        IpAddr::V4(a) => a.is_private(),
        IpAddr::V6(a) => a.segments()[0] & 0xfe00 == 0xfc00,
    };
    if !private {
        return Err(format!(
            "The door address {} is not on a private network (10.x.x.x, 172.16-31.x.x, 192.168.x.x or fc00::/7).",
            door.addr
        ));
    }
    if door.port < 1024 {
        return Err(format!(
            "The door port {} must be from 1024 to 65535.",
            door.port
        ));
    }
    Ok(())
}

/// What is said when the host cannot give the door's place.
pub fn refusal(door: &Door, kind: ErrorKind) -> String {
    match kind {
        ErrorKind::AddrInUse => format!("The door port {} on {} is busy.", door.port, door.addr),
        ErrorKind::AddrNotAvailable => {
            format!("The door address {} is not on this computer.", door.addr)
        }
        other => format!(
            "The door {} cannot be used here ({other}).",
            SocketAddr::new(door.addr, door.port)
        ),
    }
}

/// Tries the place of the door on the host once; nothing is left bound.
pub fn bind_probe(door: &Door) -> Result<(), String> {
    TcpListener::bind(SocketAddr::new(door.addr, door.port))
        .map(drop)
        .map_err(|e| refusal(door, e.kind()))
}

fn env_value<'a>(env: &'a str, key: &str) -> Option<&'a str> {
    env.lines()
        .find_map(|line| line.trim().strip_prefix(key)?.strip_prefix('='))
}

/// The door the container was made with, read from its environment (and nothing else of it).
pub fn current(d: &dyn Docker, container: &str) -> Option<Door> {
    const FMT: &str = r#"{{range .Config.Env}}{{if or (eq (index (split . "=") 0) "HORNHOOF_DOOR_ADDR") (eq (index (split . "=") 0) "HORNHOOF_DOOR_PORT")}}{{println .}}{{end}}{{end}}"#;
    let env = docker::exec(d, &["container", "inspect", "--format", FMT, container]).ok()?;
    Some(Door {
        addr: env_value(&env, ADDR_ENV)?.parse().ok()?,
        port: env_value(&env, PORT_ENV)?.parse().ok()?,
    })
}

/// A native Docker on Linux, not Docker Desktop. Only there is the address of the one who asks the machine's own, so
/// only there is the network filtered by it: Docker Desktop shows the gateway of its VM, which would cut everyone off.
pub(crate) fn native_linux(d: &dyn Docker, linux: bool) -> bool {
    linux
        && match docker::exec(d, &["info", "--format", "{{.OperatingSystem}}"]) {
            Ok(system) => !system.contains("Docker Desktop"),
            // A docker that does not say what it is counts as native: the filter stays on.
            Err(_) => true,
        }
}

/// The physical cores: the processors of one core are named in the same line of their siblings, so the cores are the
/// distinct lines, on a processor with clusters of different cores too.
#[cfg(any(target_os = "linux", test))]
fn cores_of(siblings: impl Iterator<Item = String>) -> usize {
    siblings.collect::<std::collections::BTreeSet<_>>().len()
}

/// Docker Desktop reports the VM. Ask the operating system for the physical computer separately.
fn host_hardware() -> Option<Value> {
    #[cfg(target_os = "macos")]
    {
        let read = |key| {
            let out = std::process::Command::new("/usr/sbin/sysctl")
                .args(["-n", key])
                .output()
                .ok()?;
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        };
        Some(serde_json::json!({
            "processor": read("machdep.cpu.brand_string").unwrap_or_default(),
            "hostCpus": read("hw.physicalcpu")?.parse::<u32>().ok()?,
            "hostMemory": read("hw.memsize")?.parse::<u64>().ok()?
        }))
    }
    #[cfg(target_os = "linux")]
    {
        let mem = std::fs::read_to_string("/proc/meminfo").ok()?;
        let kb = mem
            .lines()
            .find_map(|line| line.strip_prefix("MemTotal:"))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?;
        let cpu = std::fs::read_to_string("/proc/cpuinfo").ok()?;
        let model = cpu
            .lines()
            .find_map(|line| line.strip_prefix("model name")?.split_once(':'))
            .map(|(_, m)| m.trim())
            .unwrap_or("");
        let cores = cores_of(
            std::fs::read_dir("/sys/devices/system/cpu")
                .ok()?
                .filter_map(|cpu| {
                    let cpu = cpu.ok()?.path();
                    std::fs::read_to_string(cpu.join("topology/thread_siblings_list")).ok()
                }),
        );
        if cores == 0 {
            return None;
        }
        Some(serde_json::json!({"processor":model,"hostCpus":cores,"hostMemory":kb*1024}))
    }
    #[cfg(target_os = "windows")]
    {
        let out=std::process::Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",
            "$p=Get-CimInstance Win32_Processor; @{processor=($p|Select-Object -First 1).Name;hostCpus=($p|Measure-Object NumberOfCores -Sum).Sum;hostMemory=(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory}|ConvertTo-Json -Compress"]).output().ok()?;
        serde_json::from_slice(&out.stdout).ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    None
}

/// The flags of `docker run` for the size of the host and for the door: the published port, the three
/// variables of it. `linux` is true on a Linux host.
pub fn flags(
    d: &dyn Docker,
    container: &str,
    want: &Want,
    host: &HostInfo,
    linux: bool,
) -> Vec<String> {
    let mut flags: Vec<String> = vec![
        "-e".to_owned(),
        format!("HORNHOOF_HOST_CPUS={}", host.cpus),
        "-e".to_owned(),
        format!("HORNHOOF_HOST_MEMORY={}", host.memory),
    ];
    if let Some(hardware) = host_hardware() {
        flags.extend(["-e".into(), format!("HORNHOOF_HOST_HARDWARE={hardware}")]);
    }
    let door = match want {
        Want::Keep => current(d, container),
        Want::Close => None,
        Want::Open(door) => Some(*door),
    };
    if let Some(Door { addr, port }) = door {
        let place = match addr {
            IpAddr::V4(a) => a.to_string(),
            IpAddr::V6(a) => format!("[{a}]"),
        };
        flags.extend([
            "-p".to_owned(),
            format!("{place}:{port}:{port}"),
            "-e".to_owned(),
            format!("{ADDR_ENV}={addr}"),
            "-e".to_owned(),
            format!("{PORT_ENV}={port}"),
            "-e".to_owned(),
            format!("{FILTER_ENV}={}", u8::from(native_linux(d, linux))),
        ]);
    }
    flags
}

/// Looks at the decision of the owner and, if it differs from the container and is allowed, makes the
/// container again once (`apply`). A refusal or an answer that cannot be read leaves the container.
pub fn sync(
    d: &dyn Docker,
    container: &str,
    probe: &dyn Fn(&Door) -> Result<(), String>,
    apply: &mut dyn FnMut(Want) -> crate::Result<()>,
) -> Outcome {
    let decision = match d.run(&["exec", container, APP, "machines", "door"]) {
        Ok(out) if out.status.success() => parse_decision(&String::from_utf8_lossy(&out.stdout)),
        _ => Decision::Unknown,
    };
    let want = match (decision, current(d, container)) {
        (Decision::Unknown, _) => {
            return Outcome::Declined(
                "The door of machines is left as it is: this Hornhoof did not say what its owner wants."
                    .to_owned(),
            );
        }
        (Decision::Closed, None) => return Outcome::Unchanged,
        (Decision::Closed, Some(_)) => Want::Close,
        (Decision::Open(wanted), Some(now)) if wanted == now => return Outcome::Unchanged,
        (Decision::Open(wanted), _) => {
            if let Err(why) = check(&wanted).and_then(|()| probe(&wanted)) {
                return Outcome::Declined(why);
            }
            Want::Open(wanted)
        }
    };
    match apply(want) {
        Ok(()) => Outcome::Applied,
        Err(e) => Outcome::Declined(format!(
            "The door of machines could not be changed: {}",
            e.lines().next().unwrap_or_default()
        )),
    }
}

#[cfg(all(test, unix))]
#[path = "door_tests.rs"]
mod tests;
