//! Host-OS abstraction for macOS, Linux, and Windows.
//! Pure helpers accept `HostOs` and an env lookup callback so Windows and Linux
//! behavior can be thoroughly unit-tested on any build host without touching
//! real user profiles or external installations.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostOs {
    MacOs,
    Linux,
    Windows,
}

impl HostOs {
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::MacOs => "macos",
            Self::Linux => "linux",
            Self::Windows => "windows",
        }
    }
}

/// Cross-platform absolute local path check (rejects relative paths, control chars, and Windows UNC shares).
pub fn is_absolute_for(os: HostOs, raw: &str) -> bool {
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return false;
    }
    match os {
        HostOs::MacOs | HostOs::Linux => raw.starts_with('/'),
        HostOs::Windows => {
            let bytes = raw.as_bytes();
            bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && matches!(bytes[2], b'\\' | b'/')
        }
    }
}

/// Supported container CPU architectures (Linux containers on macOS, Linux, or Windows WSL2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerArch {
    Arm64,
    Amd64,
}

impl ContainerArch {
    pub const fn current() -> Self {
        if cfg!(target_arch = "aarch64") {
            Self::Arm64
        } else {
            Self::Amd64
        }
    }

    /// The architecture to ask of the engine that answered `docker info` with `info`. It is the launcher's own, except
    /// that the one Windows launcher is x86_64 and an ARM Windows runs it over an arm64 engine.
    pub fn of_engine(os: HostOs, own: Self, info: &str) -> Self {
        match (
            os,
            own,
            info.split_whitespace().nth(3).and_then(Self::parse),
        ) {
            (HostOs::Windows, Self::Amd64, Some(Self::Arm64)) => Self::Arm64,
            _ => own,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "arm64" | "aarch64" => Some(Self::Arm64),
            "amd64" | "x86_64" | "x64" => Some(Self::Amd64),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Arm64 => "arm64",
            Self::Amd64 => "amd64",
        }
    }
}

/// Per-user local application state directory (lock file, default backups).
/// Keeps the existing macOS path unchanged for full compatibility.
pub fn app_data_dir_for<F>(os: HostOs, env: F) -> crate::Result<PathBuf>
where
    F: Fn(&str) -> Option<OsString>,
{
    match os {
        HostOs::MacOs => {
            let home = env("HOME")
                .filter(|v| v.to_str().is_some_and(|s| is_absolute_for(os, s)))
                .ok_or_else(|| "Set HOME to an absolute path first.".to_string())?;
            Ok(PathBuf::from(home).join("Library/Application Support/Hornhoof Trading"))
        }
        HostOs::Linux => {
            if let Some(xdg) =
                env("XDG_DATA_HOME").filter(|v| v.to_str().is_some_and(|s| is_absolute_for(os, s)))
            {
                return Ok(PathBuf::from(xdg).join("hornhoof-trading"));
            }
            let home = env("HOME")
                .filter(|v| v.to_str().is_some_and(|s| is_absolute_for(os, s)))
                .ok_or_else(|| "Set HOME to an absolute path first.".to_string())?;
            Ok(PathBuf::from(home).join(".local/share/hornhoof-trading"))
        }
        HostOs::Windows => {
            if let Some(local) =
                env("LOCALAPPDATA").filter(|v| v.to_str().is_some_and(|s| is_absolute_for(os, s)))
            {
                return Ok(PathBuf::from(local).join("Hornhoof Trading"));
            }
            if let Some(profile) =
                env("USERPROFILE").filter(|v| v.to_str().is_some_and(|s| is_absolute_for(os, s)))
            {
                return Ok(PathBuf::from(profile)
                    .join("AppData")
                    .join("Local")
                    .join("Hornhoof Trading"));
            }
            if let Some(home) =
                env("HOME").filter(|v| v.to_str().is_some_and(|s| is_absolute_for(os, s)))
            {
                return Ok(PathBuf::from(home).join("Hornhoof Trading"));
            }
            Err("Set LOCALAPPDATA or USERPROFILE to an absolute local path first.".to_string())
        }
    }
}

pub fn app_data_dir() -> crate::Result<PathBuf> {
    app_data_dir_for(HostOs::current(), |k| std::env::var_os(k))
}

/// One launcher at a time works on an installation: the file it locks.
pub fn lock_file(data: &Path, instance: &str) -> PathBuf {
    data.join(format!("launcher-{instance}.lock"))
}

