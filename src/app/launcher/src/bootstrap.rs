//! Bootstrap: platform install commands and Docker readiness doctor (I1).

use crate::docker::{self, Docker, RealDocker};
use crate::host_os::{self, ContainerArch, HostOs};
use std::io::{self, BufRead, Write};

const DOCKER_DOCS_URL: &str = "https://www.docker.com/products/docker-desktop/";

pub fn parse_os_arg(raw: &str) -> crate::Result<HostOs> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "macos" | "mac" | "darwin" => Ok(HostOs::MacOs),
        "linux" => Ok(HostOs::Linux),
        "windows" | "win" => Ok(HostOs::Windows),
        other => Err(format!(
            "Unsupported platform '{other}'. Choose macos, linux, or windows."
        )),
    }
}

fn parse_nonzero_port(raw: &str, err: &str) -> crate::Result<u16> {
    let port: u16 = raw.parse().map_err(|_| err.to_string())?;
    if port == 0 {
        return Err(err.to_string());
    }
    Ok(port)
}

fn validate_https_authority(authority: &str) -> crate::Result<()> {
    if authority.is_empty() || authority.contains('@') {
        return Err(
            "Release channel URL must specify a valid host without userinfo or unsafe characters."
                .into(),
        );
    }
    let (host, port_opt) = authority
        .split_once(':')
        .map_or((authority, None), |(h, p)| (h, Some(p)));
    let valid_host = !host.is_empty()
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    if !valid_host {
        return Err(
            "Release channel URL contains an invalid host. Use only standard hostnames without shell metacharacters."
                .into(),
        );
    }
    if let Some(port_raw) = port_opt {
        parse_nonzero_port(port_raw, "Release channel URL contains an invalid port.")?;
    }
    Ok(())
}

fn validate_channel_url(raw: &str) -> crate::Result<&str> {
    let trimmed = raw.trim();
    let (authority_and_path, require_port) = if let Some(rest) = trimmed.strip_prefix("https://") {
        (rest, false)
    } else if let Some(rest) = trimmed.strip_prefix("http://127.0.0.1:") {
        (rest, true)
    } else {
        return Err(
            "Release channel URL must start with https:// (or http://127.0.0.1: for local QA)."
                .into(),
        );
    };
    if trimmed.contains("..") {
        return Err("Release channel URL must not contain '..'.".into());
    }
    let (authority, path) = authority_and_path
        .split_once('/')
        .map_or((authority_and_path, None), |(a, p)| (a, Some(p)));
    if require_port {
        parse_nonzero_port(
            authority,
            "Local release channel URL must specify a valid port (1-65535).",
        )?;
    } else {
        validate_https_authority(authority)?;
    }
    if let Some(p) = path
        && !p
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/'))
    {
        return Err(
            "Release channel URL contains unsafe characters. Use only standard URL path characters without shell or PowerShell metacharacters."
                .into(),
        );
    }
    Ok(trimmed.trim_end_matches('/'))
}

/// Produce copy-pasteable install commands for macOS, Linux, or Windows.
/// Never invents a fake public URL when no channel URL is provided.
pub fn install_commands(os: HostOs, channel_url: Option<&str>) -> crate::Result<String> {
    let base = match channel_url {
        Some(url) => Some(validate_channel_url(url)?),
        None => None,
    };
    let text = match os {
        HostOs::MacOs => match base {
            Some(url) => format!(
                "macOS (Apple Silicon / Intel):\n  curl -fsSL {url}/hornhoof.sh -o hornhoof.sh && sh ./hornhoof.sh\n\nOffline kit:\n  sh ~/Downloads/hornhoof.sh"
            ),
            None => "macOS (Apple Silicon / Intel):\n  sh ~/Downloads/hornhoof.sh\n\nNote: Pass --url https://<release-host> once a public release channel is published.".to_string(),
        },
        HostOs::Linux => match base {
            Some(url) => format!(
                "Linux (x86_64 / arm64):\n  curl -fsSL {url}/hornhoof.sh -o hornhoof.sh && sh ./hornhoof.sh\n\nOffline kit:\n  sh ~/Downloads/hornhoof.sh"
            ),
            None => "Linux (x86_64 / arm64):\n  sh ~/Downloads/hornhoof.sh\n\nNote: Pass --url https://<release-host> once a public release channel is published.".to_string(),
        },
        HostOs::Windows => match base {
            Some(url) => format!(
                "Windows (PowerShell, Docker Desktop with WSL 2 Linux containers):\n  Invoke-WebRequest -UseBasicParsing -ErrorAction Stop {url}/hornhoof.ps1 -OutFile hornhoof.ps1; if ($?) {{ powershell -NoProfile -ExecutionPolicy Bypass -File .\\hornhoof.ps1 }}\n\nOffline kit:\n  powershell -NoProfile -ExecutionPolicy Bypass -File \"$HOME\\Downloads\\hornhoof.ps1\""
            ),
            None => "Windows (PowerShell, Docker Desktop with WSL 2 Linux containers):\n  powershell -NoProfile -ExecutionPolicy Bypass -File \"$HOME\\Downloads\\hornhoof.ps1\"\n\nNote: Pass --url https://<release-host> once a public release channel is published.".to_string(),
        },
    };
    Ok(text)
}

