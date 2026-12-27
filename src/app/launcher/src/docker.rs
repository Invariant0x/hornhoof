use crate::host_os::{self, ContainerArch, HostOs};
pub use hornhoof_resources::HostInfo;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const DEFAULT: &str = "hornhoof-trading";
#[cfg(test)]
const CONTAINER: &str = DEFAULT;
#[cfg(test)]
const VOLUME: &str = "hornhoof-trading-data";

static INSTANCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
pub fn select_instance() -> crate::Result<()> {
    if let Some(value) = std::env::var_os("HORNHOOF_INSTANCE") {
        let name = value.to_str().ok_or("Invalid instance name.")?;
        if !name.is_empty() {
            select(name)?;
        }
    }
    Ok(())
}
fn select(name: &str) -> crate::Result<()> {
    if name.len() > 32
        || !name.starts_with(|c: char| c.is_ascii_lowercase())
        || name.ends_with('-')
        || name.contains("--")
        || !name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    {
        return Err("Use 1-32 lowercase letters, digits and single hyphens. Start with a letter and end with a letter or digit.".into());
    }
    INSTANCE
        .set(format!("hornhoof-{name}"))
        .map_err(|_| "An instance is already selected.".to_string())
}
/// The instance a scheduled run is about, by its full name (the scheduler of Windows gives no environment).
pub fn select_full(name: &str) -> crate::Result<()> {
    if name == DEFAULT {
        return Ok(());
    }
    let short = name
        .strip_prefix("hornhoof-")
        .ok_or("Invalid instance name.")?;
    select(short)
}
pub fn instance() -> &'static str {
    INSTANCE.get().map_or(DEFAULT, String::as_str)
}
pub fn instance_short() -> &'static str {
    let full = instance();
    full.strip_prefix("hornhoof-").unwrap_or(full)
}
pub const LABEL_KEY: &str = "app.hornhoof.kit";
pub const LABEL_VALUE: &str = "hornhoof-trading";
pub const LABEL: &str = "app.hornhoof.kit=hornhoof-trading";
pub const CONTAINER_PORT: &str = "8080/tcp";

/// How every service container of the launcher's own begins: it goes when it ends, reaches nothing, and one that a
/// crash leaves behind is known as ours.
pub const SERVICE_RUN: [&str; 13] = [
    "run",
    "--pull",
    "never",
    "--rm",
    "--network",
    "none",
    "--read-only",
    "--cap-drop",
    "ALL",
    "--security-opt",
    "no-new-privileges",
    "--label",
    LABEL,
];

const APP_BIN: &str = "/Applications/Docker.app/Contents/Resources/bin";
const STDERR_LINES: usize = 12;

pub trait Docker {
    fn run(&self, args: &[&str]) -> std::io::Result<Output>;

    /// `run`, with more in the environment of the docker process: a value that the arguments only name.
    fn run_with_env(&self, args: &[&str], _env: &[(String, String)]) -> std::io::Result<Output> {
        self.run(args)
    }

    fn run_to_file(&self, args: &[&str], mut out: std::fs::File) -> std::io::Result<Output> {
        use std::io::Write;
        let mut res = self.run(args)?;
        if res.status.success() {
            out.write_all(&res.stdout)?;
            res.stdout.clear();
        }
        Ok(res)
    }

    fn run_from_file(&self, args: &[&str], _input: std::fs::File) -> std::io::Result<Output> {
        self.run(args)
    }

    /// Runs docker with `input` as its standard input: what is not to be seen in the arguments, in the
    /// environment of the container, or in the list of processes. A docker that cannot do it says so.
    fn run_with_input(&self, _args: &[&str], _input: &[u8]) -> std::io::Result<Output> {
        Err(std::io::Error::other("no input for docker"))
    }
}

#[derive(Clone, Debug)]
pub struct RealDocker {
    pub path: PathBuf,
}

impl RealDocker {
    pub fn find() -> crate::Result<RealDocker> {
        let os = HostOs::current();
        let path_var = std::env::var_os("PATH");
        for c in host_os::docker_candidates_for(os, path_var.as_ref(), |k| std::env::var_os(k)) {
            if is_executable(&c) {
                return Ok(RealDocker { path: c });
            }
        }
        Err(host_os::docker_missing_message(os).into())
    }

