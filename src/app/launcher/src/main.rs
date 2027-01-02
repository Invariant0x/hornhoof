mod access;
mod access_serve;
mod backup;
mod bootstrap;
mod docker;
mod door;
mod host_os;
mod integrity;
mod join;
mod lifecycle;
#[cfg(unix)]
mod phones_adb;
mod schedule;
mod storage_cmd;
mod tidy;

use hornhoof_resources::{limits, wizard};

pub type Result<T> = std::result::Result<T, String>;

use docker::{Docker, RealDocker};
use limits::Limits;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "Usage: hornhoof-launcher [install [CPU% RAM% [DISK_GiB]] | list | start | open | login | stop | restart | resources [CPU% RAM% [DISK_GiB]] | storage | backup [DIR] | restore <DIR> | join <origin> <server> <code> [<fingerprint>] <cpu%> <ram%> | remove [--delete-data [--confirm <NAME>]] | status | access allow|off | doctor [--once] | install-command [macos|linux|windows] [--url <URL>]]";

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

/// What an update runs with when no numbers are given: a ship that is here keeps what it has and nothing is
/// asked. A new one, or one that cannot tell, is asked.
fn kept_or_chosen(d: &dyn Docker) -> Result<Limits> {
    if docker::owned(d, "container", docker::instance())? {
        lifecycle::refuse_newer(d)?;
        if let Some(limits) = installed_limits(d) {
            return Ok(limits);
        }
        println!("Cannot read the current limits. Choose them again.");
    }
    wizard::choose(&docker::host(d)?)
}

/// `install [CPU% RAM% [DISK_GiB]]`: a data size that is not given is the one the ship has.
fn install_limits(d: &dyn Docker, rest: &[&str]) -> Result<Limits> {
    if rest.is_empty() {
        return kept_or_chosen(d);
    }
    limits_from_args(d, rest, installed_disk_gib(d).unwrap_or(20))
}

