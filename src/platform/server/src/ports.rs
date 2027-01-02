//! The ports of the platform: what a slice holds instead of doing a thing itself. [`door`] is the door of the machines,
//! reached through `Resources::door()`. The rest of this file is the in-process way for one slice to call another
//! slice's HTTP API without importing it.
//!
//! The platform names no slice here: what may be called, with what body and as whom, is declared by the
//! slice that serves the API (`Facts::ports`). A call the owner did not declare is refused.

pub mod channel;
pub mod company;
pub mod door;
pub mod incoming;
/// F96: what a slice may ask of the installation's updates.
pub mod update {
    pub use crate::update::{
        after_ready, check, follow, hold, install_now, leave, set_auto, status, world, world_again,
        world_failure, world_percent,
    };
}
pub mod linking;
/// The crew takes a person who has just joined: shared/crew gives the way, shared/membership asks.
pub mod crew {
    use app_core::access::Principal;
    use serde_json::Value;
    use std::sync::{OnceLock, RwLock};
    static JOIN: OnceLock<fn(&Principal)> = OnceLock::new();
    /// Who is told of a saved record: its key, and what the slice does with it as it was and as it is.
    type Told = (&'static str, fn(&Value, &Value));
    static SAVED: RwLock<Vec<Told>> = RwLock::new(Vec::new());

    /// `told` is called after each save of the record `key` with the record as it was read before and as it is
    /// read now. It is called by whoever saves, so it only hands the work on.
    pub fn on_saved(key: &'static str, told: fn(&Value, &Value)) {
        if let Ok(mut all) = SAVED.write() {
            all.push((key, told));
        }
    }

    /// Tells those who asked for `key` of a save that is not of a document: they get no values.
    pub fn saved(key: &str) {
        for told in told_of(key) {
            told(&Value::Null, &Value::Null);
        }
    }

    pub(crate) fn told_of(key: &str) -> Vec<fn(&Value, &Value)> {
        let all = SAVED.read().map(|all| all.clone()).unwrap_or_default();
        all.into_iter()
            .filter(|(of, _)| *of == key)
            .map(|(_, told)| told)
            .collect()
    }

    pub fn give(join: fn(&Principal)) {
        let _ = JOIN.set(join);
    }

    /// Nothing where the crew is not built: they are written in with the first thing they save of it.
    pub fn join(person: &Principal) {
        if let Some(join) = JOIN.get() {
            join(person);
        }
    }
}
/// The round of the dispatcher: shared/operations gives it, the one timer of the ship in shared/inbox calls it. A port
/// and not an operation: the round asks the inbox, and slices form no ring.
pub mod round {
    use std::sync::OnceLock;
    static ROUND: OnceLock<fn()> = OnceLock::new();

    pub fn give(round: fn()) {
        let _ = ROUND.set(round);
    }

    /// Blocks. Nothing in a build without the dispatcher.
    pub fn go() {
        if let Some(round) = ROUND.get() {
            round();
        }
    }
}
/// On whose letters an agent works now, as `askers` of the mailbox says it: shared/inbox gives the way. A port and not
/// an operation, for the slice the inbox itself reaches (shared/vault): slices form no ring.
pub mod askers {
    use serde_json::Value;
    use std::sync::OnceLock;
    static WAY: OnceLock<fn(&str) -> Option<Value>> = OnceLock::new();

    pub fn give(way: fn(&str) -> Option<Value>) {
        let _ = WAY.set(way);
    }

    /// None in a build without the mailbox and when it does not answer: nobody's rights then.
    pub fn ask(agent: &str) -> Option<Value> {
        WAY.get()?(agent)
    }
}
/// The tool call now answered on this thread: `shared` tools that wait for long ask whether it was broken off.
pub mod call {
    use std::{cell::RefCell, sync::Arc, sync::atomic::AtomicBool, sync::atomic::Ordering};
    thread_local!(static GONE: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) });

    /// Set when dropped: held by what waits for the answer, so that its end by any road is seen.
    pub struct Waiting(pub Arc<AtomicBool>);
    impl Drop for Waiting {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    /// Runs `answer` as the call whose end `gone` tells.
    pub fn within<T>(gone: Arc<AtomicBool>, answer: impl FnOnce() -> T) -> T {
        GONE.set(Some(gone));
        let said = answer();
        GONE.set(None);
        said
    }

    pub fn broken() -> bool {
        GONE.with_borrow(|gone| gone.as_ref().is_some_and(|g| g.load(Ordering::Relaxed)))
    }
}

/// The files at an agent's, on whichever computer it sits: shared/terminals gives the way, the tools of the ship
/// lay a file there or take one from there. Both block.
pub mod agent_files {
    use std::sync::OnceLock;
    /// The path the file got beside the agent's work, or why it could not be laid there, in words for the agent.
    pub type Laid = Result<String, &'static str>;
    /// The name and the bytes of a file, or why it cannot be taken, in words for the agent.
    pub type Taken = Result<(String, Vec<u8>), &'static str>;
    type Lay = Box<dyn Fn(&str, &str, &[u8]) -> Laid + Send + Sync>;
    type Fetch = Box<dyn Fn(&str, &str) -> Taken + Send + Sync>;
    static WAY: OnceLock<(Lay, Fetch)> = OnceLock::new();

