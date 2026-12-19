//! Domain-agnostic session runtime: single writer per session, pause-aware
//! simulation clock, durable event journal, optimistic revision control and
//! idempotent command deduplication backed by [`crate::storage::Store`].

pub mod clock;
#[cfg(test)]
mod tests;

use crate::storage::{Store, StoreError};
use app_core::{
    FeatureId,
    protocol::{
        Command, CommandId, Event, EventId, SchemaVersion, SessionId, VersionError, VersionPolicy,
    },
};
use clock::{ClockSnapshot, SimClock};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

/// Durable representation of an applied journal event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEvent {
    pub id: String,
    pub seq: u64,
    pub session: String,
    pub source: String,
    pub command_id: Option<String>,
    pub version: String,
    pub kind: String,
    pub recorded_at_ms: u64,
    pub payload: Value,
}

impl StoredEvent {
    pub fn to_core_event(&self) -> Option<Event<Value>> {
        let cmd_id = match &self.command_id {
            Some(raw) => Some(CommandId::parse(raw)?),
            None => None,
        };
        Event::new(
            EventId::parse(&self.id)?,
            self.seq,
            SessionId::parse(&self.session)?,
            FeatureId::parse(&self.source)?,
            cmd_id,
            SchemaVersion::parse(&self.version)?,
            &self.kind,
            self.recorded_at_ms,
            self.payload.clone(),
        )
        .ok()
    }
}

/// Outcome of submitting a command to a [`SessionRuntime`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubmitOutcome {
    Applied(StoredEvent),
    Duplicate(StoredEvent),
}

impl SubmitOutcome {
    pub fn event(&self) -> &StoredEvent {
        match self {
            Self::Applied(ev) | Self::Duplicate(ev) => ev,
        }
    }
}

/// Errors produced by [`SessionRuntime`] operations.
#[derive(Debug)]
pub enum RuntimeError {
    WriterActive(String),
    SessionMismatch { expected: String, actual: String },
    Version(VersionError),
    Paused,
    RevisionConflict { expected: u64, actual: u64 },
    Rejected(String),
    Storage(StoreError),
    Io(std::io::Error),
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WriterActive(id) => write!(f, "у сеанса {id} уже есть активный писатель"),
            Self::SessionMismatch { expected, actual } => {
                write!(f, "команда адресована сеансу {actual}, ожидался {expected}")
            }
            Self::Version(err) => err.fmt(f),
            Self::Paused => f.write_str("сеанс на паузе"),
            Self::RevisionConflict { expected, actual } => {
                write!(
                    f,
                    "конфликт ревизии: ожидалась {expected}, текущая {actual}"
                )
            }
            Self::Rejected(msg) => f.write_str(msg),
            Self::Storage(err) => err.fmt(f),
            Self::Io(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for RuntimeError {}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PersistedSession {
    version: String,
    revision: u64,
    clock: ClockSnapshot,
    value: Value,
    events: Vec<StoredEvent>,
    dedup: BTreeMap<String, usize>,
}

struct SessionState {
    revision: u64,
    clock: SimClock,
    value: Value,
    events: Vec<StoredEvent>,
    dedup: BTreeMap<String, usize>,
}

impl SessionState {
    fn empty(initial: Value) -> Self {
        Self {
            revision: 0,
            clock: SimClock::new(),
            value: initial,
            events: Vec::new(),
            dedup: BTreeMap::new(),
        }
    }

    fn snapshot(&self, version: SchemaVersion) -> PersistedSession {
        PersistedSession {
            version: version.to_string(),
            revision: self.revision,
            clock: self.clock.snapshot(),
            value: self.value.clone(),
            events: self.events.clone(),
            dedup: self.dedup.clone(),
        }
    }
}

type WriterKey = (PathBuf, String);

fn active_writers() -> &'static Mutex<BTreeSet<WriterKey>> {
    static WRITERS: OnceLock<Mutex<BTreeSet<WriterKey>>> = OnceLock::new();
    WRITERS.get_or_init(|| Mutex::new(BTreeSet::new()))
}

struct WriterClaim {
    key: WriterKey,
}

impl WriterClaim {
    fn acquire(store: &Store, session: &SessionId) -> Result<Self, RuntimeError> {
        let raw = store.data_dir();
        let abs = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(raw))
                .unwrap_or_else(|_| raw.to_path_buf())
        };
        let root = crate::system::canonicalize_existing_prefix(&abs);
        let key = (root, session.as_str().to_owned());
        let mut guard = active_writers().lock().unwrap_or_else(|e| e.into_inner());
        if !guard.insert(key.clone()) {
            return Err(RuntimeError::WriterActive(session.as_str().to_owned()));
        }
        Ok(Self { key })
    }
}

