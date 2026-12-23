//! Native Rust storage layer with folder confinement, process-wide write
//! serialization, logical quota enforcement, private-volume space accounting,
//! headroom checks, and controlled retention cleanup.
//!
//! # Precise limitation
//!
//! This store enforces a **logical quota** across managed `Store` writes and
//! accounted usage (`APP_DATA_DIR` plus optional `HORNHOOF_PRIVATE_DIR`) within
//! the single installation process. **Docker host disk space cannot be capped
//! by the application for unrestricted files** written directly by external
//! processes or CLI tools, and this module makes **no claim of providing a hard
//! OS or volume-level disk quota**.

mod blobs;
mod coord;
mod lock;
mod pressure;
mod retention;
pub mod seal;
pub(crate) use blobs::FileStamp;
pub use lock::StoreLock;
pub use pressure::{OverLimit, over_limit, start_pressure_monitor};
#[cfg(test)]
mod drain;
#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

use app_core::FeatureId;
use serde::Serialize;
use serde::de::DeserializeOwned;

use coord::{MeasuredTotals, coordinator_for, is_space_error};
#[allow(unused_imports)]
pub use retention::{CleanupReport, RetentionPolicy};

static TMP_COUNTER: OnceLock<AtomicU64> = OnceLock::new();
thread_local! {
    static ACTIVE_STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
}

const MAX_COMPONENT_LEN: usize = 255;
const MAX_DEPTH: usize = 16;
const READ_RETRY_LIMIT: usize = 16;
const TMP_COLLISION_RETRY_LIMIT: usize = 64;
const RESERVED_TOP_DIRS: &[&str] = &["state", "runtime", "cache", "diagnostics", "logs", "tmp"];
const PLATFORM_STATE_STEMS: &[&str] = &["project", "installation", "owner-link"];

fn tmp_counter() -> &'static AtomicU64 {
    TMP_COUNTER.get_or_init(|| {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| (d.as_nanos() as u64) & 0x00FF_FFFF_FFFF_FFFF)
            .unwrap_or(0);
        AtomicU64::new(seed)
    })
}

fn next_tmp_counter() -> u64 {
    tmp_counter().fetch_add(1, Ordering::Relaxed)
}

/// Default logical quota (20 GiB) when `APP_DATA_QUOTA_BYTES` is unset.
pub const DEFAULT_QUOTA_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// Upper bound for `APP_DATA_QUOTA_BYTES` (4096 GiB).
pub const MAX_QUOTA_BYTES: u64 = 4096 * 1024 * 1024 * 1024;

/// Explicit boundary statement exposed in maintenance diagnostics.
#[allow(dead_code)]
pub const LOGICAL_QUOTA_LIMITATION: &str = "Приложение обеспечивает логическую квоту управляемых записей Store и учёт занятого места, но не заменяет жёсткую квоту тома ОС и не ограничивает произвольные файлы на хосте Docker.";

/// Stable machine-readable error classification for storage failures.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreErrorCode {
    QuotaExceeded,
    InvalidPath,
    SymlinkForbidden,
    OwnershipDenied,
    CorruptData,
    NotAFile,
    Io,
}

#[derive(Debug)]
pub enum StoreError {
    Quota,
    OwnershipDenied(String),
    Io(io::Error),
}

impl StoreError {
    #[allow(dead_code)]
    pub fn is_quota(&self) -> bool {
        matches!(self, StoreError::Quota)
    }

    #[allow(dead_code)]
    pub fn code(&self) -> StoreErrorCode {
        match self {
            StoreError::Quota => StoreErrorCode::QuotaExceeded,
            StoreError::OwnershipDenied(_) => StoreErrorCode::OwnershipDenied,
            StoreError::Io(e) if is_space_error(e) => StoreErrorCode::QuotaExceeded,
            StoreError::Io(e) => match e.kind() {
                ErrorKind::InvalidInput => StoreErrorCode::InvalidPath,
                ErrorKind::PermissionDenied => StoreErrorCode::SymlinkForbidden,
                ErrorKind::InvalidData => StoreErrorCode::CorruptData,
                ErrorKind::IsADirectory | ErrorKind::NotADirectory => StoreErrorCode::NotAFile,
                _ => {
                    let msg = e.to_string();
                    if msg.contains("не является файлом") || msg.contains("не является каталогом")
                    {
                        StoreErrorCode::NotAFile
                    } else {
                        StoreErrorCode::Io
                    }
                }
            },
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Quota => write!(
                f,
                "Превышена квота хранилища игры: недостаточно места для сохранения"
            ),
            StoreError::OwnershipDenied(reason) => {
                write!(f, "Отказ владения данными хранилища: {reason}")
            }
            StoreError::Io(e) => write!(f, "Ошибка хранилища игры: {e}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StoreError::Quota | StoreError::OwnershipDenied(_) => None,
            StoreError::Io(e) => Some(e),
        }
    }
}

impl From<io::Error> for StoreError {
    fn from(e: io::Error) -> Self {
        if is_space_error(&e) {
            StoreError::Quota
        } else {
            StoreError::Io(e)
        }
    }
}

/// Snapshot of remaining storage headroom before starting a provider or write.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageHeadroom {
    pub quota_bytes: u64,
    pub data_used_bytes: u64,
    pub private_used_bytes: u64,
    pub total_used_bytes: u64,
    pub atomic_write_reserve_bytes: u64,
    pub available_bytes: u64,
}

