//! F69 step 4C.3: the copy of a task goes down to the machine that works on it. The server asks `export_bundle` of task-copies once for a
//! session (the task's branch of the mirror, bundled), holds that export for as long as the call lives (task-copies keeps its own mark until the
//! task is exported again), and gives the machine the bundle in chunks by `Fetch{session, token, offset}`. What task-copies lends is read through
//! `BundleFile`; the application's source asks the operation, the tests give their own. Nothing here makes up data: a source that is not
//! connected is 503 `copies-not-connected`.
use super::{
    super::{Lent, OpenFile},
    Error, Result,
    directory::Directory,
};
use app_core::access::Principal;
use app_platform::{documents::CrewSnapshot, operations::OperationError};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{collections::BTreeMap, os::unix::fs::FileExt, sync::Arc};

/// The most of a bundle that goes in one answer: raw bytes. The answer is base64 of it (a third more), under the 512 KiB the transport takes
/// an answer (the spec's limit is 1 MB of base64).
pub const CHUNK: usize = 256 * 1024;
const COPIES: &str = "shared/task-copies";

/// A bundle that is held for reading: its size, and a read at an offset.
pub trait BundleFile: Send + Sync {
    fn len(&self) -> u64;
    /// Up to `want` bytes from `offset`; fewer only at the end.
    fn read_at(&self, offset: u64, want: usize) -> std::io::Result<Vec<u8>>;
}
/// Why a bundle could not be got: the operation is not there (or not for this slice), or task-copies refused the task or the agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopiesError {
    NotConnected,
    Refused,
    /// task-copies refused a step of a package, by one of the words of its contract.
    Rejected(&'static str),
}
/// Exports the bundle of a task for an agent (`export_bundle` of `shared/task-copies`); it may take a while, so it is asked off the runtime.
#[derive(Clone)]
pub struct BundleSource(pub Arc<AskBundle>);
/// The question itself: who asks, the agent, the task and, for a package (F91), what the machine has.
pub type AskBundle = dyn Fn(
        &Principal,
        &str,
        &str,
        Option<&str>,
    ) -> std::result::Result<Arc<dyn BundleFile>, CopiesError>
    + Send
    + Sync;
/// The exports the sessions of live calls hold, by session: dropped with the call (the folder lent for reading is let go with it).
pub type Exports = BTreeMap<String, Arc<dyn BundleFile>>;

/// The export of task-copies as it is lent: the folder, held while the bundle is read, and the bundle opened in it.
struct LentBundle {
    _held: Lent,
    file: OpenFile,
    len: u64,
}
impl BundleFile for LentBundle {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at(&self, offset: u64, want: usize) -> std::io::Result<Vec<u8>> {
        let end = self.len.min(offset.saturating_add(want as u64));
        let mut bytes = vec![0; end.saturating_sub(offset) as usize];
        let mut done = 0;
        while done < bytes.len() {
            match self
                .file
                .read_at(&mut bytes[done..], offset + done as u64)?
            {
                0 => break,
                n => done += n,
            }
        }
        bytes.truncate(done);
        Ok(bytes)
    }
}
/// What task-copies' answer means here: an `Invalid` is its refusal, by the word of its contract; the operation or the slice not being there, a
/// caller it does not let in, or a failure on its side is not connected.
pub(super) fn of_operation(error: OperationError) -> CopiesError {
    match error {
        OperationError::Invalid(word) => CopiesError::Rejected(word),
        _ => CopiesError::NotConnected,
    }
}
/// The slice's own service account: task-copies lets `shared/machines` in only as this one (`serviceActors`), and names the agent in the input.
pub(super) fn service_account() -> Principal {
    app_platform::documents::crew_principal("machines", "Machines")
}
/// The bundle of `task` for `agent` from task-copies, as the slice's service account (`who`). A slice or an operation that is not there, a caller
/// task-copies does not let in, or a folder it cannot give is not connected; a task or an agent it refuses is refused.
pub(super) fn from_task_copies(
    who: &Principal,
    task: &str,
    agent: &str,
    have: Option<&str>,
) -> std::result::Result<Arc<dyn BundleFile>, CopiesError> {
    if task.is_empty() || task.contains(['/', '\\']) || task.starts_with('.') {
        return Err(CopiesError::Refused);
    }
    let mut input = json!({"taskId": task, "agentId": agent});
    if let Some(have) = have {
        input["have"] = json!(have);
    }
    let lent = app_platform::operations::open(
        COPIES,
        who,
        "export_bundle",
        input,
        super::super::resources(),
    )
    .map_err(|error| match of_operation(error) {
        CopiesError::Rejected(_) => CopiesError::Refused,
        other => other,
    })?;
    let file = lent
        .open_read(format!("task-{task}.bundle"))
        .map_err(|_| CopiesError::NotConnected)?;
    let len = file
        .metadata()
        .map_err(|_| CopiesError::NotConnected)?
        .len();
    Ok(Arc::new(LentBundle {
        _held: lent,
        file,
        len,
    }))
}

impl Directory {
    /// One chunk of the bundle of the task of the call `session`, from `offset`: `{size, offset, data (base64), done}`. The export is asked once
    /// for the session; past the end of the bundle is invalid, the end itself is an empty last chunk.
    pub(super) async fn fetch(
        &self,
        from: &str,
        crew: &CrewSnapshot,
        session: &str,
        token: &str,
        offset: u64,
        have: Option<&str>,
    ) -> Result<Value> {
        let ask = |dir: &Directory| {
            dir.read(|book| book.fleet.call_task(crew, from, session, token))
                .map_err(|_| Error::STORAGE)?
        };
        let (agent, task) = ask(self)?;
        let held = self
            .exports
            .lock()
            .map_err(|_| Error::STORAGE)?
            .get(session)
            .cloned();
        let file = match held {
            Some(file) => file,
            None => {
                let source = self.bundles();
                let (task, agent) = (task.clone(), agent.clone());
                let have = have.map(str::to_owned);
                let who = service_account();
                let made = tokio::task::spawn_blocking(move || {
                    (source.0)(&who, &task, &agent, have.as_deref())
                })
                    .await
                    .map_err(|_| Error::COPIES_NOT_CONNECTED)?
                    .map_err(Error::of_copies)?;
                // The call may have ended while the bundle was made: it is held only when it still lives, and the check and the insert are
                // one step under the lock that the ending of a call takes after it has finished the call.
                let mut exports = self.exports.lock().map_err(|_| Error::STORAGE)?;
                ask(self)?;
                exports.entry(session.to_owned()).or_insert(made).clone()
            }
        };
        let size = file.len();
        if offset > size {
            return Err(Error::INVALID);
        }
        let bytes = tokio::task::spawn_blocking({
            let file = file.clone();
            move || file.read_at(offset, CHUNK)
        })
        .await
        .map_err(|_| Error::STORAGE)?
        .map_err(|_| Error::STORAGE)?;
        let done = offset + bytes.len() as u64 >= size;
        Ok(json!({"size": size, "offset": offset, "data": STANDARD.encode(&bytes), "done": done}))
    }
    /// The call is over: its export is let go (task-copies keeps its own mark until the task is exported again).
    pub(super) fn release_export(&self, session: &str) {
        if let Ok(mut exports) = self.exports.lock() {
            exports.remove(session);
        }
    }
}
