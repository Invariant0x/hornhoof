//! F69 P3: a chat of an agent's line on a fleet machine. The machine is one of the owner's, where this slice runs
//! the line as it does on the server, but its model is not a profile of this installation: it is the machine's own
//! relay (`runtime`: where it listens, the session's token, the kind and the model), which hands each request to
//! the server. Nothing of this installation's profiles, crew or turn state is read for it.
//!
//! The line is OpenCode, as ever, in the room of a runtime of its own per turn ([`Runtime::over`]): its store,
//! its work folder and its OpenCode session stand in a private folder that nothing else holds, empty when it
//! starts and removed when the turn ends, however it ends: the relay and its token are the turn's too.
//! [`Sessions::tidy`], at start and on the server's short cycle, removes what an earlier process left and what
//! could not be removed.
//! The point is sealed in that store as a local model, so the runtime's own rules (the room, the gateway, the
//! checkpoint) are the ones that run, and its address is the machine's loopback and nothing else.
//!
//! A point may name a `session`, the task's session on the machine. Nothing opens one yet (F69 135), so a turn of
//! it is refused before the line (`fleet_chat` of api.rs: 409 `no_copy`), and none reaches [`Sessions`].
#[cfg(test)]
use super::gateway;
use super::{
    Dir, Response, Runtime, Target,
    endpoint::{Endpoint, HostMode, Kind, Protocol, normalize_for},
    filters::{Secret, agent_id},
    handles,
    store::{Roots, Store},
};
use axum::http::StatusCode;
use serde_json::{Value, json};
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};

/// Where the sessions' folders are, below the slice's private folder.
const FOLDER: &str = "fleet";

/// Where the line's model is, as the machine's own relay gives it.
pub(in super::super) struct Point {
    pub(in super::super) endpoint: Endpoint,
    /// The task's session on the machine, by name; none: a conversation with no task.
    pub(in super::super) session: Option<String>,
}

/// The most a session's name is long.
const SESSION_MAX: usize = 128;

/// The `session` of a request: none when it names none (or `null`), else a name of 1 to 128 letters, digits, `-`
/// and `_` (the format agreed with F74), or 400.
fn session_name(runtime: &Value) -> Result<Option<String>, StatusCode> {
    match runtime.get("session") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(name))
            if (1..=SESSION_MAX).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') =>
        {
            Ok(Some(name.clone()))
        }
        Some(_) => bad(),
    }
}

fn bad<T>() -> Result<T, StatusCode> {
    Err(StatusCode::BAD_REQUEST)
}

/// `http://127.0.0.1:<port>` or `http://[::1]:<port>`, written so and nothing else (a trailing `/` is the
/// address itself): not `localhost`, not another address, not another scheme, no user, path, query or fragment.
/// Returns the address without the `/`.
fn loopback(raw: &str) -> Result<String, StatusCode> {
    let rest = raw.strip_prefix("http://").map_or_else(bad, Ok)?;
    let (host, port) = if let Some(port) = rest.strip_prefix("[::1]:") {
        ("[::1]", port)
    } else if let Some(port) = rest.strip_prefix("127.0.0.1:") {
        ("127.0.0.1", port)
    } else {
        return bad();
    };
    let port = port.strip_suffix('/').unwrap_or(port);
    if port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()) {
        return bad();
    }
    match port.parse::<u16>() {
        Ok(port) if port != 0 => Ok(format!("http://{host}:{port}")),
        _ => bad(),
    }
}

/// The point the `runtime` of a request names, or 400: the machine's loopback, a kind of line OpenCode runs, its
/// protocol, the session's token and the model's name. The same rules as a local model's sealed point
/// ([`normalize_for`]) are asked of it once more, as a native host's.
pub(in super::super) fn point(runtime: &Value) -> Result<Point, StatusCode> {
    let text = |name: &str| {
        runtime
            .get(name)
            .and_then(Value::as_str)
            .map_or_else(bad, Ok)
    };
    let base_url = loopback(text("endpoint")?)?;
    if !handles(text("kind")?) {
        return bad();
    }
    let protocol = Protocol::parse(text("protocol")?).map_or_else(bad, Ok)?;
    let (token, model) = (text("token")?, text("model")?);
    if token.is_empty() || token.len() > 4096 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return bad();
    }
    let mut endpoint = Endpoint {
        model: model.to_owned(),
        protocol,
        base_url,
        key: Secret::new(token.to_owned()),
        revision: String::new(),
        served: String::new(),
    };
    normalize_for(Kind::LocalModel, &mut endpoint, HostMode::Native)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(Point {
        endpoint,
        session: session_name(runtime)?,
    })
}

/// The sessions and what is left of ended ones, under one lock: a session's folder is made and removed only under
/// it, so no pass takes the folder of a session being opened.
#[derive(Default)]
struct Table {
    held: HashMap<String, Arc<Runtime>>,
    /// Folders still to remove: of ended sessions and of an earlier process, each name once.
    left: Vec<Left>,
    /// The folders of an earlier process were listed.
    swept: bool,
    /// The log was told that they could not be.
    list_told: bool,
    /// In a test: the lines written to the log.
    #[cfg(test)]
    lines: usize,
}

/// A folder still to remove.
struct Left {
    name: OsString,
    /// The log was told that it could not be.
    told: bool,
}

impl Table {
    fn leave(&mut self, name: OsString) {
        if !self.left.iter().any(|one| one.name == name) {
            self.left.push(Left { name, told: false });
        }
    }
}

/// The fleet sessions of this process.
#[derive(Default)]
pub(in super::super) struct Sessions {
    table: Mutex<Table>,
    #[cfg(test)]
    mock: Option<gateway::MockHandler>,
    /// In a test: no folder can be removed while this is set.
    #[cfg(test)]
    jammed: AtomicBool,
}