pub fn docker_install_guide(os: HostOs) -> String {
    match os {
        HostOs::MacOs => format!(
            "Docker Desktop is missing or not running on macOS:\n  1. Download Docker Desktop: {DOCKER_DOCS_URL}\n  2. Drag Docker.app into Applications and launch it.\n  3. Wait until Docker Engine shows Running, then retry."
        ),
        HostOs::Linux => format!(
            "Docker Engine is missing or not running on Linux:\n  1. Install Docker Engine or Docker Desktop: {DOCKER_DOCS_URL}\n  2. Start the daemon (e.g. sudo systemctl start docker) and ensure your user can access the local Unix socket.\n  3. Retry this check."
        ),
        HostOs::Windows => format!(
            "Docker Desktop is missing or not running on Windows:\n  1. Download Docker Desktop for Windows: {DOCKER_DOCS_URL}\n  2. Enable WSL 2 and Linux containers in Docker Desktop settings.\n  3. Launch Docker Desktop until Engine is running, then retry."
        ),
    }
}

pub fn probe_docker_once(
    d: &dyn Docker,
    os: HostOs,
    arch: ContainerArch,
    endpoint: &str,
) -> crate::Result<String> {
    host_os::validate_local_docker_endpoint(os, endpoint)?;
    let info_raw = docker::exec(
        d,
        &[
            "info",
            "--format",
            "{{.NCPU}} {{.MemTotal}} {{.OSType}} {{.Architecture}}",
        ],
    )
    .map_err(|e| format!("Docker daemon is not reachable: {e}"))?;
    let arch = ContainerArch::of_engine(os, arch, &info_raw);
    let host = docker::parse_host_for_arch(&info_raw, arch)?;
    let gib = host.memory / (1024 * 1024 * 1024);
    Ok(format!(
        "Docker ready ({} · Linux/{} · {} CPU · {} GiB RAM · local endpoint verified).",
        os.label(),
        arch.label(),
        host.cpus,
        gib
    ))
}

/// Interactive/retrying Docker readiness check (I1: instructions + retry on missing/stopped Docker).
pub fn doctor_with<F, R, W>(
    os: HostOs,
    mut check_once: F,
    reader: &mut R,
    writer: &mut W,
) -> crate::Result<String>
where
    F: FnMut() -> crate::Result<String>,
    R: BufRead,
    W: Write,
{
    loop {
        match check_once() {
            Ok(summary) => {
                writeln!(writer, "{summary}").map_err(|e| e.to_string())?;
                return Ok(summary);
            }
            Err(err) => {
                writeln!(writer, "Docker check failed: {err}").map_err(|e| e.to_string())?;
                writeln!(writer, "\n{}\n", docker_install_guide(os)).map_err(|e| e.to_string())?;
                write!(
                    writer,
                    "Press Enter to check Docker again, or type 'q' to quit: "
                )
                .map_err(|e| e.to_string())?;
                writer.flush().map_err(|e| e.to_string())?;
                let mut line = String::new();
                let n = reader
                    .read_line(&mut line)
                    .map_err(|e| format!("Cannot read input: {e}"))?;
                let trimmed = line.trim();
                if n == 0
                    || trimmed.eq_ignore_ascii_case("q")
                    || trimmed.eq_ignore_ascii_case("quit")
                    || trimmed.eq_ignore_ascii_case("exit")
                {
                    return Err(format!("Docker is not ready: {err}"));
                }
            }
        }
    }
}

