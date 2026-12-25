//! What a slice needs to take requests from the running lines of agents: a token for each line with whose line it is,
//! a listener on this computer only, and the token a request carries.
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
};
use rand_core::{OsRng, RngCore};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, OnceLock},
};

/// The open lines of one slice: `H` is what it keeps of each.
pub struct Lines<H> {
    open: Mutex<HashMap<String, H>>,
    /// The listener's address; it starts with the first line.
    address: OnceLock<Option<String>>,
}

impl<H> Default for Lines<H> {
    fn default() -> Self {
        Self {
            open: Mutex::default(),
            address: OnceLock::new(),
        }
    }
}

impl<H: Clone> Lines<H> {
    fn all(&self) -> MutexGuard<'_, HashMap<String, H>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new line of `holder`: `{url, token}`, the listener serving `app`.
    pub fn open(&self, holder: H, app: impl FnOnce() -> Router) -> Option<Value> {
        let url = self.address.get_or_init(|| listen(app())).clone()?;
        let token = token()?;
        self.insert(token.clone(), holder);
        Some(json!({ "url": url, "token": token }))
    }

    /// The line `token` of `holder` is open.
    pub fn insert(&self, token: String, holder: H) {
        self.all().insert(token, holder);
    }

    /// The token takes nothing any more; an unknown one changes nothing.
    pub fn close(&self, token: &str) {
        self.all().remove(token);
    }

    /// Whose line asks, and its token.
    pub fn holder(&self, headers: &HeaderMap) -> Option<(H, String)> {
        let token = bearer(headers)?;
        let holder = self.all().get(token).cloned()?;
        Some((holder, token.to_owned()))
    }
}

/// What a listener answers a request whose token is no line's.
pub fn no_line() -> Response {
    let body = json!({ "error": "The token of this line is not valid." });
    (StatusCode::UNAUTHORIZED, Json(body)).into_response()
}

/// A token of 32 random bytes, in hex; `None` when the system gives no random bytes.
fn token() -> Option<String> {
    let mut bytes = [0u8; 32];
    OsRng.try_fill_bytes(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Serves `app` on a port of this computer only, on the runtime this is called in, and gives its address.
fn listen(app: Router) -> Option<String> {
    let runtime = tokio::runtime::Handle::try_current().ok()?;
    let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?;
    socket.set_nonblocking(true).ok()?;
    let url = format!("http://{}", socket.local_addr().ok()?);
    runtime.spawn(async move {
        if let Ok(socket) = tokio::net::TcpListener::from_std(socket) {
            let _ = axum::serve(socket, app).await;
        }
    });
    Some(url)
}

/// The token of the line that asks.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let said = headers.get(AUTHORIZATION)?.to_str().ok()?;
    said.strip_prefix("Bearer ")
}
