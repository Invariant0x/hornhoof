//! `canon/pending.json`: refusals over the hourly limit that are not yet in the chain, by principal. They are kept on
//! disk, so a restart or a kill loses none of them; the next window of the principal, or the next start of the server,
//! writes them as one `suppressed` link.
use app_platform::system::{self, System};
use std::{collections::BTreeMap, fs, io, path::PathBuf};

fn path(system: &System) -> PathBuf {
    system.canon().join("pending.json")
}

/// The counts; a missing or unreadable file is no counts (a refusal that cannot be counted is still refused).
pub fn load(system: &System) -> BTreeMap<String, u64> {
    fs::read(path(system))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn store(system: &System, counts: &BTreeMap<String, u64>) -> io::Result<()> {
    if counts.is_empty() {
        return match fs::remove_file(path(system)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    system::replace_file(
        &path(system),
        &serde_json::to_vec(counts).map_err(io::Error::other)?,
    )
}