    pub fn give(
        lay: impl Fn(&str, &str, &[u8]) -> Laid + Send + Sync + 'static,
        fetch: impl Fn(&str, &str) -> Taken + Send + Sync + 'static,
    ) {
        let _ = WAY.set((Box::new(lay), Box::new(fetch)));
    }

    pub fn lay(agent: &str, name: &str, bytes: &[u8]) -> Laid {
        (WAY.get().ok_or("Your computer is not ready yet.")?.0)(agent, name, bytes)
    }

    pub fn fetch(agent: &str, path: &str) -> Taken {
        (WAY.get().ok_or("Your computer is not ready yet.")?.1)(agent, path)
    }
}
/// What another ship wants done for its agent that sits at this computer: shared/machines brings it, shared/terminals
/// does it. Blocks.
pub mod far_agent {
    use serde_json::Value;
    use std::sync::OnceLock;
    static WAY: OnceLock<fn(&Value) -> Value> = OnceLock::new();

    pub fn give(way: fn(&Value) -> Value) {
        let _ = WAY.set(way);
    }

    pub fn ask(wanted: &Value) -> Option<Value> {
        WAY.get().map(|way| way(wanted))
    }
}
/// F64: the vault of the ship, for an installation that joined one: shared/machines gives the way, shared/vault asks.
pub mod ship_vault {
    use serde_json::Value;
    use std::{future::Future, pin::Pin, sync::OnceLock};
    /// The status and the body the ship's vault answers with.
    pub type Answer = Pin<Box<dyn Future<Output = (u16, Value)> + Send>>;
    type Ask = Box<dyn Fn(Value) -> Option<Answer> + Send + Sync>;
    static SHIP: OnceLock<Ask> = OnceLock::new();

    pub fn give(ask: impl Fn(Value) -> Option<Answer> + Send + Sync + 'static) {
        let _ = SHIP.set(Box::new(ask));
    }

    /// None: this installation joined no ship, and its own book is the vault.
    pub fn ask(input: Value) -> Option<Answer> {
        SHIP.get()?(input)
    }
}
pub mod secret;

use app_core::access::{Access, Delegated};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use serde_json::Value;
use tower::ServiceExt;

/// Whose rights a call carries.
pub enum Caller {
    /// The verified access of the person on whose behalf the slice calls.
    Access(Access),
    /// The installation acting for a paired machine.
    Delegated,
}

#[derive(Clone)]
pub struct Port {
    router: Router,
    checked: bool,
}

impl Port {
    pub fn new(router: Router) -> Self {
        Self {
            router,
            checked: true,
        }
    }

    /// A port that skips the owner's list of allowed calls, for tests of a client slice against a stand-in
    /// server in a build that holds only that client.
    #[cfg(any(test, feature = "test-support"))]
    pub fn unchecked(router: Router) -> Self {
        Self {
            router,
            checked: false,
        }
    }

    /// Calls `/api/<owner>/<sub>`. `body` is the JSON the call carries, if any.
    pub async fn call(
        &self,
        owner: &str,
        method: Method,
        sub: &str,
        caller: Caller,
        body: Option<Value>,
    ) -> Result<(StatusCode, Value), StatusCode> {
        let sub = sub.trim();
        let route = if self.checked {
            match crate::catalog::get().port_route(owner, &method, sub, body.is_some()) {
                Some(Ok(route)) => Some(route),
                Some(Err(())) => return Err(StatusCode::BAD_REQUEST),
                None => return Err(StatusCode::FORBIDDEN),
            }
        } else {
            None
        };
        if let Some(route) = &route
            && (route.acting == crate::facts::Acting::Delegated)
                != matches!(caller, Caller::Delegated)
        {
            return Err(StatusCode::FORBIDDEN);
        }
        let mut request = Request::builder()
            .method(method)
            .header("host", "127.0.0.1");
        let mut payload = String::new();
        if let Some(route) = &route {
            if let Some(allow) = route.allow
                && body.as_ref().is_some_and(|b| !allow(b))
            {
                return Err(StatusCode::FORBIDDEN);
            }
            if let (Some(headers), Some(body)) = (route.headers, &body) {
                for (name, value) in headers(body)? {
                    request = request.header(name, value);
                }
            }
            if route.body == crate::facts::PortBody::Json {
                payload = body.as_ref().map(Value::to_string).unwrap_or_default();
            }
            if payload.len() > route.max_body {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
        } else if let Some(body) = &body {
            payload = body.to_string();
        }
        request = request
            .header("x-hornhoof", "bridge")
            .header("accept", "application/json");
        if !payload.is_empty() {
            request = request.header("content-type", "application/json");
        }
        let address = if sub.is_empty() {
            format!("/api/{owner}")
        } else {
            format!("/api/{owner}/{sub}")
        };
        let mut request = request
            .uri(address)
            .body(Body::from(payload))
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        match caller {
            Caller::Access(access) => {
                request.extensions_mut().insert(access);
            }
            Caller::Delegated => {
                request.extensions_mut().insert(Delegated);
            }
        }
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .map_err(|_| StatusCode::BAD_GATEWAY)?;
        let status = response.status();
        // No route: an unchecked port of a test.
        let limit = route.map_or(usize::MAX, |r| r.max_response);
        let bytes = to_bytes(response.into_body(), limit)
            .await
            .map_err(|_| StatusCode::BAD_GATEWAY)?;
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_GATEWAY)?
        };
        Ok((status, value))
    }
}