#[allow(dead_code)]
impl StorageHeadroom {
    pub fn can_fit(&self, required_bytes: u64) -> bool {
        self.available_bytes >= required_bytes
    }

    fn from_totals(quota_bytes: u64, totals: MeasuredTotals, physical_free: Option<u64>) -> Self {
        let total_used_bytes = totals.total_bytes();
        let atomic_write_reserve_bytes = totals.atomic_write_reserve(quota_bytes);
        // Incomplete accounting (an unreadable private dir) must
        // never be reported as free space.
        let available_bytes = if incomplete(&totals) {
            0
        } else {
            let logical = quota_bytes
                .saturating_sub(total_used_bytes)
                .saturating_sub(atomic_write_reserve_bytes);
            cap_by_physical(logical, atomic_write_reserve_bytes, physical_free)
        };
        Self {
            quota_bytes,
            data_used_bytes: totals.data_bytes,
            private_used_bytes: totals.private_bytes,
            total_used_bytes,
            atomic_write_reserve_bytes,
            available_bytes,
        }
    }
}

/// Non-sensitive storage status summary for maintenance and diagnostics.
/// Never includes file names or paths from `HORNHOOF_PRIVATE_DIR`.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaintenanceInfo {
    pub quota_bytes: u64,
    pub data_used_bytes: u64,
    pub private_used_bytes: u64,
    pub private_dir_configured: bool,
    pub private_dir_unreadable: bool,
    pub total_used_bytes: u64,
    pub atomic_write_reserve_bytes: u64,
    pub available_headroom_bytes: u64,
    /// What the disk itself can still take, whoever filled it; `None` when it cannot be read.
    pub physical_free_bytes: Option<u64>,
    pub last_cleanup: Option<CleanupReport>,
    pub limitation: &'static str,
}

#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    quota_bytes: u64,
    private_dir: Option<PathBuf>,
    retention: RetentionPolicy,
}

