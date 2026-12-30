//! The one way the ship seals what it keeps: AES-256-GCM, bound to a purpose. The key is its caller's.
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use rand_core::{OsRng, RngCore};

const NONCE: usize = 12;

/// A random nonce, then the ciphertext with its tag. `None`: the key is not 32 bytes, or no randomness.
pub fn seal(key: &[u8], aad: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let mut out = vec![0u8; NONCE];
    OsRng.try_fill_bytes(&mut out).ok()?;
    let sealed = cipher
        .encrypt(Nonce::from_slice(&out), Payload { msg: data, aad })
        .ok()?;
    out.extend_from_slice(&sealed);
    Some(out)
}

/// What [`seal`] made. `None`: another key or purpose, or the bytes were changed.
pub fn open(key: &[u8], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let (nonce, data) = sealed.split_at_checked(NONCE)?;
    cipher
        .decrypt(Nonce::from_slice(nonce), Payload { msg: data, aad })
        .ok()
}