impl Drop for WriterClaim {
    fn drop(&mut self) {
        let mut guard = active_writers().lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&self.key);
    }
}

/// Exclusive single-writer runtime for one session, backed by atomic [`Store`] persistence.
pub struct SessionRuntime {
    store: Store,
    session: SessionId,
    storage_key: String,
    policy: VersionPolicy,
    respect_global_pause: bool,
    inner: Mutex<SessionState>,
    _claim: WriterClaim,
}

impl SessionRuntime {
    /// Opens or initializes an exclusive writer for `session`.
    /// Rejects a second concurrent writer on the same `(store, session)` and rejects
    /// persisted data with an unknown/incompatible version without modifying disk.
    pub fn open(
        store: Store,
        session: SessionId,
        policy: VersionPolicy,
        initial: Value,
    ) -> Result<Arc<Self>, RuntimeError> {
        Self::open_with_options(store, session, policy, initial, false)
    }

    pub fn open_with_global_pause(
        store: Store,
        session: SessionId,
        policy: VersionPolicy,
        initial: Value,
    ) -> Result<Arc<Self>, RuntimeError> {
        Self::open_with_options(store, session, policy, initial, true)
    }

    fn open_with_options(
        store: Store,
        session: SessionId,
        policy: VersionPolicy,
        initial: Value,
        respect_global_pause: bool,
    ) -> Result<Arc<Self>, RuntimeError> {
        let claim = WriterClaim::acquire(&store, &session)?;
        let storage_key = format!("runtime/sessions/{}.json", session.as_str());
        let state = match store
            .read_json::<PersistedSession>(&storage_key)
            .map_err(RuntimeError::Io)?
        {
            Some(saved) => {
                policy
                    .parse_and_check(&saved.version)
                    .map_err(RuntimeError::Version)?;
                SessionState {
                    revision: saved.revision,
                    clock: SimClock::from_snapshot(saved.clock),
                    value: saved.value,
                    events: saved.events,
                    dedup: saved.dedup,
                }
            }
            None => SessionState::empty(initial),
        };
        Ok(Arc::new(Self {
            store,
            session,
            storage_key,
            policy,
            respect_global_pause,
            inner: Mutex::new(state),
            _claim: claim,
        }))
    }

    pub fn session(&self) -> &SessionId {
        &self.session
    }

    pub fn storage_key(&self) -> &str {
        &self.storage_key
    }

    pub fn revision(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revision
    }

    pub fn clock(&self) -> ClockSnapshot {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clock
            .snapshot()
    }

    pub fn state_value(&self) -> Value {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .value
            .clone()
    }