impl Store {
    /// Startup entry point: fails fast with a clear message on an invalid
    /// `APP_DATA_QUOTA_BYTES`. Use [`Store::try_configured`] to handle the error.
    pub fn configured() -> Self {
        Self::try_configured().unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn current() -> Self {
        ACTIVE_STORE
            .with(|slot| slot.borrow().clone())
            .unwrap_or_else(Self::configured)
    }

    pub fn scoped<T>(&self, f: impl FnOnce() -> T) -> T {
        struct Guard(Option<Store>);
        impl Drop for Guard {
            fn drop(&mut self) {
                ACTIVE_STORE.with(|slot| *slot.borrow_mut() = self.0.take());
            }
        }
        let prev = ACTIVE_STORE.with(|slot| slot.borrow_mut().replace(self.clone()));
        let _guard = Guard(prev);
        f()
    }

    pub fn try_configured() -> io::Result<Self> {
        let dir = non_empty_env_path("APP_DATA_DIR")
            .unwrap_or_else(|| PathBuf::from("target/local-data"));
        let raw_quota = std::env::var_os("APP_DATA_QUOTA_BYTES");
        let quota = parse_quota(raw_quota.as_deref().map(|v| v.to_str().unwrap_or("?")))?;
        let private_dir = non_empty_env_path("HORNHOOF_PRIVATE_DIR");
        Ok(Self::configured_from(dir, quota, private_dir))
    }

    fn configured_from(dir: PathBuf, quota_bytes: u64, private_dir: Option<PathBuf>) -> Self {
        Store {
            dir,
            quota_bytes,
            private_dir,
            retention: RetentionPolicy::default(),
        }
    }

    pub fn new(dir: PathBuf, quota_bytes: u64) -> Self {
        Store {
            dir,
            quota_bytes,
            private_dir: None,
            retention: RetentionPolicy::default(),
        }
    }

    #[allow(dead_code)]
    pub fn data_dir(&self) -> &Path {
        &self.dir
    }

    /// Claims exclusive ownership of the project directory via an advisory
    /// lock. Creates the root if needed, never follows a symlinked root. The
    /// caller must keep the returned `File` alive for the server lifetime.
    #[allow(dead_code)]
    pub fn claim_server(&self) -> io::Result<File> {
        self.ensure_root()?;
        let file = File::open(&self.dir)?;
        #[cfg(unix)]
        {
            let opened = file.metadata()?;
            let path_meta = fs::symlink_metadata(&self.dir)?;
            if path_meta.file_type().is_symlink()
                || opened.dev() != path_meta.dev()
                || opened.ino() != path_meta.ino()
            {
                return Err(io::Error::new(
                    ErrorKind::PermissionDenied,
                    "Каталог хранилища игры недоступен: символические ссылки запрещены",
                ));
            }
        }
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(fs::TryLockError::WouldBlock) => Err(io::Error::new(
                ErrorKind::WouldBlock,
                "Каталог проекта уже занят другим сервером: остановите его или выберите другой APP_DATA_DIR",
            )),
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }

    /// Attaches a separate private directory whose occupied bytes count against
    /// `quota_bytes`. Files in `private_dir` are never read, logged, or purged.
    #[allow(dead_code)]
    pub fn with_private_dir(mut self, private_dir: PathBuf) -> Self {
        self.private_dir = Some(private_dir);
        self
    }

    /// Overrides retention thresholds (useful for tests and tuned deployments).
    #[allow(dead_code)]
    pub fn with_retention_policy(mut self, policy: RetentionPolicy) -> Self {
        self.retention = policy;
        self
    }

    #[allow(dead_code)]
    pub fn used_bytes(&self) -> io::Result<u64> {
        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();
        let totals = state.measure(&self.dir, self.private_dir.as_deref(), true)?;
        Ok(totals.total_bytes())
    }

    /// Whether the disk itself can take `required_bytes` more, the quota aside: what a CLI is launched under.
    /// The quota holds files; started work and talk go on past it, or nothing would ever be finished or said.
    pub fn disk_has(&self, required_bytes: u64) -> bool {
        self.physical_free()
            .is_none_or(|free| free >= required_bytes)
    }

    /// Measures current headroom under the logical quota after reserving room
    /// for one atomic replacement write.
    #[allow(dead_code)]
    pub fn headroom(&self) -> io::Result<StorageHeadroom> {
        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();
        let totals = state.measure(&self.dir, self.private_dir.as_deref(), true)?;
        Ok(self.headroom_of(totals))
    }

    /// Verifies that at least `required_bytes` of headroom remain before
    /// launching a provider or heavy task (preserving room for one atomic
    /// replacement write). Under pressure, runs one controlled retention pass
    /// before refusing with [`StoreError::Quota`].
    #[allow(dead_code)]
    pub fn ensure_headroom(&self, required_bytes: u64) -> Result<StorageHeadroom, StoreError> {
        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();
        let mut totals = state.measure(&self.dir, self.private_dir.as_deref(), true)?;
        let mut room = self.headroom_of(totals);
        if !incomplete(&totals) && room.can_fit(required_bytes) {
            return Ok(room);
        }
        state.cleanup(
            &self.dir,
            self.private_dir.as_deref(),
            &self.retention,
            SystemTime::now(),
            short_of(totals, &room, required_bytes),
        )?;
        // One standard re-measure after cleanup, even if nothing was removed.
        totals = state.measure(&self.dir, self.private_dir.as_deref(), true)?;
        room = self.headroom_of(totals);
        if !incomplete(&totals) && room.can_fit(required_bytes) {
            Ok(room)
        } else {
            if !incomplete(&totals) {
                state.pending_bytes = required_bytes;
            }
            Err(StoreError::Quota)
        }
    }

    /// Room asked for and not had, `short_by` bytes of it: reported by [`Self::storage_shortfall`] as a refused
    /// write is.
    pub fn short_of_room(&self, short_by: u64) {
        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();
        if let Ok(totals) = state.measure(&self.dir, self.private_dir.as_deref(), true) {
            state.pending_bytes = self
                .headroom_of(totals)
                .available_bytes
                .saturating_add(short_by);
        }
    }

    /// Report a real outstanding refusal, with a fresh per-root measurement and no paths.
    pub fn storage_shortfall(&self) -> Option<(u64, StorageHeadroom)> {
        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();
        let needed = state.pending_bytes;
        if needed == 0 {
            return None;
        }
        let totals = state
            .measure(&self.dir, self.private_dir.as_deref(), true)
            .ok()?;
        if incomplete(&totals) {
            return None;
        }
        let room = self.headroom_of(totals);
        if room.can_fit(needed) {
            state.pending_bytes = 0;
            return None;
        }
        Some((needed, room))
    }

    /// Runs one controlled retention pass strictly inside `self.dir` (stale
    /// `Store` temp files and allowlisted old rotated diagnostics/cache).
    #[cfg(test)]
    pub fn run_maintenance(&self) -> io::Result<CleanupReport> {
        self.cleanup_until(None)
    }

    /// One retention pass that stops once `need` bytes are free; `None` removes all that may go.
    fn cleanup_until(&self, need: Option<u64>) -> io::Result<CleanupReport> {
        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();
        state.cleanup(
            &self.dir,
            self.private_dir.as_deref(),
            &self.retention,
            SystemTime::now(),
            need,
        )
    }

    /// Returns maintenance and quota diagnostics without exposing any file
    /// names or contents from `HORNHOOF_PRIVATE_DIR`.
    #[allow(dead_code)]
    pub fn maintenance_info(&self) -> io::Result<MaintenanceInfo> {
        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();
        let totals = state.measure(&self.dir, self.private_dir.as_deref(), true)?;
        let free = self.physical_free();
        let room = StorageHeadroom::from_totals(self.quota_bytes, totals, free);
        Ok(MaintenanceInfo {
            quota_bytes: self.quota_bytes,
            data_used_bytes: totals.data_bytes,
            private_used_bytes: totals.private_bytes,
            private_dir_configured: self.private_dir.is_some(),
            private_dir_unreadable: totals.private_unreadable,
            total_used_bytes: room.total_used_bytes,
            atomic_write_reserve_bytes: room.atomic_write_reserve_bytes,
            available_headroom_bytes: room.available_bytes,
            physical_free_bytes: free,
            last_cleanup: state.last_cleanup.clone(),
            limitation: LOGICAL_QUOTA_LIMITATION,
        })
    }

    pub(crate) fn read_json<T: DeserializeOwned>(&self, rel: &str) -> io::Result<Option<T>> {
        let parts = validate_rel(rel)?;
        let Some(data) = self.read_confined_bytes(rel, &parts)? else {
            return Ok(None);
        };
        serde_json::from_slice(&data).map(Some).map_err(|e| {
            io::Error::new(
                ErrorKind::InvalidData,
                format!("Повреждённый файл данных «{rel}»: {e}"),
            )
        })
    }

    /// Binds this handle to a single slice's namespace inside `APP_DATA_DIR`.
    /// Refuses binding to a strict subdirectory of any known data root (prevents
    /// bypassing the root coordinator or targeting a sibling slice's folder).
    pub fn for_slice(&self, owner: &str) -> Result<SliceStore, StoreError> {
        let owner_id = parse_owner(owner)?;
        let self_key = coord::normalize_root_key(&self.dir);
        for data_root in known_data_roots() {
            let data_key = coord::normalize_root_key(&data_root);
            if self_key != data_key && self_key.starts_with(&data_key) {
                return Err(StoreError::OwnershipDenied(
                    "нельзя привязать хранилище среза к подкаталогу APP_DATA_DIR".into(),
                ));
            }
        }
        Ok(SliceStore {
            store: self.clone(),
            owner: owner_id,
            private: false,
        })
    }

    /// Opens a slice's dedicated private directory (`<private_root>/<prefix>`).
    /// Refuses symlinks and rejects any symmetric overlap between `private_root`
    /// (or `<private_root>/<prefix>`) and any known `APP_DATA_DIR`.
    pub fn open_private_slice(
        owner: &str,
        private_root: &Path,
        quota_bytes: u64,
    ) -> Result<SliceStore, StoreError> {
        let owner_id = parse_owner(owner)?;
        if private_root.as_os_str().is_empty() {
            return Err(StoreError::OwnershipDenied(
                "не задан приватный каталог среза".into(),
            ));
        }
        let prefix = slice_storage_prefix(&owner_id);
        if RESERVED_TOP_DIRS.contains(&prefix.as_str()) {
            return Err(StoreError::OwnershipDenied(format!(
                "зарезервированный префикс хранилища «{prefix}»"
            )));
        }
        let target = private_root.join(&prefix);
        if let Ok(meta) = fs::symlink_metadata(private_root)
            && meta.file_type().is_symlink()
        {
            return Err(StoreError::Io(symlink_error(
                &private_root.to_string_lossy(),
            )));
        }
        check_private_paths_disjoint_from_data_roots(private_root, &target)?;
        let parent = Store::new(private_root.to_path_buf(), quota_bytes);
        parent.ensure_root().map_err(StoreError::Io)?;
        let store = Store::new(target, quota_bytes);
        store.ensure_root().map_err(StoreError::Io)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&store.dir, fs::Permissions::from_mode(0o700))
                .map_err(StoreError::Io)?;
        }
        Ok(SliceStore {
            store,
            owner: owner_id,
            private: true,
        })
    }

    /// The bytes a record of `value` would take, written as a file is: held by the quota.
    #[cfg(test)]
    pub(crate) fn write_held<T: Serialize>(&self, rel: &str, value: &T) -> Result<(), StoreError> {
        self.write_bytes(rel, &serde_json::to_vec_pretty(value).expect("a value"))
    }

    /// Platform-internal unrestricted write. Slices must write through [`SliceStore`].
    pub(crate) fn write_json<T: Serialize>(&self, rel: &str, value: &T) -> Result<(), StoreError> {
        self.write_json_with_writer(rel, value, write_atomic)
    }

    /// [`Self::write_json`] that also tells the stamp of the file it put in place; `None` when that file
    /// cannot be looked at, which is no failure of the write.
    pub(crate) fn write_json_stamped<T: Serialize>(
        &self,
        rel: &str,
        value: &T,
    ) -> Result<Option<FileStamp>, StoreError> {
        let mut stamp = None;
        self.write_json_with_writer(rel, value, |tmp, target, data| {
            write_atomic(tmp, target, data)?;
            stamp = fs::symlink_metadata(target)
                .ok()
                .filter(|meta| meta.is_file() && meta.len() == data.len() as u64)
                .map(|meta| FileStamp::of(&meta));
            Ok(())
        })?;
        Ok(stamp)
    }

    fn write_json_with_writer<T, F>(
        &self,
        rel: &str,
        value: &T,
        writer: F,
    ) -> Result<(), StoreError>
    where
        T: Serialize,
        F: FnMut(&Path, &Path, &[u8]) -> io::Result<()>,
    {
        validate_rel(rel)?;
        let data = serde_json::to_vec_pretty(value).map_err(|e| {
            StoreError::Io(io::Error::new(
                ErrorKind::InvalidData,
                format!("Не удалось подготовить данные для «{rel}»: {e}"),
            ))
        })?;
        // A record is small and says what happened: the quota holds files, not this.
        self.write_bytes_with_writer(rel, &data, false, writer)
    }

    /// One atomic, quota-accounted replacement of the file at `rel` with `data`. `held`: refused past the quota.
    fn write_bytes_with_writer<F>(
        &self,
        rel: &str,
        data: &[u8],
        held: bool,
        mut writer: F,
    ) -> Result<(), StoreError>
    where
        F: FnMut(&Path, &Path, &[u8]) -> io::Result<()>,
    {
        let parts = validate_rel(rel)?;
        let new_len = data.len() as u64;

        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();

        self.check_root_if_present()?;

        if held && new_len > self.quota_bytes {
            state.pending_bytes = new_len;
            return Err(StoreError::Quota);
        }

        let mut cleaned_for_pressure = false;
        let mut totals = state.measure(&self.dir, self.private_dir.as_deref(), false)?;
        let fits = |t: MeasuredTotals| {
            !incomplete(&t)
                && t.total_bytes()
                    .checked_add(new_len)
                    .is_some_and(|peak| peak <= self.quota_bytes)
        };

        if held && !fits(totals) {
            totals = state.measure(&self.dir, self.private_dir.as_deref(), true)?;
            if !fits(totals) {
                cleaned_for_pressure = true;
                // How far the write is from fitting; unknown after a partial measure.
                let need = (!incomplete(&totals)).then(|| {
                    let peak = totals.total_bytes().saturating_add(new_len);
                    peak.saturating_sub(self.quota_bytes)
                });
                state.cleanup(
                    &self.dir,
                    self.private_dir.as_deref(),
                    &self.retention,
                    SystemTime::now(),
                    need,
                )?;
                totals = state.measure(&self.dir, self.private_dir.as_deref(), true)?;
                if !fits(totals) {
                    if !incomplete(&totals) {
                        state.pending_bytes = new_len;
                    }
                    return Err(StoreError::Quota);
                }
            }
        }

        self.ensure_root()?;
        let mut parent = self.ensure_parents(rel, &parts)?;
        let name = &parts[parts.len() - 1];
        let mut target = parent.join(name);
        let (mut old_existed, mut old_len, mut old_single_link) = inspect_target(rel, &target)?;

        let mut retried_after_enospc = false;
        let mut collision_retries = 0usize;
        loop {
            let counter = next_tmp_counter();
            let tmp = parent.join(format!(".{name}.tmp-{}-{counter}", std::process::id()));
            match writer(&tmp, &target, data) {
                Ok(()) => {
                    sync_dir(&parent);
                    if old_single_link {
                        state.record_write(&self.dir, old_len, old_existed, new_len);
                    } else {
                        state.invalidate();
                    }
                    return Ok(());
                }
                Err(err) => {
                    if err.kind() == ErrorKind::AlreadyExists
                        && collision_retries < TMP_COLLISION_RETRY_LIMIT
                    {
                        collision_retries += 1;
                        continue;
                    }
                    if err.kind() != ErrorKind::AlreadyExists {
                        let _ = fs::remove_file(&tmp);
                    }
                    state.invalidate();
                    if is_space_error(&err) {
                        if !cleaned_for_pressure && !retried_after_enospc {
                            cleaned_for_pressure = true;
                            retried_after_enospc = true;
                            // The disk is full by more than anyone measured.
                            let report = state.cleanup(
                                &self.dir,
                                self.private_dir.as_deref(),
                                &self.retention,
                                SystemTime::now(),
                                None,
                            )?;
                            if report.removed_any() {
                                let fresh =
                                    state.measure(&self.dir, self.private_dir.as_deref(), true)?;
                                if fits(fresh) {
                                    self.ensure_root()?;
                                    parent = self.ensure_parents(rel, &parts)?;
                                    target = parent.join(name);
                                    (old_existed, old_len, old_single_link) =
                                        inspect_target(rel, &target)?;
                                    continue;
                                }
                            }
                        }
                        state.pending_bytes = new_len;
                        return Err(StoreError::Quota);
                    }
                    return Err(StoreError::Io(err));
                }
            }
        }
    }

    fn read_confined_bytes(&self, rel: &str, parts: &[String]) -> io::Result<Option<Vec<u8>>> {
        let Some(mut file) = self.open_confined(rel, parts)? else {
            return Ok(None);
        };
        let len = file.metadata()?.len();
        let mut buf = Vec::with_capacity(len.min(1024 * 1024) as usize);
        file.read_to_end(&mut buf)?;
        Ok(Some(buf))
    }

    /// Opens the regular file at `rel` inside the root: no symlink on the way, and the file
    /// opened is the one that was checked.
    fn open_confined(&self, rel: &str, parts: &[String]) -> io::Result<Option<File>> {
        for _ in 0..READ_RETRY_LIMIT {
            let path = match self.resolve_existing(rel, parts)? {
                Some(p) => p,
                None => return Ok(None),
            };
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => {
                    if m.file_type().is_symlink() {
                        return Err(symlink_error(rel));
                    }
                    if !m.is_file() {
                        return Err(io::Error::other(format!(
                            "Путь «{rel}» не является файлом данных"
                        )));
                    }
                    m
                }
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            };

            let file = match File::open(&path) {
                Ok(f) => f,
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            };

            let opened = file.metadata()?;
            if !opened.is_file() {
                return Err(io::Error::other(format!(
                    "Путь «{rel}» не является файлом данных"
                )));
            }

            #[cfg(unix)]
            if opened.dev() != meta.dev() || opened.ino() != meta.ino() {
                // Either an atomic rename replaced the file concurrently or a
                // symlink was swapped in; re-check before accepting or retrying.
                match fs::symlink_metadata(&path) {
                    Ok(latest) if latest.file_type().is_symlink() => {
                        return Err(symlink_error(rel));
                    }
                    Ok(latest)
                        if latest.is_file()
                            && latest.dev() == opened.dev()
                            && latest.ino() == opened.ino() => {}
                    Ok(_) => continue,
                    Err(e) if e.kind() == ErrorKind::NotFound => continue,
                    Err(e) => return Err(e),
                }
            }

            return Ok(Some(file));
        }

        Err(io::Error::new(
            ErrorKind::Interrupted,
            format!("Файл данных «{rel}» обновился во время чтения, повторите попытку"),
        ))
    }

    fn check_root_if_present(&self) -> io::Result<()> {
        match fs::symlink_metadata(&self.dir) {
            Ok(m) if m.file_type().is_symlink() => Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "Каталог хранилища игры недоступен: символические ссылки запрещены",
            )),
            Ok(m) if !m.is_dir() => Err(io::Error::other(
                "Каталог хранилища игры недоступен: путь не является каталогом",
            )),
            Ok(_) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn ensure_root(&self) -> io::Result<()> {
        self.check_root_if_present()?;
        fs::create_dir_all(&self.dir)?;
        let m = fs::symlink_metadata(&self.dir)?;
        if m.file_type().is_symlink() {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "Каталог хранилища игры недоступен: символические ссылки запрещены",
            ));
        }
        if !m.is_dir() {
            return Err(io::Error::other(
                "Каталог хранилища игры недоступен: путь не является каталогом",
            ));
        }
        Ok(())
    }

    fn resolve_existing(&self, rel: &str, parts: &[String]) -> io::Result<Option<PathBuf>> {
        match fs::symlink_metadata(&self.dir) {
            Ok(m) if m.file_type().is_symlink() => return Err(symlink_error(rel)),
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                return Err(io::Error::other(
                    "Каталог хранилища игры недоступен: путь не является каталогом",
                ));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
        let mut path = self.dir.clone();
        for part in &parts[..parts.len() - 1] {
            path.push(part);
            match fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_symlink() => return Err(symlink_error(rel)),
                Ok(m) if m.is_dir() => {}
                Ok(_) => return Err(not_dir_error(rel)),
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        path.push(&parts[parts.len() - 1]);
        Ok(Some(path))
    }

    fn ensure_parents(&self, rel: &str, parts: &[String]) -> io::Result<PathBuf> {
        let mut path = self.dir.clone();
        for part in &parts[..parts.len() - 1] {
            path.push(part);
            match fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_symlink() => return Err(symlink_error(rel)),
                Ok(m) if m.is_dir() => {}
                Ok(_) => return Err(not_dir_error(rel)),
                Err(e) if e.kind() == ErrorKind::NotFound => match fs::create_dir(&path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                        let m = fs::symlink_metadata(&path)?;
                        if m.file_type().is_symlink() {
                            return Err(symlink_error(rel));
                        }
                        if !m.is_dir() {
                            return Err(not_dir_error(rel));
                        }
                    }
                    Err(e) => return Err(e),
                },
                Err(e) => return Err(e),
            }
        }
        Ok(path)
    }
}

