//! The identifier of a command, the version of a saved form and the shape of a refusal code.

use std::fmt;

#[cfg(test)]
mod tests;

const MAX_TOKEN_LEN: usize = 64;

/// Whether `code` is a valid refusal code: 1–64 characters of `a-z`, `0-9` and `_`, starting with a letter.
pub fn valid_refusal_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 64
        && code.starts_with(|c: char| c.is_ascii_lowercase())
        && code
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn valid_id(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let bounded = !bytes.is_empty() && bytes.len() <= MAX_TOKEN_LEN;
    let edges = bounded
        && bytes[0].is_ascii_alphanumeric()
        && bytes[bytes.len() - 1].is_ascii_alphanumeric();
    edges
        && !raw.contains("..")
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_' | b'.'))
}

/// Unique idempotency identifier of a submitted command.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(String);

impl CommandId {
    pub fn parse(value: &str) -> Option<Self> {
        valid_id(value).then(|| Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CommandId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Strict `major.minor` schema version (`major >= 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SchemaVersion {
    major: u16,
    minor: u16,
}

impl SchemaVersion {
    pub const fn new(major: u16, minor: u16) -> Option<Self> {
        if major == 0 {
            return None;
        }
        Some(Self { major, minor })
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let (maj, min) = raw.split_once('.')?;
        if maj.is_empty() || min.is_empty() || min.contains('.') {
            return None;
        }
        if !maj.bytes().all(|b| b.is_ascii_digit()) || !min.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if maj.starts_with('0') || (min.len() > 1 && min.starts_with('0')) {
            return None;
        }
        Self::new(maj.parse().ok()?, min.parse().ok()?)
    }

    pub const fn major(self) -> u16 {
        self.major
    }

    pub const fn minor(self) -> u16 {
        self.minor
    }
}

impl fmt::Display for SchemaVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Compatibility outcome for an incoming version against a [`VersionPolicy`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compatibility {
    Exact,
    CompatibleUpgrade {
        from: SchemaVersion,
        to: SchemaVersion,
    },
}

/// Rejection reasons when a version string or schema version is not supported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionError {
    InvalidFormat(String),
    UnknownMajor {
        incoming: SchemaVersion,
        supported: SchemaVersion,
    },
    UnsupportedMinor {
        incoming: SchemaVersion,
        min_minor: u16,
        max_minor: u16,
    },
}

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat(raw) => write!(f, "некорректный формат версии: {raw}"),
            Self::UnknownMajor {
                incoming,
                supported,
            } => write!(
                f,
                "неподдерживаемая основная версия {incoming} (ожидается {}.x)",
                supported.major()
            ),
            Self::UnsupportedMinor {
                incoming,
                min_minor,
                max_minor,
            } => write!(
                f,
                "неподдерживаемая минорная версия {incoming} (допустимо {}.{}..={}.{})",
                incoming.major(),
                min_minor,
                incoming.major(),
                max_minor
            ),
        }
    }
}

impl std::error::Error for VersionError {}

/// Supported version window for a single major protocol or save schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionPolicy {
    supported: SchemaVersion,
    min_minor: u16,
}

impl VersionPolicy {
    pub const fn exact(version: SchemaVersion) -> Self {
        Self {
            supported: version,
            min_minor: version.minor(),
        }
    }

    pub const fn range(major: u16, min_minor: u16, max_minor: u16) -> Option<Self> {
        if major == 0 || min_minor > max_minor {
            return None;
        }
        Some(Self {
            supported: SchemaVersion {
                major,
                minor: max_minor,
            },
            min_minor,
        })
    }

    pub const fn supported(self) -> SchemaVersion {
        self.supported
    }

    pub const fn min_minor(self) -> u16 {
        self.min_minor
    }

    pub fn check(self, incoming: SchemaVersion) -> Result<Compatibility, VersionError> {
        if incoming.major() != self.supported.major() {
            return Err(VersionError::UnknownMajor {
                incoming,
                supported: self.supported,
            });
        }
        if incoming.minor() < self.min_minor || incoming.minor() > self.supported.minor() {
            return Err(VersionError::UnsupportedMinor {
                incoming,
                min_minor: self.min_minor,
                max_minor: self.supported.minor(),
            });
        }
        if incoming == self.supported {
            Ok(Compatibility::Exact)
        } else {
            Ok(Compatibility::CompatibleUpgrade {
                from: incoming,
                to: self.supported,
            })
        }
    }

    pub fn parse_and_check(
        self,
        raw: &str,
    ) -> Result<(SchemaVersion, Compatibility), VersionError> {
        let version =
            SchemaVersion::parse(raw).ok_or_else(|| VersionError::InvalidFormat(raw.to_owned()))?;
        let compat = self.check(version)?;
        Ok((version, compat))
    }
}
