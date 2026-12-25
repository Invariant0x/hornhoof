//! Install, update, open and stop an instance, or sign in as its owner.
//! The kit label has the form key=value
//! (app.hornhoof.kit=hornhoof-trading).

use crate::backup;
use crate::docker::{self, Docker, LABEL};
use crate::door::Want;
use crate::limits::Limits;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const HEALTH_TIMEOUT: Duration = Duration::from_secs(90);
const PORT_RANGE_START: u16 = 20_000;
const PORT_RANGE_LEN: u16 = 12_000; // 20000..=31999
const PORT_BIND_ATTEMPTS: usize = 16;

fn label_kv() -> (&'static str, &'static str) {
    LABEL
        .split_once('=')
        .unwrap_or(("app.hornhoof.kit", "hornhoof-trading"))
}

fn owned_label(value: &str) -> bool {
    value == label_kv().1
}

fn same_id(a: &str, b: &str) -> bool {
    a.trim().trim_start_matches("sha256:") == b.trim().trim_start_matches("sha256:")
}

/// Return the object ID and kit label, or None if the object is missing.
/// The supported kinds are "image" and "container".
fn inspect_labeled(
    d: &dyn Docker,
    kind: &str,
    reference: &str,
) -> crate::Result<Option<(String, String)>> {
    let key = label_kv().0;
    let fmt = format!("{{{{.Id}}}}|{{{{index .Config.Labels \"{key}\"}}}}");
    let out = d
        .run(&[kind, "inspect", "--format", &fmt, reference])
        .map_err(|e| format!("Cannot start Docker: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.to_ascii_lowercase().contains("no such") {
            return Ok(None);
        }
        return Err(format!("Docker {kind} inspect failed: {}", err.trim()));
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let (id, label) = text.split_once('|').unwrap_or((text.as_str(), ""));
    Ok(Some((id.trim().to_string(), label.trim().to_string())))
}

fn inspect_image(d: &dyn Docker, reference: &str) -> crate::Result<Option<(String, String)>> {
    inspect_labeled(d, "image", reference)
}

fn container_info(d: &dyn Docker, name: &str) -> crate::Result<Option<(String, String)>> {
    inspect_labeled(d, "container", name)
}

/// The name under which this Docker has the kit's image, of those its manifest gives.
fn loaded_image(d: &dyn Docker, names: &[String]) -> crate::Result<Option<String>> {
    for name in names {
        if let Some((id, label)) = inspect_image(d, name)? {
            if !same_id(&id, name) || !owned_label(&label) {
                return Err(format!(
                    "Image {id} does not match the verified ID {name} \
                     or the kit label ({LABEL})."
                ));
            }
            return Ok(Some(name.clone()));
        }
    }
    Ok(None)
}

/// A kit whose archive is gone cannot give the image again: without its mark the installer downloads it anew.
pub fn forget_kit(root: &Path) {
    if !root.join(crate::integrity::IMAGE_FILE).exists()
        && let Some(kit) = root.parent()
    {
        let _ = std::fs::remove_file(kit.join(".complete"));
    }
}

fn ensure_image(d: &dyn Docker, root: &Path, names: &[String]) -> crate::Result<String> {
    if let Some(id) = loaded_image(d, names)? {
        println!("Image {id} is already loaded.");
        return Ok(id);
    }
    let tar = root.join(crate::integrity::IMAGE_FILE);
    let tar = tar
        .to_str()
        .ok_or_else(|| "The image archive path is invalid.".to_string())?;
    println!("Loading the verified Hornhoof image...");
    if let Err(error) = docker::exec(d, &["load", "-i", tar]) {
        if Path::new(tar).exists() {
            return Err(error);
        }
        forget_kit(root);
        return Err(
            "Docker no longer has the image of this version. Run the installer again: \
                    it downloads it anew."
                .to_string(),
        );
    }
    loaded_image(d, names)?.ok_or_else(|| {
        format!(
            "Docker did not load the verified Hornhoof image {}.",
            names.join(" or ")
        )
    })
}

fn running(d: &dyn Docker) -> crate::Result<bool> {
    let container = docker::instance();
    let s = docker::exec(
        d,
        &[
            "inspect",
            "--type",
            "container",
            "-f",
            "{{.State.Running}}",
            container,
        ],
    )?;
    Ok(s == "true")
}

fn healthy(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    let req = b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
    if (&stream).write_all(req).is_err() {
        return false;
    }
    let mut buf = Vec::new();
    let _ = (&stream).take(64).read_to_end(&mut buf);
    let head = String::from_utf8_lossy(&buf);
    head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200")
}

/// Wait for a successful /api/health response and return the local port.
fn wait_healthy(d: &dyn Docker) -> crate::Result<u16> {
    wait_healthy_with(d, &healthy)
}

fn wait_healthy_with(d: &dyn Docker, probe: &dyn Fn(u16) -> bool) -> crate::Result<u16> {
    let container = docker::instance();
    println!("Waiting for Hornhoof to start...");
    let deadline = Instant::now() + HEALTH_TIMEOUT;
    loop {
        if !running(d)? {
            return Err(format!(
                "The container stopped. Check docker logs {container}"
            ));
        }
        if let Some(p) = docker::port(d).ok().filter(|p| probe(*p)) {
            return Ok(p);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "No response after {} seconds. Check docker logs {container}",
                HEALTH_TIMEOUT.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Whether any installation on this computer still has its container. The image and the kit go with the last one.
pub fn any_installed(d: &dyn Docker) -> crate::Result<bool> {
    let filter = format!("label={LABEL}");
    Ok(!docker::exec(d, &["ps", "-a", "-q", "--filter", &filter])?
        .trim()
        .is_empty())
}

/// Pick an unused name for the rollback container.
fn backup_name(d: &dyn Docker) -> crate::Result<String> {
    let container = docker::instance();
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|t| t.as_secs())
        .unwrap_or(0);
    for n in 0..100u32 {
        let name = format!("{container}-backup-{secs}-{n}");
        if container_info(d, &name)?.is_none() {
            return Ok(name);
        }
    }
    Err("Cannot find an available backup container name.".to_string())
}

/// One image stays with an installation: the replaced one goes after a good start, the refused one after the
/// return, or each leaves some 500 MB. Docker keeps one that a container still uses, and that is no failure.
fn remove_unless(d: &dyn Docker, image: &str, kept: &str) {
    if !same_id(image, kept) {
        let _ = d.run(&["image", "rm", image]);
    }
}

/// Remove only the candidate we created under this instance name.
/// Preserve the previous container and both volumes.
fn cleanup_candidate(d: &dyn Docker, old_id: Option<&str>) -> crate::Result<()> {
    let container = docker::instance();
    if let Some((id, label)) = container_info(d, container)? {
        let is_old = old_id.is_some_and(|o| same_id(o, &id));
        if owned_label(&label) && !is_old {
            docker::exec(d, &["rm", "-f", &id])?;
        }
    }
    Ok(())
}

const MAIL: [&str; 3] = [
    "HORNHOOF_MAIL_KEY",
    "HORNHOOF_MAIL_FROM",
    "HORNHOOF_MAIL_CLOUDFLARE_ACCOUNT",
];

/// The mail settings of the former container that the shell does not give, so that a plain reinstall keeps them.
/// Nothing else of its environment is used.
fn former_mail(
    d: &dyn Docker,
    container: &str,
    provided: impl Fn(&str) -> bool,
) -> crate::Result<Vec<(String, String)>> {
    const FMT: &str = "{{range .Config.Env}}{{println .}}{{end}}";
    let env = docker::exec(d, &["container", "inspect", "--format", FMT, container])?;
    Ok(env
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(name, _)| MAIL.contains(name) && !provided(name))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect())
}

fn instance_environment(container: &str, provided: impl Fn(&str) -> bool) -> Vec<String> {
    // Docker resolves an option with no '=' from its own environment.
    // Do not pass secrets in arguments or forward unrelated variables.
    let name = container
        .strip_prefix("hornhoof-")
        .expect("validated instance");
    let mut args = vec!["-e".into(), format!("HORNHOOF_INSTANCE={name}")];
    for variable in MAIL {
        if provided(variable) {
            args.extend(["-e".to_string(), variable.to_string()]);
        }
    }
    args
}

fn is_port_conflict_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    [
        "port is already allocated",
        "address already in use",
        "ports are not available",
        "failed to bind host port",
        "bind for 127.0.0.1:",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn host_port_base(container: &str) -> u16 {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(container.as_bytes());
    let seed = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]);
    PORT_RANGE_START + (seed % u32::from(PORT_RANGE_LEN)) as u16
}

fn reserved_ports(d: &dyn Docker) -> crate::Result<BTreeSet<u16>> {
    let filter = format!("label={LABEL}");
    let names = docker::exec(
        d,
        &["ps", "-a", "--filter", &filter, "--format", "{{.Names}}"],
    )?;
    let mut reserved = BTreeSet::new();
    for name in names.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match docker::port_binding(d, name) {
            Ok(docker::PortBinding::Pinned(p)) => {
                reserved.insert(p);
            }
            Ok(docker::PortBinding::Dynamic) => {
                if let Ok(p) = docker::port_of(d, name) {
                    reserved.insert(p);
                }
            }
            Err(_) => {}
        }
    }
    Ok(reserved)
}

