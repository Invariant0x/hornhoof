//! What the system gives a slice instead of the file system and the process environment.
//!
//! A slice never reads `std::env`, never names `std::fs` or `tokio::fs` and never builds a path of its own.
//! The trusted build of the host hands each slice one [`Resources`] value made for that slice's public ID
//! (`src/app/server/resources.json`), and the slice uses only that value through its own generated scope
//! (`super::resources()`). What it holds is exactly what the host listed for the ID:
//!
//! * **environment** — only the variables named in the grant, by exact name (no pattern, no base key such as
//!   `APP_DATA_DIR`, no switch made for tests). Anything else is refused, not read as "unset";
//! * **folders** — only the listed kinds of root ([`Root`]), each cut down to a sub-folder and read-only or
//!   read-write. A [`Dir`] opened from a root takes names relative to it; absolute names, `..`, and any symbolic
//!   link on the way are refused at every step (each step is opened with `O_NOFOLLOW` from the folder above, so
//!   a link swapped in after a check does not help);
//! * **temporary space** — [`Resources::scratch`] (a private folder with a stable name, namespaced by the slice)
//!   and [`Resources::temp`] (a unique folder removed on drop). Both lie in `std::env::temp_dir()`;
//! * **programs** — [`Resources::program`] answers where an executable is, from a granted variable or `PATH`.
//!
//! Writes are atomic: the bytes go to a temporary file in the same folder, are synced, then renamed over the
//! target (or linked, for "create only if absent"). This module is the one place that owns the OS and the
//! disk; the platform itself and the host may use it, a slice reaches it only through the host's grant.

use std::{
    ffi::{OsStr, OsString},
    io,
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use crate::ports::door::DoorPort;
pub use std::fs::File as OpenFile;

#[cfg(test)]
mod build_rules;
mod dir;
mod rules;
mod temp;
pub use dir::{Dir, Entry, FolderId, Kind, Lent, Lock, Stat};
pub use rules::Root;
use temp::private_dirs;
pub use temp::{SOCKET_PATH_MAX, TempDir};

fn denied(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message.to_owned())
}

fn errno(error: rustix::io::Errno) -> io::Error {
    match error {
        // `O_NOFOLLOW` meeting a link: refused as a link, never followed.
        rustix::io::Errno::LOOP => denied("a symbolic link is not followed"),
        other => io::Error::from(other),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Names inside a folder
// ---------------------------------------------------------------------------------------------------------------

/// The steps of a relative name. Absolute names, `..`, a drive or root prefix and NUL are refused; `.` is dropped.
fn steps(rel: &Path) -> io::Result<Vec<&OsStr>> {
    let mut out = Vec::new();
    for part in rel.components() {
        match part {
            Component::Normal(name) if !name.as_bytes().contains(&0) => out.push(name),
            Component::CurDir => {}
            _ => return Err(denied("the name must stay inside the folder")),
        }
    }
    Ok(out)
}

fn unique(tag: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    format!(
        ".{tag}.{}.{}.{nanos}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

// ---------------------------------------------------------------------------------------------------------------
// The grant
// ---------------------------------------------------------------------------------------------------------------

/// One folder a slice may use, under a name the slice asks for it by. The host writes these, the slice only
/// names one: the kind of root, a relative sub-folder of it, whether it may write, and (when not empty) the
/// only first-level names inside it the slice may reach.
#[derive(Clone, Copy, Debug)]
pub struct Grant {
    pub name: &'static str,
    pub root: Root,
    pub sub: &'static str,
    pub write: bool,
    pub only: &'static [&'static str],
    /// Where a `Private` grant goes when `HORNHOOF_PRIVATE_DIR` is not set: only `Some(Root::Data)`, and only for
    /// a slice that kept that habit. `None`: the folder is then not found.
    pub fallback: Option<Root>,
}

/// What the host gives one slice. Made only by the host from `resources.json`; the ID is the host's.
#[derive(Clone, Copy)]
pub struct Resources {
    slice: &'static str,
    env: &'static [&'static str],
    grants: &'static [Grant],
    ports: &'static [&'static str],
    lookup: fn(&str) -> Option<OsString>,
    container: bool,
}

impl std::fmt::Debug for Resources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resources")
            .field("slice", &self.slice)
            .field("env", &self.env)
            .field("grants", &self.grants)
            .field("ports", &self.ports)
            .finish()
    }
}

