//! The ports of the platform: what a slice holds instead of doing a thing itself. [`door`] is the door of the machines,
//! reached through `Resources::door()`. The rest of this file is the in-process way for one slice to call another
//! slice's HTTP API without importing it.
//!
//! The platform names no slice here: what may be called, with what body and as whom, is declared by the
//! slice that serves the API (`Facts::ports`). A call the owner did not declare is refused.

pub mod company;
pub mod door;
pub mod incoming;
/// F96: what a slice may ask of the installation's updates.
pub mod update {
    pub use crate::update::{after_ready, check, follow, install_now, leave, set_auto, status};
}
pub mod linking;
/// The crew takes a person who has just joined: shared/crew gives the way, shared/membership asks.
pub mod crew {
    use app_core::access::Principal;
    use std::sync::OnceLock;
    static JOIN: OnceLock<fn(&Principal)> = OnceLock::new();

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
/// Timers an agent asks for in its answer: shared/schedules gives the way, shared/inbox asks. A port and not an
/// operation: the schedules already call the inbox.
pub mod timers {
    use serde_json::Value;
    use std::sync::OnceLock;
    type Set = Box<dyn Fn(Value) -> Value + Send + Sync>;
    static SCHEDULES: OnceLock<Set> = OnceLock::new();

    pub fn give(set: impl Fn(Value) -> Value + Send + Sync + 'static) {
        let _ = SCHEDULES.set(Box::new(set));
    }

    /// `{}` when the timer stands, `{"refused": why}` when not; `Null` in a build without the schedules.
    pub fn set(input: Value) -> Value {
        SCHEDULES.get().map_or(Value::Null, |set| set(input))
    }
}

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
