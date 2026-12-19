mod backup;
mod bootstrap;
mod docker;
mod host_os;
mod integrity;
mod lifecycle;
mod storage_cmd;

use hornhoof_resources::{limits, wizard};

pub type Result<T> = std::result::Result<T, String>;

use docker::{Docker, RealDocker};
use limits::Limits;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "Usage: hornhoof-launcher [install [CPU% RAM% [DISK_GiB]] | list | start | open | login | stop | restart | resources [CPU% RAM% [DISK_GiB]] | storage | backup [DIR] | restore <DIR> | remove [--delete-data [--confirm <NAME>]] | status | doctor [--once] | install-command [macos|linux|windows] [--url <URL>] | verify-release <MANIFEST> <ARTIFACT>]";

/// The launcher lives at <kit>/bin/hornhoof-launcher.
fn kit_root() -> Result<PathBuf> {
    let exe = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(|e| format!("Cannot locate the launcher: {e}"))?;
    exe.parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| "Keep the launcher inside the bin folder of the kit.".to_string())
}

fn build_limits(cpu: &str, ram: &str, disk: &str) -> Result<Limits> {
    let cpu_pct = cpu
        .parse::<u8>()
        .map_err(|_| format!("Invalid CPU percentage: {cpu}"))?;
    let ram_pct = ram
        .parse::<u8>()
        .map_err(|_| format!("Invalid memory percentage: {ram}"))?;
    let disk_gib = disk
        .parse::<u32>()
        .map_err(|_| format!("Invalid disk quota: {disk}"))?;
    let limits = Limits {
        cpu_pct,
        ram_pct,
        disk_gib,
    };
    limits.validate()?;
    Ok(limits)
}

fn limits_from_args(d: &dyn Docker, rest: &[&str], default_disk_gib: u32) -> Result<Limits> {
    let default_disk = default_disk_gib.to_string();
    match rest {
        [] => wizard::choose(&docker::host(d)?),
        [cpu, ram] => build_limits(cpu, ram, &default_disk),
        [cpu, ram, disk] => build_limits(cpu, ram, disk),
        _ => Err(USAGE.to_string()),
    }
}

/// Serialize local operations per instance, including updates and owner sign-in.
/// Closing the file or exiting the process releases the lock.
fn lock() -> Result<std::fs::File> {
    let dir = host_os::app_data_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let path = dir.join(format!("launcher-{}.lock", docker::instance()));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            Err("Another launcher operation is in progress.".to_string())
        }
        Err(std::fs::TryLockError::Error(e)) => Err(format!("Cannot lock {}: {e}", path.display())),
    }
}

fn open_locked(d: &dyn Docker) -> Result<()> {
    let _lock = lock()?;
    lifecycle::open(d)
}

fn start_locked(d: &dyn Docker) -> Result<()> {
    let _lock = lock()?;
    lifecycle::start(d).map(|_| ())
}

fn stop_locked(d: &dyn Docker) -> Result<()> {
    let _lock = lock()?;
    lifecycle::stop(d)
}

fn restart_locked(d: &dyn Docker) -> Result<()> {
    let _lock = lock()?;
    lifecycle::restart(d).map(|_| ())
}

fn deploy(d: &dyn Docker, root: &Path, limits: &Limits) -> Result<()> {
    let _lock = lock()?;
    lifecycle::install(d, root, limits)?;
    lifecycle::open(d)
}

fn resources_locked(d: &dyn Docker, root: &Path, limits: &Limits) -> Result<()> {
    let _lock = lock()?;
    lifecycle::update_resources(d, root, limits)
}

fn backup_locked(d: &dyn Docker, root: &Path, dest: Option<&Path>) -> Result<()> {
    let _lock = lock()?;
    lifecycle::backup_instance(d, root, dest).map(|_| ())
}

fn restore_locked(d: &dyn Docker, root: &Path, dir: &Path) -> Result<()> {
    let _lock = lock()?;
    lifecycle::restore_instance(d, root, dir)
}

fn remove_locked(d: &dyn Docker, delete_data: bool, confirm: Option<&str>) -> Result<()> {
    let _lock = lock()?;
    lifecycle::remove(d, delete_data, confirm)
}