    pub fn events(&self) -> Vec<StoredEvent> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .events
            .clone()
    }

    fn is_paused_since(&self, state: &SessionState, pause_gen: Option<u64>) -> bool {
        state.clock.is_paused() || pause_gen.is_some_and(app_core::pause::paused_since)
    }

    /// Pauses the session simulation clock and persists the updated clock state.
    pub fn pause(&self) -> Result<ClockSnapshot, RuntimeError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.clock.is_paused() {
            return Ok(guard.clock.snapshot());
        }
        let mut next_clock = guard.clock;
        next_clock.pause();
        let mut persisted = guard.snapshot(self.policy.supported());
        persisted.clock = next_clock.snapshot();
        self.store
            .write_json(&self.storage_key, &persisted)
            .map_err(RuntimeError::Storage)?;
        guard.clock = next_clock;
        Ok(guard.clock.snapshot())
    }

    /// Resumes the session simulation clock and persists the updated clock state.
    pub fn resume(&self) -> Result<ClockSnapshot, RuntimeError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.clock.is_paused() {
            return Ok(guard.clock.snapshot());
        }
        let mut next_clock = guard.clock;
        next_clock.resume();
        let mut persisted = guard.snapshot(self.policy.supported());
        persisted.clock = next_clock.snapshot();
        self.store
            .write_json(&self.storage_key, &persisted)
            .map_err(RuntimeError::Storage)?;
        guard.clock = next_clock;
        Ok(guard.clock.snapshot())
    }

    /// Advances the simulation clock by `delta_ms` when unpaused and persists atomically.
    pub fn tick(&self, delta_ms: u64) -> Result<ClockSnapshot, RuntimeError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let pause_gen = self.respect_global_pause.then(app_core::pause::epoch);
        if self.is_paused_since(&guard, pause_gen) {
            return Err(RuntimeError::Paused);
        }
        let mut next_clock = guard.clock;
        let snap = next_clock.advance(delta_ms).ok_or(RuntimeError::Paused)?;
        let mut persisted = guard.snapshot(self.policy.supported());
        persisted.clock = snap;
        if self.is_paused_since(&guard, pause_gen) {
            return Err(RuntimeError::Paused);
        }
        self.store
            .write_json(&self.storage_key, &persisted)
            .map_err(RuntimeError::Storage)?;
        guard.clock = next_clock;
        Ok(snap)
    }

    /// Executes `cmd` through the single writer with version validation, command
    /// deduplication, pause gating, optimistic revision checking and atomic persistence.
    pub fn submit<F>(&self, cmd: &Command<Value>, apply: F) -> Result<SubmitOutcome, RuntimeError>
    where
        F: FnOnce(&mut Value, ClockSnapshot) -> Result<(String, Value), String>,
    {
        self.policy
            .check(cmd.version)
            .map_err(RuntimeError::Version)?;
        if cmd.session != self.session {
            return Err(RuntimeError::SessionMismatch {
                expected: self.session.as_str().to_owned(),
                actual: cmd.session.as_str().to_owned(),
            });
        }

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&idx) = guard.dedup.get(cmd.id.as_str())
            && let Some(existing) = guard.events.get(idx).cloned()
        {
            return Ok(SubmitOutcome::Duplicate(existing));
        }
        let pause_gen = self.respect_global_pause.then(app_core::pause::epoch);
        if self.is_paused_since(&guard, pause_gen) {
            return Err(RuntimeError::Paused);
        }
        if let Some(expected) = cmd.expected_revision
            && expected != guard.revision
        {
            return Err(RuntimeError::RevisionConflict {
                expected,
                actual: guard.revision,
            });
        }

        let mut next_value = guard.value.clone();
        let clock_snap = guard.clock.snapshot();
        let (event_kind, event_payload) =
            apply(&mut next_value, clock_snap).map_err(RuntimeError::Rejected)?;

        let seq = (guard.events.len() as u64).saturating_add(1);
        let event_id = EventId::parse(&format!("ev-{seq}"))
            .ok_or_else(|| RuntimeError::Rejected("некорректный идентификатор события".into()))?;
        let core_event = Event::new(
            event_id,
            seq,
            self.session.clone(),
            cmd.target.clone(),
            Some(cmd.id.clone()),
            self.policy.supported(),
            &event_kind,
            clock_snap.elapsed_ms,
            event_payload,
        )
        .map_err(|err| RuntimeError::Rejected(err.to_string()))?;
        let event = StoredEvent {
            id: core_event.id.as_str().to_owned(),
            seq: core_event.seq,
            session: core_event.session.as_str().to_owned(),
            source: core_event.source.as_str().to_owned(),
            command_id: core_event.command_id.map(|id| id.as_str().to_owned()),
            version: core_event.version.to_string(),
            kind: core_event.kind,
            recorded_at_ms: core_event.recorded_at_ms,
            payload: core_event.payload,
        };

        let mut persisted = guard.snapshot(self.policy.supported());
        persisted.revision = guard.revision.saturating_add(1);
        persisted.value = next_value.clone();
        let event_index = persisted.events.len();
        persisted.events.push(event.clone());
        persisted
            .dedup
            .insert(cmd.id.as_str().to_owned(), event_index);

        if self.is_paused_since(&guard, pause_gen) {
            return Err(RuntimeError::Paused);
        }
        self.store
            .write_json(&self.storage_key, &persisted)
            .map_err(RuntimeError::Storage)?;

        guard.revision = persisted.revision;
        guard.value = next_value;
        guard.events.push(event.clone());
        guard.dedup.insert(cmd.id.as_str().to_owned(), event_index);
        Ok(SubmitOutcome::Applied(event))
    }
}