/// A turn in hand: with it its session ends, its room first and then its folder.
struct InHand<'a> {
    sessions: &'a Sessions,
    id: String,
}

impl Drop for InHand<'_> {
    fn drop(&mut self) {
        let mut table = self.sessions.table();
        table.held.remove(&self.id);
        table.leave(std::mem::take(&mut self.id).into());
        if let Ok(base) = base() {
            self.sessions.remove_left(&base, &mut table);
        }
    }
}

impl Sessions {
    #[cfg(test)]
    pub(in super::super) fn with_test_mock(mock: gateway::MockHandler) -> Self {
        Self {
            mock: Some(mock),
            ..Self::default()
        }
    }

    /// In a test: how many session folders stand.
    #[cfg(test)]
    pub(in super::super) fn folders_for_test(&self) -> usize {
        base()
            .and_then(|dir| dir.list(FOLDER))
            .map_or(0, |entries| entries.len())
    }

    #[cfg(test)]
    pub(in super::super) fn lines_for_test(&self) -> usize {
        self.table().lines
    }

    #[cfg(test)]
    pub(in super::super) fn jam_for_test(&self, jammed: bool) {
        self.jammed.store(jammed, SeqCst);
    }

    /// One turn of `agent` over `point`, in a session of its own. `Err` is the runtime's status.
    pub(in super::super) async fn chat(
        &self,
        point: &Point,
        agent: &str,
        prompt: &str,
        system: &str,
    ) -> Response {
        if !agent_id(agent) {
            return Err(StatusCode::BAD_REQUEST);
        }
        // Before the runtime: it is dropped after it. The name is one the store takes for a profile.
        let turn = InHand {
            sessions: self,
            id: format!("p{}", super::hex(10)),
        };
        let (runtime, target) = self.session(&turn.id, point, agent)?;
        let asked = json!({ "prompt": prompt, "system": system });
        runtime.call(&target, agent, "chat", asked).await
    }

    /// Removes the folders no turn holds: once in a process those an earlier one left, and each time those that
    /// could not be removed before.
    pub(in super::super) fn tidy(&self) {
        let Ok(base) = base() else { return };
        let mut table = self.table();
        self.sweep(&base, &mut table);
        self.remove_left(&base, &mut table);
    }

    /// The server stops: the sessions are let go; their runtimes are for the caller to shut down. The folders
    /// go at the next start.
    pub(in super::super) fn end_all(&self) -> Vec<Arc<Runtime>> {
        let mut table = self.table();
        table.held.drain().map(|(_, one)| one).collect()
    }

    fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Lists what an earlier process left, once.
    fn sweep(&self, base: &Dir, table: &mut Table) {
        if table.swept {
            return;
        }
        // Nothing of an earlier process is held by this one: a folder no session holds is a leftover.
        match base.list(FOLDER) {
            Ok(entries) => {
                for name in entries.into_iter().map(|entry| entry.name) {
                    let held = name
                        .to_str()
                        .is_some_and(|name| table.held.contains_key(name));
                    if !held {
                        table.leave(name);
                    }
                }
                table.swept = true;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => table.swept = true,
            Err(e) if !table.list_told => {
                table.list_told = true;
                eprintln!("[providers] fleet sessions were not listed: {:?}", e.kind());
                #[cfg(test)]
                {
                    table.lines += 1;
                }
            }
            Err(_) => {}
        }
    }

    /// Tries every folder left: one that goes leaves the list, one that does not is told of once.
    fn remove_left(&self, base: &Dir, table: &mut Table) {
        table.left.retain_mut(|one| {
            let Err(e) = self.remove(base, &one.name) else {
                return false;
            };
            if !one.told {
                one.told = true;
                eprintln!(
                    "[providers] a fleet session's folder was not removed: {:?}",
                    e.kind()
                );
                #[cfg(test)]
                {
                    table.lines += 1;
                }
            }
            true
        });
    }

    /// Removes a session's folder; one that is not there is removed.
    fn remove(&self, base: &Dir, name: &OsStr) -> io::Result<()> {
        #[cfg(test)]
        if self.jammed.load(SeqCst) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        match base.remove_dir_all(Path::new(FOLDER).join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The runtime of a new session, over a new empty folder.
    fn session(
        &self,
        id: &str,
        point: &Point,
        agent: &str,
    ) -> Result<(Arc<Runtime>, Target), StatusCode> {
        let base = base().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let mut table = self.table();
        let (runtime, target) = open(&base, id, point, agent)?;
        #[cfg(test)]
        let runtime = runtime.with_upstream(self.mock.clone());
        let runtime = Arc::new(runtime);
        table.held.insert(id.into(), runtime.clone());
        Ok((runtime, target))
    }
}

/// The slice's private folder (the data folder when there is none).
fn base() -> io::Result<Dir> {
    super::resources().dir("private")
}

/// A new session: its folder (empty, 0700), the runtime over it, and the point sealed in its store.
fn open(base: &Dir, id: &str, point: &Point, agent: &str) -> Result<(Runtime, Target), StatusCode> {
    let folder = base
        .sub_create(Path::new(FOLDER).join(id), 0o700)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    (|| {
        let runtime = Runtime::over(&folder)?;
        let roots = Roots::under(&folder)?;
        let target = Target {
            id: id.to_owned(),
            kind: "local_model".into(),
            home: roots.private.path().join("local_model").join(id),
        };
        let store = Store::open_with(roots, runtime.mode())?;
        let location = store
            .location(&target, agent)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        store.save(&location, &point.endpoint)?;
        Ok::<_, io::Error>((runtime, target))
    })()
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[cfg(test)]
#[path = "../../tests/runtime/fleet_chat_tests.rs"]
mod tests;