fn installed_disk_gib(d: &dyn Docker) -> Option<u32> {
    let quota = storage_cmd::container_quota_bytes(d, docker::instance())?;
    u32::try_from(quota >> 30).ok().filter(|&g| g >= 1)
}

/// Read the current resource limits without returning other environment values.
fn installed_limits(d: &dyn Docker) -> Option<Limits> {
    const FMT: &str = "{{.HostConfig.NanoCpus}}\n{{.HostConfig.Memory}}";
    let host = docker::host(d).ok()?;
    let out = docker::exec(
        d,
        &["container", "inspect", "--format", FMT, docker::instance()],
    )
    .ok()?;
    let mut lines = out.lines().map(str::trim);
    let nano: u128 = lines.next()?.parse().ok()?;
    let mem: u128 = lines.next()?.parse().ok()?;
    let disk_gib = installed_disk_gib(d)?;
    let cpus = host.cpus as u128;
    let host_mem = host.memory as u128;
    if nano == 0 || mem == 0 || cpus == 0 || host_mem == 0 {
        return None;
    }
    let limits = Limits {
        cpu_pct: u8::try_from((nano * 100 + cpus * 500_000_000) / (cpus * 1_000_000_000)).ok()?,
        ram_pct: u8::try_from((mem * 100 + host_mem / 2) / host_mem).ok()?,
        disk_gib,
    };
    limits.validate().ok()?;
    Some(limits)
}

fn show_status(d: &dyn Docker) -> Result<()> {
    println!("{}", lifecycle::status(d)?);
    Ok(())
}

fn show_storage(d: &dyn Docker, root: &Path) -> Result<()> {
    let report = storage_cmd::inspect_instance(d, root)?;
    println!("{}", storage_cmd::format_report(&report));
    Ok(())
}

fn show_list(d: &dyn Docker) -> Result<()> {
    println!("{}", lifecycle::list(d)?);
    Ok(())
}

fn interactive(d: &dyn Docker, root: &Path) -> Result<()> {
    if !docker::owned(d, "container", docker::instance())? {
        let limits = wizard::choose(&docker::host(d)?)?;
        return deploy(d, root, &limits);
    }
    let installed = docker::exec(
        d,
        &[
            "container",
            "inspect",
            "--format",
            "{{.Image}}",
            docker::instance(),
        ],
    )?;
    let expected = integrity::verify(root)?;
    let outdated = installed.trim() != expected.trim();
    println!("Hornhoof is installed.");
    if outdated {
        println!("  1 / Enter  Update and open with current limits and data");
    } else {
        println!("  1 / Enter  Open Hornhoof");
    }
    println!("  2          Stop Hornhoof");
    println!("  3          Change limits and update, keeping all data");
    println!("  4          Show status");
    println!("  5          Restart Hornhoof");
    println!("  6          Back up data");
    println!("  7          List installations");
    println!("  8          Remove container (keeps data)");
    print!("Your choice: ");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut line = String::new();
    let n = io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| format!("Cannot read input: {e}"))?;
    if n == 0 {
        println!();
        println!("Input closed. No changes made.");
        return Ok(());
    }
    match line.trim() {
        "" | "1" if outdated => {
            let limits = match installed_limits(d) {
                Some(l) => l,
                None => {
                    println!("Cannot read the current limits. Choose them again.");
                    wizard::choose(&docker::host(d)?)?
                }
            };
            deploy(d, root, &limits)
        }
        "" | "1" => open_locked(d),
        "2" => stop_locked(d),
        "3" => {
            let limits = wizard::choose(&docker::host(d)?)?;
            deploy(d, root, &limits)
        }
        "4" => show_status(d),
        "5" => restart_locked(d),
        "6" => backup_locked(d, root, None),
        "7" => show_list(d),
        "8" => remove_locked(d, false, None),
        other => Err(format!("Unknown menu option: {other}")),
    }
}

fn validate_docker_context_name(ctx: &str) -> Result<()> {
    if ctx.is_empty()
        || ctx.starts_with('-')
        || !ctx
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err("Invalid DOCKER_CONTEXT name.".into());
    }
    Ok(())
}