fn is_local_port_available(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    match TcpListener::bind(addr) {
        Ok(_listener) => true,
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => false,
        // In sandboxed environments where binding is denied, defer the final check to Docker.
        Err(_) => true,
    }
}

fn pick_host_port_with(
    container: &str,
    reserved: &BTreeSet<u16>,
    is_free: impl Fn(u16) -> bool,
) -> crate::Result<u16> {
    let start = u32::from(host_port_base(container) - PORT_RANGE_START);
    for offset in 0..u32::from(PORT_RANGE_LEN) {
        let port = PORT_RANGE_START + ((start + offset) % u32::from(PORT_RANGE_LEN)) as u16;
        if reserved.contains(&port) {
            continue;
        }
        if is_free(port) {
            return Ok(port);
        }
    }
    Err("Could not find a free local port in 127.0.0.1:20000-31999.".to_string())
}

fn format_port_change_notice(
    previous_port: Option<u16>,
    actual_port: Option<u16>,
) -> Option<String> {
    match (previous_port, actual_port) {
        (Some(prev), Some(actual)) if prev != actual => Some(format!(
            "This container uses a legacy dynamic port binding, so the previous port {prev} \
             could not be preserved. The new working address is http://127.0.0.1:{actual}/."
        )),
        _ => None,
    }
}

fn running_port(d: &dyn Docker, is_running: bool) -> Option<u16> {
    is_running.then(|| docker::port(d).ok()).flatten()
}

/// Start the previous container again. A refusal leaves the ship off, which the person has to be told.
fn start_again(d: &dyn Docker, target: &str) -> crate::Result<()> {
    docker::exec(d, &["start", target])
        .map(|_| ())
        .map_err(|e| format!("Hornhoof is stopped: {e}"))
}

fn restart_port_notice(d: &dyn Docker, target: &str, previous_port: Option<u16>) -> Option<String> {
    match start_again(d, target) {
        Ok(()) => format_port_change_notice(previous_port, docker::port(d).ok()),
        Err(stopped) => Some(stopped),
    }
}

fn with_port_notice(msg: String, notice: Option<String>) -> String {
    match notice {
        Some(n) => format!("{msg}. {n}"),
        None => msg,
    }
}

/// `--pids-limit` counts threads too: the server, its tmux and CLIs, the builds and tests of a task.
pub(crate) const PIDS_LIMIT: &str = "4096";

