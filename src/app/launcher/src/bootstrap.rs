//! Bootstrap, manifest/SHA-256 release verification, platform install commands, and Docker readiness doctor (I1).

use crate::docker::{self, Docker, RealDocker};
use crate::host_os::{self, ContainerArch, HostOs};
use crate::integrity;
use serde::Deserialize;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

const MAX_RELEASE_MANIFEST_BYTES: u64 = 1024 * 1024;
const DOCKER_DOCS_URL: &str = "https://www.docker.com/products/docker-desktop/";

#[derive(Debug, Deserialize)]
pub struct ReleaseManifest {
    pub version: String,
    pub platform: String,
    pub arch: String,
    pub artifact: String,
    pub sha256: String,
    #[serde(default)]
    pub signature_sha256: Option<String>,
}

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

fn read_release_manifest(manifest_path: &Path) -> crate::Result<ReleaseManifest> {
    let meta = std::fs::symlink_metadata(manifest_path)
        .map_err(|e| format!("Cannot access release manifest: {e}"))?;
    if !meta.is_file() {
        return Err("Release manifest must be a regular file (symlinks are rejected).".into());
    }
    let file =
        File::open(manifest_path).map_err(|e| format!("Cannot open release manifest: {e}"))?;
    let mut raw = Vec::new();
    file.take(MAX_RELEASE_MANIFEST_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("Cannot read release manifest: {e}"))?;
    if raw.len() as u64 > MAX_RELEASE_MANIFEST_BYTES {
        return Err("Release manifest is too large.".into());
    }
    serde_json::from_slice(&raw).map_err(|e| format!("Invalid release manifest JSON: {e}"))
}

fn verify_signature_sha(artifact_path: &Path, sig_sha: &str) -> crate::Result<()> {
    if !integrity::is_hex64(sig_sha) {
        return Err("Invalid signature_sha256 in release manifest.".into());
    }
    let mut sig_os = OsString::from(artifact_path.as_os_str());
    sig_os.push(".sig");
    let sig_path = PathBuf::from(sig_os);
    let (actual_sig_hash, _) = integrity::hash_regular_file(&sig_path, "release signature")?;
    if !actual_sig_hash.eq_ignore_ascii_case(sig_sha) {
        return Err(format!(
            "Release signature SHA-256 mismatch. Expected {}, got {actual_sig_hash}. Execution blocked.",
            sig_sha.to_ascii_lowercase()
        ));
    }
    Ok(())
}