pub fn run_doctor(once: bool) -> crate::Result<()> {
    let os = HostOs::current();
    let arch = ContainerArch::current();
    let check_once = || -> crate::Result<String> {
        let real = RealDocker::find()?;
        let endpoint = crate::read_active_docker_host(&real)?;
        probe_docker_once(&real, os, arch, &endpoint)
    };
    if once {
        let summary = check_once().map_err(|e| format!("{e}\n\n{}", docker_install_guide(os)))?;
        println!("{summary}");
        return Ok(());
    }
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();
    doctor_with(os, check_once, &mut reader, &mut stdout).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn install_commands_cover_macos_linux_and_windows_with_url_validation() {
        let mac =
            install_commands(HostOs::MacOs, Some("https://releases.example.com/v0.3.3")).unwrap();
        assert!(mac.contains("curl -fsSL https://releases.example.com/v0.3.3/hornhoof.sh"));

        let lin = install_commands(HostOs::Linux, None).unwrap();
        assert!(lin.contains("sh ~/Downloads/hornhoof.sh"));

        let win =
            install_commands(HostOs::Windows, Some("https://releases.example.com/v0.3.3")).unwrap();
        assert!(win.contains("if ($?) { powershell -NoProfile -ExecutionPolicy Bypass -File"));
        assert!(win.contains("hornhoof.ps1"));

        assert!(install_commands(HostOs::MacOs, Some("http://127.0.0.1:8080/kit")).is_ok());
        assert!(install_commands(HostOs::Windows, Some("http://insecure.example.com")).is_err());
        assert!(install_commands(HostOs::MacOs, Some("https://")).is_err());
        assert!(install_commands(HostOs::MacOs, Some("https:///path")).is_err());
        assert!(install_commands(HostOs::MacOs, Some("http://127.0.0.1:")).is_err());
        assert!(install_commands(HostOs::MacOs, Some("http://127.0.0.1:0/v1")).is_err());
        assert!(install_commands(HostOs::MacOs, Some("https://good.test@evil.test/v1")).is_err());
        assert!(install_commands(HostOs::Windows, Some("https://x.test/a,b")).is_err());
        assert!(install_commands(HostOs::MacOs, Some("https://x.test/../evil")).is_err());
        assert!(install_commands(HostOs::MacOs, Some("https://bad host/path")).is_err());
        assert!(install_commands(HostOs::Linux, Some("https://x.test/;id")).is_err());
        assert!(install_commands(HostOs::MacOs, Some("https://x.test/$(id)")).is_err());
        assert!(install_commands(HostOs::Windows, Some("https://x.test/'foo'")).is_err());
        assert!(install_commands(HostOs::MacOs, Some("https://x.test/v1?a=1")).is_err());
        assert!(install_commands(HostOs::MacOs, Some("https://x.test/v1#frag")).is_err());
    }

    #[test]
    fn doctor_retries_after_missing_docker_and_shows_platform_instructions() {
        let mut attempts = 0u32;
        let mut input = Cursor::new(b"\n");
        let mut out = Vec::new();
        let res = doctor_with(
            HostOs::Windows,
            || {
                attempts += 1;
                if attempts == 1 {
                    Err("docker.exe not found".into())
                } else {
                    Ok("Docker ready (Windows · Linux/amd64 · 8 CPU · 16 GiB RAM).".into())
                }
            },
            &mut input,
            &mut out,
        )
        .unwrap();
        assert_eq!(attempts, 2);
        assert!(res.contains("Docker ready"));
        let printed = String::from_utf8(out).unwrap();
        assert!(printed.contains("Docker Desktop for Windows"), "{printed}");
        assert!(printed.contains("WSL 2"), "{printed}");

        // Quitting with 'q' or 'exit' aborts cleanly with clear error
        for quit_cmd in [b"q\n".as_slice(), b"exit\n".as_slice()] {
            let mut quit_in = Cursor::new(quit_cmd);
            let mut quit_out = Vec::new();
            let err = doctor_with(
                HostOs::Linux,
                || Err("daemon stopped".into()),
                &mut quit_in,
                &mut quit_out,
            )
            .unwrap_err();
            assert!(err.contains("Docker is not ready"), "{err}");
        }
    }
}