impl Store {
    /// Smallest physical free space among the data and private volumes, or
    /// `None` when no volume could be read (unsupported FS, non-Unix).
    /// Taking the minimum is safe when both paths share one volume.
    fn physical_free(&self) -> Option<u64> {
        [Some(self.dir.as_path()), self.private_dir.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(physical_free_bytes)
            .min()
    }

    fn headroom_of(&self, totals: MeasuredTotals) -> StorageHeadroom {
        StorageHeadroom::from_totals(self.quota_bytes, totals, self.physical_free())
    }
}

/// For tests: the disk takes nothing more under `root` and its `state/`, or takes again. A record is held back
/// by the disk alone, and a folder made earlier takes a write though `root` does not.
#[cfg(any(test, feature = "test-support"))]
pub fn disk_takes(root: &Path, takes: bool) {
    use std::os::unix::fs::PermissionsExt;
    let state = root.join("state");
    fs::create_dir_all(&state).expect("the folder of the records");
    let mode = fs::Permissions::from_mode(if takes { 0o700 } else { 0o500 });
    for dir in [root, &state] {
        fs::set_permissions(dir, mode.clone()).expect("a folder of this test");
    }
}

/// Runtime-confined storage handle bound to a single slice's [`FeatureId`].
/// Every write is checked against the owner's allowed path space before
/// touching disk; platform service files and foreign slice paths fail closed
/// with [`StoreError::OwnershipDenied`].
#[derive(Debug, Clone)]
pub struct SliceStore {
    store: Store,
    owner: FeatureId,
    private: bool,
}

#[allow(dead_code)]
impl SliceStore {
    pub fn short_of_room(&self, short_by: u64) {
        self.store.short_of_room(short_by);
    }