/// The arguments of `docker run` for a new container: the fixed confinement, the one published port on
/// loopback, the volumes, the environment, then what the caller adds (`flags`: limits, the door, the host's size).
pub(crate) fn run_args(
    limits: &Limits,
    flags: &[String],
    image_id: &str,
    host_port: u16,
) -> Vec<String> {
    let container = docker::instance();
    let network = &*format!("{container}-network");
    let volume = &*format!("{container}-data");
    let quota = u64::from(limits.disk_gib) * 1024 * 1024 * 1024;
    let publish = format!("127.0.0.1:{host_port}:8080");
    let mut args: Vec<String> = [
        "run",
        "--pull",
        "never",
        "-d",
        "--name",
        container,
        "--label",
        LABEL,
        "--restart",
        "unless-stopped",
        "--network",
        network,
        "--read-only",
        "--tmpfs",
        // Held in memory, only what is written there: builds run in TMPDIR, on the volume.
        "/tmp:rw,nosuid,nodev,exec,size=256m",
        "--cap-drop",
        "ALL",
        // No `no-new-privileges`: with it the AppArmor profiles of Debian 13 for runc and crun let no process
        // here signal another, so nothing stops in order. The image has no setuid program (its Dockerfile).
        // As PID 1 the server collected none of the closed tmux and CLIs: the init does.
        "--init",
        // A plain `docker stop`, Docker quitting and the installer give the server this long. Longer than the 8 s it
        // waits for open requests (`DRAIN_PATIENCE`); without it the engine's default counts, seen as short as 1 s.
        "--stop-timeout",
        "15",
        "--pids-limit",
        PIDS_LIMIT,
        "--log-opt",
        "max-size=2m",
        "--log-opt",
        "max-file=2",
        "-p",
        &publish,
        "-v",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.push(format!("{volume}:/data"));
    args.extend([
        "-v".to_owned(),
        format!("{volume}-private:/var/lib/hornhoof-private"),
    ]);
    args.push("-e".to_string());
    args.push(format!("APP_DATA_QUOTA_BYTES={quota}"));
    args.extend([
        "-e".to_owned(),
        format!("HORNHOOF_CPU_PERCENT={}", limits.cpu_pct),
        "-e".to_owned(),
        format!("HORNHOOF_RAM_PERCENT={}", limits.ram_pct),
    ]);
    args.extend(instance_environment(container, |key| {
        std::env::var_os(key).is_some()
    }));
    if let Some(name) = crate::host_os::machine_name() {
        args.extend(["-e".to_owned(), format!("HORNHOOF_MACHINE_NAME={name}")]);
    }
    args.extend(flags.iter().cloned());
    args.push(image_id.to_string());
    args
}

fn run_candidate(
    d: &dyn Docker,
    limits: &Limits,
    flags: &[String],
    image_id: &str,
    host_port: u16,
    env: &[(String, String)],
) -> crate::Result<String> {
    let args = run_args(limits, flags, image_id, host_port);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    docker::exec_with_env(d, &refs, env)
}

fn launch_candidate(
    d: &dyn Docker,
    limits: &Limits,
    flags: &[String],
    image_id: &str,
    previous_port: Option<u16>,
    old_id: Option<&str>,
    env: &[(String, String)],
) -> crate::Result<String> {
    if let Some(port) = previous_port {
        return run_candidate(d, limits, flags, image_id, port, env);
    }
    let mut reserved = reserved_ports(d)?;
    let mut last_err = None;
    for _ in 0..PORT_BIND_ATTEMPTS {
        let port = pick_host_port_with(docker::instance(), &reserved, is_local_port_available)?;
        match run_candidate(d, limits, flags, image_id, port, env) {
            Ok(cid) => return Ok(cid),
            Err(e) if is_port_conflict_error(&e) => {
                // Real Docker Desktop may leave a Created container when port binding fails.
                cleanup_candidate(d, old_id)?;
                reserved.insert(port);
                last_err = Some(e);
            }
            Err(e) => return Err(e),
        }
    }
    Err(last_err.unwrap_or_else(|| "Could not bind a local port for Hornhoof.".to_string()))
}

/// Restore the previous container, restore volume data when the candidate may
/// have touched volumes, and restore its original running state.
/// Returns the restored container's live port when it was started.
fn rollback(
    d: &dyn Docker,
    old_id: &str,
    backup: &str,
    was_running: bool,
    candidate_started: bool,
    image_id: &str,
    pre_update_backup: &Path,
) -> crate::Result<Option<u16>> {
    let container = docker::instance();
    cleanup_candidate(d, Some(old_id))?;
    if candidate_started
        && let Err(vol_err) = backup::restore_volumes(d, image_id, container, pre_update_backup)
    {
        // Still restore the container name so the instance is not left orphaned,
        // but keep it stopped because volume rollback failed.
        let rename_note = match docker::exec(d, &["rename", backup, container]) {
            Ok(_) => "previous container renamed back and left stopped".to_string(),
            Err(re) => format!("previous container remains as {backup} ({re})"),
        };
        return Err(format!("volume restore failed ({vol_err}); {rename_note}"));
    }
    docker::exec(d, &["rename", backup, container])?;
    if was_running {
        start_again(d, old_id)?;
        return Ok(docker::port(d).ok());
    }
    Ok(None)
}

/// Prefer Docker IPAM. A development Mac can have exhausted every default
/// subnet. In that case request a small private block, keeping Docker as the
/// authority on overlap and without pruning unrelated networks.
fn create_network(d: &dyn Docker, name: &str) -> crate::Result<()> {
    use sha2::{Digest, Sha256};
    let create = |subnet: Option<&str>| {
        let mut args = vec!["network", "create", "--driver", "bridge", "--label", LABEL];
        if let Some(cidr) = subnet {
            args.extend(["--subnet", cidr]);
        }
        args.push(name);
        docker::exec(d, &args).map(|_| ())
    };
    match create(None) {
        Err(msg)
            if msg.contains("address pools have been fully subnetted")
                || msg.contains("available, non-overlapping IPv4 address pool") => {}
        result => return result,
    }
    let hash = Sha256::digest(name.as_bytes());
    for pair in hash.chunks_exact(2) {
        let cidr = format!(
            "10.{}.{}.{}/28",
            208 + (pair[0] >> 4),
            pair[1],
            (pair[0] & 15) * 16
        );
        match create(Some(&cidr)) {
            Ok(()) => {
                println!("Created network {name} on {cidr}.");
                return Ok(());
            }
            Err(msg) if msg.to_ascii_lowercase().contains("overlap") => continue,
            Err(msg) => return Err(msg),
        }
    }
    Err("Docker could not allocate a subnet for this instance.".into())
}

/// Verify the kit and start the selected instance using its own volumes.
/// Keep the old container until the replacement passes its health check.
pub fn install(d: &dyn Docker, root: &Path, limits: &Limits) -> crate::Result<()> {
    install_door(d, root, limits, &Want::Keep)
}

/// `install`, with the door of machines made as `want` says (`Keep`: as the container has it now).
pub fn install_door(
    d: &dyn Docker,
    root: &Path,
    limits: &Limits,
    want: &Want,
) -> crate::Result<()> {
    install_with(d, root, limits, want, &healthy)
}

fn install_with(
    d: &dyn Docker,
    root: &Path,
    limits: &Limits,
    want: &Want,
    probe: &dyn Fn(u16) -> bool,
) -> crate::Result<()> {
    let container = docker::instance();
    let network = &*format!("{container}-network");
    let volume = &*format!("{container}-data");
    limits.validate()?;
    let names = crate::integrity::verify(root)?;
    let host = docker::host(d)?;
    take_back_cut_off(d)?;
    // The flags are made before anything is renamed or removed: the door that the old container has is read from it.
    let mut flags = limits.docker_args(&host)?;
    flags.extend(crate::door::flags(
        d,
        container,
        want,
        &host,
        cfg!(target_os = "linux"),
    ));
    // A model on this machine is reached as host.docker.internal: Docker Desktop knows the name, Linux does not.
    if cfg!(target_os = "linux") && docker::knows_host_gateway(d) {
        flags.extend(["--add-host", "host.docker.internal:host-gateway"].map(str::to_owned));
    }

    // Check ownership of every existing resource before changing anything.
    let old_id = match container_info(d, container)? {
        Some((id, label)) if owned_label(&label) => Some(id),
        Some(_) => {
            return Err(format!(
                "Container {container} does not belong to Hornhoof. \
                 Rename it or choose another instance."
            ));
        }
        None => None,
    };
    let mail = match &old_id {
        Some(id) => former_mail(d, id, |key| std::env::var_os(key).is_some())?,
        None => Vec::new(),
    };
    for (name, _) in &mail {
        flags.extend(["-e".to_owned(), name.clone()]);
    }
    let has_network = docker::owned(d, "network", network)?;
    let vol_exists = docker::owned(d, "volume", volume)?;
    let private = format!("{volume}-private");
    let has_private = docker::owned(d, "volume", &private)?;
    if old_id.is_some() && !vol_exists {
        return Err(format!(
            "Container {container} exists but its data volume {volume} is missing. \
             Installation stopped to protect your data."
        ));
    }

    let image_id = ensure_image(d, root, &names)?;
    println!("Verified kit image {image_id}.");
    if !has_network {
        create_network(d, network)?;
    }
    if !has_private {
        docker::exec(d, &["volume", "create", "--label", LABEL, &private])?;
    }

    if vol_exists {
        println!("Keeping existing data in volume {volume}.");
    } else {
        docker::exec(d, &["volume", "create", "--label", LABEL, volume])?;
        println!("Created data volume {volume}.");
    }

    let Some(old) = old_id else {
        // On first install, a failed start leaves both volumes intact.
        let started = launch_candidate(d, limits, &flags, &image_id, None, None, &[])
            .and_then(|_| wait_healthy_with(d, probe));
        return match started {
            Ok(_) => {
                println!("Created and started container {container}.");
                Ok(())
            }
            Err(e) => match cleanup_candidate(d, None) {
                Ok(()) => Err(e),
                Err(c) => Err(format!("{e}. Could not remove the new container: {c}")),
            },
        };
    };

    // Validate the existing loopback port binding before stopping anything.
    let configured_binding = docker::port_binding(d, container)?;
    // Stop the old container first so the pre-update data backup is crash-consistent.
    let backup_container = backup_name(d)?;
    let was_running = running(d)?;
    let previous_port = if was_running {
        Some(docker::port(d)?)
    } else {
        match configured_binding {
            docker::PortBinding::Pinned(p) => Some(p),
            docker::PortBinding::Dynamic => None,
        }
    };
    println!("Keeping the previous container as {backup_container} during the update...");
    if was_running {
        docker::exec(d, &["stop", &old])?;
    }

    // Create a verified data backup before replacing the container.
    let pre_update_dir = match backup::create_auto_pre_update(d, &image_id, container) {
        Ok(dir) => {
            println!("Saved pre-update data backup to {}.", dir.display());
            dir
        }
        Err(e) => {
            let notice = was_running
                .then(|| restart_port_notice(d, &old, previous_port))
                .flatten();
            return Err(with_port_notice(
                format!("Pre-update backup failed; update aborted: {e}"),
                notice,
            ));
        }
    };

    if let Err(e) = docker::exec(d, &["rename", &old, &backup_container]) {
        let notice = was_running
            .then(|| restart_port_notice(d, &old, previous_port))
            .flatten();
        return Err(with_port_notice(
            format!("Could not rename the previous container: {e}"),
            notice,
        ));
    }

    let replaced = docker::exec(d, &["container", "inspect", "--format", "{{.Image}}", &old]);
    let candidate = launch_candidate(
        d,
        limits,
        &flags,
        &image_id,
        previous_port,
        Some(&old),
        &mail,
    );
    let candidate_started = candidate.is_ok();
    let started = candidate.and_then(|_| wait_healthy_with(d, probe));
    match started {
        Ok(_) => {
            println!("Created and started container {container}.");
            match docker::exec(d, &["rm", &old]) {
                Ok(_) => {
                    println!(
                        "Removed backup container {backup_container}. Your data is intact (backup: {}).",
                        pre_update_dir.display()
                    );
                    if let Ok(replaced) = &replaced {
                        remove_unless(d, replaced, &image_id);
                    }
                }
                Err(e) => {
                    eprintln!(
                        "Could not remove backup container {backup_container} (ID {old}): {e}"
                    )
                }
            }
            Ok(())
        }
        Err(e) => {
            eprintln!(
                "The new container failed to start: {e}. Restoring previous data and container..."
            );
            match rollback(
                d,
                &old,
                &backup_container,
                was_running,
                candidate_started,
                &image_id,
                &pre_update_dir,
            ) {
                Ok(restored_port) => {
                    if let Ok(replaced) = &replaced {
                        remove_unless(d, &image_id, replaced);
                    }
                    let port_note = if !was_running {
                        String::new()
                    } else if let Some(notice) =
                        format_port_change_notice(previous_port, restored_port)
                    {
                        format!(" {notice}")
                    } else if let Some(port) = restored_port {
                        format!(" Working address: http://127.0.0.1:{port}/.")
                    } else {
                        String::new()
                    };
                    Err(format!(
                        "{e}. Restored the previous container and data from {}.{port_note}",
                        pre_update_dir.display()
                    ))
                }
                Err(r) => Err(format!(
                    "{e}. Recovery failed: {r}. \
                     The previous container (ID {old}) is kept; the data backup is at {}.",
                    pre_update_dir.display()
                )),
            }
        }
    }
}

fn browser(url: &str) -> bool {
    let Some((bin, args)) =
        crate::host_os::browser_command_for(crate::host_os::HostOs::current(), url)
    else {
        return false;
    };
    Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// This explicit command only targets an owned, already running instance.
/// Inspect raw stdout without trimming or echoing either subprocess stream.
pub fn login(d: &dyn Docker) -> crate::Result<()> {
    let container = docker::instance();
    if !docker::owned(d, "container", container)? {
        return Err("Hornhoof is not installed. Run install first.".into());
    }
    if !running(d)? {
        return Err("Hornhoof is stopped. Run open first.".into());
    }
    let port = docker::port(d)?;
    let output = d
        .run(&["exec", container, "/app/app-server", "owner-link"])
        .map_err(|_| "Could not request an owner sign-in link.")?;
    if !output.status.success() {
        return Err(
            "Could not create the sign-in link. Check that the owner profile exists.".into(),
        );
    }
    let token = &output.stdout;
    if token.len() != 43
        || !token
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        return Err("Invalid sign-in response from Hornhoof.".into());
    }
    let token =
        std::str::from_utf8(token).map_err(|_| "Invalid sign-in response from Hornhoof.")?;
    let url = format!("http://127.0.0.1:{port}/#login={token}");
    if std::env::var("HORNHOOF_NO_OPEN").as_deref() == Ok("1") {
        println!("{url}");
    } else if !browser(&url) {
        return Err("Could not open the browser. Run login again with HORNHOOF_NO_OPEN=1.".into());
    }
    Ok(())
}

/// Start the container when needed and wait for readiness (without opening a browser).
pub fn start(d: &dyn Docker) -> crate::Result<u16> {
    start_with(d, &healthy)
}

fn start_with(d: &dyn Docker, probe: &dyn Fn(u16) -> bool) -> crate::Result<u16> {
    let container = docker::instance();
    take_back_cut_off(d)?;
    if !docker::owned(d, "container", container)? {
        return Err("Hornhoof is not installed. Run install first.".into());
    }
    if !running(d)? {
        println!("Starting Hornhoof...");
        docker::exec(d, &["start", container])?;
    }
    let port = wait_healthy_with(d, probe)?;
    let url = format!("http://127.0.0.1:{port}/");
    println!("Hornhoof is available at {url}");
    Ok(port)
}

/// Start the container when needed, wait for readiness, let `after_start` look at the container, and open the normal URL.
pub fn open(d: &dyn Docker, after_start: &mut dyn FnMut()) -> crate::Result<()> {
    let started = start(d)?;
    after_start();
    // What `after_start` did may have made the container again: the browser goes to the port it has now.
    let port = docker::port(d).unwrap_or(started);
    let url = format!("http://127.0.0.1:{port}/");
    if std::env::var_os("HORNHOOF_NO_OPEN").is_some() {
        return Ok(());
    }
    if !browser(&url) {
        eprintln!("Could not open your browser. Open {url} manually.");
        // The ship listens on this computer only: from another one the way in is an SSH tunnel.
        eprintln!(
            "From another computer: run `ssh -L {port}:127.0.0.1:{port} user@this-server` there, then open it."
        );
    }
    Ok(())
}

/// Restart the selected owned container and verify readiness.
pub fn restart(d: &dyn Docker) -> crate::Result<u16> {
    restart_with(d, &healthy)
}

fn restart_with(d: &dyn Docker, probe: &dyn Fn(u16) -> bool) -> crate::Result<u16> {
    let container = docker::instance();
    if !docker::owned(d, "container", container)? {
        return Err("Hornhoof is not installed. Run install first.".into());
    }
    let was_running = running(d)?;
    let previous_port = running_port(d, was_running);
    if was_running {
        println!("Stopping Hornhoof for restart...");
        docker::exec(d, &["stop", container])?;
    }
    println!("Starting Hornhoof...");
    docker::exec(d, &["start", container])?;
    let port = wait_healthy_with(d, probe)?;
    let url = format!("http://127.0.0.1:{port}/");
    if let Some(notice) = format_port_change_notice(previous_port, Some(port)) {
        eprintln!("Warning: {notice}");
    }
    println!("Hornhoof restarted at {url}");
    Ok(port)
}

/// Stop the selected container without removing its data.
pub fn stop(d: &dyn Docker) -> crate::Result<()> {
    let container = docker::instance();
    if !docker::owned(d, "container", container)? {
        println!("Nothing to stop. Hornhoof is not installed.");
        return Ok(());
    }
    if running(d)? {
        docker::exec(d, &["stop", container])?;
        println!("Hornhoof stopped.");
    } else {
        println!("Hornhoof is already stopped.");
    }
    Ok(())
}

/// Return a short status for the selected instance.
pub fn status(d: &dyn Docker) -> crate::Result<String> {
    let container = docker::instance();
    if !docker::owned(d, "container", container)? {
        let volume = format!("{container}-data");
        let private = format!("{volume}-private");
        let has_volume = docker::owned(d, "volume", &volume)?;
        let has_private = docker::owned(d, "volume", &private)?;
        return match (has_volume, has_private) {
            (true, true) => Ok(format!(
                "Container removed. Data volumes {volume} and {private} are preserved."
            )),
            (true, false) => Ok(format!(
                "Container removed. Data volume {volume} is preserved."
            )),
            (false, true) => Ok(format!(
                "Container removed. Private volume {private} is preserved."
            )),
            (false, false) => Ok("Not installed.".to_string()),
        };
    }
    if !running(d)? {
        return Ok("Installed and stopped.".to_string());
    }
    match docker::port(d) {
        Ok(p) => Ok(format!("Running at http://127.0.0.1:{p}/")),
        Err(_) => Ok("Running. Waiting for a local port.".to_string()),
    }
}

fn is_rollback_container(name: &str) -> bool {
    let Some((_, tail)) = name.rsplit_once("-backup-") else {
        return false;
    };
    let Some((ts, idx)) = tail.split_once('-') else {
        return false;
    };
    !ts.is_empty()
        && !idx.is_empty()
        && ts.bytes().all(|b| b.is_ascii_digit())
        && idx.bytes().all(|b| b.is_ascii_digit())
}

#[derive(Default)]
struct InstanceRow {
    container_state: Option<String>,
    port: Option<u16>,
    has_data: bool,
    has_private: bool,
}

/// List all Hornhoof-owned installations (running, stopped, or with preserved volumes).
pub fn list(d: &dyn Docker) -> crate::Result<String> {
    let filter = format!("label={LABEL}");
    let containers_raw = docker::exec(
        d,
        &[
            "ps",
            "-a",
            "--filter",
            &filter,
            "--format",
            "{{.Names}}|{{.State}}",
        ],
    )?;
    let volumes_raw = docker::exec(
        d,
        &["volume", "ls", "--filter", &filter, "--format", "{{.Name}}"],
    )?;

    let mut rows: BTreeMap<String, InstanceRow> = BTreeMap::new();
    let mut orphaned_rollbacks: Vec<String> = Vec::new();
    for line in containers_raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        let (name, state) = line.split_once('|').unwrap_or((line, "unknown"));
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        if is_rollback_container(name) {
            orphaned_rollbacks.push(name.to_string());
            continue;
        }
        let state = state.trim().to_string();
        let port = if state == "running" {
            docker::port_of(d, name).ok()
        } else {
            None
        };
        let entry = rows.entry(name.to_string()).or_default();
        entry.container_state = Some(state);
        entry.port = port;
    }

    for vol in volumes_raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(base) = vol.strip_suffix("-data-private") {
            rows.entry(base.to_string()).or_default().has_private = true;
        } else if let Some(base) = vol.strip_suffix("-data") {
            rows.entry(base.to_string()).or_default().has_data = true;
        }
    }

    if rows.is_empty() && orphaned_rollbacks.is_empty() {
        return Ok("No Hornhoof installations found.".to_string());
    }

    let mut lines = Vec::new();
    for (container, row) in rows {
        let short = container.strip_prefix("hornhoof-").unwrap_or(&container);
        let state_text = match (row.container_state.as_deref(), row.port) {
            (Some("running"), Some(p)) => format!("running (http://127.0.0.1:{p}/)"),
            (Some(s), _) => s.to_string(),
            (None, _) => "removed (data preserved)".to_string(),
        };
        let volumes_text = match (row.has_data, row.has_private) {
            (true, true) => "data+private",
            (true, false) => "data",
            (false, true) => "private",
            (false, false) => "none",
        };
        lines.push(format!(
            "{short}  container={container}  state={state_text}  volumes={volumes_text}"
        ));
    }
    if !orphaned_rollbacks.is_empty() {
        orphaned_rollbacks.sort();
        lines.push(format!(
            "Orphaned rollback containers: {} (remove manually with: docker rm <name>)",
            orphaned_rollbacks.join(", ")
        ));
    }
    Ok(lines.join("\n"))
}

