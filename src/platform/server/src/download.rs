//! A file from outside, put in place only when its sum is the expected one.

use crate::resources::Dir;
use sha2::{Sha256, Sha512, digest::DynDigest};
use std::{io::Write, path::PathBuf};
use tokio::runtime::Handle;

/// Why nothing was put there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    Download,
    Integrity,
}

/// The file of `url` at `to` in `dir`; `expected` is its sha256 or sha512.
pub async fn download(
    client: &reqwest::Client,
    url: &str,
    expected: Vec<u8>,
    dir: Dir,
    to: PathBuf,
) -> Result<(), Failed> {
    let answer = client.get(url).send().await.map_err(|_| Failed::Download)?;
    let mut answer = answer.error_for_status().map_err(|_| Failed::Download)?;
    let runtime = Handle::current();
    tokio::task::spawn_blocking(move || {
        let mut wrong = false;
        let written = dir.write_with(&to, 0o600, |file| {
            let mut hash: Box<dyn DynDigest> = match expected.len() {
                32 => Box::new(Sha256::default()),
                _ => Box::new(Sha512::default()),
            };
            while let Some(chunk) = runtime
                .block_on(answer.chunk())
                .map_err(std::io::Error::other)?
            {
                hash.update(&chunk);
                file.write_all(&chunk)?;
            }
            wrong = *hash.finalize() != *expected;
            match wrong {
                true => Err(std::io::Error::other("integrity")),
                false => Ok(()),
            }
        });
        written.map_err(|_| match wrong {
            true => Failed::Integrity,
            false => Failed::Download,
        })
    })
    .await
    .map_err(|_| Failed::Download)?
}