    pub fn owner(&self) -> &FeatureId {
        &self.owner
    }

    pub fn data_dir(&self) -> &Path {
        self.store.data_dir()
    }

    /// Underlying handle for platform services that manage their own fixed path
    /// (such as `owner_link`); exposes no public write method.
    pub fn as_store(&self) -> &Store {
        &self.store
    }

    pub fn with_private_dir(mut self, private_dir: PathBuf) -> Self {
        self.store = self.store.with_private_dir(private_dir);
        self
    }

    pub fn with_retention_policy(mut self, policy: RetentionPolicy) -> Self {
        self.store = self.store.with_retention_policy(policy);
        self
    }

    pub fn scoped<T>(&self, f: impl FnOnce() -> T) -> T {
        self.store.scoped(f)
    }

    pub fn used_bytes(&self) -> io::Result<u64> {
        self.store.used_bytes()
    }

    pub fn headroom(&self) -> io::Result<StorageHeadroom> {
        self.store.headroom()
    }

    pub fn ensure_headroom(&self, required_bytes: u64) -> Result<StorageHeadroom, StoreError> {
        self.store.ensure_headroom(required_bytes)
    }

    pub fn maintenance_info(&self) -> io::Result<MaintenanceInfo> {
        self.store.maintenance_info()
    }

