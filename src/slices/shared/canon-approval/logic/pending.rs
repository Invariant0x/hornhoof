//! `canon/pending.json`: refusals over the hourly limit that are not yet in the chain, by principal. They are kept on
//! disk, so a restart or a kill loses none of them; the next window of the principal, or the next start of the server,
//! writes them as one `suppressed` link.
use app_platform::system;
use std::{collections::BTreeMap, io};

use super::super::Dir;

const FILE: &str = "pending.json";

/// The counts; a missing or unreadable file is no counts (a refusal that cannot be counted is still refused).
pub fn load(canon: &Dir) -> BTreeMap<String, u64> {
    canon
        .read(FILE)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn store(canon: &Dir, counts: &BTreeMap<String, u64>) -> io::Result<()> {
    if counts.is_empty() {
        return match canon.remove_file(FILE) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    system::replace_file(
        &canon.join(FILE)?,
        &serde_json::to_vec(counts).map_err(io::Error::other)?,
    )
}
