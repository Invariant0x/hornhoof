//! Native Rust storage layer with folder confinement, process-wide write
//! serialization, quota accounting, private-volume space accounting and
//! headroom checks.
//!
//! # Precise limitation
//!
//! This store counts a **logical quota** over managed `Store` writes and
//! accounted usage (`APP_DATA_DIR` plus optional `HORNHOOF_PRIVATE_DIR`) within
//! the single installation process. **Docker host disk space cannot be capped
//! by the application for unrestricted files** written directly by external
//! processes or CLI tools, and this module makes **no claim of providing a hard
//! OS or volume-level disk quota**.

mod blobs;
mod coord;
mod full;
mod lock;
mod pressure;
mod room;
pub mod seal;
mod usage;
pub use blobs::FileStamp;
pub use full::Full;
pub use lock::StoreLock;
pub use pressure::{OverLimit, over_limit, start_pressure_monitor};
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use app_core::FeatureId;
use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;
use serde::Serialize;
use serde::de::DeserializeOwned;

use coord::{MeasuredTotals, coordinator_for, is_space_error};
pub use room::CACHE_TAG;

thread_local! {
    static ACTIVE_STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
}

const MAX_COMPONENT_LEN: usize = 255;
const MAX_DEPTH: usize = 16;
const RESERVED_TOP_DIRS: &[&str] = &["state", "runtime", "cache", "diagnostics", "logs", "tmp"];
const PLATFORM_STATE_STEMS: &[&str] = &["project", "installation", "owner-link"];

/// Temporary files are counted from the time of the start: a process ID repeats in a container, and the name must not.
static FIRST_TMP: LazyLock<u64> = LazyLock::new(|| {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_nanos() as u64)
});