    pub fn read_json<T: DeserializeOwned>(&self, rel: &str) -> io::Result<Option<T>> {
        validate_slice_path(&self.owner, rel, self.private)
            .map_err(|error| io::Error::new(ErrorKind::PermissionDenied, error.to_string()))?;
        let value = self.store.read_json(rel)?;
        if value.is_none()
            && !self.private
            && let Some(legacy) = crate::catalog::legacy_state(self.owner.as_str())
            && rel == format!("state/{}.json", self.owner.storage_prefix())
        {
            return self.store.read_json(legacy);
        }
        Ok(value)
    }

    /// The owner of the clock projects a duration for this same installation.
    pub fn company_elapsed_ms(&self, now: u64, paused: bool) -> Option<u64> {
        if self.private {
            return None;
        }
        crate::catalog::get().elapsed_ms(self, now, paused)
    }

    pub fn write_json<T: Serialize>(&self, rel: &str, value: &T) -> Result<(), StoreError> {
        validate_slice_path(&self.owner, rel, self.private)?;
        self.store.write_json(rel, value)
    }
}

fn parse_owner(owner: &str) -> Result<FeatureId, StoreError> {
    FeatureId::parse(owner).ok_or_else(|| {
        StoreError::OwnershipDenied(format!("недопустимый идентификатор среза «{owner}»"))
    })
}

pub(crate) fn slice_storage_prefix(id: &FeatureId) -> String {
    id.storage_prefix()
}

fn is_platform_service_path(parts: &[String]) -> bool {
    let Some(first) = parts.first().map(String::as_str) else {
        return true;
    };
    if first != "state" && RESERVED_TOP_DIRS.contains(&first) {
        return true;
    }
    if first == "state"
        && let Some(file) = parts.get(1).map(String::as_str)
    {
        return PLATFORM_STATE_STEMS.iter().any(|stem| {
            file == format!("{stem}.json")
                || file
                    .strip_prefix(stem)
                    .is_some_and(|rest| rest.starts_with('.'))
        });
    }
    false
}

fn is_canonical_state_file(name: &str, prefix: &str) -> bool {
    let Some(rest) = name.strip_prefix(prefix) else {
        return false;
    };
    if rest == ".json" {
        return true;
    }
    let Some(suffix) = rest.strip_prefix('.').and_then(|s| s.strip_suffix(".json")) else {
        return false;
    };
    !suffix.is_empty()
        && !suffix.starts_with('.')
        && !suffix.ends_with('.')
        && !suffix.contains("..")
        && suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

fn is_json_leaf(name: &str) -> bool {
    name.strip_suffix(".json")
        .is_some_and(|stem| !stem.is_empty() && !stem.starts_with('.'))
}

fn validate_slice_path(owner: &FeatureId, rel: &str, private: bool) -> Result<(), StoreError> {
    let parts = validate_rel(rel).map_err(|e| {
        StoreError::OwnershipDenied(format!(
            "срез «{}» не имеет доступа к «{rel}»: {e}",
            owner.as_str()
        ))
    })?;
    if is_platform_service_path(&parts) {
        return Err(StoreError::OwnershipDenied(format!(
            "срез «{}» не имеет доступа к служебному пути платформы «{rel}»",
            owner.as_str()
        )));
    }
    if private {
        if parts.len() == 1 && is_json_leaf(&parts[0]) {
            return Ok(());
        }
        return Err(StoreError::OwnershipDenied(format!(
            "приватное хранилище среза «{}» допускает только плоские .json файлы, получено «{rel}»",
            owner.as_str()
        )));
    }
    let prefix = slice_storage_prefix(owner);
    if parts.len() == 2 && parts[0] == "state" && is_canonical_state_file(&parts[1], &prefix) {
        return Ok(());
    }
    if parts.len() >= 2
        && parts[0] == prefix
        && !RESERVED_TOP_DIRS.contains(&parts[0].as_str())
        && is_json_leaf(&parts[parts.len() - 1])
    {
        return Ok(());
    }
    Err(StoreError::OwnershipDenied(format!(
        "срез «{}» не владеет путём «{rel}»",
        owner.as_str()
    )))
}

fn known_data_roots() -> Vec<PathBuf> {
    let mut roots = vec![
        non_empty_env_path("APP_DATA_DIR").unwrap_or_else(|| PathBuf::from("target/local-data")),
    ];
    if let Some(active) = ACTIVE_STORE.with(|slot| slot.borrow().as_ref().map(|s| s.dir.clone())) {
        roots.push(active);
    }
    roots
}

fn roots_overlap(a: &Path, b: &Path) -> bool {
    let ak = coord::normalize_root_key(a);
    let bk = coord::normalize_root_key(b);
    ak == bk || ak.starts_with(&bk) || bk.starts_with(&ak)
}

fn check_private_paths_disjoint_from_data_roots(
    private_root: &Path,
    target: &Path,
) -> Result<(), StoreError> {
    for data_root in known_data_roots() {
        if roots_overlap(private_root, &data_root) || roots_overlap(target, &data_root) {
            return Err(StoreError::OwnershipDenied(
                "приватный каталог среза не может пересекаться с APP_DATA_DIR".into(),
            ));
        }
    }
    Ok(())
}

/// The bytes `ensure_headroom` is short of, with the same reserve for one write; `None` when a cleanup cannot
/// know them: a partial measure, or the disk itself leaving less room than the quota does.
fn short_of(totals: MeasuredTotals, room: &StorageHeadroom, required_bytes: u64) -> Option<u64> {
    let taken = room
        .total_used_bytes
        .saturating_add(room.atomic_write_reserve_bytes);
    let by_quota = room.quota_bytes.saturating_sub(taken);
    if incomplete(&totals) || room.available_bytes < by_quota {
        return None;
    }
    Some(
        taken
            .saturating_add(required_bytes)
            .saturating_sub(room.quota_bytes),
    )
}

/// Lowers (never raises) the logical headroom to the physical free space that
/// remains after the atomic-write reserve. `None` keeps the logical value.
fn cap_by_physical(logical: u64, reserve: u64, physical_free: Option<u64>) -> u64 {
    physical_free.map_or(logical, |free| logical.min(free.saturating_sub(reserve)))
}

/// Usable space for an unprivileged writer, at the kernel's allocation granularity.
#[cfg(unix)]
pub(crate) fn volume_available(st: &rustix::fs::StatVfs) -> u64 {
    let unit = if st.f_frsize == 0 {
        st.f_bsize
    } else {
        st.f_frsize
    };
    st.f_bavail.saturating_mul(unit)
}

/// Bytes available to unprivileged writers on the volume holding `path`, read
/// from the nearest existing ancestor. Read-only; any other failure is skipped.
#[cfg(unix)]
fn physical_free_bytes(path: &Path) -> Option<u64> {
    let mut cur = coord::normalize_root_key(path);
    loop {
        match rustix::fs::statvfs(cur.as_path()) {
            Ok(st) => return Some(volume_available(&st)),
            Err(rustix::io::Errno::NOENT | rustix::io::Errno::NOTDIR) => {
                if !cur.pop() {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
}

#[cfg(not(unix))]
fn physical_free_bytes(_path: &Path) -> Option<u64> {
    None
}

fn incomplete(t: &MeasuredTotals) -> bool {
    t.private_unreadable
}

/// Unset or blank means the default; otherwise an integer in `1..=MAX_QUOTA_BYTES`.
fn parse_quota(raw: Option<&str>) -> io::Result<u64> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(DEFAULT_QUOTA_BYTES);
    };
    match s.parse::<u64>() {
        Ok(v) if (1..=MAX_QUOTA_BYTES).contains(&v) => Ok(v),
        _ => Err(io::Error::new(
            ErrorKind::InvalidInput,
            format!(
                "Недопустимое значение APP_DATA_QUOTA_BYTES: ожидается целое число байт от 1 до {MAX_QUOTA_BYTES}"
            ),
        )),
    }
}

fn non_empty_env_path(name: &str) -> Option<PathBuf> {
    let raw = std::env::var_os(name)?;
    if raw.is_empty() {
        return None;
    }
    if let Some(s) = raw.to_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return None;
        }
        return Some(PathBuf::from(trimmed));
    }
    Some(PathBuf::from(raw))
}

fn validate_rel(rel: &str) -> io::Result<Vec<String>> {
    let invalid = |why: &str| -> io::Error {
        io::Error::new(
            ErrorKind::InvalidInput,
            format!("Недопустимый путь «{rel}»: {why}"),
        )
    };
    if rel.is_empty() {
        return Err(invalid("пустой путь"));
    }
    if rel.contains('\\') {
        return Err(invalid("обратная косая черта запрещена"));
    }
    if rel.starts_with('/') {
        return Err(invalid("абсолютные пути запрещены"));
    }
    let mut parts = Vec::new();
    for seg in rel.split('/') {
        if seg.is_empty() {
            return Err(invalid("пустой элемент пути"));
        }
        if seg == "." || seg == ".." {
            return Err(invalid("выход за пределы хранилища запрещён"));
        }
        if seg.starts_with('.') {
            return Err(invalid("скрытые и служебные имена запрещены"));
        }
        if seg.len() > MAX_COMPONENT_LEN {
            return Err(invalid("слишком длинное имя"));
        }
        if seg.chars().any(|c| c.is_control()) {
            return Err(invalid("управляющие символы запрещены"));
        }
        let mut comps = Path::new(seg).components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(_)), None) => {}
            _ => return Err(invalid("некорректный элемент пути")),
        }
        parts.push(seg.to_string());
    }
    if parts.len() > MAX_DEPTH {
        return Err(invalid("слишком глубокая вложенность"));
    }
    Ok(parts)
}