    fn search_path(&self) -> OsString {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(parent) = self.path.parent() {
            dirs.push(parent.to_path_buf());
        }
        if HostOs::current() == HostOs::MacOs {
            dirs.push(PathBuf::from(APP_BIN));
        }
        if let Some(p) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&p));
        }
        if HostOs::current() != HostOs::Windows {
            dirs.push(PathBuf::from("/usr/local/bin"));
            if HostOs::current() == HostOs::MacOs {
                dirs.push(PathBuf::from("/opt/homebrew/bin"));
            }
            dirs.push(PathBuf::from("/usr/bin"));
            dirs.push(PathBuf::from("/bin"));
        }
        std::env::join_paths(dirs).unwrap_or_else(|_| OsString::from("/usr/bin:/bin"))
    }
    pub(crate) fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(&self.path);
        cmd.args(args)
            .env("PATH", self.search_path())
            .env_remove("DOCKER_TLS_VERIFY")
            .env_remove("DOCKER_CERT_PATH");
        cmd
    }
}

impl Docker for RealDocker {
    fn run(&self, args: &[&str]) -> std::io::Result<Output> {
        self.run_with_env(args, &[])
    }

    fn run_with_env(&self, args: &[&str], env: &[(String, String)]) -> std::io::Result<Output> {
        self.command(args)
            .envs(env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
    }

    fn run_to_file(&self, args: &[&str], out: std::fs::File) -> std::io::Result<Output> {
        self.command(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::piped())
            .output()
    }

    fn run_from_file(&self, args: &[&str], input: std::fs::File) -> std::io::Result<Output> {
        self.command(args)
            .stdin(Stdio::from(input))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
    }

    fn run_with_input(&self, args: &[&str], input: &[u8]) -> std::io::Result<Output> {
        use std::io::Write;
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            // A command that ends before it has read it all says why in its output.
            let _ = stdin.write_all(input);
        }
        child.wait_with_output()
    }
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    p.is_file()
}

/// What Docker said when it failed: its last lines, each whole, so the cause is not cut off.
fn short_stderr(out: &Output) -> String {
    let text = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let said = lines[lines.len().saturating_sub(STDERR_LINES)..].join("\n");
    if said.is_empty() {
        "No details available.".into()
    } else {
        said
    }
}

fn cmd_name(args: &[&str]) -> String {
    args.iter()
        .take(2)
        .filter(|a| !a.starts_with('-'))
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
}

fn call(d: &dyn Docker, args: &[&str], env: &[(String, String)]) -> crate::Result<Output> {
    d.run_with_env(args, env)
        .map_err(|e| format!("Cannot run Docker: {e}"))
}

pub fn exec(d: &dyn Docker, args: &[&str]) -> crate::Result<String> {
    exec_with_env(d, args, &[])
}

pub fn exec_with_env(
    d: &dyn Docker,
    args: &[&str],
    env: &[(String, String)],
) -> crate::Result<String> {
    let out = call(d, args, env)?;
    if !out.status.success() {
        return Err(format!(
            "Docker command '{}' failed: {}",
            cmd_name(args),
            short_stderr(&out)
        ));
    }
    String::from_utf8(out.stdout)
        .map(|s| s.trim().to_string())
        .map_err(|_| "Docker returned invalid UTF-8.".to_string())
}

pub fn exec_to_file(d: &dyn Docker, args: &[&str], out_file: std::fs::File) -> crate::Result<()> {
    let out = d
        .run_to_file(args, out_file)
        .map_err(|e| format!("Cannot run Docker: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Docker command '{}' failed: {}",
            cmd_name(args),
            short_stderr(&out)
        ));
    }
    Ok(())
}

pub fn exec_from_file(
    d: &dyn Docker,
    args: &[&str],
    in_file: std::fs::File,
) -> crate::Result<String> {
    let out = d
        .run_from_file(args, in_file)
        .map_err(|e| format!("Cannot run Docker: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Docker command '{}' failed: {}",
            cmd_name(args),
            short_stderr(&out)
        ));
    }
    String::from_utf8(out.stdout)
        .map(|s| s.trim().to_string())
        .map_err(|_| "Docker returned invalid UTF-8.".to_string())
}

pub fn parse_host_for_arch(s: &str, expected: ContainerArch) -> crate::Result<HostInfo> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 4 {
        return Err("Cannot read Docker resources. Check that Docker Desktop is running.".into());
    }
    let cpus: u32 = parts[0]
        .parse()
        .map_err(|_| "Docker returned an invalid CPU count.".to_string())?;
    let memory: u64 = parts[1]
        .parse()
        .map_err(|_| "Docker returned an invalid memory size.".to_string())?;
    if parts[2] != "linux" {
        return Err("Switch Docker Desktop to Linux containers.".into());
    }
    let actual = ContainerArch::parse(parts[3]);
    if actual != Some(expected) {
        return Err(format!(
            "Docker requires Linux/{} containers. Found {}.",
            expected.label(),
            parts[3]
        ));
    }
    if cpus == 0 || memory == 0 {
        return Err("Docker reported no resources. Check Docker Desktop settings.".into());
    }
    Ok(HostInfo { cpus, memory })
}

