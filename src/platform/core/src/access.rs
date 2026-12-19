//! Access to one local workspace. No credentials or transport objects cross this boundary.
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub id: String,
    pub name: String,
    pub email: String,
    pub owner: bool,
}

/// Request extension set only inside the server's ProviderPort::call.
/// It is never derived from headers or other caller-supplied input.
#[derive(Clone, Copy, Debug)]
pub struct Delegated;

#[derive(Clone)]
pub struct Access {
    pub user: Option<Principal>,
    pub external: bool,
    pub begin: Arc<dyn Fn(Principal) -> Option<String> + Send + Sync>,
    pub end: Arc<dyn Fn() -> String + Send + Sync>,
}

/// Only the infrastructure can start an external listener. The address
/// controller publishes a verified HTTPS origin, never the tunnel key.
#[derive(Clone, Default)]
pub struct Publication {
    pub port: u16,
    pub configured: Option<String>,
    address: Arc<std::sync::RwLock<Option<Lease>>>,
}

#[derive(Clone)]
struct Lease {
    origin: String,
    start: u128,
}
impl Publication {
    pub fn new(port: u16, configured: Option<String>) -> Self {
        Self {
            port,
            configured,
            ..Self::default()
        }
    }
    pub fn origin(&self) -> Option<String> {
        self.configured.clone().or_else(|| {
            self.address
                .read()
                .ok()?
                .as_ref()
                .map(|lease| lease.origin.clone())
        })
    }
    /// Invitation audiences expire with the lease. Re-using a slug does not
    /// re-enable a URL shared under an older lease.
    pub fn audience(&self) -> Option<String> {
        self.configured.clone().or_else(|| {
            self.address
                .read()
                .ok()?
                .as_ref()
                .map(|lease| format!("{}:{}", lease.origin, lease.start))
        })
    }
    pub fn set(&self, origin: Option<String>) {
        let start = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        if let Ok(mut value) = self.address.write() {
            *value = origin.map(|origin| Lease { origin, start });
        }
    }
}