/// Validate that the active Docker context / host uses a strictly local transport:
/// - macOS / Linux: `unix://<non-empty path>`
/// - Windows: local named pipe `npipe:////./pipe/<non-empty name>` (Docker Desktop)
///   or `unix://<non-empty path>` (WSL 2). Remote `tcp://`, `ssh://`, `http://`,
///   and remote named pipes (`npipe:////other-host/pipe/...`) are always rejected.
pub fn validate_local_docker_endpoint(os: HostOs, raw_host: &str) -> crate::Result<()> {
    let host = raw_host.trim();
    if host.chars().any(char::is_control) {
        return Err("Docker endpoint contains invalid control characters.".into());
    }
    if let Some(path) = host.strip_prefix("unix://")
        && path.starts_with('/')
        && path.len() > 1
    {
        return Ok(());
    }
    if os == HostOs::Windows {
        let normalized = host.replace('\\', "/");
        if let Some(pipe_name) = normalized.strip_prefix("npipe:////./pipe/")
            && !pipe_name.is_empty()
            && pipe_name != "."
            && !pipe_name.contains('/')
            && !pipe_name.contains("..")
            && !pipe_name.chars().any(char::is_whitespace)
        {
            return Ok(());
        }
        return Err(
            "Docker must use a local Windows named pipe (npipe:////./pipe/...) or local Unix socket. Check the active Docker context."
                .into(),
        );
    }
    Err("Docker must use a local Unix socket. Check the active Docker context.".into())
}

pub fn docker_bin_name(os: HostOs) -> &'static str {
    match os {
        HostOs::Windows => "docker.exe",
        HostOs::MacOs | HostOs::Linux => "docker",
    }
}

pub fn docker_candidates_for<F>(os: HostOs, path_var: Option<&OsString>, env: F) -> Vec<PathBuf>
where
    F: Fn(&str) -> Option<OsString>,
{
    let bin = docker_bin_name(os);
    let mut candidates = Vec::new();
    if let Some(override_bin) =
        env("HORNHOOF_DOCKER_BIN").filter(|v| v.to_str().is_some_and(|s| is_absolute_for(os, s)))
    {
        candidates.push(PathBuf::from(override_bin));
    }
    if let Some(p) = path_var {
        for dir in std::env::split_paths(p) {
            if dir.to_str().is_some_and(|s| is_absolute_for(os, s)) {
                candidates.push(dir.join(bin));
            }
        }
    }
    match os {
        HostOs::MacOs => {
            candidates.push(Path::new("/Applications/Docker.app/Contents/Resources/bin").join(bin));
            if let Some(home) = env("HOME") {
                candidates.push(
                    PathBuf::from(home)
                        .join("Applications/Docker.app/Contents/Resources/bin")
                        .join(bin),
                );
            }
            candidates.push(PathBuf::from("/usr/local/bin").join(bin));
            candidates.push(PathBuf::from("/opt/homebrew/bin").join(bin));
        }
        HostOs::Linux => {
            candidates.push(PathBuf::from("/usr/bin").join(bin));
            candidates.push(PathBuf::from("/usr/local/bin").join(bin));
            candidates.push(PathBuf::from("/snap/bin").join(bin));
        }
        HostOs::Windows => {
            for key in ["ProgramFiles", "ProgramW6432"] {
                if let Some(base) = env(key).filter(|v| !v.is_empty()) {
                    candidates.push(
                        PathBuf::from(base)
                            .join("Docker")
                            .join("Docker")
                            .join("resources")
                            .join("bin")
                            .join(bin),
                    );
                }
            }
            if let Some(local) = env("LOCALAPPDATA").filter(|v| !v.is_empty()) {
                candidates.push(
                    PathBuf::from(local)
                        .join("Docker")
                        .join("resources")
                        .join("bin")
                        .join(bin),
                );
            }
        }
    }
    candidates
}

pub fn docker_missing_message(os: HostOs) -> &'static str {
    match os {
        HostOs::MacOs => "Install Docker Desktop for macOS and start it.",
        HostOs::Linux => {
            "Install Docker Engine or Docker Desktop for Linux, start the daemon, and try again."
        }
        HostOs::Windows => {
            "Install Docker Desktop for Windows with WSL 2 (Linux containers) and start it."
        }
    }
}

pub fn launcher_rel_path_for(os: HostOs) -> &'static str {
    match os {
        HostOs::Windows => "bin/hornhoof-launcher.exe",
        HostOs::MacOs | HostOs::Linux => "bin/hornhoof-launcher",
    }
}

