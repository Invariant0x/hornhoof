//! The certificate of the ship's own address: ordered once per name, kept sealed across restarts, renewed in time.
use super::{Result, vault::Vault};
use app_core::access::Publication;
use app_platform::public_tls::{self, Refused};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    future::Future,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;

const AUTHORITY: &str = "https://acme-v02.api.letsencrypt.org/directory";
/// The age at which a certificate is ordered again: a third of the ninety days it holds.
const RENEW: Duration = Duration::from_secs(30 * 24 * 3600);
/// A certificate that cannot be shown: the authority gives five of the same name in a week.
const UNUSABLE: Duration = Duration::from_secs(24 * 3600);
/// Written down before an order: a server that stops in the middle of one does not ask again at once.
const STARTED: Duration = Duration::from_secs(300);

/// The names share one record and one account: one pass over it at a time.
static ONE: Mutex<()> = Mutex::const_new(());

/// Who gives certificates. Tests hand in their own: they never ask the real one.
pub trait Authority: Send + Sync + 'static {
    fn register(&self) -> impl Future<Output = std::result::Result<String, Refused>> + Send;
    fn order(
        &self,
        account: &str,
        host: &str,
    ) -> impl Future<Output = std::result::Result<(String, String), Refused>> + Send;
}

pub struct LetsEncrypt;

impl Authority for LetsEncrypt {
    async fn register(&self) -> std::result::Result<String, Refused> {
        public_tls::register(AUTHORITY).await
    }
    async fn order(
        &self,
        account: &str,
        host: &str,
    ) -> std::result::Result<(String, String), Refused> {
        public_tls::order(account, host).await
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Record {
    account: Option<String>,
    names: BTreeMap<String, Name>,
}

#[derive(Default, Deserialize, Serialize)]
struct Name {
    issued: Option<Issued>,
    /// Seconds since 1970 before which the authority is left alone about this name.
    after: u64,
}

#[derive(Deserialize, Serialize)]
struct Issued {
    chain: String,
    key: String,
    at: u64,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Keeps `host` shown with a certificate for as long as its tunnel is up; the caller ends it with the tunnel.
pub async fn keep(vault: Vault, authority: impl Authority, host: String, publication: Publication) {
    loop {
        let wait = if publication.origin().is_none() {
            STARTED
        } else {
            pass(&vault, &authority, &host).await.unwrap_or_else(|_| {
                eprintln!("public-link: the certificate record cannot be read or saved");
                RENEW
            })
        };
        // The clock may jump while a computer sleeps: look again within the hour.
        tokio::time::sleep(wait.min(Duration::from_secs(3600))).await;
    }
}

/// Shows what is held and orders what is due. Returns how long nothing is left to do.
pub async fn pass(vault: &Vault, authority: &impl Authority, host: &str) -> Result<Duration> {
    let one = ONE.lock().await;
    let mut record: Record = vault.open()?.unwrap_or_default();
    let name = record.names.entry(host.to_owned()).or_default();
    let at = now();
    let mut due = name.after;
    if let Some(issued) = &name.issued
        && public_tls::install(host, &issued.chain, &issued.key).is_ok()
    {
        due = due.max(issued.at + RENEW.as_secs());
    }
    if at < due {
        return Ok(Duration::from_secs(due - at));
    }
    name.after = at + STARTED.as_secs();
    vault.seal(Some(&record))?;
    if record.account.is_none() {
        match authority.register().await {
            Ok(account) => record.account = Some(account),
            Err(refused) => return put_off(vault, record, host, at, refused),
        }
        vault.seal(Some(&record))?;
    }
    let account = record.account.clone().unwrap_or_default();
    drop(one);
    let outcome = authority.order(&account, host).await;
    let _one = ONE.lock().await;
    let done = now();
    let mut record: Record = vault.open()?.unwrap_or_default();
    match outcome {
        Ok((chain, key)) => {
            let sha = match public_tls::install(host, &chain, &key) {
                Ok(sha) => sha,
                Err(error) => {
                    let unusable = Refused {
                        wait: UNUSABLE,
                        why: format!("the certificate cannot be used, {error}"),
                    };
                    return put_off(vault, record, host, done, unusable);
                }
            };
            let name = record.names.entry(host.to_owned()).or_default();
            name.issued = Some(Issued {
                chain,
                key,
                at: done,
            });
            vault.seal(Some(&record))?;
            println!("public-link: certificate for {host}, SHA-256 {sha}");
            Ok(STARTED)
        }
        Err(refused) => put_off(vault, record, host, done, refused),
    }
}

fn put_off(
    vault: &Vault,
    mut record: Record,
    host: &str,
    now: u64,
    refused: Refused,
) -> Result<Duration> {
    eprintln!("public-link: no certificate for {host}: {}", refused.why);
    record.names.entry(host.to_owned()).or_default().after = now + refused.wait.as_secs();
    vault.seal(Some(&record))?;
    Ok(refused.wait)
}

#[cfg(test)]
#[path = "../tests/certificate.rs"]
mod tests;
