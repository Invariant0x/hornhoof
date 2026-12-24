//! Minimal domain-agnostic platform contracts for identifiers, schema versions,
//! commands, events and version-safe saves.
//!
//! This module contains no transport, persistence, balance, crew, ship, victory
//! or experience fields. Unknown or incompatible versions are rejected before
//! any state mutation occurs.

use super::FeatureId;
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

fn valid_kind(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let bounded = !bytes.is_empty() && bytes.len() <= MAX_TOKEN_LEN;
    let edges =
        bounded && bytes[0].is_ascii_lowercase() && bytes[bytes.len() - 1].is_ascii_alphanumeric();
    edges
        && !raw.contains("..")
        && !raw.contains("--")
        && bytes.iter().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(*b, b'.' | b'-' | b'_')
        })
}

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn parse(value: &str) -> Option<Self> {
                valid_id(value).then(|| Self(value.to_owned()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_type!(
    /// Unique identifier of an execution or simulation session.
    SessionId
);
id_type!(
    /// Unique idempotency identifier of a submitted command.
    CommandId
);
id_type!(
    /// Unique identifier of a recorded journal event.
    EventId
);
id_type!(
    /// Generic entity identifier free of domain assumptions.
    EntityId
);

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

/// Errors returned while constructing commands or events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    InvalidKind(String),
    InvalidVersion(VersionError),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidKind(kind) => write!(f, "недопустимый вид сообщения: {kind}"),
            Self::InvalidVersion(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Minimal generic command envelope with no domain-specific fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command<P> {
    pub id: CommandId,
    pub session: SessionId,
    pub target: FeatureId,
    pub version: SchemaVersion,
    pub kind: String,
    pub expected_revision: Option<u64>,
    pub issued_at_ms: u64,
    pub payload: P,
}

impl<P> Command<P> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: CommandId,
        session: SessionId,
        target: FeatureId,
        version: SchemaVersion,
        kind: &str,
        expected_revision: Option<u64>,
        issued_at_ms: u64,
        payload: P,
    ) -> Result<Self, ProtocolError> {
        if !valid_kind(kind) {
            return Err(ProtocolError::InvalidKind(kind.to_owned()));
        }
        Ok(Self {
            id,
            session,
            target,
            version,
            kind: kind.to_owned(),
            expected_revision,
            issued_at_ms,
            payload,
        })
    }
}

/// Minimal generic event envelope with no domain-specific fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event<P> {
    pub id: EventId,
    pub seq: u64,
    pub session: SessionId,
    pub source: FeatureId,
    pub command_id: Option<CommandId>,
    pub version: SchemaVersion,
    pub kind: String,
    pub recorded_at_ms: u64,
    pub payload: P,
}

impl<P> Event<P> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: EventId,
        seq: u64,
        session: SessionId,
        source: FeatureId,
        command_id: Option<CommandId>,
        version: SchemaVersion,
        kind: &str,
        recorded_at_ms: u64,
        payload: P,
    ) -> Result<Self, ProtocolError> {
        if !valid_kind(kind) {
            return Err(ProtocolError::InvalidKind(kind.to_owned()));
        }
        Ok(Self {
            id,
            seq,
            session,
            source,
            command_id,
            version,
            kind: kind.to_owned(),
            recorded_at_ms,
            payload,
        })
    }
}

/// Error returned when applying a versioned mutation to a [`SaveEnvelope`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError<E> {
    Version(VersionError),
    Apply(E),
}

/// Versioned save container guaranteeing zero mutation on unknown versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveEnvelope<S> {
    version: SchemaVersion,
    revision: u64,
    state: S,
}

impl<S> SaveEnvelope<S> {
    pub fn new(version: SchemaVersion, state: S) -> Self {
        Self {
            version,
            revision: 0,
            state,
        }
    }

    pub const fn version(&self) -> SchemaVersion {
        self.version
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub const fn state(&self) -> &S {
        &self.state
    }

    pub fn verify_version(&self, policy: VersionPolicy) -> Result<Compatibility, VersionError> {
        policy.check(self.version)
    }

    /// Validates both `self.version` and `incoming_version` against `policy`
    /// before invoking `apply`. When either version is unknown or incompatible,
    /// `apply` is not called and `self` (version, revision and state) remains
    /// completely unchanged.
    pub fn try_apply<F, E>(
        &mut self,
        incoming_version: SchemaVersion,
        policy: VersionPolicy,
        apply: F,
    ) -> Result<Compatibility, UpdateError<E>>
    where
        F: FnOnce(&mut S) -> Result<(), E>,
    {
        self.verify_version(policy).map_err(UpdateError::Version)?;
        let compat = policy
            .check(incoming_version)
            .map_err(UpdateError::Version)?;
        apply(&mut self.state).map_err(UpdateError::Apply)?;
        self.revision = self.revision.saturating_add(1);
        self.version = policy.supported();
        Ok(compat)
    }

    /// Parses and validates a raw version string before invoking `apply`.
    /// Rejects unknown or malformed version strings without touching `self`.
    pub fn try_apply_raw<F, E>(
        &mut self,
        raw_version: &str,
        policy: VersionPolicy,
        apply: F,
    ) -> Result<Compatibility, UpdateError<E>>
    where
        F: FnOnce(&mut S) -> Result<(), E>,
    {
        self.verify_version(policy).map_err(UpdateError::Version)?;
        let (version, _) = policy
            .parse_and_check(raw_version)
            .map_err(UpdateError::Version)?;
        self.try_apply(version, policy, apply)
    }
}
