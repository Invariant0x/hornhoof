//! Disposable provider homes. Only confirmed CLI logins are published.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use std::{
    fs::{self, DirBuilder},
    io::ErrorKind,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};
const DIRECTORY: &str = "Provider storage unavailable";

fn random() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    OsRng.try_fill_bytes(&mut bytes).map_err(|_| DIRECTORY)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) struct Scratch(pub(super) PathBuf);
impl Scratch {
    pub(super) fn create(base: &Path) -> Result<Self, String> {
        let root = base.join(format!(".hh-claude-{}", random()?));
        DirBuilder::new()
            .mode(0o700)
            .create(&root)
            .map_err(|_| DIRECTORY)?;
        Ok(Self(root))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn disconnect(home: &Path) -> Result<(), String> {
    match fs::remove_dir_all(home) {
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
        let backup = self.fresh.0.join("prior");
        let old = match fs::rename(&self.target, &backup) {
            Ok(()) => true,
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(_) => return Err(DIRECTORY.into()),
        };
        if fs::rename(self.fresh.0.join("home"), &self.target).is_err() {
            if old && fs::rename(&backup, &self.target).is_err() {
                // Do not delete the only copy of the previous profile.
                std::mem::forget(self.fresh);
            }
            return Err(DIRECTORY.into());
        }
        Ok(())
    }
}