/// The storage prefix of a slice ID (`shared/x` → `x`, `directions/w/x` → `w-x`): the one rule of `storage`.
/// A text that is not a feature ID has none: it is the host's mistake and stops the start.
pub fn prefix_of(slice: &str) -> String {
    let id = app_core::FeatureId::parse(slice)
        .unwrap_or_else(|| panic!("{slice:?} is not a feature ID"));
    crate::storage::slice_storage_prefix(&id)
}

fn process_env(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

fn rule_of(slice: &str, grant: &Grant) -> rules::Rule {
    rules::Rule {
        slice: slice.to_owned(),
        name: grant.name.to_owned(),
        root: grant.root,
        sub: grant.sub.to_owned(),
        write: grant.write,
        only: grant.only.iter().map(|n| (*n).to_owned()).collect(),
        fallback: grant.fallback,
    }
}

/// The grants of different slices never reach the same place (read or write): not equal, not one inside the
/// other, own folders of every slice counted. `all` is every slice of the build with its grants.
pub fn check_disjoint(all: &[(&str, &[Grant])]) -> Result<(), String> {
    let slices: Vec<String> = all.iter().map(|(id, _)| (*id).to_owned()).collect();
    let granted: Vec<rules::Rule> = all
        .iter()
        .flat_map(|(id, grants)| grants.iter().map(|g| rule_of(id, g)))
        .collect();
    rules::check_disjoint(&slices, &granted, &prefix_of)
}

impl Resources {
    /// For the host only (the generated code of `build.rs`, which has already refused the same things at build
    /// time). Refuses a malformed grant: a pattern or base key or test switch as an environment name, a sub-folder
    /// that is not a plain relative name, a whole shared root, a folder granted twice.
    pub fn new(
        slice: &'static str,
        env: &'static [&'static str],
        grants: &'static [Grant],
    ) -> Self {
        Self::new_ported(slice, env, grants, &[])
    }

    /// The one constructor that takes ports, called only by the generated host: no file of a slice may name it (see
    /// `build_rules::own_grant`), however the slice gets hold of the type. `new` gives no port.
    pub fn new_ported(
        slice: &'static str,
        env: &'static [&'static str],
        grants: &'static [Grant],
        ports: &'static [&'static str],
    ) -> Self {
        prefix_of(slice);
        let listed = ports.iter().map(|p| (*p).to_owned()).collect();
        rules::check_ports(&[(slice.to_owned(), listed)]).unwrap_or_else(|e| panic!("{e}"));
        for name in env {
            rules::check_env_rule(name).unwrap_or_else(|e| panic!("{slice}: {e}"));
        }
        for (n, grant) in grants.iter().enumerate() {
            rules::check_grant(&rule_of(slice, grant)).unwrap_or_else(|e| panic!("{e}"));
            assert!(
                grants[..n].iter().all(|g| g.name != grant.name),
                "{slice}: folder {:?} granted twice",
                grant.name
            );
        }
        Self {
            slice,
            env,
            grants,
            ports,
            lookup: process_env,
            container: temp::detect_container(),
        }
    }

    #[cfg(test)]
    fn with_lookup(mut self, lookup: fn(&str) -> Option<OsString>) -> Self {
        self.lookup = lookup;
        self
    }

    pub fn slice(&self) -> &'static str {
        self.slice
    }

    /// What the host granted this slice, for the host's own checks.
    pub fn grants(&self) -> &'static [Grant] {
        self.grants
    }

    /// The door of the machines, for the slice the host granted the port `machine-door`.
    pub fn door(&self) -> io::Result<Arc<dyn DoorPort>> {
        if !self.ports.contains(&"machine-door") {
            return Err(denied(
                "the door of the machines is not granted to this slice",
            ));
        }
        Ok(Arc::new(crate::machine_door::Granted))
    }

    // -- environment ---------------------------------------------------------------------------------------------

    fn allows_env(&self, name: &str) -> bool {
        self.env.contains(&name)
    }

    /// The value of a granted variable (`Ok(None)` when it is unset); a variable not granted is an error.
    pub fn env_os(&self, name: &str) -> io::Result<Option<OsString>> {
        if !self.allows_env(name) {
            return Err(denied("this variable is not granted to the slice"));
        }
        Ok((self.lookup)(name))
    }

    /// Like [`Resources::env_os`], as text; a value that is not UTF-8 reads as unset.
    pub fn env(&self, name: &str) -> io::Result<Option<String>> {
        Ok(self.env_os(name)?.and_then(|v| v.into_string().ok()))
    }

    /// A granted variable that holds a non-empty path.
    pub fn env_path(&self, name: &str) -> io::Result<Option<PathBuf>> {
        Ok(self
            .env_os(name)?
            .filter(|v| !v.is_empty())
            .map(PathBuf::from))
    }

    // -- folders -------------------------------------------------------------------------------------------------

    fn absolute(&self, path: PathBuf) -> io::Result<PathBuf> {
        std::path::absolute(path)
    }

    fn data_root(&self) -> io::Result<PathBuf> {
        let base = (self.lookup)("APP_DATA_DIR")
            .filter(|v| !v.is_empty())
            .map_or_else(|| PathBuf::from("target/local-data"), PathBuf::from);
        self.absolute(base)
    }

    /// The folder name the storage gives a slice's records: the storage's own rule, not a copy of it.
    fn prefix(&self) -> String {
        prefix_of(self.slice)
    }

    fn private_root(&self) -> io::Result<PathBuf> {
        match (self.lookup)("HORNHOOF_PRIVATE_DIR").filter(|v| !v.is_empty()) {
            Some(dir) if Path::new(&dir).is_absolute() => Ok(PathBuf::from(dir)),
            Some(_) => Err(denied("the private folder must be an absolute path")),
            None => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "the private folder is not configured",
            )),
        }
    }

    fn base(&self, root: Root) -> io::Result<PathBuf> {
        let missing = |what: &str| {
            io::Error::new(io::ErrorKind::NotFound, format!("{what} is not configured"))
        };
        match root {
            Root::Own | Root::Data => self.data_root(),
            Root::OwnPrivate | Root::Private => self.private_root(),
            Root::UserTemp => Err(denied("the user's temporary folder has no base")),
            Root::Hulls => (self.lookup)("HORNHOOF_HULLS_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .ok_or_else(|| missing("the hulls folder")),
            Root::System => (self.lookup)("APP_SYSTEM_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .ok_or_else(|| missing("the system store")),
        }
    }

    /// The folder this slice was granted under `name`. A name the host did not grant to this slice is refused.
    /// A root that is not configured is `NotFound` (a `Private` grant goes to the data folder only when it says
    /// so). A writable grant makes its missing folders, mode `0o700` for the ones it makes and nothing changed in
    /// the ones that exist; a read-only one must already exist. Only the base the operator names is made real
    /// (`canonicalize`); the slice's own folder, the sub-folder and every step below go one at a time without
    /// following a link, so a link where a folder should stand is refused.
    pub fn dir(&self, name: &str) -> io::Result<Dir> {
        let Some(grant) = self.grants.iter().find(|g| g.name == name) else {
            return Err(denied("this folder is not granted to the slice"));
        };
        let mut dir = match grant.root {
            Root::UserTemp => temp::open_user_temp(grant.sub)?,
            _ => self.open_grant(grant)?,
        };
        dir.only = grant.only;
        Ok(dir)
    }

    fn open_grant(&self, grant: &Grant) -> io::Result<Dir> {
        let base = match (self.base(grant.root), grant.fallback) {
            (Err(e), Some(Root::Data)) if e.kind() == io::ErrorKind::NotFound => {
                self.data_root()?
            }
            (base, _) => base?,
        };
        let ours = matches!(
            grant.root,
            Root::Own | Root::OwnPrivate | Root::Data | Root::Private
        );
        if grant.write && ours {
            private_dirs(&base)?;
        }
        let root = Dir::open_root(&base, grant.write, &[])?;
        let below = match grant.root {
            Root::Own | Root::OwnPrivate => Path::new(&self.prefix()).join(grant.sub),
            _ => PathBuf::from(grant.sub),
        };
        match (below.as_os_str().is_empty(), grant.write) {
            (true, _) => Ok(root),
            (false, true) => root.sub_create(&below, 0o700),
            (false, false) => root.sub(&below),
        }
    }
}

#[cfg(test)]
mod tests;
