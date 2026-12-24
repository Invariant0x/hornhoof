//! The hardware key of a phone: what makes a phone one record whatever its cable or address. It is made here from the
//! maker of the phone and its hardware serial (`ro.serialno`, else `ro.boot.serialno`; never the name adb gives it) with
//! the key of the project, which the machines of the project give (`project_key`, F69) and which is kept in memory only.
//! The serial does not leave this computer; the key of the project is never written, answered or logged.
use super::{Error, Result};
use ring::hmac;
use std::{
    future::Future,
    pin::Pin,
    sync::{Mutex, MutexGuard},
};

pub(super) type KeyAnswer<'a> = Pin<Box<dyn Future<Output = Result<String>> + Send + 'a>>;
pub(super) trait Keys: Send + Sync {
    /// The hardware key of the phone of this maker whose hardware serial is this, when it can be had without waiting.
    fn key(&self, maker: &str, serial: &str) -> Result<String>;
    /// The same, from where a wait is allowed.
    fn key_async<'a>(&'a self, maker: &'a str, serial: &'a str) -> KeyAnswer<'a> {
        Box::pin(async move { self.key(maker, serial) })
    }
    /// Takes the key of the project (`None`: forgets it) and says whether it is another than before. Keys that are not
    /// made with it take none.
    fn give(&self, _: Option<[u8; 32]>) -> bool {
        false
    }
}
pub(super) const WORDS: &str = "A phone cannot be added yet: its key is made by the machines of the project, and this computer is not connected to them.";
/// The keys made with the key of the project; until it is given there is no key, so no phone is added. No `Debug` and
/// no `Serialize`: what holds the key cannot be printed or written.
#[derive(Default)]
pub(super) struct ProjectKey(Mutex<Option<[u8; 32]>>);
impl ProjectKey {
    fn held(&self) -> MutexGuard<'_, Option<[u8; 32]>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}
impl Keys for ProjectKey {
    fn key(&self, maker: &str, serial: &str) -> Result<String> {
        let key = *self.held();
        fingerprint(&key.ok_or(Error::NoKey)?, maker, serial)
    }
    fn give(&self, key: Option<[u8; 32]>) -> bool {
        let mut held = self.held();
        let another = *held != key;
        *held = key;
        another
    }
}
/// The formula of F69: `hex_lower(HMAC-SHA256(key, maker + "\n" + serial))`, the maker trimmed and ASCII-lowercased, the
/// serial trimmed with its case kept; each of 1 to 128 bytes after the trim and without a line break.
fn fingerprint(key: &[u8; 32], maker: &str, serial: &str) -> Result<String> {
    const MOST: usize = 128;
    let (maker, serial) = (maker.trim(), serial.trim());
    let whole = |part: &str| !part.is_empty() && part.len() <= MOST && !part.contains(['\n', '\r']);
    if !whole(maker) || !whole(serial) {
        return Err(Error::Invalid);
    }
    let message = format!("{}\n{serial}", maker.to_ascii_lowercase());
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), message.as_bytes());
    Ok(tag.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}
