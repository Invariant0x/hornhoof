//! One short-lived local capability issued only to the installation operator.
//! A web request can redeem a link, but cannot mint one.
use crate::storage::Store;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io,
    time::{SystemTime, UNIX_EPOCH},
};

const PATH: &str = "state/owner-link.json";
const TTL: u64 = 600;

#[derive(Deserialize, Serialize)]
struct Grant {
    digest: [u8; 32],
    expires_at: u64,
}
fn now() -> io::Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs())
}
pub fn issue(store: &Store) -> io::Result<String> {
    let mut random = [0u8; 32];
    OsRng
        .try_fill_bytes(&mut random)
        .map_err(|_| io::Error::other("Local login unavailable"))?;
    let token = URL_SAFE_NO_PAD.encode(random);
    let grant = Grant {
        digest: Sha256::digest(token.as_bytes()).into(),
        expires_at: now()? + TTL,
    };
    store.write_json(PATH, &grant).map_err(io::Error::other)?;
    Ok(token)
}

// Membership serialises read and invalidation with its document lock.
#[allow(dead_code)] // Membership is optional in a single-slice build.
pub fn consume(store: &Store, token: &str) -> io::Result<bool> {
    if token.len() != 43 {
        return Ok(false);
    }
    let Some(grant) = store.read_json::<Option<Grant>>(PATH)?.flatten() else {
        return Ok(false);
    };
    if grant.expires_at <= now()?
        || grant.digest != <[u8; 32]>::from(Sha256::digest(token.as_bytes()))
    {
        return Ok(false);
    }
    invalidate(store)?;
    Ok(true)
}
pub fn invalidate(store: &Store) -> io::Result<()> {
    store
        .write_json(PATH, &None::<Grant>)
        .map_err(io::Error::other)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_use_and_newest_only() {
        let dir = std::env::temp_dir().join(format!(
            "local-access-{}-{}",
            std::process::id(),
            now().unwrap()
        ));
        let store = Store::new(dir.clone(), 1024 * 1024);
        let previous = issue(&store).unwrap();
        let current = issue(&store).unwrap();
        assert_eq!(current.len(), 43);
        assert!(
            !std::fs::read_to_string(dir.join(PATH))
                .unwrap()
                .contains(&current)
        );
        assert!(!consume(&store, &previous).unwrap());
        assert!(consume(&store, &current).unwrap());
        assert!(!consume(&store, &current).unwrap());
        store
            .write_json(
                PATH,
                &Grant {
                    digest: Sha256::digest(current.as_bytes()).into(),
                    expires_at: now().unwrap(),
                },
            )
            .unwrap();
        assert!(!consume(&store, &current).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