/// Verify a release manifest and artifact SHA-256 strictly BEFORE execution.
/// Rejects symlinks, missing fields, path traversal, platform/arch mismatch, and hash mismatch.
pub fn verify_release_for(
    manifest_path: &Path,
    artifact_path: &Path,
    expected_os: HostOs,
    expected_arch: ContainerArch,
) -> crate::Result<ReleaseManifest> {
    let manifest = read_release_manifest(manifest_path)?;
    if manifest.version.trim().is_empty() || manifest.version.chars().any(char::is_control) {
        return Err("Release manifest is missing or has an invalid version.".into());
    }
    let manifest_os = parse_os_arg(&manifest.platform)?;
    if manifest_os != expected_os {
        return Err(format!(
            "Release platform mismatch: manifest is for {}, host requires {}.",
            manifest_os.label(),
            expected_os.label()
        ));
    }
    let manifest_arch = ContainerArch::parse(&manifest.arch)
        .ok_or_else(|| format!("Unsupported release architecture: {}", manifest.arch))?;
    if manifest_arch != expected_arch {
        return Err(format!(
            "Release architecture mismatch: manifest is for {}, host requires {}.",
            manifest_arch.label(),
            expected_arch.label()
        ));
    }
    let invalid_artifact = manifest.artifact.is_empty()
        || manifest.artifact == "."
        || manifest.artifact.contains("..")
        || manifest.artifact.contains(['/', '\\'])
        || manifest.artifact.chars().any(char::is_control);
    if invalid_artifact {
        return Err("Invalid artifact filename in release manifest.".into());
    }
    let actual_name = artifact_path.file_name().and_then(|n| n.to_str());
    if actual_name != Some(manifest.artifact.as_str()) {
        return Err(format!(
            "Release artifact filename mismatch: manifest expects '{}', got '{}'.",
            manifest.artifact,
            actual_name.unwrap_or("<non-utf8>")
        ));
    }
    if !integrity::is_hex64(&manifest.sha256) {
        return Err("Invalid sha256 in release manifest.".into());
    }
    if let Some(ref sig_sha) = manifest.signature_sha256 {
        verify_signature_sha(artifact_path, sig_sha)?;
    }

    let (actual_hash, _) = integrity::hash_regular_file(artifact_path, "release artifact")?;
    if !actual_hash.eq_ignore_ascii_case(&manifest.sha256) {
        return Err(format!(
            "Release artifact SHA-256 mismatch. Expected {}, got {actual_hash}. Execution blocked.",
            manifest.sha256.to_ascii_lowercase()
        ));
    }
    Ok(manifest)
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
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir().join(format!(
                "hornhoof-bootstrap-test-{}-{}",
                std::process::id(),
                n
            ));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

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
    fn verify_release_accepts_valid_and_blocks_tamper_wrong_platform_and_symlinks() {
        let tmp = TempDir::new();
        let artifact = tmp.0.join("hornhoof-launcher.exe");
        std::fs::write(&artifact, b"signed-windows-launcher-bytes").unwrap();
        let (hash, _) = integrity::hash_regular_file(&artifact, "artifact").unwrap();

        let manifest_path = tmp.0.join("release-manifest.json");
        let valid = serde_json::json!({
            "version": "0.3.3",
            "platform": "windows",
            "arch": "amd64",
            "artifact": "hornhoof-launcher.exe",
            "sha256": hash,
        });
        std::fs::write(&manifest_path, serde_json::to_vec(&valid).unwrap()).unwrap();

        let ok = verify_release_for(
            &manifest_path,
            &artifact,
            HostOs::Windows,
            ContainerArch::Amd64,
        )
        .unwrap();
        assert_eq!(ok.version, "0.3.3");

        // Mismatched artifact filename rejected even with identical bytes/hash
        let renamed = tmp.0.join("other-name.exe");
        std::fs::copy(&artifact, &renamed).unwrap();
        assert!(
            verify_release_for(
                &manifest_path,
                &renamed,
                HostOs::Windows,
                ContainerArch::Amd64
            )
            .is_err()
        );

        // Wrong platform rejected
        assert!(
            verify_release_for(
                &manifest_path,
                &artifact,
                HostOs::MacOs,
                ContainerArch::Arm64
            )
            .is_err()
        );

        // Tampered binary rejected before execution
        std::fs::write(&artifact, b"tampered-bytes").unwrap();
        let err = verify_release_for(
            &manifest_path,
            &artifact,
            HostOs::Windows,
            ContainerArch::Amd64,
        )
        .unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");

        // Path traversal in manifest artifact name rejected
        let bad = serde_json::json!({
            "version": "0.3.3",
            "platform": "windows",
            "arch": "amd64",
            "artifact": "../evil.exe",
            "sha256": hash,
        });
        std::fs::write(&manifest_path, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(
            verify_release_for(
                &manifest_path,
                &artifact,
                HostOs::Windows,
                ContainerArch::Amd64
            )
            .is_err()
        );
    }

    #[test]
    fn verify_release_enforces_companion_signature_sha256() {
        let tmp = TempDir::new();
        let artifact = tmp.0.join("hornhoof-launcher.exe");
        std::fs::write(&artifact, b"signed-windows-launcher-bytes").unwrap();
        let (hash, _) = integrity::hash_regular_file(&artifact, "artifact").unwrap();
        let sig_path = tmp.0.join("hornhoof-launcher.exe.sig");
        std::fs::write(&sig_path, b"detached-signature-bytes").unwrap();
        let (sig_hash, _) = integrity::hash_regular_file(&sig_path, "sig").unwrap();

        let manifest_path = tmp.0.join("release-manifest.json");
        let with_sig = serde_json::json!({
            "version": "0.3.3",
            "platform": "windows",
            "arch": "amd64",
            "artifact": "hornhoof-launcher.exe",
            "sha256": hash,
            "signature_sha256": sig_hash,
        });
        std::fs::write(&manifest_path, serde_json::to_vec(&with_sig).unwrap()).unwrap();
        assert!(
            verify_release_for(
                &manifest_path,
                &artifact,
                HostOs::Windows,
                ContainerArch::Amd64
            )
            .is_ok()
        );

        std::fs::write(&sig_path, b"forged-signature-bytes").unwrap();
        let sig_err = verify_release_for(
            &manifest_path,
            &artifact,
            HostOs::Windows,
            ContainerArch::Amd64,
        )
        .unwrap_err();
        assert!(
            sig_err.contains("Release signature SHA-256 mismatch"),
            "{sig_err}"
        );

        std::fs::remove_file(&sig_path).unwrap();
        assert!(
            verify_release_for(
                &manifest_path,
                &artifact,
                HostOs::Windows,
                ContainerArch::Amd64
            )
            .is_err()
        );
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