pub(crate) fn read_active_docker_host_with<F>(d: &dyn Docker, env: F) -> Result<String>
where
    F: Fn(&str) -> Option<std::ffi::OsString>,
{
    const FMT: &str = "{{.Endpoints.docker.Host}}";
    // Match Docker CLI precedence: non-empty DOCKER_HOST always overrides DOCKER_CONTEXT.
    if let Some(raw_host) = env("DOCKER_HOST") {
        let host = raw_host
            .to_str()
            .ok_or_else(|| "DOCKER_HOST contains invalid UTF-8.".to_string())?;
        if !host.trim().is_empty() {
            return Ok(host.to_string());
        }
    }
    if let Some(raw_ctx) = env("DOCKER_CONTEXT") {
        let ctx = raw_ctx
            .to_str()
            .ok_or_else(|| "DOCKER_CONTEXT contains invalid UTF-8.".to_string())?;
        if !ctx.is_empty() {
            validate_docker_context_name(ctx)?;
            return docker::exec(d, &["context", "inspect", ctx, "--format", FMT]);
        }
    }
    docker::exec(d, &["context", "inspect", "--format", FMT])
}

pub(crate) fn read_active_docker_host(d: &dyn Docker) -> Result<String> {
    read_active_docker_host_with(d, |k| std::env::var_os(k))
}

/// Only allow a local Docker transport (Unix socket on macOS/Linux; local named pipe or WSL2 socket on Windows).
fn ensure_local_endpoint(d: &dyn Docker) -> Result<()> {
    let host = read_active_docker_host(d)?;
    host_os::validate_local_docker_endpoint(host_os::HostOs::current(), &host)
}

