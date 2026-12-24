//! Which ADB server this installation borrows, by environment: macOS and native Linux
//! the owner's loopback server, Linux in Docker the host's. See SOURCE.md.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Platform {
    MacOs,
    LinuxDocker,
    LinuxNative,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Endpoint {
    pub program: &'static str,
    pub host: &'static str,
    pub port: &'static str,
}

impl Platform {
    /// By environment: loopback on macOS and native Linux, the host's server in Docker.
    pub(super) const fn detect(macos: bool, linux: bool, container: bool) -> Option<Self> {
        match (macos, linux, container) {
            (true, _, _) => Some(Self::MacOs),
            (_, true, true) => Some(Self::LinuxDocker),
            (_, true, false) => Some(Self::LinuxNative),
            _ => None,
        }
    }

    pub(super) const fn current(in_container: bool) -> Option<Self> {
        let (macos, linux) = (cfg!(target_os = "macos"), cfg!(target_os = "linux"));
        Self::detect(macos, linux, in_container)
    }

    pub(super) const fn needs_loopback_probe(self) -> bool {
        !matches!(self, Self::LinuxDocker)
    }

    pub(super) const fn host_args(self) -> [&'static str; 4] {
        match self {
            Self::MacOs | Self::LinuxNative => ["-H", "127.0.0.1", "-P", "5037"],
            Self::LinuxDocker => ["-H", "host.docker.internal", "-P", "5037"],
        }
    }

    const fn binaries(self) -> &'static [&'static str] {
        match self {
            Self::MacOs => &["/opt/homebrew/bin/adb", "/usr/local/bin/adb"],
            Self::LinuxDocker | Self::LinuxNative => &["/usr/bin/adb"],
        }
    }
}

pub(super) fn resolve_endpoint(
    platform: Platform,
    available: impl Fn(&str) -> bool,
) -> Option<Endpoint> {
    let program = platform.binaries().iter().copied().find(|p| available(p))?;
    let [_, host, _, port] = platform.host_args();
    Some(Endpoint {
        program,
        host,
        port,
    })
}
