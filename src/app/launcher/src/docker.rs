use crate::host_os::{self, ContainerArch, HostOs};
pub use hornhoof_resources::HostInfo;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub const IMAGE: &str = "hornhoof-trading:0.3.3";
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
                .map_err(|_| "An instance is already selected.")?;
        }
    }
    Ok(())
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

const APP_BIN: &str = "/Applications/Docker.app/Contents/Resources/bin";
const STDERR_LIMIT: usize = 200;

pub trait Docker {
    fn run(&self, args: &[&str]) -> std::io::Result<Output>;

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
    fn command(&self, args: &[&str]) -> Command {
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
        self.command(args)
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

fn short_stderr(out: &Output) -> String {
    let text = String::from_utf8_lossy(&out.stderr);
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let cut: String = line.chars().take(STDERR_LIMIT).collect();
    if cut.is_empty() {
        "No details available.".into()
    } else {
        cut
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

fn call(d: &dyn Docker, args: &[&str]) -> crate::Result<Output> {
    d.run(args).map_err(|e| format!("Cannot run Docker: {e}"))
}

pub fn exec(d: &dyn Docker, args: &[&str]) -> crate::Result<String> {
    let out = call(d, args)?;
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
    parse_host_for_arch(s, ContainerArch::current())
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
    let out = call(d, &[kind, "inspect", "--format", format, name])?;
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
}