pub fn parse_host(s: &str) -> crate::Result<HostInfo> {
    let arch = ContainerArch::of_engine(HostOs::current(), ContainerArch::current(), s);
    parse_host_for_arch(s, arch)
}

pub fn host(d: &dyn Docker) -> crate::Result<HostInfo> {
    let s = exec(
        d,
        &[
            "info",
            "--format",
            "{{.NCPU}} {{.MemTotal}} {{.OSType}} {{.Architecture}}",
        ],
    )
    .map_err(|e| format!("Start Docker Desktop and try again. ({e})"))?;
    parse_host(&s)
}

/// `--add-host name:host-gateway` came with Docker 20.10; an older one refuses the whole `docker run`.
pub fn knows_host_gateway(d: &dyn Docker) -> bool {
    exec(d, &["info", "--format", "{{.ServerVersion}}"]).is_ok_and(|v| gateway_version(&v))
}

fn gateway_version(version: &str) -> bool {
    let mut parts = version.trim().split('.').map(str::parse::<u32>);
    matches!((parts.next(), parts.next()), (Some(Ok(major)), Some(Ok(minor))) if (major, minor) >= (20, 10))
}

fn check_name(name: &str) -> crate::Result<()> {
    if name.is_empty()
        || name.starts_with('-')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    {
        return Err("Invalid Docker resource name.".into());
    }
    Ok(())
}

pub fn parse_owned(kind: &str, name: &str, stdout: &str) -> crate::Result<bool> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim())
        .map_err(|_| "Docker returned invalid inspection data.".to_string())?;
    let expected = if kind == "container" {
        format!("/{name}")
    } else {
        name.to_string()
    };
    let got = v.get("name").and_then(|x| x.as_str()).unwrap_or("");
    let label_ok = v
        .get("labels")
        .and_then(|l| l.get(LABEL_KEY))
        .and_then(|x| x.as_str())
        == Some(LABEL_VALUE);
    if got == expected && label_ok {
        Ok(true)
    } else {
        let what = match kind {
            "container" => "Container",
            "network" => "Network",
            _ => "Volume",
        };
        Err(format!(
            "{what} '{name}' does not belong to Hornhoof. Rename it or choose another instance."
        ))
    }
}

pub fn owned(d: &dyn Docker, kind: &str, name: &str) -> crate::Result<bool> {
    let format = match kind {
        "container" => r#"{"name":{{json .Name}},"labels":{{json .Config.Labels}}}"#,
        "network" | "volume" => r#"{"name":{{json .Name}},"labels":{{json .Labels}}}"#,
        _ => return Err("Unknown Docker resource type.".into()),
    };
    check_name(name)?;
    let out = call(d, &[kind, "inspect", "--format", format, name], &[])?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).to_lowercase();
        if err.contains("no such") || (kind == "network" && err.contains("not found")) {
            return Ok(false);
        }
        return Err(format!(
            "Cannot inspect the Docker resource: {}",
            short_stderr(&out)
        ));
    }
    let stdout =
        String::from_utf8(out.stdout).map_err(|_| "Docker returned invalid UTF-8.".to_string())?;
    parse_owned(kind, name, &stdout)
}

pub fn parse_port(s: &str) -> crate::Result<u16> {
    let mut found: Option<u16> = None;
    for line in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let rest = line.strip_prefix("127.0.0.1:").ok_or_else(|| {
            "The application port must bind only to 127.0.0.1. Recreate the container.".to_string()
        })?;
        let p: u16 = rest
            .parse()
            .map_err(|_| "Docker returned an invalid port.".to_string())?;
        if p == 0 {
            return Err("Docker returned an invalid port.".into());
        }
        match found {
            Some(prev) if prev != p => {
                return Err("Docker reported several application ports.".into());
            }
            _ => found = Some(p),
        }
    }
    found.ok_or_else(|| "The application port is unavailable.".to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortBinding {
    Pinned(u16),
    Dynamic,
}

pub fn parse_port_bindings(stdout: &str) -> crate::Result<PortBinding> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim())
        .map_err(|_| "Docker returned invalid port binding data.".to_string())?;
    let bindings = v
        .as_object()
        .and_then(|m| m.get(CONTAINER_PORT))
        .and_then(|x| x.as_array())
        .ok_or_else(|| "The application port is not bound. Recreate the container.".to_string())?;
    if bindings.len() != 1 {
        return Err(
            "The application port must have exactly one 127.0.0.1 binding. Recreate the container."
                .to_string(),
        );
    }
    let entry = bindings[0]
        .as_object()
        .ok_or_else(|| "Docker returned invalid port binding data.".to_string())?;
    let host_ip = entry.get("HostIp").and_then(|x| x.as_str()).unwrap_or("");
    if host_ip != "127.0.0.1" {
        return Err(
            "The application port must bind only to 127.0.0.1. Recreate the container.".to_string(),
        );
    }
    let host_port = entry
        .get("HostPort")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "Docker returned an invalid port binding.".to_string())?;
    if host_port.is_empty() || host_port == "0" {
        return Ok(PortBinding::Dynamic);
    }
    if host_port.starts_with('0') || !host_port.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Docker returned an invalid port.".to_string());
    }
    let port: u16 = host_port
        .parse()
        .map_err(|_| "Docker returned an invalid port.".to_string())?;
    if port == 0 {
        return Err("Docker returned an invalid port.".to_string());
    }
    Ok(PortBinding::Pinned(port))
}