/// Build an OS-native, shell-free browser launch command for a strictly local Hornhoof URL.
/// On Windows uses `rundll32.exe url.dll,FileProtocolHandler <url>` instead of `cmd /C start`
/// to avoid shell metacharacter injection on `&`, `|`, `%`, or `#` fragments.
pub fn browser_command_for(os: HostOs, url: &str) -> Option<(&'static str, Vec<String>)> {
    let rest = url.strip_prefix("http://127.0.0.1:")?;
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let port_end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let port: u16 = rest[..port_end].parse().ok()?;
    if port == 0 {
        return None;
    }
    let suffix = &rest[port_end..];
    if !suffix.is_empty() && !matches!(suffix.as_bytes()[0], b'/' | b'?' | b'#') {
        return None;
    }
    match os {
        HostOs::MacOs => Some(("/usr/bin/open", vec![url.to_string()])),
        HostOs::Linux => Some(("xdg-open", vec![url.to_string()])),
        HostOs::Windows => Some((
            "rundll32.exe",
            vec!["url.dll,FileProtocolHandler".to_string(), url.to_string()],
        )),
    }
}

fn sanitize_machine_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    if !name.is_empty() && name.chars().count() <= 160 && !name.chars().any(char::is_control) {
        Some(name.to_string())
    } else {
        None
    }
}

