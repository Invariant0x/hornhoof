//! The rules only the host's `build.rs` applies (`#[path]`, like `rules.rs`), with nothing but `std`. The platform
//! compiles this file for its tests alone: at run time it has no file of a slice and no `resources.json` to judge.

use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

/// What a file of a slice may not say, for it builds a grant of its own: the phrase found, if any.
pub fn own_grant(text: &str) -> Option<&'static str> {
    // `new_ported`: the type can be had without its name, so the constructor that gives ports is banned by its own.
    const BANNED: &[&str] = &[
        "Resources::new",
        "resources::Grant",
        "resources::Root",
        "new_ported",
    ];
    BANNED.iter().copied().find(|b| text.contains(b))
}

/// What of a file is read to tell a text from a sound or a model.
const HEAD: u64 = 4096;

/// The phrase of [`own_grant`] in a file of a slice, whatever its name: `include!` and `#[path]` take any. A file
/// whose first 4 KiB are not UTF-8 is no source and is read no further; a letter cut by that border is no error.
pub fn own_grant_in(file: &Path) -> io::Result<Option<&'static str>> {
    let mut source = File::open(file)?;
    let mut bytes = Vec::new();
    (&mut source).take(HEAD).read_to_end(&mut bytes)?;
    if std::str::from_utf8(&bytes).is_err_and(|e| e.error_len().is_some()) {
        return Ok(None);
    }
    source.read_to_end(&mut bytes)?;
    Ok(own_grant(&String::from_utf8_lossy(&bytes)))
}

/// An entry of `resources.json` has only the keys the build reads: a misspelt one grants nothing without a word.
pub fn check_keys(slice: &str, keys: &[&str]) -> Result<(), String> {
    const KEYS: &[&str] = &["env", "dirs", "pins", "ports"];
    match keys.iter().find(|key| !KEYS.contains(key)) {
        Some(key) => Err(format!("{slice}: unknown key {key:?}")),
        None => Ok(()),
    }
}
