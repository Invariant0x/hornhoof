//! What slices need to take requests from the running agents: one listener of this computer only, one token for
//! each agent's talks and one for its work on each task. Both last: a console keeps them from turn to turn, and
//! they are the same after a restart of the server. A token ends when its agent is excluded or moves away, a
//! task's when its copy is closed.
use crate::storage::Store;
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
};
use rand_core::{OsRng, RngCore};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, OnceLock},
};

/// In the private folder: a file for each line with its token alone, readable by its owner only, and one with
/// the port.
const DIR: &str = "lines";
const PORT: &str = "port";

#[derive(Default)]
struct Kept {
    port: u16,
    /// The token by `<agent>` or `<agent>:<task>`.
    lines: BTreeMap<String, String>,
}

/// Whose request it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Holder {
    pub agent: String,
    pub task: Option<String>,
}

/// The lines of one installation.
pub struct Lines {
    store: Store,
    /// What the listener serves, by the first part of the path.
    served: Mutex<BTreeMap<&'static str, Router>>,
    kept: Mutex<Option<Kept>>,
    /// The listener's address; it starts with the first line.
    address: OnceLock<Option<String>>,
}

/// The lines of this ship.
pub fn ship() -> Arc<Lines> {
    static SHIP: OnceLock<Arc<Lines>> = OnceLock::new();
    SHIP.get_or_init(|| Lines::new(Store::configured())).clone()
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Lines {
    pub fn new(store: Store) -> Arc<Self> {
        Arc::new(Self {
            store,
            served: Mutex::default(),
            kept: Mutex::default(),
            address: OnceLock::new(),
        })
    }

    /// Lines of their own, kept in a fresh directory, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn temp() -> Arc<Self> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("hornhoof-lines-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        Self::new(Store::new(dir, 2_000_000))
    }

    /// `app` answers under `/name`. Said before the first line is opened.
    pub fn serve(&self, name: &'static str, app: Router) {
        locked(&self.served).insert(name, app);
    }

    /// The line of `agent`'s talks, or of its work on `task`: `{url, token, served}`. The same token every time.
    pub fn open(&self, agent: &str, task: Option<&str>) -> Option<Value> {
        let served: Vec<&str> = locked(&self.served).keys().copied().collect();
        if served.is_empty() {
            return None;
        }
        let url = self.address.get_or_init(|| self.listen()).clone()?;
        // Both are parts of the name of a file.
        let parts = [Some(agent), task];
        if parts
            .iter()
            .flatten()
            .any(|part| part.contains(['/', '\\']))
            || agent.contains(':')
            || agent.starts_with('.')
            || agent == PORT
        {
            return None;
        }
        let who = match task {
            Some(task) => format!("{agent}:{task}"),
            None => agent.to_owned(),
        };
        let token = self.with(|kept| {
            if let Some(token) = kept.lines.get(&who) {
                return Some(token.clone());
            }
            let token = token()?;
            self.write(&who, token.as_bytes())?;
            kept.lines.insert(who.clone(), token.clone());
            Some(token)
        })??;
        let file = self.dir().join(&who);
        Some(json!({ "url": url, "token": token, "file": file, "served": served }))
    }

    /// Listens again, on the port it had, as the server starts: a console that outlived the last run asks
    /// before any new line is opened. Said once everything is served.
    pub fn resume(&self) {
        if self.with(|kept| kept.port).is_some_and(|port| port != 0) {
            self.address.get_or_init(|| self.listen());
        }
    }

    /// Ends the lines `gone` names by their agent and task.
    pub fn revoke(&self, gone: impl Fn(&str, Option<&str>) -> bool) {
        self.with(|kept| {
            kept.lines.retain(|who, _| {
                let (agent, task) = named(who);
                let file = self.dir().join(who);
                !gone(agent, task) || std::fs::remove_file(file).is_err()
            });
        });
    }

    /// Whose line asks, and its token. An excluded agent has none.
    pub fn holder(&self, headers: &HeaderMap) -> Option<(Holder, String)> {
        let token = bearer(headers)?;
        let found = self.with(|kept| {
            let (who, _) = kept.lines.iter().find(|(_, held)| *held == token)?;
            let (agent, task) = named(who);
            Some(Holder {
                agent: agent.to_owned(),
                task: task.map(str::to_owned),
            })
        })??;
        (!app_core::exclusion::is_excluded(&found.agent)).then(|| (found, token.to_owned()))
    }

    /// What is kept, read once. `None` when it cannot be read.
    fn with<T>(&self, act: impl FnOnce(&mut Kept) -> T) -> Option<T> {
        let mut held = locked(&self.kept);
        if held.is_none() {
            *held = Some(self.read()?);
        }
        held.as_mut().map(act)
    }

    fn dir(&self) -> PathBuf {
        self.store.private_or_data_dir().join(DIR)
    }

    fn read(&self) -> Option<Kept> {
        let mut kept = Kept::default();
        let entries = match std::fs::read_dir(self.dir()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Some(kept),
            Err(_) => return None,
        };
        for entry in entries {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            // A write that never finished.
            if name.starts_with('.') {
                continue;
            }
            let data = std::fs::read(entry.path()).ok()?;
            if name == PORT {
                kept.port = serde_json::from_slice(&data).unwrap_or_default();
            } else if let Ok(token) = String::from_utf8(data) {
                kept.lines.insert(name, token);
            }
        }
        Some(kept)
    }

    /// Written whole or not at all. `None`: a line that would be lost with a restart is not given.
    fn write(&self, name: &str, data: &[u8]) -> Option<()> {
        let dir = self.dir();
        let mut new = std::fs::DirBuilder::new();
        new.recursive(true).mode(0o700).create(&dir).ok()?;
        let tmp = dir.join(format!(".{name}"));
        let _ = std::fs::remove_file(&tmp);
        let mut new = std::fs::OpenOptions::new();
        let mut file = new
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .ok()?;
        file.write_all(data).ok()?;
        file.sync_all().ok()?;
        std::fs::rename(tmp, dir.join(name)).ok()
    }

    /// Serves on a port of this computer only, the one of the last run when it is free, on the runtime this is
    /// called in, and gives the address.
    fn listen(&self) -> Option<String> {
        let runtime = tokio::runtime::Handle::try_current().ok()?;
        let bind = |port: u16| std::net::TcpListener::bind(("127.0.0.1", port)).ok();
        let last = self.with(|kept| kept.port)?;
        let socket = bind(last).or_else(|| bind(0))?;
        socket.set_nonblocking(true).ok()?;
        let at = socket.local_addr().ok()?;
        if at.port() != last {
            self.write(PORT, at.port().to_string().as_bytes())?;
            self.with(|kept| kept.port = at.port())?;
        }
        let app = locked(&self.served)
            .iter()
            .fold(Router::new(), |all, (name, app)| {
                all.nest(&format!("/{name}"), app.clone())
            });
        runtime.spawn(async move {
            if let Ok(socket) = tokio::net::TcpListener::from_std(socket) {
                let _ = axum::serve(socket, app).await;
            }
        });
        Some(format!("http://{at}"))
    }
}

