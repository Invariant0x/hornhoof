//! Access to one local workspace. No credentials or transport objects cross this boundary.
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub id: String,
    pub name: String,
    pub email: String,
    pub owner: bool,
}

/// The local listener alone gets peer information. A browser on another origin
/// cannot mint this extension by supplying a Host or forwarding header.
#[derive(Clone, Copy)]
pub struct LocalBrowser;

/// Request extension set only inside the server's ProviderPort::call.
/// It is never derived from headers or other caller-supplied input.
#[derive(Clone, Copy, Debug)]
pub struct Delegated;

/// Request extension set by the server's guard: ends every sign-in of one account, but the one the request
/// itself came with.
#[derive(Clone)]
pub struct SignOut(pub Arc<dyn Fn(&str) + Send + Sync>);

#[derive(Clone)]
pub struct Access {
    pub user: Option<Principal>,
    pub external: bool,
    pub begin: Arc<dyn Fn(Principal) -> Option<String> + Send + Sync>,
    pub end: Arc<dyn Fn() -> String + Send + Sync>,
}

impl Access {
    /// Came by the published address and is not the captain. The captain signed in by their own session is the
    /// captain wherever they come from; `external` alone says only which address the request used.
    pub fn outsider(&self) -> bool {
        self.external && !self.user.as_ref().is_some_and(|u| u.owner)
    }
}

/// Only the infrastructure can start an external listener. The address
/// controller publishes a verified HTTPS origin, never the tunnel key.
#[derive(Clone, Default)]
pub struct Publication {
    pub port: u16,
    pub configured: Option<String>,
    address: Channel,
    alias: Arc<std::sync::RwLock<Option<Channel>>>,
}

type Channel = Arc<std::sync::RwLock<LeaseState>>;

#[derive(Default)]
struct LeaseState {
    active: Option<Lease>,
    last_start: u128,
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
    /// Computers use the permanent transport even after the web address is renamed.
    pub fn transport(&self) -> Self {
        Self {
            port: self.port,
            configured: self.configured.clone(),
            address: self.address.clone(),
            alias: Default::default(),
        }
    }

    /// Switch only after the replacement tunnel has acknowledged its host.
    pub fn set_alias(&self, alias: Option<&Self>) {
        *self.alias.write().unwrap_or_else(|e| e.into_inner()) = alias.map(|a| a.address.clone());
    }

    fn current(&self) -> Channel {
        self.alias
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| self.address.clone())
    }

    pub fn origin(&self) -> Option<String> {
        self.configured.clone().or_else(|| {
            let channel = self.current();
            let state = channel.read().unwrap_or_else(|e| e.into_inner());
            state.active.as_ref().map(|lease| lease.origin.clone())
        })
    }
    /// Invitation audiences expire with the lease. Re-using a slug does not
    /// re-enable a URL shared under an older lease.
    pub fn audience(&self) -> Option<String> {
        self.configured.clone().or_else(|| {
            let channel = self.current();
            let state = channel.read().unwrap_or_else(|e| e.into_inner());
            state
                .active
                .as_ref()
                .map(|lease| format!("{}:{}", lease.origin, lease.start))
        })
    }
    pub fn set(&self, origin: Option<String>) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let mut state = self.address.write().unwrap_or_else(|e| {
            self.address.clear_poison();
            e.into_inner()
        });
        match origin {
            Some(origin) => {
                let start = now.max(state.last_start.saturating_add(1));
                state.last_start = start;
                state.active = Some(Lease { origin, start });
            }
            None => {
                state.active = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_origin_overrides_dynamic_lease() {
        let pub_state = Publication::new(443, Some("https://fixed.example.test".into()));
        assert_eq!(
            pub_state.origin().as_deref(),
            Some("https://fixed.example.test")
        );
        assert_eq!(
            pub_state.audience().as_deref(),
            Some("https://fixed.example.test")
        );
        pub_state.set(Some("https://tunnel.example.test".into()));
        assert_eq!(
            pub_state.origin().as_deref(),
            Some("https://fixed.example.test")
        );
        assert_eq!(
            pub_state.audience().as_deref(),
            Some("https://fixed.example.test")
        );
    }

    #[test]
    fn reusing_same_origin_produces_distinct_strictly_increasing_audiences() {
        let pub_state = Publication::new(0, None);
        assert_eq!(pub_state.origin(), None);
        assert_eq!(pub_state.audience(), None);

        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..32 {
            pub_state.set(Some("https://relay.example.test".into()));
            assert_eq!(
                pub_state.origin().as_deref(),
                Some("https://relay.example.test")
            );
            let aud = pub_state.audience().unwrap();
            assert!(seen.insert(aud.clone()), "duplicate audience: {aud}");
            pub_state.set(None);
            assert_eq!(pub_state.origin(), None);
            assert_eq!(pub_state.audience(), None);
        }
    }

    #[test]
    fn recovers_from_poisoned_lease_lock() {
        let pub_state = Publication::new(0, None);
        pub_state.set(Some("https://before.example.test".into()));
        let clone = pub_state.clone();
        let _ = std::thread::spawn(move || {
            let _guard = clone.address.write().unwrap();
            panic!("simulate panic while holding publication lock");
        })
        .join();
        assert_eq!(
            pub_state.origin().as_deref(),
            Some("https://before.example.test")
        );
        let before_aud = pub_state.audience().unwrap();
        pub_state.set(Some("https://before.example.test".into()));
        assert_ne!(pub_state.audience().unwrap(), before_aud);
    }
}