pub fn port_binding(d: &dyn Docker, container: &str) -> crate::Result<PortBinding> {
    check_name(container)?;
    let s = exec(
        d,
        &[
            "container",
            "inspect",
            "--format",
            "{{json .HostConfig.PortBindings}}",
            container,
        ],
    )?;
    parse_port_bindings(&s)
}

pub fn port_of(d: &dyn Docker, container: &str) -> crate::Result<u16> {
    check_name(container)?;
    let s = exec(d, &["port", container, CONTAINER_PORT])?;
    parse_port(&s)
}

pub fn port(d: &dyn Docker) -> crate::Result<u16> {
    port_of(d, instance())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    #[test]
    fn the_host_gateway_is_asked_for_from_docker_20_10_on() {
        for version in ["20.10.0", "24.0.7\n", "28.5.1-rd"] {
            assert!(gateway_version(version), "{version}");
        }
        for version in ["19.03.13", "18.09.1", "4.9.3", "", "8 1024 linux x86_64"] {
            assert!(!gateway_version(version), "{version}");
        }
    }

    struct Fake {
        code: i32,
        out: &'static str,
        err: &'static str,
    }

    impl Docker for Fake {
        fn run(&self, _args: &[&str]) -> std::io::Result<Output> {
            Ok(Output {
                status: ExitStatus::from_raw(self.code << 8),
                stdout: self.out.as_bytes().to_vec(),
                stderr: self.err.as_bytes().to_vec(),
            })
        }
    }

    #[test]
    fn a_failed_run_shows_the_whole_of_what_docker_said() {
        let fake = Fake {
            code: 125,
            out: "",
            err: "docker: Error response from daemon: failed to set up container networking: driver failed programming external connectivity on endpoint hornhoof-node-d8bba4cfe71d8820 (4f0c2b7a9d1e): Unable to enable DNAT rule:  (iptables failed: iptables --wait -t nat -A DOCKER -p tcp -d 127.0.0.1 --dport 30172 -j DNAT --to-destination 172.18.0.2:8080 ! -i br-1a2b3c4d5e6f: Warning: Extension DNAT revision 0 not supported, missing kernel module?\niptables v1.8.11 (nf_tables):  RULE_APPEND failed (No such file or directory): rule in chain DOCKER\n (exit status 4))\n\nRun 'docker run --help' for more information\n",
        };
        let said = exec(&fake, &["run", "-d"]).unwrap_err();
        assert!(said.contains("(iptables failed:"), "{said}");
        assert!(
            said.contains("Extension DNAT revision 0 not supported, missing kernel module"),
            "{said}"
        );
        assert!(said.contains("(exit status 4))"), "{said}");
    }

    fn ok(out: &'static str) -> Fake {
        Fake {
            code: 0,
            out,
            err: "",
        }
    }

    #[test]
    fn host_parsing() {
        assert_eq!(
            parse_host_for_arch("8 8000000000 linux aarch64\n", ContainerArch::Arm64).unwrap(),
            HostInfo {
                cpus: 8,
                memory: 8_000_000_000
            }
        );
        assert_eq!(
            parse_host_for_arch("8 16000000000 linux x86_64\n", ContainerArch::Amd64).unwrap(),
            HostInfo {
                cpus: 8,
                memory: 16_000_000_000
            }
        );
        assert!(parse_host_for_arch("8 8000000000 linux x86_64", ContainerArch::Arm64).is_err());

        // The x86_64 launcher of Windows runs on an ARM Windows too, where the engine is arm64.
        let of = |os, own| ContainerArch::of_engine(os, own, "8 8000000000 linux aarch64\n");
        assert_eq!(
            of(HostOs::Windows, ContainerArch::Amd64),
            ContainerArch::Arm64
        );
        assert_eq!(
            of(HostOs::Linux, ContainerArch::Amd64),
            ContainerArch::Amd64
        );
        assert_eq!(
            of(HostOs::MacOs, ContainerArch::Amd64),
            ContainerArch::Amd64
        );
        assert!(parse_host_for_arch("8 8000000000 linux aarch64", ContainerArch::Amd64).is_err());
        assert!(parse_host_for_arch("8 8000000000 windows arm64", ContainerArch::Arm64).is_err());
        assert!(parse_host_for_arch("8 8000000000 windows x86_64", ContainerArch::Amd64).is_err());
    }

    #[test]
    fn owned_cases() {
        let mine =
            ok(r#"{"name":"/hornhoof-trading","labels":{"app.hornhoof.kit":"hornhoof-trading"}}"#);
        assert_eq!(owned(&mine, "container", CONTAINER), Ok(true));
        let foreign = ok(r#"{"name":"/hornhoof-trading","labels":null}"#);
        assert!(owned(&foreign, "container", CONTAINER).is_err());
        let vol = ok(
            r#"{"name":"hornhoof-trading-data","labels":{"app.hornhoof.kit":"hornhoof-trading"}}"#,
        );
        assert_eq!(owned(&vol, "volume", VOLUME), Ok(true));
        let missing = Fake {
            code: 1,
            out: "",
            err: "Error: No such container: hornhoof-trading",
        };
        assert_eq!(owned(&missing, "container", CONTAINER), Ok(false));
        let broken = Fake {
            code: 1,
            out: "",
            err: "Cannot connect to the Docker daemon",
        };
        assert!(owned(&broken, "container", CONTAINER).is_err());
        assert!(owned(&mine, "image", CONTAINER).is_err());
        assert!(owned(&mine, "container", "-x").is_err());
    }

    #[test]
    fn real_docker_strips_tls_env_vars() {
        let docker = RealDocker {
            path: PathBuf::from("/usr/bin/docker"),
        };
        let cmd = docker.command(&["version"]);
        let envs: std::collections::HashMap<_, _> = cmd.get_envs().collect();
        assert_eq!(
            envs.get(std::ffi::OsStr::new("DOCKER_TLS_VERIFY")),
            Some(&None)
        );
        assert_eq!(
            envs.get(std::ffi::OsStr::new("DOCKER_CERT_PATH")),
            Some(&None)
        );
    }

    #[test]
    fn port_strict() {
        assert_eq!(port(&ok("127.0.0.1:49153\n")), Ok(49153));
        assert!(parse_port("0.0.0.0:49153").is_err());
        assert!(parse_port("127.0.0.1:1\n[::]:1").is_err());
        assert!(parse_port("").is_err());
        assert!(parse_port("127.0.0.1:0").is_err());
    }

    #[test]
    fn port_bindings_strict() {
        assert_eq!(
            parse_port_bindings(r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":"25123"}]}"#),
            Ok(PortBinding::Pinned(25123))
        );
        assert_eq!(
            port_binding(
                &ok(r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":"20000"}]}"#),
                CONTAINER
            ),
            Ok(PortBinding::Pinned(20000))
        );
        assert_eq!(
            parse_port_bindings(r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":""}]}"#),
            Ok(PortBinding::Dynamic)
        );
        assert_eq!(
            parse_port_bindings(r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":"0"}]}"#),
            Ok(PortBinding::Dynamic)
        );
        for bad in [
            r#"{"8080/tcp":[{"HostIp":"0.0.0.0","HostPort":"25123"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"","HostPort":"25123"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"[::]","HostPort":"25123"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"::1","HostPort":"25123"}]}"#,
            r#"{"8080/tcp":[{"HostPort":"25123"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":"20001"},{"HostIp":"127.0.0.1","HostPort":"20002"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":"00"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":"08080"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":"65536"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":"-1"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":"abc"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"127.0.0.1"}]}"#,
            r#"{"8080/tcp":[{"HostIp":"127.0.0.1","HostPort":8080}]}"#,
            r#"{"8080/tcp":[]}"#,
            r#"{"8080/tcp":null}"#,
            r#"{}"#,
            r#"null"#,
            r#"not-json"#,
        ] {
            assert!(
                parse_port_bindings(bad).is_err(),
                "expected error for PortBindings: {bad}"
            );
        }
    }
}