/// The agent and the task a line is of.
fn named(who: &str) -> (&str, Option<&str>) {
    match who.split_once(':') {
        Some((agent, task)) => (agent, Some(task)),
        None => (who, None),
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
    Some(crate::ports::linking::hex(&bytes))
}

/// The token of the line that asks.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let said = headers.get(AUTHORIZATION)?.to_str().ok()?;
    said.strip_prefix("Bearer ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(lines: &Lines, token: &str) -> Option<Holder> {
        let mut headers = HeaderMap::new();
        let bearer = format!("Bearer {token}").parse().unwrap();
        headers.insert(AUTHORIZATION, bearer);
        lines.holder(&headers).map(|(who, _)| who)
    }

    fn said(line: &Value, key: &str) -> String {
        line[key].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn an_agent_and_each_task_keep_a_token_and_a_port_until_revoked() {
        let lines = Lines::temp();
        lines.serve("vault", Router::new());
        let chat = lines.open("ada", None).unwrap();
        let work = lines.open("ada", Some("t1")).unwrap();
        let other = lines.open("ada", Some("t2")).unwrap();
        let (chat_token, work_token) = (said(&chat, "token"), said(&work, "token"));
        assert_ne!(chat_token, work_token);
        assert_ne!(said(&other, "token"), work_token);
        let again = lines.open("ada", Some("t1")).unwrap();
        assert_eq!(said(&again, "token"), work_token);
        let task = asks(&lines, &work_token).unwrap().task;
        assert_eq!(task.as_deref(), Some("t1"));

        let file = lines.dir().join("ada:t1");
        let mode = std::os::unix::fs::PermissionsExt::mode(&file.metadata().unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600);

        // A restart: the same store, another process. The port is taken by the first one still.
        let next = Lines::new(lines.store.clone());
        assert_eq!(asks(&next, &chat_token).unwrap().agent, "ada");
        next.serve("vault", Router::new());
        let after = next.open("ada", None).unwrap();
        assert_eq!(said(&after, "token"), chat_token);

        next.revoke(|_, task| task == Some("t1"));
        assert_eq!(asks(&next, &work_token), None);
        assert_eq!(asks(&next, &chat_token).unwrap().agent, "ada");
        next.revoke(|agent, _| agent == "ada");
        assert_eq!(asks(&next, &chat_token), None);
        assert_eq!(asks(&next, &said(&other, "token")), None);
    }

    #[test]
    fn a_free_port_of_the_last_run_is_taken_again() {
        let first = Lines::temp();
        let port = {
            let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            socket.local_addr().unwrap().port()
        };
        first.write(PORT, port.to_string().as_bytes()).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _in = runtime.enter();
        first.serve("vault", Router::new());
        // Listening before anybody opens a line: a console of the last run asks first.
        first.resume();
        std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let line = first.open("ada", None).unwrap();
        assert_eq!(said(&line, "url"), format!("http://127.0.0.1:{port}"));
    }
}
