//! All that is kept of a password: a slow salted hash, written as `salt.hash`.
use super::{Failure, Result};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use rand_core::{OsRng, RngCore};
use ring::pbkdf2::{PBKDF2_HMAC_SHA256, derive, verify};
use std::num::NonZeroU32;

const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();

/// Slow on purpose: never on an async thread, never under the lock of the records.
pub fn hash(password: &str) -> Result<String> {
    let mut salt = [0u8; 16];
    OsRng
        .try_fill_bytes(&mut salt)
        .map_err(|_| Failure::INTERNAL)?;
    let mut out = [0u8; 32];
    derive(
        PBKDF2_HMAC_SHA256,
        ROUNDS,
        &salt,
        password.as_bytes(),
        &mut out,
    );
    Ok(format!(
        "{}.{}",
        STANDARD_NO_PAD.encode(salt),
        STANDARD_NO_PAD.encode(out)
    ))
}

/// With nothing kept the same work is done and the answer is no, so the time tells nothing.
pub fn matches(password: &str, kept: Option<&str>) -> bool {
    let parts = kept.and_then(|kept| {
        let (salt, out) = kept.split_once('.')?;
        Some((
            STANDARD_NO_PAD.decode(salt).ok()?,
            STANDARD_NO_PAD.decode(out).ok()?,
        ))
    });
    let known = parts.is_some();
    let (salt, out) = parts.unwrap_or_else(|| (vec![0; 16], vec![0; 32]));
    let same = verify(
        PBKDF2_HMAC_SHA256,
        ROUNDS,
        &salt,
        password.as_bytes(),
        &out,
    )
    .is_ok();
    same && known
}