/// Resolve a verified Hornhoof image ID for volume operations.
/// Verifies the kit manifest when present (never swallowing integrity errors);
/// falls back to the owned container's verified image only when no kit manifest exists.
pub(crate) fn resolve_verified_image(d: &dyn Docker, root: &Path) -> crate::Result<String> {
    let manifest_path = root.join(crate::integrity::MANIFEST_FILE);
    match std::fs::symlink_metadata(&manifest_path) {
        Ok(_) => {
            return ensure_image(d, root, &crate::integrity::verify(root)?);
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(format!("Cannot inspect kit manifest: {e}"));
        }
    }
    let container = docker::instance();
    if docker::owned(d, "container", container)? {
        let img = docker::exec(
            d,
            &["container", "inspect", "--format", "{{.Image}}", container],
        )?;
        if let Some((id, label)) = inspect_image(d, img.trim())?
            && owned_label(&label)
        {
            return Ok(id);
        }
    }
    Err(
        "Cannot locate a verified Hornhoof image. Run from an intact kit or install first."
            .to_string(),
    )
}

/// How the standing container relates to the kit at `root`.
pub enum Standing {
    /// Made from an image of a newer version: an older kit leaves it.
    Newer(String),
    SameImage,
    Other,
}

pub fn standing(d: &dyn Docker, root: &Path) -> crate::Result<Standing> {
    let wanted = crate::integrity::verify(root)?;
    let inspect = |format: &str| {
        docker::exec(
            d,
            &[
                "container",
                "inspect",
                "--format",
                format,
                docker::instance(),
            ],
        )
    };
    // A container carries the labels of its image. One without a readable version counts as older.
    let version = inspect("{{index .Config.Labels \"app.hornhoof.version\"}}")?;
    let numbers = |v: &str| {
        v.trim()
            .split('.')
            .map(|n| n.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()
    };
    if numbers(&version) > numbers(env!("CARGO_PKG_VERSION")) {
        return Ok(Standing::Newer(version.trim().to_string()));
    }
    let standing = inspect("{{.Image}}")?;
    Ok(if wanted.iter().any(|id| same_id(&standing, id)) {
        Standing::SameImage
    } else {
        Standing::Other
    })
}

/// A replacement cut off after the old container was renamed: give it its name back, so that the size,
/// the port and the door are read from it again.
pub fn take_back_cut_off(d: &dyn Docker) -> crate::Result<()> {
    let container = docker::instance();
    if docker::owned(d, "container", container)? {
        return Ok(());
    }
    if let Some(name) = set_aside(d, container)?.iter().max() {
        println!("The update was cut short: bringing back the previous container {name}.");
        docker::exec(d, &["rename", name, container])?;
    }
    Ok(())
}

/// The containers an update of this installation set aside: `<container>-backup-<ts>-<n>` with our label.
fn set_aside(d: &dyn Docker, container: &str) -> crate::Result<Vec<String>> {
    let filter = format!("label={LABEL}");
    let names = docker::exec(
        d,
        &["ps", "-a", "--filter", &filter, "--format", "{{.Names}}"],
    )?;
    Ok(names
        .lines()
        .map(str::trim)
        .filter(|name| {
            // The last `-backup-`: an installation may have these words in its own name.
            name.rsplit_once("-backup-")
                .is_some_and(|(owner, _)| owner == container)
                && is_rollback_container(name)
        })
        .map(str::to_owned)
        .collect())
}

/// Change CPU, memory, and disk limits of an existing installation while keeping all data.
pub fn update_resources(d: &dyn Docker, root: &Path, limits: &Limits) -> crate::Result<()> {
    let container = docker::instance();
    if !docker::owned(d, "container", container)? {
        return Err("Hornhoof is not installed. Run install first.".into());
    }
    install(d, root, limits)
}

/// Back up the selected instance's owned data and private volumes with SHA-256 verification.
pub fn backup_instance(d: &dyn Docker, root: &Path, dest: Option<&Path>) -> crate::Result<PathBuf> {
    let container = docker::instance();
    let data_volume = format!("{container}-data");
    let private_volume = format!("{container}-data-private");
    let has_container = docker::owned(d, "container", container)?;
    let has_data = docker::owned(d, "volume", &data_volume)?;
    if !has_data {
        return Err(format!(
            "Data volume {data_volume} does not exist. Nothing to back up."
        ));
    }
    let _has_private = docker::owned(d, "volume", &private_volume)?;
    if let Some(path) = dest {
        backup::validate_target_dir(path)?;
    }
    let image_id = resolve_verified_image(d, root)?;
    let allocated_default = dest.is_none();
    let was_running = has_container && running(d)?;
    let previous_port = running_port(d, was_running);
    if was_running {
        println!("Stopping Hornhoof briefly for a consistent backup...");
        docker::exec(d, &["stop", container])?;
    }
    let target_dir = match dest {
        Some(path) => path.to_path_buf(),
        None => match backup::allocate_backup_dir(container, "backup") {
            Ok(path) => path,
            Err(e) => {
                if was_running
                    && let Some(notice) = restart_port_notice(d, container, previous_port)
                {
                    eprintln!("Warning: {notice}");
                }
                return Err(e);
            }
        },
    };
    let result = backup::create_in_dir(d, &image_id, container, &target_dir);
    if result.is_err() && allocated_default {
        let _ = std::fs::remove_dir_all(&target_dir);
    }
    let mut stopped = None;
    if was_running {
        if let Err(e) = start_again(d, container) {
            stopped = Some(e);
        } else {
            let restarted_port = match wait_healthy(d) {
                Ok(p) => Some(p),
                Err(e) => {
                    eprintln!(
                        "Warning: container restarted after backup, health check failed: {e}"
                    );
                    docker::port(d).ok()
                }
            };
            if let Some(notice) = format_port_change_notice(previous_port, restarted_port) {
                eprintln!("Warning: {notice}");
            }
        }
    }
    let manifest = match result {
        Ok(manifest) => manifest,
        Err(e) => return Err(with_port_notice(e, stopped)),
    };
    println!(
        "Backup created at {} (data={} bytes, private={} bytes).",
        target_dir.display(),
        manifest.data_bytes,
        manifest.private_bytes
    );
    match stopped {
        Some(stopped) => Err(stopped),
        None => Ok(target_dir),
    }
}

fn create_pre_restore_safety(
    d: &dyn Docker,
    image_id: &str,
    container: &str,
    had_existing_data: bool,
    had_existing_private: bool,
    restores_private: bool,
) -> crate::Result<Option<backup::SafetySnapshot>> {
    if had_existing_data {
        let path = backup::create_auto_pre_restore(d, image_id, container).map_err(|e| {
            format!("Could not create pre-restore safety snapshot; restore aborted: {e}")
        })?;
        println!(
            "Saved safety snapshot before restore at {}.",
            path.display()
        );
        Ok(Some(backup::SafetySnapshot::Full(path)))
    } else if had_existing_private && restores_private {
        let path =
            backup::create_auto_pre_restore_private(d, image_id, container).map_err(|e| {
                format!(
                    "Could not create pre-restore private safety snapshot; restore aborted: {e}"
                )
            })?;
        println!(
            "Saved private-volume safety snapshot before restore at {}.",
            path.display()
        );
        Ok(Some(backup::SafetySnapshot::PrivateOnly(path)))
    } else {
        Ok(None)
    }
}

/// Restore the selected instance's owned data and private volumes from a verified backup.
pub fn restore_instance(d: &dyn Docker, root: &Path, dir: &Path) -> crate::Result<()> {
    let container = docker::instance();
    // Validate backup manifest, instance match, regular files, and SHA-256 BEFORE touching Docker.
    let manifest = backup::verify_backup(dir, container)?;
    let has_container = docker::owned(d, "container", container)?;
    let data_volume = format!("{container}-data");
    let private_volume = format!("{container}-data-private");
    let had_existing_data = docker::owned(d, "volume", &data_volume)?;
    let had_existing_private = docker::owned(d, "volume", &private_volume)?;
    let image_id = resolve_verified_image(d, root)?;

    let was_running = has_container && running(d)?;
    let previous_port = running_port(d, was_running);
    if was_running {
        println!("Stopping Hornhoof before restoring data...");
        docker::exec(d, &["stop", container])?;
    }

    // Every volume is asked before any is touched: the rollback below would be refused for the same reason.
    let restores_private = manifest.private_sha256.is_some();
    let replaced = [
        had_existing_data.then_some(data_volume.as_str()),
        (had_existing_private && restores_private).then_some(private_volume.as_str()),
    ];
    let safety = match backup::check_volumes(d, &image_id, replaced).and_then(|()| {
        create_pre_restore_safety(
            d,
            &image_id,
            container,
            had_existing_data,
            had_existing_private,
            restores_private,
        )
    }) {
        Ok(s) => s,
        Err(e) => {
            let notice = was_running
                .then(|| restart_port_notice(d, container, previous_port))
                .flatten();
            return Err(with_port_notice(e, notice));
        }
    };

    let restored = backup::restore_volumes(d, &image_id, container, dir);
    if let Err(e) = restored {
        if let Some(ref snap) = safety {
            eprintln!("Restore failed ({e}). Rolling back to pre-restore snapshot...");
            let rb = backup::restore_safety_snapshot(d, &image_id, container, snap);
            if let Err(rb_err) = rb {
                return Err(format!(
                    "{e}. Rollback to safety snapshot {} also failed: {rb_err}. \
                     Container was left stopped to avoid running on inconsistent data.",
                    snap.path().display()
                ));
            }
            backup::end_restore(snap.path());
        }
        let notice = was_running
            .then(|| restart_port_notice(d, container, previous_port))
            .flatten();
        return Err(with_port_notice(e, notice));
    }
    if let Some(ref snap) = safety {
        backup::end_restore(snap.path());
    }

    if was_running {
        println!("Starting Hornhoof after restore...");
        let res = start_again(d, container).and_then(|()| {
            wait_healthy(d)
                .map(|port| {
                    if let Some(notice) = format_port_change_notice(previous_port, Some(port)) {
                        eprintln!("Warning: {notice}");
                    }
                    println!(
                        "Restored data from {} and started at http://127.0.0.1:{port}/",
                        dir.display()
                    );
                })
                .map_err(
                    |e| match format_port_change_notice(previous_port, docker::port(d).ok()) {
                        Some(notice) => format!("{e}. {notice}"),
                        None => e,
                    },
                )
        });
        if let Err(e) = res {
            return match safety {
                Some(ref snap) => Err(format!(
                    "{e}. Data was restored from {}; pre-restore safety snapshot is at {}.",
                    dir.display(),
                    snap.path().display()
                )),
                None => Err(format!("{e}. Data was restored from {}.", dir.display())),
            };
        }
    } else {
        println!("Restored data for {container} from {}.", dir.display());
    }
    if safety.is_some() {
        backup::prune_pre_restore_backups(container, dir);
    }
    Ok(())
}

fn confirm_matches(container: &str, short: &str, token: &str) -> bool {
    let trimmed = token.trim();
    !trimmed.is_empty() && (trimmed == container || trimmed == short)
}

fn require_delete_data_confirmation(
    container: &str,
    short: &str,
    volume: &str,
    private: &str,
    confirm: Option<&str>,
) -> crate::Result<()> {
    if let Some(token) = confirm {
        if confirm_matches(container, short, token) {
            return Ok(());
        }
        return Err(format!(
            "Confirmation mismatch. Pass --confirm {short} (or {container}) to delete {volume} and {private}."
        ));
    }
    println!("WARNING: Permanent data deletion requested for {container}.");
    println!("This will permanently delete volumes: {volume} and {private}.");
    print!("Type '{short}' to confirm permanent data deletion: ");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut line = String::new();
    let n = io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| format!("Cannot read confirmation: {e}"))?;
    if n == 0 || !confirm_matches(container, short, &line) {
        return Err(format!(
            "Data deletion cancelled. Volumes {volume} and {private} were not removed."
        ));
    }
    Ok(())
}

