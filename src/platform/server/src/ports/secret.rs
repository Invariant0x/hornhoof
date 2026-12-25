//! The one token a slice keeps in its private folder: `{"token": ...}` in a file only the server's user reads.

use crate::resources::Dir;
use serde::{Deserialize, Serialize};

const FILE: &str = "secret.json";
/// The largest secret file read back: one token with room to spare.
const CAP: usize = 64 * 1024;

#[derive(Serialize, Deserialize, Default)]
struct Secret {
    #[serde(default)]
    token: Option<String>,
}

/// The stored token, if any. A file over the cap is not read.
pub fn read_secret(dir: &Dir) -> Option<String> {
    let bytes = dir.read(FILE).ok()?;
    if bytes.len() > CAP {
        return None;
    }
    serde_json::from_slice::<Secret>(&bytes).ok()?.token
}

/// Replaces the stored token atomically.
pub fn write_secret(dir: &Dir, token: Option<&str>) -> std::io::Result<()> {
    let secret = Secret {
        token: token.map(str::to_owned),
    };
    dir.write(FILE, &serde_json::to_vec(&secret)?, 0o600)
}