fn symlink_error(rel: &str) -> io::Error {
    io::Error::new(
        ErrorKind::PermissionDenied,
        format!("Недопустимый путь «{rel}»: символические ссылки запрещены"),
    )
}

fn not_dir_error(rel: &str) -> io::Error {
    io::Error::other(format!(
        "Недопустимый путь «{rel}»: промежуточный элемент не является каталогом"
    ))
}

fn inspect_target(rel: &str, target: &Path) -> Result<(bool, u64, bool), StoreError> {
    match fs::symlink_metadata(target) {
        Ok(m) => {
            if m.file_type().is_symlink() {
                return Err(StoreError::Io(symlink_error(rel)));
            }
            if !m.is_file() {
                return Err(StoreError::Io(io::Error::other(format!(
                    "Путь «{rel}» занят и не является файлом данных"
                ))));
            }
            #[cfg(unix)]
            let single_link = m.nlink() == 1;
            #[cfg(not(unix))]
            let single_link = true;
            Ok((true, m.len(), single_link))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok((false, 0, true)),
        Err(e) => Err(StoreError::Io(e)),
    }
}

fn write_atomic(tmp: &Path, target: &Path, data: &[u8]) -> io::Result<()> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut f = opts.open(tmp)?;
    let result = (|| -> io::Result<()> {
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        fs::rename(tmp, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) {}