pub fn machine_name() -> Option<String> {
    match HostOs::current() {
        HostOs::MacOs => {
            let output = std::process::Command::new("/usr/sbin/scutil")
                .args(["--get", "ComputerName"])
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            let value = String::from_utf8(output.stdout).ok()?;
            sanitize_machine_name(&value)
        }
        HostOs::Windows => std::env::var("COMPUTERNAME")
            .ok()
            .and_then(|v| sanitize_machine_name(&v)),
        HostOs::Linux => std::fs::read_to_string("/etc/hostname")
            .ok()
            .and_then(|v| sanitize_machine_name(&v))
            .or_else(|| {
                std::env::var("HOSTNAME")
                    .ok()
                    .and_then(|v| sanitize_machine_name(&v))
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_from<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(v))
        }
    }

    #[test]
    fn app_data_dirs_match_platform_conventions() {
        let mac = app_data_dir_for(HostOs::MacOs, env_from(&[("HOME", "/Users/alice")])).unwrap();
        assert_eq!(
            mac,
            PathBuf::from("/Users/alice/Library/Application Support/Hornhoof Trading")
        );

        let lin = app_data_dir_for(HostOs::Linux, env_from(&[("HOME", "/home/alice")])).unwrap();
        assert_eq!(
            lin,
            PathBuf::from("/home/alice/.local/share/hornhoof-trading")
        );

        let lin_xdg = app_data_dir_for(
            HostOs::Linux,
            env_from(&[("HOME", "/home/alice"), ("XDG_DATA_HOME", "/var/lib/xdg")]),
        )
        .unwrap();
        assert_eq!(lin_xdg, PathBuf::from("/var/lib/xdg/hornhoof-trading"));

        let win = app_data_dir_for(
            HostOs::Windows,
            env_from(&[("LOCALAPPDATA", r"C:\Users\Alice\AppData\Local")]),
        )
        .unwrap();
        assert_eq!(
            win,
            PathBuf::from(r"C:\Users\Alice\AppData\Local").join("Hornhoof Trading")
        );

        let win_fallback = app_data_dir_for(
            HostOs::Windows,
            env_from(&[("USERPROFILE", r"C:\Users\Alice")]),
        )
        .unwrap();
        assert_eq!(
            win_fallback,
            PathBuf::from(r"C:\Users\Alice")
                .join("AppData")
                .join("Local")
                .join("Hornhoof Trading")
        );

        // Relative paths and Windows UNC network shares are rejected.
        assert!(
            app_data_dir_for(HostOs::Windows, env_from(&[("LOCALAPPDATA", "relative")])).is_err()
        );
        assert!(
            app_data_dir_for(
                HostOs::Windows,
                env_from(&[("LOCALAPPDATA", r"\\evil-server\share")])
            )
            .is_err()
        );
        assert!(app_data_dir_for(HostOs::MacOs, env_from(&[("HOME", "relative/home")])).is_err());
    }

    #[test]
    fn local_docker_endpoint_accepts_unix_and_local_windows_npipe_only() {
        assert!(
            validate_local_docker_endpoint(
                HostOs::MacOs,
                "unix:///Users/alice/.docker/run/docker.sock"
            )
            .is_ok()
        );
        assert!(
            validate_local_docker_endpoint(HostOs::Linux, "unix:///var/run/docker.sock").is_ok()
        );
        assert!(
            validate_local_docker_endpoint(
                HostOs::Windows,
                "npipe:////./pipe/dockerDesktopLinuxEngine"
            )
            .is_ok()
        );
        assert!(
            validate_local_docker_endpoint(HostOs::Windows, "npipe:////./pipe/docker_engine")
                .is_ok()
        );
        assert!(
            validate_local_docker_endpoint(HostOs::Windows, "unix:///var/run/docker.sock").is_ok()
        );

        // Strict rejections: remote TCP, SSH, HTTP, relative unix://, remote Windows pipes, and npipe on Unix
        assert!(validate_local_docker_endpoint(HostOs::Linux, "unix://relative.sock").is_err());
        assert!(validate_local_docker_endpoint(HostOs::Windows, "tcp://127.0.0.1:2375").is_err());
        assert!(validate_local_docker_endpoint(HostOs::Windows, "ssh://user@host").is_err());
        assert!(
            validate_local_docker_endpoint(
                HostOs::Windows,
                "npipe:////remote-host/pipe/docker_engine"
            )
            .is_err()
        );
        assert!(validate_local_docker_endpoint(HostOs::Windows, "npipe:////./pipe/").is_err());
        assert!(validate_local_docker_endpoint(HostOs::Windows, "npipe:////./pipe/.").is_err());
        assert!(
            validate_local_docker_endpoint(HostOs::Windows, "npipe:////./pipe/bad name").is_err()
        );
        assert!(
            validate_local_docker_endpoint(HostOs::Linux, "unix:///var/run/docker.sock\n").is_ok()
        );
        assert!(
            validate_local_docker_endpoint(HostOs::Linux, "unix:///var/run/\0docker.sock").is_err()
        );
        assert!(
            validate_local_docker_endpoint(HostOs::MacOs, "npipe:////./pipe/docker_engine")
                .is_err()
        );
    }

    #[test]
    fn docker_candidates_include_windows_and_linux_paths() {
        let win = docker_candidates_for(
            HostOs::Windows,
            None,
            env_from(&[
                ("HORNHOOF_DOCKER_BIN", r"C:\Custom\docker.exe"),
                ("ProgramFiles", r"C:\Program Files"),
                ("LOCALAPPDATA", r"C:\Users\Alice\AppData\Local"),
            ]),
        );
        assert_eq!(win[0], PathBuf::from(r"C:\Custom\docker.exe"));
        assert!(win.iter().any(|p| p.ends_with("docker.exe")));
        assert!(win.iter().any(|p| p.to_string_lossy().contains("Docker")));

        // Relative HORNHOOF_DOCKER_BIN override is ignored.
        let win_rel = docker_candidates_for(
            HostOs::Windows,
            None,
            env_from(&[("HORNHOOF_DOCKER_BIN", r".\docker.exe")]),
        );
        assert!(!win_rel.iter().any(|p| p == Path::new(r".\docker.exe")));

        let lin = docker_candidates_for(
            HostOs::Linux,
            None,
            env_from(&[("HORNHOOF_DOCKER_BIN", "/opt/docker/bin/docker")]),
        );
        assert_eq!(lin[0], PathBuf::from("/opt/docker/bin/docker"));
        assert!(lin.contains(&PathBuf::from("/usr/bin/docker")));
    }

    #[test]
    fn browser_command_is_shell_free_and_loopback_only() {
        let url = "http://127.0.0.1:49153/#login=abc_123";
        let (bin, args) = browser_command_for(HostOs::Windows, url).unwrap();
        assert_eq!(bin, "rundll32.exe");
        assert_eq!(args, vec!["url.dll,FileProtocolHandler", url]);

        let (mbin, margs) = browser_command_for(HostOs::MacOs, url).unwrap();
        assert_eq!(mbin, "/usr/bin/open");
        assert_eq!(margs, vec![url]);

        let (lbin, largs) = browser_command_for(HostOs::Linux, url).unwrap();
        assert_eq!(lbin, "xdg-open");
        assert_eq!(largs, vec![url]);

        assert!(browser_command_for(HostOs::Windows, "https://evil.example/").is_none());
        assert!(browser_command_for(HostOs::Windows, "http://127.0.0.1:8080/\ncalc").is_none());
        assert!(browser_command_for(HostOs::Windows, "http://127.0.0.1:80@evil.com/").is_none());
        assert!(browser_command_for(HostOs::Windows, "http://127.0.0.1:0/").is_none());
        assert!(browser_command_for(HostOs::Windows, "http://127.0.0.1:8080 /foo").is_none());
    }
}