fn next_tmp_counter() -> u64 {
    static COUNTER: LazyLock<AtomicU64> = LazyLock::new(|| AtomicU64::new(*FIRST_TMP));
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

/// Whether `file` is `.<name>.tmp-<pid>-<n>` of a server before this one, killed between the write and the rename.
/// One server has the folder, so nobody writes it.
fn left_by_killed(file: &OsStr) -> bool {
    let file = file.to_str().unwrap_or_default();
    let numbers = file
        .rsplit_once(".tmp-")
        .and_then(|(_, at)| at.split_once('-'));
    let former = |n: &str| n.parse::<u64>().is_ok_and(|n| n < *FIRST_TMP);
    file.starts_with('.') && numbers.is_some_and(|(pid, n)| pid.parse::<u32>().is_ok() && former(n))
}

/// Default logical quota (20 GiB) when `APP_DATA_QUOTA_BYTES` is unset.
pub const DEFAULT_QUOTA_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// Upper bound for `APP_DATA_QUOTA_BYTES` (4096 GiB).
pub const MAX_QUOTA_BYTES: u64 = 4096 * 1024 * 1024 * 1024;

/// Stable machine-readable error classification for storage failures.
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
    pub fn is_quota(&self) -> bool {
        matches!(self, StoreError::Quota)
    }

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
                    if msg.contains("is not a data file") || msg.contains("is not a folder") {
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
            StoreError::Quota => write!(f, "Not enough storage space"),
            StoreError::OwnershipDenied(reason) => {
                write!(f, "Storage access refused: {reason}")
            }
            StoreError::Io(e) => write!(f, "Storage error: {e}"),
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

/// What is used and what is free, by one walk of the folders. No file names or paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageHeadroom {
    pub quota_bytes: u64,
    pub data_used_bytes: u64,
    pub private_used_bytes: u64,
    /// The count is partial: see `MeasuredTotals::incomplete`.
    pub incomplete: bool,
    pub total_used_bytes: u64,
    pub atomic_write_reserve_bytes: u64,
    pub available_bytes: u64,
    /// What the disk itself can still take, whoever filled it; `None` when it cannot be read.
    pub physical_free_bytes: Option<u64>,
}

impl StorageHeadroom {
    pub fn can_fit(&self, required_bytes: u64) -> bool {
        self.available_bytes >= required_bytes
    }

    fn from_totals(quota_bytes: u64, totals: MeasuredTotals, physical_free: Option<u64>) -> Self {
        let total_used_bytes = totals.total_bytes();
        let atomic_write_reserve_bytes = totals.atomic_write_reserve(quota_bytes);
        // Incomplete accounting must never be reported as free space.
        let available_bytes = if totals.incomplete {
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
            incomplete: totals.incomplete,
            total_used_bytes,
            atomic_write_reserve_bytes,
            available_bytes,
            physical_free_bytes: physical_free,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    quota_bytes: u64,
    private_dir: Option<PathBuf>,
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
        Ok(Store {
            dir,
            quota_bytes: parse_quota(raw_quota.as_deref().map(|v| v.to_str().unwrap_or("?")))?,
            private_dir: non_empty_env_path("HORNHOOF_PRIVATE_DIR"),
        })
    }

    pub fn new(dir: PathBuf, quota_bytes: u64) -> Self {
        Store {
            dir,
            quota_bytes,
            private_dir: None,
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.dir
    }

    /// Claims exclusive ownership of the project directory via an advisory
    /// lock. Creates the root if needed, never follows a symlinked root. The
    /// caller must keep the returned `File` alive for the server lifetime.
    pub fn claim_server(&self) -> io::Result<File> {
        self.ensure_root()?;
        let file = open_itself(&self.dir)?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(fs::TryLockError::WouldBlock) => Err(io::Error::new(
                ErrorKind::WouldBlock,
                "The project folder is taken by another server: stop it or choose another APP_DATA_DIR",
            )),
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }

    /// Attaches a separate private directory whose occupied bytes count against
    /// `quota_bytes`. Of `private_dir` only what can be fetched again is ever removed.
    pub fn with_private_dir(mut self, private_dir: PathBuf) -> Self {
        self.private_dir = Some(private_dir);
        self
    }

    pub fn used_bytes(&self) -> io::Result<u64> {
        let coord = coordinator_for(&self.dir);
        let totals = coord.measure(&self.dir, self.private_dir.as_deref())?;
        Ok(totals.total_bytes())
    }

    /// Whether the disk itself can take `required_bytes` more, the quota aside: what a CLI is downloaded and
    /// launched under.
    /// The quota holds files; started work and talk go on past it, or nothing would ever be finished or said.
    pub fn disk_has(&self, required_bytes: u64) -> bool {
        self.physical_free()
            .is_none_or(|free| free >= required_bytes)
    }

    /// Measures now, with room for one atomic replacement write set aside.
    fn headroom(&self) -> io::Result<StorageHeadroom> {
        let coord = coordinator_for(&self.dir);
        let totals = coord.measure(&self.dir, self.private_dir.as_deref())?;
        Ok(self.headroom_of(totals))
    }

    /// Room asked for and not had, `short_by` bytes of it: reported by [`Self::storage_shortfall`] as a refused
    /// write is. `waits` says who waits for it and what holds it; it goes with the shortfall. Counted from the
    /// last measure, the one `short_by` was told by.
    pub fn short_of_room(&self, short_by: u64, waits: Option<String>) {
        let coord = coordinator_for(&self.dir);
        let available = self
            .headroom_of(coord.last(self.private_dir.as_deref()))
            .available_bytes;
        let mut state = coord.lock();
        state.pending_bytes = available.saturating_add(short_by);
        state.waits = waits;
    }

    /// What was waited for as told to [`Self::short_of_room`] was had after all: nothing of it is reported.
    pub fn wait_is_over(&self) {
        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();
        if state.waits.take().is_some() {
            state.pending_bytes = 0;
        }
    }

    /// Report a real outstanding refusal, or files past the quota, with no paths. Counted from the last walk,
    /// the monitor's as a rule, with the disk's free space of now; before the first walk it says nothing. This
    /// is asked at every turn of the first officer, who does not wait for a walk of the disk.
    pub fn storage_shortfall(&self) -> Option<(u64, StorageHeadroom, Option<String>)> {
        let coord = coordinator_for(&self.dir);
        let totals = coord.last(self.private_dir.as_deref());
        if totals.incomplete {
            return None;
        }
        let room = self.headroom_of(totals);
        let mut state = coord.lock();
        let needed = state.pending_bytes;
        if needed > 0 && !room.can_fit(needed) {
            return Some((needed, room, state.waits.clone()));
        }
        state.pending_bytes = 0;
        state.waits = None;
        // The quota refuses no write, so what is kept may pass it by itself: that is told the same way.
        let over = totals.total_bytes().checked_sub(self.quota_bytes)?;
        (over > 0).then(|| (room.available_bytes.saturating_add(over), room, None))
    }

    pub(crate) fn read_json<T: DeserializeOwned>(&self, rel: &str) -> io::Result<Option<T>> {
        let Some(mut file) = self.open_confined(rel)? else {
            return Ok(None);
        };
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        serde_json::from_slice(&data).map(Some).map_err(|e| {
            io::Error::new(
                ErrorKind::InvalidData,
                format!("Damaged data file '{rel}': {e}"),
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
                    "a slice store cannot be bound to a subfolder of APP_DATA_DIR".into(),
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
                "the private folder of the slice is not set".into(),
            ));
        }
        let prefix = slice_storage_prefix(&owner_id);
        if RESERVED_TOP_DIRS.contains(&prefix.as_str()) {
            return Err(StoreError::OwnershipDenied(format!(
                "reserved storage prefix '{prefix}'"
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
        fs::set_permissions(&store.dir, fs::Permissions::from_mode(0o700))
            .map_err(StoreError::Io)?;
        Ok(SliceStore {
            store,
            owner: owner_id,
            private: true,
        })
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
        F: FnOnce(&Path, &Path, &[u8]) -> io::Result<()>,
    {
        validate_rel(rel)?;
        let data = serde_json::to_vec_pretty(value).map_err(|e| {
            StoreError::Io(io::Error::new(
                ErrorKind::InvalidData,
                format!("Could not prepare the data for '{rel}': {e}"),
            ))
        })?;
        self.write_bytes_with_writer(rel, &data, writer)
    }

    /// One atomic replacement of the file at `rel` with `data`. The quota refuses no write: what is written
    /// is small and worth keeping, and what gives way is the copies. Only a full disk refuses.
    fn write_bytes_with_writer<F>(
        &self,
        rel: &str,
        data: &[u8],
        writer: F,
    ) -> Result<(), StoreError>
    where
        F: FnOnce(&Path, &Path, &[u8]) -> io::Result<()>,
    {
        let parts = validate_rel(rel)?;
        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();

        self.ensure_root()?;
        let parent = self.ensure_parents(rel, &parts)?;
        let name = &parts[parts.len() - 1];
        let target = parent.join(name);
        inspect_target(rel, &target)?;

        let (pid, counter) = (std::process::id(), next_tmp_counter());
        let tmp = parent.join(format!(".{name}.tmp-{pid}-{counter}"));
        let Err(err) = writer(&tmp, &target, data) else {
            sync_dir(&parent);
            return Ok(());
        };
        // One that was there before is not of this write.
        if err.kind() != ErrorKind::AlreadyExists {
            let _ = fs::remove_file(&tmp);
        }
        if is_space_error(&err) {
            state.pending_bytes = data.len() as u64;
            state.waits = None;
        }
        Err(err.into())
    }

    /// The stamp of the file at `rel`, `None` when there is none: a look that reads nothing of it.
    fn stamp(&self, rel: &str) -> io::Result<Option<FileStamp>> {
        let Some(file) = self.open_confined(rel)? else {
            return Ok(None);
        };
        Ok(Some(FileStamp::of(&file.metadata()?)))
    }

    /// Opens the regular file at `rel` inside the root: no symlink on the way, and none at its end.
    fn open_confined(&self, rel: &str) -> io::Result<Option<File>> {
        let Some(path) = self.resolve_existing(rel, &validate_rel(rel)?)? else {
            return Ok(None);
        };
        let file = match open_itself(&path) {
            Err(Errno::NOENT) => return Ok(None),
            Err(Errno::LOOP) => return Err(symlink_error(rel)),
            opened => opened?,
        };
        if !file.metadata()?.is_file() {
            return Err(io::Error::other(format!("Path '{rel}' is not a data file")));
        }
        Ok(Some(file))
    }

    fn ensure_root(&self) -> io::Result<()> {
        if fs::symlink_metadata(&self.dir).is_err() {
            fs::create_dir_all(&self.dir)?;
        }
        check_root(&fs::symlink_metadata(&self.dir)?)
    }

    fn resolve_existing(&self, rel: &str, parts: &[String]) -> io::Result<Option<PathBuf>> {
        match fs::symlink_metadata(&self.dir) {
            Ok(m) => check_root(&m)?,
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
            match fs::create_dir(&path) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                made => {
                    made?;
                    continue;
                }
            }
            let there = fs::symlink_metadata(&path)?;
            if there.is_symlink() {
                return Err(symlink_error(rel));
            }
            if !there.is_dir() {
                return Err(not_dir_error(rel));
            }
        }
        Ok(path)
    }
}

impl Store {
    /// Smallest physical free space among the data and private volumes, or
    /// `None` when no volume could be read (unsupported FS).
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

impl SliceStore {
    pub fn short_of_room(&self, short_by: u64, waits: Option<String>) {
        self.store.short_of_room(short_by, waits);
    }

    pub fn wait_is_over(&self) {
        self.store.wait_is_over();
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

    pub fn scoped<T>(&self, f: impl FnOnce() -> T) -> T {
        self.store.scoped(f)
    }

    pub fn used_bytes(&self) -> io::Result<u64> {
        self.store.used_bytes()
    }

    /// See [`FileStamp`].
    pub fn stamp(&self, rel: &str) -> io::Result<Option<FileStamp>> {
        validate_slice_path(&self.owner, rel, self.private)
            .map_err(|error| io::Error::new(ErrorKind::PermissionDenied, error.to_string()))?;
        self.store.stamp(rel)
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
    FeatureId::parse(owner)
        .ok_or_else(|| StoreError::OwnershipDenied(format!("slice id '{owner}' is not allowed")))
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
            "slice '{}' has no access to '{rel}': {e}",
            owner.as_str()
        ))
    })?;
    if is_platform_service_path(&parts) {
        return Err(StoreError::OwnershipDenied(format!(
            "slice '{}' has no access to the platform's own path '{rel}'",
            owner.as_str()
        )));
    }
    if private {
        if parts.len() == 1 && is_json_leaf(&parts[0]) {
            return Ok(());
        }
        return Err(StoreError::OwnershipDenied(format!(
            "the private store of slice '{}' takes only flat .json files, got '{rel}'",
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
        "slice '{}' does not own path '{rel}'",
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
                "the private folder of a slice cannot overlap APP_DATA_DIR".into(),
            ));
        }
    }
    Ok(())
}

/// Lowers (never raises) the logical headroom to the physical free space that
/// remains after the atomic-write reserve. `None` keeps the logical value.
fn cap_by_physical(logical: u64, reserve: u64, physical_free: Option<u64>) -> u64 {
    physical_free.map_or(logical, |free| logical.min(free.saturating_sub(reserve)))
}

/// Usable space for an unprivileged writer, at the kernel's allocation granularity.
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
fn physical_free_bytes(path: &Path) -> Option<u64> {
    let mut cur = coord::normalize_root_key(path);
    loop {
        match rustix::fs::statvfs(cur.as_path()) {
            Ok(st) => return Some(volume_available(&st)),
            Err(Errno::NOENT | Errno::NOTDIR) => {
                if !cur.pop() {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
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
                "Invalid APP_DATA_QUOTA_BYTES: expected a whole number of bytes from 1 to {MAX_QUOTA_BYTES}"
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
            format!("Invalid path '{rel}': {why}"),
        )
    };
    if rel.is_empty() {
        return Err(invalid("empty path"));
    }
    if rel.contains('\\') {
        return Err(invalid("backslashes are not allowed"));
    }
    if rel.starts_with('/') {
        return Err(invalid("absolute paths are not allowed"));
    }
    let mut parts = Vec::new();
    for seg in rel.split('/') {
        if seg.is_empty() {
            return Err(invalid("empty path element"));
        }
        if seg == "." || seg == ".." {
            return Err(invalid("leaving the store is not allowed"));
        }
        if seg.starts_with('.') {
            return Err(invalid("hidden and service names are not allowed"));
        }
        if seg.len() > MAX_COMPONENT_LEN {
            return Err(invalid("the name is too long"));
        }
        if seg.chars().any(|c| c.is_control()) {
            return Err(invalid("control characters are not allowed"));
        }
        let mut comps = Path::new(seg).components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(_)), None) => {}
            _ => return Err(invalid("invalid path element")),
        }
        parts.push(seg.to_string());
    }
    if parts.len() > MAX_DEPTH {
        return Err(invalid("nested too deep"));
    }
    Ok(parts)
}

/// The folder of a store is a folder itself, never a link to one.
fn check_root(meta: &fs::Metadata) -> io::Result<()> {
    if meta.is_symlink() {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "The storage folder is unavailable: symbolic links are not allowed",
        ));
    }
    if !meta.is_dir() {
        return Err(io::Error::other(
            "The storage folder is unavailable: the path is not a folder",
        ));
    }
    Ok(())
}

/// Opens what lies at `path` itself, never what a link there leads to, and waits for no other end of a pipe.
fn open_itself(path: &Path) -> Result<File, Errno> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    rustix::fs::open(path, flags, Mode::empty()).map(File::from)
}

fn symlink_error(rel: &str) -> io::Error {
    io::Error::new(
        ErrorKind::PermissionDenied,
        format!("Invalid path '{rel}': symbolic links are not allowed"),
    )
}

fn not_dir_error(rel: &str) -> io::Error {
    io::Error::other(format!(
        "Invalid path '{rel}': an element on the way is not a folder"
    ))
}

/// Refuses to write over a link or a folder.
fn inspect_target(rel: &str, target: &Path) -> Result<(), StoreError> {
    match fs::symlink_metadata(target) {
        Ok(m) if m.file_type().is_symlink() => Err(StoreError::Io(symlink_error(rel))),
        Ok(m) if !m.is_file() => Err(StoreError::Io(io::Error::other(format!(
            "Path '{rel}' is taken and is not a data file"
        )))),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(StoreError::Io(e)),
    }
}

fn write_atomic(tmp: &Path, target: &Path, data: &[u8]) -> io::Result<()> {
    let mut new = OpenOptions::new();
    let mut file = new.write(true).create_new(true).mode(0o600).open(tmp)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(tmp, target)
}

fn sync_dir(dir: &Path) {
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
}
