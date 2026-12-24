//! Disposable provider homes. Only confirmed CLI logins are published.
//! Every folder here is reached through the slice's grants (`super::super::resources()`), never by a raw path.
use super::super::Dir;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};
const DIRECTORY: &str = "Provider storage unavailable";
/// A folder outside the provider grants is refused, never replaced by another place.
pub(super) const NOT_GRANTED: &str = "Provider storage not granted";
/// The provider grants a profile home or a staging folder lives in (`resources.json`); `clients`: the shelf,
/// where the trial of a downloaded client has its home.
const GRANTS: [&str; 3] = ["data", "private", "clients"];

fn random() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    OsRng.try_fill_bytes(&mut bytes).map_err(|_| DIRECTORY)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// The granted folder that holds `path`, and the name of `path` inside it. The grant's path is its real one
/// (on a Mac `/private/var/…`), so `path` must be built from a granted folder too; any other path is `None`.
pub(super) fn granted(path: &Path) -> Option<(Dir, PathBuf)> {
    let resources = super::super::resources();
    GRANTS.into_iter().find_map(|name| {
        let dir = resources.dir(name).ok()?;
        let rel = path.strip_prefix(dir.path()).ok()?.to_path_buf();
        Some((dir, rel))
    })
}

/// A disposable folder `.hh-claude-<random>` (mode 0700), removed with everything in it when dropped.
/// `.0` is its absolute path, for a child process; the folder itself is only touched through its parent.
pub(super) struct Scratch(pub(super) PathBuf, Dir, String);
impl Scratch {
    /// A new folder inside `parent`; a test passes the slice's own `resources().temp(…)`.
    pub(super) fn within(parent: &Dir) -> Result<Self, String> {
        Self::make(parent, format!(".hh-claude-{}", random()?))
    }

    /// A folder of a fixed name in `parent`, emptied first: what a killed server left in it goes, and there is
    /// never a second one.
    pub(super) fn named(parent: &Dir, name: String) -> Result<Self, String> {
        let _ = parent.remove_dir_all(&name);
        Self::make(parent, name)
    }

    fn make(parent: &Dir, name: String) -> Result<Self, String> {
        let parent = parent.try_clone().map_err(|_| DIRECTORY)?;
        if parent.exists(&name) {
            return Err(DIRECTORY.into());
        }
        parent.create_dir_all(&name, 0o700).map_err(|_| DIRECTORY)?;
        let path = parent.join(&name).map_err(|_| DIRECTORY)?;
        Ok(Self(path, parent, name))
    }

    /// A new folder in the slice's own temporary space (a CLI's working folder, say).
    pub(super) fn temporary() -> Result<Self, String> {
        let space = super::super::resources()
            .scratch("staging")
            .map_err(|_| DIRECTORY)?;
        Self::within(&space)
    }

    /// A new folder in `base`, a folder of the provider grants (beside a profile home, so that `publish` can
    /// move it into place). A base outside the grants is refused (`NOT_GRANTED`): the caller asked for one place
    /// and never silently gets another; a working folder of its own is `temporary()` or `within()`.
    pub(super) fn create(base: &Path) -> Result<Self, String> {
        match granted(base) {
            Some((dir, rel)) if rel.as_os_str().is_empty() => Self::within(&dir),
            Some((dir, rel)) => Self::within(&dir.sub_create(&rel, 0o700).map_err(|_| DIRECTORY)?),
            None => Err(NOT_GRANTED.into()),
        }
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = self.1.remove_dir_all(&self.2);
    }
}

pub(super) fn disconnect(home: &Path) -> Result<(), String> {
    let (dir, rel) = granted(home).ok_or(DIRECTORY)?;
    match dir.remove_dir_all(&rel) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(DIRECTORY.into()),
    }
}

// Rename only a verified candidate. Failed or cancelled sessions leave
// the original home untouched and the temporary directory is removed.
pub(super) struct Verified {
    pub(super) fresh: Scratch,
    pub(super) target: PathBuf,
}

impl Verified {
    pub(super) fn publish(self) -> Result<(), String> {
        // Both names are taken inside the one granted folder that holds the target.
        let (dir, target) = granted(&self.target).ok_or(DIRECTORY)?;
        let fresh = self
            .fresh
            .0
            .strip_prefix(dir.path())
            .map_err(|_| DIRECTORY)?
            .to_path_buf();
        let backup = fresh.join("prior");
        let old = match dir.rename(&target, &backup) {
            Ok(()) => true,
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(_) => return Err(DIRECTORY.into()),
        };
        if dir.rename(fresh.join("home"), &target).is_err() {
            if old && dir.rename(&backup, &target).is_err() {
                // Do not delete the only copy of the previous profile.
                std::mem::forget(self.fresh);
            }
            return Err(DIRECTORY.into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/staging_tests.rs"]
mod tests;