/// Serialize local operations per instance, including updates and owner sign-in.
/// Closing the file or exiting the process releases the lock.
fn lock() -> Result<std::fs::File> {
    let dir = host_os::app_data_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let path = host_os::lock_file(&dir, docker::instance());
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

/// An update cut off after the rename left the container under another name: it is taken back before the size and
/// the yes to full access are read from what stands.
fn take_back(d: &dyn Docker) -> Result<()> {
    if docker::owned(d, "container", docker::instance())? {
        return Ok(());
    }
    let _lock = lock()?;
    lifecycle::take_back_cut_off(d)
}

/// Looks at what the owner decided about the door of machines and, when it differs from the container and is
/// allowed, makes the container again once. It never changes how the command ends: what it cannot do is one line
/// on the error output.
fn sync_door(d: &dyn Docker, root: &Path) {
    let declined = door::sync(d, docker::instance(), &door::bind_probe, &mut |want| {
        let limits = installed_limits(d).ok_or("Cannot read the current limits.")?;
        lifecycle::install_door(d, root, &limits, &want)
    });
    if let Some(why) = declined {
        eprintln!("Warning: {why}");
    }
}

/// A stopped ship whose port another program took does not start: it is made again, on a free one. Only from the
/// kit it was made from: another one would update it unasked.
fn off_a_taken_port(d: &dyn Docker, root: &Path, why: String) -> Result<()> {
    if !lifecycle::is_port_conflict_error(&why)
        || !matches!(
            lifecycle::standing(d, root)?,
            lifecycle::Standing::SameImage
        )
    {
        return Err(why);
    }
    let limits = installed_limits(d).ok_or(why)?;
    lifecycle::install(d, root, &limits)
}

fn open_locked(d: &dyn Docker, root: &Path) -> Result<()> {
    let _lock = lock()?;
    let open = || lifecycle::open(d, &mut || sync_door(d, root));
    open().or_else(|why| off_a_taken_port(d, root, why).and_then(|()| open()))
}

fn start_locked(d: &dyn Docker, root: &Path) -> Result<()> {
    let _lock = lock()?;
    lifecycle::start(d)
        .map(drop)
        .or_else(|why| off_a_taken_port(d, root, why))?;
    sync_door(d, root);
    Ok(())
}

fn stop_locked(d: &dyn Docker) -> Result<()> {
    let _lock = lock()?;
    lifecycle::stop(d)
}

fn restart_locked(d: &dyn Docker, root: &Path) -> Result<()> {
    let _lock = lock()?;
    lifecycle::restart(d).or_else(|why| off_a_taken_port(d, root, why))?;
    sync_door(d, root);
    Ok(())
}

fn deploy(d: &dyn Docker, root: &Path, limits: &Limits) -> Result<()> {
    let _lock = lock()?;
    // Before anything of the installation is taken off or armed anew from this kit.
    lifecycle::refuse_newer(d)?;
    // A clearing that had begun takes nothing of an installation made by hand: it is taken off first.
    let data = host_os::app_data_dir()?;
    let had = tidy::disarm(&data);
    let installed = lifecycle::install(d, root, limits);
    if tidy::wanted(d, had) {
        tidy::arm(&data);
    }
    installed?;
    keep_one_kit(root);
    access::arm(&data);
    #[cfg(unix)]
    phones_adb::after_install(docker::instance());
    lifecycle::open(d, &mut || sync_door(d, root))
}

fn keep_one_kit(root: &Path) {
    if let Ok(data) = host_os::app_data_dir() {
        storage_cmd::drop_other_kits(&data.join("kits"), root);
    }
}

fn resources_locked(d: &dyn Docker, root: &Path, limits: &Limits) -> Result<()> {
    let _lock = lock()?;
    lifecycle::update_resources(d, root, limits)?;
    sync_door(d, root);
    Ok(())
}

/// Joins a server: the installation is made with the share of the line (or made again when its share is another),
/// then it is given the data of the line, then it is opened.
fn join_locked(d: &dyn Docker, root: &Path, words: &[&str]) -> Result<()> {
    let request = join::parse(words)?;
    let _lock = lock()?;
    let container = docker::instance();
    // The same line run again renews the launcher; a join that is new starts full access afresh.
    let was_joined = tidy::node_says(d, "joined");
    let mut made = false;
    let joined = join::run(d, container, &request, &mut || {
        lifecycle::take_back_cut_off(d)?;
        if !docker::owned(d, "container", container)? {
            lifecycle::install(d, root, &request.limits(20))?;
            made = true;
            return Ok(());
        }
        // A newer kit carries another image: its line replaces the node as a changed share does.
        // The line of an older kit changes nothing: its server would run on newer data.
        match lifecycle::standing(d, root)? {
            lifecycle::Standing::Newer(version) => {
                println!("{}", lifecycle::stays(&version));
            }
            standing => {
                if matches!(standing, lifecycle::Standing::Other)
                    || request.differs_from(installed_limits(d).as_ref())
                {
                    let disk = installed_disk_gib(d).unwrap_or(20);
                    lifecycle::update_resources(d, root, &request.limits(disk))?;
                }
            }
        }
        lifecycle::start(d)
            .map(drop)
            .or_else(|why| off_a_taken_port(d, root, why))?;
        made = true;
        Ok(())
    });
    if !made {
        return joined;
    }
    // A server that did not answer is asked again by the node itself, so the computer is ready for a join that
    // comes through later.
    // Not where a newer version stays: the older kit that was run is no one's to keep.
    if let Ok(lifecycle::Standing::SameImage) = lifecycle::standing(d, root) {
        keep_one_kit(root);
    }
    let data = host_os::app_data_dir()?;
    tidy::arm(&data);
    if !was_joined {
        access::forget(&data);
    }
    let armed = access::arm(&data);
    // A colleague's computer is set up this way, and its phones are the ones they bring.
    #[cfg(unix)]
    phones_adb::after_install(container);
    joined?;
    if armed {
        println!(
            "Full access can be turned on on this computer's card: the crew then works here as you."
        );
    }
    lifecycle::open(d, &mut || sync_door(d, root))
}

fn backup_locked(d: &dyn Docker, root: &Path, dest: Option<&Path>) -> Result<()> {
    let _lock = lock()?;
    lifecycle::backup_instance(d, root, dest).map(|_| ())
}

fn restore_locked(d: &dyn Docker, root: &Path, dir: &Path) -> Result<()> {
    let _lock = lock()?;
    lifecycle::restore_instance(d, root, dir)
}

fn remove_locked(
    d: &dyn Docker,
    root: &Path,
    delete_data: bool,
    confirm: Option<&str>,
) -> Result<()> {
    let _lock = lock()?;
    lifecycle::remove(d, delete_data, confirm)?;
    let data = host_os::app_data_dir()?;
    tidy::disarm(&data);
    access::forget(&data);
    // The last installation takes the image with it.
    if !lifecycle::any_installed(d)? {
        lifecycle::forget_kit(root);
    }
    #[cfg(unix)]
    phones_adb::after_remove(docker::instance());
    // The launcher runs from this folder: Unix lets it go, Windows does not, so there its installer removes it.
    #[cfg(unix)]
    if !lifecycle::any_installed(d)? {
        let kits = host_os::app_data_dir()?.join("kits");
        let kits = kits.canonicalize().unwrap_or(kits);
        storage_cmd::drop_kits(&kits, root.parent());
        let own = root.parent().filter(|kit| kit.starts_with(&kits));
        if own.is_some_and(|kit| std::fs::remove_dir_all(kit).is_ok()) {
            println!("Removed the downloaded kit.");
        }
        // Only when nothing is in it.
        let _ = std::fs::remove_dir(&kits);
    }
    Ok(())
}

fn installed_disk_gib(d: &dyn Docker) -> Option<u32> {
    let quota = storage_cmd::container_quota_bytes(d, docker::instance())?;
    u32::try_from(quota >> 30).ok().filter(|&g| g >= 1)
}

/// The share of this computer that the owner chose for the installation, as the container was told it when it was
/// made; no other variable of its environment is read. It is not the container's limits and is not worked back
/// from them: those are counted from what Docker had at that time.
fn installed_limits(d: &dyn Docker) -> Option<Limits> {
    let percent = |name: &str| -> Option<u8> {
        storage_cmd::container_variable(d, docker::instance(), name)?
            .parse::<u8>()
            .ok()
    };
    let limits = Limits {
        cpu_pct: percent("HORNHOOF_CPU_PERCENT")?,
        ram_pct: percent("HORNHOOF_RAM_PERCENT")?,
        disk_gib: installed_disk_gib(d)?,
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
    let installed = docker::container_image(d, docker::instance())?;
    // An older kit has nothing to update a newer ship with.
    let newer = lifecycle::newer(d)?;
    let outdated = newer.is_none() && !integrity::verify(root)?.iter().any(|id| id == &installed);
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
        "" | "1" if outdated => deploy(d, root, &kept_or_chosen(d)?),
        "" | "1" => open_locked(d, root),
        "2" => stop_locked(d),
        "3" => {
            if let Some(version) = newer {
                return Err(lifecycle::stays(&version));
            }
            let limits = wizard::choose(&docker::host(d)?)?;
            deploy(d, root, &limits)
        }
        "4" => show_status(d),
        "5" => restart_locked(d, root),
        "6" => backup_locked(d, root, None),
        "7" => show_list(d),
        "8" => remove_locked(d, root, false, None),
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
        _ => return Ok(false),
    }
    Ok(true)
}

fn run(args: &[String]) -> Result<()> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if try_bootstrap_command(&args)? {
        return Ok(());
    }

    // The scheduled run names its instance, and runs from a copy of its own, not from a kit.
    if let ["tidy", instance] = args.as_slice() {
        docker::select_full(instance)?;
        let real = RealDocker::find()?;
        ensure_local_endpoint(&real)?;
        let _lock = lock()?;
        let phones = || {
            #[cfg(unix)]
            phones_adb::after_remove(docker::instance());
        };
        return tidy::run(&real, &host_os::app_data_dir()?, &phones, &|label| {
            schedule::never(label)
        });
    }
    if let ["access", words @ ..] = args.as_slice() {
        return access::command(words);
    }
    docker::select_instance()?;
    let root = kit_root()?;
    let real = RealDocker::find()?;
    let d: &dyn Docker = &real;
    ensure_local_endpoint(d)?;
    let _kit = storage_cmd::hold_kit(&root);
    if matches!(
        args.as_slice(),
        [] | ["install" | "restart" | "resources", ..]
    ) {
        take_back(d)?;
    }
    match args.as_slice() {
        [] => interactive(d, &root),
        ["install", rest @ ..] => deploy(d, &root, &install_limits(d, rest)?),
        ["list"] => show_list(d),
        ["start"] => start_locked(d, &root),
        ["open"] => open_locked(d, &root),
        ["login"] => {
            let _lock = lock()?;
            lifecycle::login(d)
        }
        ["stop"] => stop_locked(d),
        ["restart"] => restart_locked(d, &root),
        ["join", rest @ ..] => join_locked(d, &root, rest),
        ["resources", rest @ ..] => {
            if !docker::owned(d, "container", docker::instance())? {
                return Err("Hornhoof is not installed. Run install first.".into());
            }
            lifecycle::refuse_newer(d)?;
            let default_disk = installed_disk_gib(d).unwrap_or(20);
            let limits = limits_from_args(d, rest, default_disk)?;
            resources_locked(d, &root, &limits)
        }
        ["storage"] => show_storage(d, &root),
        ["backup"] => backup_locked(d, &root, None),
        ["backup", dir] => backup_locked(d, &root, Some(Path::new(dir))),
        ["restore", dir] => restore_locked(d, &root, Path::new(dir)),
        ["remove"] => remove_locked(d, &root, false, None),
        ["remove", "--delete-data"] => remove_locked(d, &root, true, None),
        ["remove", "--delete-data", "--confirm", token] => {
            remove_locked(d, &root, true, Some(token))
        }
        ["status"] => show_status(d),
        _ => Err(USAGE.to_string()),
    }
}

/// Fails when this test binary was built from another tree than the one under check (`app_core::tree`).
#[cfg(test)]
#[test]
fn built_from_the_tree_under_check() {
    app_core::tree::assert_built_in_checked_tree(env!("CARGO_MANIFEST_DIR"));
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
#[path = "installed_limits_tests.rs"]
mod installed_limits_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};
    use std::sync::Mutex;

    #[test]
    fn usage_names_join_and_has_no_command_to_open_a_door() {
        assert!(
            USAGE.contains("join <origin> <server> <code> [<fingerprint>] <cpu%> <ram%>"),
            "{USAGE}"
        );
        assert!(!USAGE.contains("door"), "{USAGE}");
    }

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