fn format_preserved_volumes(
    has_volume: bool,
    has_private: bool,
    volume: &str,
    private: &str,
) -> String {
    match (has_volume, has_private) {
        (true, true) => format!("{volume}, {private}"),
        (true, false) => volume.to_string(),
        (false, true) => private.to_string(),
        (false, false) => String::new(),
    }
}

/// Remove the selected Hornhoof container (and network), keeping all data volumes by default.
/// Deleting data volumes requires `delete_data = true` AND separate explicit confirmation.
pub fn remove(d: &dyn Docker, delete_data: bool, confirm: Option<&str>) -> crate::Result<()> {
    let container = docker::instance();
    let short = docker::instance_short();
    let network = format!("{container}-network");
    let volume = format!("{container}-data");
    let private = format!("{volume}-private");

    // Verify ownership of all relevant resources BEFORE asking or changing anything.
    let has_container = docker::owned(d, "container", container)?;
    let has_network = docker::owned(d, "network", &network)?;
    let has_volume = docker::owned(d, "volume", &volume)?;
    let has_private = docker::owned(d, "volume", &private)?;
    let aside = set_aside(d, container)?;
    let nothing_runs = !has_container && !has_network && aside.is_empty();

    if delete_data {
        if nothing_runs && !has_volume && !has_private {
            println!("Nothing to remove. Hornhoof instance {container} does not exist.");
            return Ok(());
        }
        require_delete_data_confirmation(container, short, &volume, &private, confirm)?;
    } else if nothing_runs {
        if has_volume || has_private {
            let preserved = format_preserved_volumes(has_volume, has_private, &volume, &private);
            println!(
                "Container {container} is already removed. Data volumes are preserved ({preserved})."
            );
        } else {
            println!("Nothing to remove. Hornhoof is not installed.");
        }
        return Ok(());
    }

    let image = has_container
        .then(|| {
            docker::exec(
                d,
                &["container", "inspect", "--format", "{{.Image}}", container],
            )
        })
        .transpose()?;
    if has_container {
        if running(d)? {
            docker::exec(d, &["stop", container])?;
        }
        docker::exec(d, &["rm", container])?;
        println!("Removed container {container}.");
    }
    // Left behind, `start` would bring an old image back over newer data, and each would hold the volumes.
    for name in &aside {
        docker::exec(d, &["rm", "-f", name])?;
        println!("Removed container {name}.");
    }
    if has_network {
        docker::exec(d, &["network", "rm", &network])?;
    }
    if let Some(image) = image
        && !any_installed(d)?
    {
        let _ = d.run(&["image", "rm", image.trim()]);
    }

    if delete_data {
        if has_volume {
            docker::exec(d, &["volume", "rm", &volume])?;
            println!("Deleted data volume {volume}.");
        }
        if has_private {
            docker::exec(d, &["volume", "rm", &private])?;
            println!("Deleted private volume {private}.");
        }
    } else if has_volume || has_private {
        let preserved = format_preserved_volumes(has_volume, has_private, &volume, &private);
        // The installer says how it was run: the launcher is not on the person's PATH, and it goes with the kit.
        let installer = std::env::var("HORNHOOF_INSTALLER")
            .unwrap_or_else(|_| "the Hornhoof installer with".into());
        println!(
            "Data volumes preserved ({preserved}). To delete data permanently, run: {installer} remove --delete-data --confirm {short}"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Limits, PORT_RANGE_LEN, PORT_RANGE_START, confirm_matches, format_port_change_notice,
        former_mail, host_port_base, instance_environment, is_port_conflict_error,
        is_rollback_container, launch_candidate, pick_host_port_with,
    };
    use crate::backup;
    use crate::docker::Docker;
    use std::collections::BTreeSet;
    use std::process::{ExitStatus, Output};

    #[cfg(unix)]
    #[test]
    fn start_and_restart_control_container_and_verify_health() {
        use super::{restart_with, start_with};
        use crate::docker::Docker;
        use std::os::unix::process::ExitStatusExt;
        use std::process::{ExitStatus, Output};
        use std::sync::Mutex;

        struct ScriptedDocker {
            running: Mutex<bool>,
            log: Mutex<Vec<String>>,
        }

        impl ScriptedDocker {
            fn new(running: bool) -> Self {
                Self {
                    running: Mutex::new(running),
                    log: Mutex::new(Vec::new()),
                }
            }
            fn ok(stdout: &str) -> Output {
                Output {
                    status: ExitStatus::from_raw(0),
                    stdout: stdout.as_bytes().to_vec(),
                    stderr: Vec::new(),
                }
            }
        }

        impl Docker for ScriptedDocker {
            fn run(&self, args: &[&str]) -> std::io::Result<Output> {
                self.log.lock().unwrap().push(args.join(" "));
                match args {
                    ["container", "inspect", "--format", _, name] => Ok(Self::ok(&format!(
                        r#"{{"name":"/{name}","labels":{{"app.hornhoof.kit":"hornhoof-trading"}}}}"#
                    ))),
                    [
                        "inspect",
                        "--type",
                        "container",
                        "-f",
                        "{{.State.Running}}",
                        _,
                    ] => {
                        let r = *self.running.lock().unwrap();
                        Ok(Self::ok(if r { "true\n" } else { "false\n" }))
                    }
                    ["start", _] => {
                        *self.running.lock().unwrap() = true;
                        Ok(Self::ok(""))
                    }
                    ["stop", _] => {
                        *self.running.lock().unwrap() = false;
                        Ok(Self::ok(""))
                    }
                    ["port", _, "8080/tcp"] => Ok(Self::ok("127.0.0.1:49200\n")),
                    _ => Ok(Output {
                        status: ExitStatus::from_raw(1 << 8),
                        stdout: Vec::new(),
                        stderr: b"unexpected command".to_vec(),
                    }),
                }
            }
        }

        let d = ScriptedDocker::new(false);
        let port = start_with(&d, &|p| p == 49200).unwrap();
        assert_eq!(port, 49200);
        assert!(*d.running.lock().unwrap());

        let port2 = restart_with(&d, &|p| p == 49200).unwrap();
        assert_eq!(port2, 49200);
        assert!(*d.running.lock().unwrap());
        let calls = d.log.lock().unwrap().join("\n");
        assert!(calls.contains("stop hornhoof-trading"), "{calls}");
        assert_eq!(
            calls.matches("start hornhoof-trading").count(),
            2,
            "{calls}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_image_goes_with_the_last_installation() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::{ExitStatus, Output};
        use std::sync::Mutex;
        struct Last(&'static str, Mutex<Vec<String>>);
        impl crate::docker::Docker for Last {
            fn run(&self, args: &[&str]) -> std::io::Result<Output> {
                self.1.lock().unwrap().push(args.join(" "));
                let said: String = match args {
                    ["container", "inspect", "--format", "{{.Image}}", _] => "sha256:one\n".into(),
                    // Docker writes the slash before a container's name only.
                    [kind, "inspect", "--format", _, name] => format!(
                        r#"{{"name":"{}{name}","labels":{{"app.hornhoof.kit":"hornhoof-trading"}}}}"#,
                        if *kind == "container" { "/" } else { "" }
                    ),
                    ["inspect", ..] => "false\n".into(),
                    ["ps", ..] => self.0.into(),
                    _ => String::new(),
                };
                Ok(Output {
                    status: ExitStatus::from_raw(0),
                    stdout: said.into_bytes(),
                    stderr: Vec::new(),
                })
            }
        }

        for (others, goes) in [("", true), ("another\n", false)] {
            let d = Last(others, Mutex::new(Vec::new()));
            super::remove(&d, false, None).unwrap();
            let calls = d.1.lock().unwrap();
            assert_eq!(
                calls.contains(&"image rm sha256:one".into()),
                goes,
                "{calls:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_classic_store_loads_the_image_and_names_it_by_its_config() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::{ExitStatus, Output};
        // Docker without containerd: the loaded image answers to its config, never to its manifest.
        struct Classic(std::sync::atomic::AtomicBool);
        impl crate::docker::Docker for Classic {
            fn run(&self, args: &[&str]) -> std::io::Result<Output> {
                use std::sync::atomic::Ordering;
                let found = match args {
                    ["load", ..] => {
                        self.0.store(true, Ordering::SeqCst);
                        Some(String::new())
                    }
                    ["image", "inspect", .., name] => (*name == "sha256:config"
                        && self.0.load(Ordering::SeqCst))
                    .then(|| format!("sha256:config|{}", super::label_kv().1)),
                    other => panic!("an unexpected docker call: {other:?}"),
                };
                Ok(Output {
                    status: ExitStatus::from_raw(if found.is_some() { 0 } else { 256 }),
                    stderr: match found {
                        Some(_) => Vec::new(),
                        None => b"Error: No such image".to_vec(),
                    },
                    stdout: found.unwrap_or_default().into_bytes(),
                })
            }
        }
        let names = ["sha256:manifest".to_owned(), "sha256:config".to_owned()];
        let d = Classic(Default::default());
        let kit = std::path::Path::new("/kit");
        assert_eq!(
            super::ensure_image(&d, kit, &names).unwrap(),
            "sha256:config"
        );
        // And a second run finds it without loading.
        assert_eq!(
            super::ensure_image(&d, kit, &names).unwrap(),
            "sha256:config"
        );
        let other = Classic(Default::default());
        assert!(super::ensure_image(&other, kit, &names[..1]).is_err());
    }

    #[test]
    fn an_image_is_removed_and_never_the_one_that_is_kept() {
        struct Asked(std::sync::Mutex<Vec<String>>);
        impl crate::docker::Docker for Asked {
            fn run(&self, args: &[&str]) -> std::io::Result<std::process::Output> {
                self.0.lock().unwrap().push(args.join(" "));
                Err(std::io::Error::other("not run"))
            }
        }
        let d = Asked(Default::default());
        super::remove_unless(&d, "sha256:new", "sha256:new");
        super::remove_unless(&d, "sha256:old", "sha256:new");
        assert_eq!(*d.0.lock().unwrap(), ["image rm sha256:old"]);
    }

    #[cfg(unix)]
    #[test]
    fn launch_candidate_retries_busy_port_cleans_created_and_stops_on_other_error() {
        use super::{host_port_base, launch_candidate};
        use crate::docker::Docker;
        use crate::limits::Limits;
        use std::os::unix::process::ExitStatusExt;
        use std::process::{ExitStatus, Output};
        use std::sync::Mutex;

        struct PortRetryDocker {
            busy_port: u16,
            created_id: Mutex<Option<String>>,
            run_ports: Mutex<Vec<String>>,
            removed: Mutex<Vec<String>>,
            fail_other: Option<&'static str>,
            neighbor_port: Option<u16>,
        }

        impl PortRetryDocker {
            fn ok(stdout: &str) -> Output {
                Output {
                    status: ExitStatus::from_raw(0),
                    stdout: stdout.as_bytes().to_vec(),
                    stderr: Vec::new(),
                }
            }
            fn err(stderr: &str) -> Output {
                Output {
                    status: ExitStatus::from_raw(125 << 8),
                    stdout: Vec::new(),
                    stderr: stderr.as_bytes().to_vec(),
                }
            }
        }

        impl Docker for PortRetryDocker {
            fn run(&self, args: &[&str]) -> std::io::Result<Output> {
                match args {
                    ["ps", "-a", ..] => {
                        if self.neighbor_port.is_some() {
                            Ok(Self::ok("hornhoof-neighbor\n"))
                        } else {
                            Ok(Self::ok(""))
                        }
                    }
                    ["container", "inspect", "--format", fmt, "hornhoof-neighbor"]
                        if fmt.contains("PortBindings") =>
                    {
                        let p = self.neighbor_port.unwrap_or(0);
                        Ok(Self::ok(&format!(
                            r#"{{"8080/tcp":[{{"HostIp":"127.0.0.1","HostPort":"{p}"}}]}}"#
                        )))
                    }
                    ["container", "inspect", "--format", _, "hornhoof-trading"] => {
                        if let Some(cid) = self.created_id.lock().unwrap().clone() {
                            Ok(Self::ok(&format!("{cid}|hornhoof-trading\n")))
                        } else {
                            Ok(Self::err("Error: No such container: hornhoof-trading"))
                        }
                    }
                    ["rm", "-f", cid] => {
                        self.removed.lock().unwrap().push((*cid).to_string());
                        *self.created_id.lock().unwrap() = None;
                        Ok(Self::ok(""))
                    }
                    ["run", ..] => {
                        let p_arg = args
                            .windows(2)
                            .find(|w| w[0] == "-p")
                            .map(|w| w[1])
                            .unwrap_or("");
                        self.run_ports.lock().unwrap().push(p_arg.to_string());
                        let host_port: u16 = p_arg
                            .strip_prefix("127.0.0.1:")
                            .and_then(|s| s.strip_suffix(":8080"))
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0);
                        if let Some(msg) = self.fail_other {
                            return Ok(Self::err(msg));
                        }
                        if host_port == self.busy_port {
                            *self.created_id.lock().unwrap() =
                                Some(format!("cid-created-{host_port}"));
                            return Ok(Self::err(
                                "Error response from daemon: ports are not available: bind: address already in use",
                            ));
                        }
                        Ok(Self::ok(&format!("cid-ok-{host_port}")))
                    }
                    _ => Ok(Self::err("unexpected")),
                }
            }
        }

        let limits = Limits {
            cpu_pct: 50,
            ram_pct: 50,
            disk_gib: 20,
        };
        let base = host_port_base("hornhoof-trading");
        let next = super::PORT_RANGE_START
            + ((u32::from(base - super::PORT_RANGE_START) + 1) % u32::from(super::PORT_RANGE_LEN))
                as u16;
        let d = PortRetryDocker {
            busy_port: next,
            created_id: Mutex::new(None),
            run_ports: Mutex::new(Vec::new()),
            removed: Mutex::new(Vec::new()),
            fail_other: None,
            neighbor_port: Some(base),
        };
        let cid = launch_candidate(&d, &limits, &[], "sha256:img", None, None, &[]).unwrap();
        assert!(cid.starts_with("cid-ok-"), "{cid}");
        assert_eq!(d.removed.lock().unwrap().len(), 1);
        assert_eq!(d.removed.lock().unwrap()[0], format!("cid-created-{next}"));
        let tried = d.run_ports.lock().unwrap().clone();
        assert_eq!(tried.len(), 2, "{tried:?}");
        assert_eq!(tried[0], format!("127.0.0.1:{next}:8080"));
        assert!(!tried[1].contains(&format!(":{base}:")));

        // Non-port-conflict error must fail immediately without retrying ports.
        let d_err = PortRetryDocker {
            busy_port: base,
            created_id: Mutex::new(None),
            run_ports: Mutex::new(Vec::new()),
            removed: Mutex::new(Vec::new()),
            fail_other: Some("Error response from daemon: No such image"),
            neighbor_port: None,
        };
        assert!(launch_candidate(&d_err, &limits, &[], "sha256:img", None, None, &[]).is_err());
        assert_eq!(d_err.run_ports.lock().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn restart_with_legacy_dynamic_port_returns_new_port() {
        use super::restart_with;
        use crate::docker::Docker;
        use std::os::unix::process::ExitStatusExt;
        use std::process::{ExitStatus, Output};
        use std::sync::Mutex;

        struct DynamicDocker {
            running: Mutex<bool>,
            live_port: Mutex<u16>,
        }

        impl Docker for DynamicDocker {
            fn run(&self, args: &[&str]) -> std::io::Result<Output> {
                let ok = |s: String| Output {
                    status: ExitStatus::from_raw(0),
                    stdout: s.into_bytes(),
                    stderr: Vec::new(),
                };
                match args {
                    ["container", "inspect", "--format", _, name] => Ok(ok(format!(
                        r#"{{"name":"/{name}","labels":{{"app.hornhoof.kit":"hornhoof-trading"}}}}"#
                    ))),
                    [
                        "inspect",
                        "--type",
                        "container",
                        "-f",
                        "{{.State.Running}}",
                        _,
                    ] => Ok(ok(if *self.running.lock().unwrap() {
                        "true\n".into()
                    } else {
                        "false\n".into()
                    })),
                    ["stop", _] => {
                        *self.running.lock().unwrap() = false;
                        Ok(ok(String::new()))
                    }
                    ["start", _] => {
                        *self.running.lock().unwrap() = true;
                        let mut p = self.live_port.lock().unwrap();
                        *p += 1;
                        Ok(ok(String::new()))
                    }
                    ["port", _, "8080/tcp"] => Ok(ok(format!(
                        "127.0.0.1:{}\n",
                        *self.live_port.lock().unwrap()
                    ))),
                    _ => Ok(Output {
                        status: ExitStatus::from_raw(1 << 8),
                        stdout: Vec::new(),
                        stderr: b"unexpected".to_vec(),
                    }),
                }
            }
        }

        let d = DynamicDocker {
            running: Mutex::new(true),
            live_port: Mutex::new(49210),
        };
        let port = restart_with(&d, &|p| p == 49211).unwrap();
        assert_eq!(port, 49211);
    }

    #[cfg(unix)]
    #[test]
    fn a_restore_one_volume_refuses_touches_nothing_and_starts_the_ship_again() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::{ExitStatus, Output};
        // The private volume refuses every shell run over it, the data volume none.
        struct Refuses(std::sync::Mutex<Vec<String>>);
        impl crate::docker::Docker for Refuses {
            fn run(&self, args: &[&str]) -> std::io::Result<Output> {
                let call = args.join(" ");
                let refused = call.contains("-data-private:/data ");
                self.0.lock().unwrap().push(call);
                let said: String = match args {
                    ["container", "inspect", "--format", "{{.Image}}", _] => "sha256:one".into(),
                    [
                        kind @ ("container" | "volume"),
                        "inspect",
                        "--format",
                        _,
                        name,
                    ] => format!(
                        r#"{{"name":"{}{name}","labels":{{"app.hornhoof.kit":"hornhoof-trading"}}}}"#,
                        if *kind == "container" { "/" } else { "" }
                    ),
                    ["image", "inspect", ..] => "sha256:one|hornhoof-trading".into(),
                    ["inspect", ..] => "true".into(),
                    ["port", ..] => "127.0.0.1:49200".into(),
                    _ => String::new(),
                };
                Ok(Output {
                    status: ExitStatus::from_raw(if refused { 256 } else { 0 }),
                    stdout: said.into_bytes(),
                    stderr: b"Restore refused".to_vec(),
                })
            }
        }

        let dir = std::env::temp_dir().join(format!("hornhoof-refused-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(backup::DATA_ARCHIVE), "x").unwrap();
        std::fs::write(dir.join(backup::PRIVATE_ARCHIVE), "x").unwrap();
        let sha = crate::integrity::hash_reader(&b"x"[..]).unwrap();
        let manifest = serde_json::json!({
            "format": 1, "version": "1", "instance": "hornhoof-trading", "created_unix": 1,
            "data_volume": "", "private_volume": "", "data_sha256": sha, "data_bytes": 1,
            "private_sha256": sha, "private_bytes": 1,
        });
        std::fs::write(dir.join(backup::MANIFEST_FILE), manifest.to_string()).unwrap();

        let d = Refuses(Default::default());
        let err = super::restore_instance(&d, &dir, &dir).unwrap_err();
        std::fs::remove_dir_all(&dir).unwrap();
        let calls = d.0.lock().unwrap().join("\n");
        assert!(
            !calls.contains("/bin/tar") && !calls.contains("tar -xf"),
            "{calls}"
        );
        assert!(calls.contains("start hornhoof-trading"), "{calls}");
        assert!(
            err.contains("Restore refused") && !err.contains("inconsistent"),
            "{err}"
        );
    }

    #[test]
    fn mail_settings_are_optional_and_passed_by_name_only() {
        assert_eq!(
            instance_environment("hornhoof-keel", |_| false),
            ["-e", "HORNHOOF_INSTANCE=keel"]
        );
        assert_eq!(
            instance_environment("hornhoof-my-ship", |_| true),
            [
                "-e",
                "HORNHOOF_INSTANCE=my-ship",
                "-e",
                "HORNHOOF_MAIL_KEY",
                "-e",
                "HORNHOOF_MAIL_FROM",
                "-e",
                "HORNHOOF_MAIL_CLOUDFLARE_ACCOUNT"
            ]
        );
    }

    type Run = (Vec<String>, Vec<(String, String)>);

    /// A former container with made-up mail settings; keeps what `docker run` is given.
    struct MailDocker(std::sync::Mutex<Vec<Run>>);

    impl Docker for MailDocker {
        fn run(&self, _args: &[&str]) -> std::io::Result<Output> {
            Ok(Output {
                status: ExitStatus::default(),
                stdout: b"HORNHOOF_MAIL_KEY=made=up\nHORNHOOF_MAIL_FROM=ship@example.com\n"
                    .to_vec(),
                stderr: Vec::new(),
            })
        }
        fn run_with_env(&self, args: &[&str], env: &[(String, String)]) -> std::io::Result<Output> {
            if args[0] == "run" {
                let args = args.iter().map(|a| a.to_string()).collect();
                self.0.lock().unwrap().push((args, env.to_vec()));
            }
            self.run(args)
        }
    }

    #[test]
    fn mail_of_the_former_container_is_kept_and_never_in_arguments() {
        let d = MailDocker(Default::default());
        let mail = former_mail(&d, "old", |_| false).unwrap();
        let flags: Vec<String> = mail
            .iter()
            .flat_map(|(name, _)| ["-e".to_owned(), name.clone()])
            .collect();
        let limits = Limits {
            cpu_pct: 50,
            ram_pct: 50,
            disk_gib: 20,
        };
        launch_candidate(&d, &limits, &flags, "sha256:img", Some(20123), None, &mail).unwrap();
        let runs = d.0.lock().unwrap();
        let (args, env) = &runs[0];
        assert!(args.windows(2).any(|w| w == ["-e", "HORNHOOF_MAIL_KEY"]));
        assert!(args.iter().all(|a| !a.contains("made=up")));
        assert!(env.contains(&("HORNHOOF_MAIL_KEY".to_owned(), "made=up".to_owned())));
    }

    #[test]
    fn mail_the_shell_gives_wins_over_the_former_container() {
        let d = MailDocker(Default::default());
        let mail = former_mail(&d, "old", |name| name == "HORNHOOF_MAIL_KEY").unwrap();
        assert_eq!(
            mail,
            [(
                "HORNHOOF_MAIL_FROM".to_owned(),
                "ship@example.com".to_owned()
            )]
        );
    }

    #[test]
    fn delete_confirmation_requires_exact_instance_name() {
        assert!(confirm_matches("hornhoof-keel", "keel", "keel"));
        assert!(confirm_matches("hornhoof-keel", "keel", "hornhoof-keel\n"));
        assert!(!confirm_matches("hornhoof-keel", "keel", "yes"));
        assert!(!confirm_matches("hornhoof-keel", "keel", ""));
        assert!(!confirm_matches("hornhoof-keel", "keel", "other"));
    }

    #[test]
    fn detects_rollback_containers_only() {
        assert!(is_rollback_container("hornhoof-keel-backup-1700000000-0"));
        assert!(!is_rollback_container("hornhoof-keel"));
        assert!(!is_rollback_container("hornhoof-backup"));
        assert!(!is_rollback_container("hornhoof-keel-backup-manual"));
    }

    #[test]
    fn port_conflict_error_matching_is_targeted() {
        for msg in [
            "Error response from daemon: driver failed programming external connectivity: Bind for 127.0.0.1:24000 failed: port is already allocated",
            "listen tcp 127.0.0.1:24000: bind: address already in use",
            "ports are not available: exposing port TCP 127.0.0.1:24000 -> 0.0.0.0:0",
            "failed to bind host port for 127.0.0.1:24000",
            "Bind for 127.0.0.1:24000 failed",
        ] {
            assert!(is_port_conflict_error(msg), "should match: {msg}");
        }
        for msg in [
            "Error response from daemon: No such image: sha256:deadbeef",
            "permission denied while trying to connect to the Docker daemon socket",
            "Cannot connect to the Docker daemon",
            "invalid reference format",
        ] {
            assert!(!is_port_conflict_error(msg), "should not match: {msg}");
        }
    }

    #[test]
    fn host_port_selection_is_deterministic_isolated_and_skips_reserved() {
        let base_alpha = host_port_base("hornhoof-alpha");
        let base_beta = host_port_base("hornhoof-beta");
        assert!((PORT_RANGE_START..PORT_RANGE_START + PORT_RANGE_LEN).contains(&base_alpha));
        assert!((PORT_RANGE_START..PORT_RANGE_START + PORT_RANGE_LEN).contains(&base_beta));
        assert_eq!(base_alpha, host_port_base("hornhoof-alpha"));
        assert_ne!(base_alpha, base_beta);

        let next = PORT_RANGE_START
            + ((u32::from(base_alpha - PORT_RANGE_START) + 1) % u32::from(PORT_RANGE_LEN)) as u16;
        let next2 = PORT_RANGE_START
            + ((u32::from(base_alpha - PORT_RANGE_START) + 2) % u32::from(PORT_RANGE_LEN)) as u16;
        let mut reserved = BTreeSet::new();
        reserved.insert(base_alpha);
        let picked = pick_host_port_with("hornhoof-alpha", &reserved, |p| p != next).unwrap();
        assert_eq!(picked, next2);

        let mut all_reserved = BTreeSet::new();
        for p in PORT_RANGE_START..PORT_RANGE_START + PORT_RANGE_LEN {
            all_reserved.insert(p);
        }
        assert!(pick_host_port_with("hornhoof-alpha", &all_reserved, |_| true).is_err());
    }

    #[test]
    fn port_change_notice_only_fires_when_port_changes() {
        assert_eq!(format_port_change_notice(Some(49153), Some(49153)), None);
        assert_eq!(format_port_change_notice(None, Some(25000)), None);
        assert_eq!(format_port_change_notice(Some(49153), None), None);
        let notice = format_port_change_notice(Some(49153), Some(49154)).unwrap();
        assert!(notice.contains("legacy dynamic"), "{notice}");
        assert!(notice.contains("49153"), "{notice}");
        assert!(notice.contains("http://127.0.0.1:49154/"), "{notice}");
    }
}