fn try_bootstrap_command(args: &[&str]) -> Result<bool> {
    match args {
        ["doctor"] => bootstrap::run_doctor(false)?,
        ["doctor", "--once"] => bootstrap::run_doctor(true)?,
        ["install-command"] => {
            println!(
                "{}",
                bootstrap::install_commands(host_os::HostOs::current(), None)?
            );
        }
        ["install-command", os] => {
            println!(
                "{}",
                bootstrap::install_commands(bootstrap::parse_os_arg(os)?, None)?
            );
        }
        ["install-command", "--url", url] => {
            println!(
                "{}",
                bootstrap::install_commands(host_os::HostOs::current(), Some(url))?
            );
        }
        ["install-command", os, "--url", url] => {
            println!(
                "{}",
                bootstrap::install_commands(bootstrap::parse_os_arg(os)?, Some(url))?
            );
        }
        ["verify-release", manifest, artifact] => {
            let verified = bootstrap::verify_release_for(
                Path::new(manifest),
                Path::new(artifact),
                host_os::HostOs::current(),
                host_os::ContainerArch::current(),
            )?;
            println!(
                "Verified {} ({}/{}) SHA-256 {}.",
                verified.artifact, verified.platform, verified.arch, verified.sha256
            );
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn run(args: &[String]) -> Result<()> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if try_bootstrap_command(&args)? {
        return Ok(());
    }

    docker::select_instance()?;
    let root = kit_root()?;
    let real = RealDocker::find()?;
    let d: &dyn Docker = &real;
    ensure_local_endpoint(d)?;
    match args.as_slice() {
        [] => interactive(d, &root),
        ["install", rest @ ..] => {
            let limits = limits_from_args(d, rest, 20)?;
            deploy(d, &root, &limits)
        }
        ["list"] => show_list(d),
        ["start"] => start_locked(d),
        ["open"] => open_locked(d),
        ["login"] => {
            let _lock = lock()?;
            lifecycle::login(d)
        }
        ["stop"] => stop_locked(d),
        ["restart"] => restart_locked(d),
        ["resources", rest @ ..] => {
            let default_disk = installed_disk_gib(d).unwrap_or(20);
            let limits = limits_from_args(d, rest, default_disk)?;
            resources_locked(d, &root, &limits)
        }
        ["storage"] => show_storage(d, &root),
        ["backup"] => backup_locked(d, &root, None),
        ["backup", dir] => backup_locked(d, &root, Some(Path::new(dir))),
        ["restore", dir] => restore_locked(d, &root, Path::new(dir)),
        ["remove"] => remove_locked(d, false, None),
        ["remove", "--delete-data"] => remove_locked(d, true, None),
        ["remove", "--delete-data", "--confirm", token] => remove_locked(d, true, Some(token)),
        ["status"] => show_status(d),
        _ => Err(USAGE.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};
    use std::sync::Mutex;

    struct RecordingDocker {
        reply: &'static str,
        calls: Mutex<Vec<Vec<String>>>,
    }

    impl RecordingDocker {
        fn new(reply: &'static str) -> Self {
            Self {
                reply,
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<Vec<String>> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Docker for RecordingDocker {
        fn run(&self, args: &[&str]) -> std::io::Result<Output> {
            self.calls
                .lock()
                .unwrap()
                .push(args.iter().map(|s| s.to_string()).collect());
            Ok(Output {
                status: ExitStatus::from_raw(0),
                stdout: self.reply.as_bytes().to_vec(),
                stderr: Vec::new(),
            })
        }
    }

    fn env_from<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(v))
        }
    }

    #[test]
    fn docker_host_takes_precedence_over_docker_context() {
        let d = RecordingDocker::new("unix:///var/run/docker.sock\n");
        let host = read_active_docker_host_with(
            &d,
            env_from(&[
                ("DOCKER_HOST", "tcp://evil.invalid:2375"),
                ("DOCKER_CONTEXT", "default"),
            ]),
        )
        .unwrap();
        assert_eq!(host, "tcp://evil.invalid:2375");
        assert!(
            d.calls().is_empty(),
            "must not inspect context when DOCKER_HOST is set"
        );
        assert!(host_os::validate_local_docker_endpoint(host_os::HostOs::MacOs, &host).is_err());
    }

    #[test]
    fn docker_context_valid_name_inspects_named_context_when_host_empty() {
        let d = RecordingDocker::new("unix:///Users/test/.colima/default/docker.sock\n");
        let host = read_active_docker_host_with(
            &d,
            env_from(&[("DOCKER_HOST", "   "), ("DOCKER_CONTEXT", "colima")]),
        )
        .unwrap();
        assert_eq!(host, "unix:///Users/test/.colima/default/docker.sock");
        assert_eq!(
            d.calls(),
            vec![vec![
                "context",
                "inspect",
                "colima",
                "--format",
                "{{.Endpoints.docker.Host}}",
            ]]
        );
    }

    #[test]
    fn docker_context_rejects_flags_and_unsafe_characters_without_calling_docker() {
        for bad in [
            "-H",
            "--help",
            "-",
            "colima prod",
            "colima\n",
            "a;id",
            "a/b",
            " colima",
            "colima ",
        ] {
            let d = RecordingDocker::new("unix:///var/run/docker.sock\n");
            let err =
                read_active_docker_host_with(&d, env_from(&[("DOCKER_CONTEXT", bad)])).unwrap_err();
            assert!(err.contains("Invalid DOCKER_CONTEXT"), "bad={bad:?}: {err}");
            assert!(
                d.calls().is_empty(),
                "docker called for bad context {bad:?}"
            );
        }
    }

    #[test]
    fn docker_env_rejects_non_utf8_values() {
        use std::os::unix::ffi::OsStrExt;
        let d = RecordingDocker::new("unix:///var/run/docker.sock\n");
        let bad = OsString::from(std::ffi::OsStr::from_bytes(b"colima\xff"));
        assert!(
            read_active_docker_host_with(&d, |k| (k == "DOCKER_HOST").then(|| bad.clone()))
                .is_err()
        );
        assert!(
            read_active_docker_host_with(&d, |k| (k == "DOCKER_CONTEXT").then(|| bad.clone()))
                .is_err()
        );
        assert!(d.calls().is_empty());
    }

    #[test]
    fn falls_back_to_default_context_when_both_unset_or_empty() {
        let d = RecordingDocker::new("unix:///var/run/docker.sock\n");
        let host = read_active_docker_host_with(
            &d,
            env_from(&[("DOCKER_HOST", ""), ("DOCKER_CONTEXT", "")]),
        )
        .unwrap();
        assert_eq!(host, "unix:///var/run/docker.sock");
        assert_eq!(
            d.calls(),
            vec![vec![
                "context",
                "inspect",
                "--format",
                "{{.Endpoints.docker.Host}}",
            ]]
        );
    }
}
