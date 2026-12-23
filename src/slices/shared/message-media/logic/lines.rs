//! How an agent passes files itself, as a person does: each running line has a token of its own, told the address of
//! a listener on this computer only. It lists the files the agent may see, takes one, hands in one it made. On a
//! computer that joined a ship the listener asks the ship, in pieces: the files are there.
use super::super::api::media::{self, MAX_BYTES, Thread};
use super::super::api::{self, Attachment, blob_of, store::records, store::write_new};
use app_platform::{access::lines as agent_lines, operations::OperationError, storage::SliceStore};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Query},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom},
    sync::{Mutex, OnceLock},
};

/// A piece the ship sends down, and one a joined computer sends up: each fits one packet of the machines' door.
const DOWN: usize = 192 * 1024;
const UP: usize = 48 * 1024;
/// A file an agent made and handed in is marked with this and the agent; any other sent file was passed on.
pub(in super::super) const MADE: &str = "made:";
const LIST_MAX: usize = 100;

#[derive(Clone)]
struct Holder {
    agent: String,
    task: Option<String>,
}

#[derive(Default)]
struct Kept {
    open: agent_lines::Lines<Holder>,
    /// A file a joined computer is sending in pieces, by agent and name.
    coming: Mutex<HashMap<(String, String), Vec<u8>>>,
    /// The task each agent's running turn is about.
    on: Mutex<HashMap<String, String>>,
}
static KEPT: OnceLock<Kept> = OnceLock::new();
fn kept() -> &'static Kept {
    KEPT.get_or_init(Kept::default)
}
fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `line {agent, task?}` of the operations.
pub(super) fn open(agent: &str, task: Option<&str>) -> Option<Value> {
    let holder = Holder {
        agent: agent.to_owned(),
        task: task.map(str::to_owned),
    };
    kept().open.open(holder, app)
}

pub(super) fn close(token: &str) {
    kept().open.close(token);
}

/// `on {agent, task?}` of the operations: what the running turn of the agent is about, none once it ended. A line outlives
/// its turn (a client's session keeps the one it was started with), so a line told of no task asks here.
pub(super) fn on(agent: &str, task: Option<&str>) {
    let mut on = locked(&kept().on);
    match task {
        Some(task) => on.insert(agent.to_owned(), task.to_owned()),
        None => on.remove(agent),
    };
}

/// The holder with the task it is on now.
fn current(mut holder: Holder) -> Holder {
    if holder.task.is_none() {
        holder.task = locked(&kept().on).get(&holder.agent).cloned();
    }
    holder
}

/// Where the files of a task lie: the same conversation its card reads.
pub(in super::super) fn of_task(task: &str) -> Option<Thread> {
    Thread::parse(&format!("meeting:task/{task}"))
}

/// The sent files the agent may see, those of its task first, the newest first. Everything of the work is the whole
/// team's: the files of any task, the crew's, what it made, its own talk, and the meetings and groups where it
/// receives them; another's talk is not.
pub(super) fn visible(
    store: &SliceStore,
    agent: &str,
    task: Option<&str>,
) -> Vec<(Thread, Attachment)> {
    let who = app_platform::documents::crew_principal(agent, agent);
    let task = task.and_then(of_task);
    let mut found: Vec<_> = records(store)
        .into_iter()
        .filter(|(thread, a)| {
            let made = a.attached_to.as_deref().and_then(|m| m.strip_prefix(MADE));
            match thread {
                _ if made == Some(agent) => a.is_sent(),
                Thread::Direct(of) => of == agent && a.is_sent(),
                Thread::Meeting(scope) if scope.starts_with("task/") => a.is_sent(),
                Thread::Group(crew) if crew == "crew" && a.key.is_none() => a.is_sent(),
                _ => super::rooms::receives(&who, thread, a, agent).unwrap_or(false),
            }
        })
        .collect();
    found.sort_by(|(at, a), (bt, b)| {
        let first = |t: &Thread| Some(t) == task.as_ref();
        (first(bt), b.created_at_ms).cmp(&(first(at), a.created_at_ms))
    });
    found
}

/// The one the agent named: by its id, or by the name of the newest such file.
pub(super) fn named(
    store: &SliceStore,
    agent: &str,
    task: Option<&str>,
    wanted: &str,
) -> Option<(Thread, Attachment)> {
    let mut all = visible(store, agent, task);
    let at = all
        .iter()
        .position(|(_, a)| a.id == wanted)
        .or_else(|| all.iter().position(|(_, a)| a.name == wanted))?;
    Some(all.swap_remove(at))
}

fn listed(store: &SliceStore, holder: &Holder) -> Value {
    let files: Vec<_> = visible(store, &holder.agent, holder.task.as_deref())
        .iter()
        .take(LIST_MAX)
        .map(|(thread, a)| {
            json!({ "id": a.id, "name": a.name, "type": a.mime, "size": a.size, "in": thread.key() })
        })
        .collect();
    json!({ "files": files })
}

/// The id of the named file, its bytes from `from`, at most `most`, and its whole size.
fn piece(
    store: &SliceStore,
    holder: &Holder,
    wanted: &str,
    from: u64,
    most: usize,
) -> Option<(String, Vec<u8>, u64)> {
    let (thread, a) = named(store, &holder.agent, holder.task.as_deref(), wanted)?;
    let (mut file, size) = store.open_blob(&blob_of(&a, &thread)?).ok()??;
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.take(most as u64).read_to_end(&mut bytes).ok()?;
    Some((a.id, bytes, size))
}

fn holds(store: &SliceStore, blob: &str, bytes: &[u8]) -> bool {
    let Ok(Some((mut file, size))) = store.open_blob(blob) else {
        return false;
    };
    let mut there = Vec::new();
    size == bytes.len() as u64 && file.read_to_end(&mut there).is_ok() && there == bytes
}

/// A file the agent made: of its task when the line has one, else of its own talk.
fn keep(
    store: &SliceStore,
    holder: &Holder,
    name: &str,
    bytes: &[u8],
) -> Result<Value, (u16, &'static str)> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err((413, "The file is empty or bigger than 50 MB."));
    }
    let name = media::clean_name(name);
    let mime = media::sniff(bytes, "", &name).ok_or((415, "This type of file is not taken."))?;
    let thread = match holder.task.as_deref() {
        Some(task) => of_task(task),
        None => Thread::parse(&format!("direct:{}", holder.agent)),
    };
    let thread = thread.ok_or((400, "The task of this line takes no files."))?;
    // The same file handed in again is the one already there.
    let same = records(store).into_iter().find(|(of, a)| {
        *of == thread
            && a.name == name
            && a.size == bytes.len() as u64
            && blob_of(a, of).is_some_and(|blob| holds(store, &blob, bytes))
    });
    if let Some((_, a)) = same {
        return Ok(json!({ "id": a.id, "name": a.name }));
    }
    let now = api::now_ms();
    let mut a = Attachment::draft(
        &thread,
        name,
        mime.to_owned(),
        bytes.len() as u64,
        now,
        None,
    );
    a.attached_to = Some(format!("{MADE}{}", holder.agent));
    write_new(store, &thread, &a, bytes)
        .map_err(|_| (507, "There is no room in the project for this file."))?;
    Ok(json!({ "id": a.id, "name": a.name }))
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
enum Ask {
    List,
    Get {
        id: String,
        #[serde(default)]
        from: u64,
    },
    Put {
        name: String,
        from: usize,
        data: String,
        done: bool,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FromMachine {
    agent: String,
    task: Option<String>,
    file: Value,
}

/// `agent` of the operations: what a line of a joined computer asks, answered as `{status, body}`.
pub(super) fn of_machine(store: &SliceStore, input: Value) -> Result<Value, OperationError> {
    let invalid = || OperationError::Invalid("the input of the operation");
    let FromMachine { agent, task, file } = serde_json::from_value(input).map_err(|_| invalid())?;
    let ask: Ask = serde_json::from_value(file).map_err(|_| invalid())?;
    let holder = current(Holder { agent, task });
    let no = |status: u16, words: &str| json!({ "status": status, "body": { "error": words } });
    let yes = |body: Value| json!({ "status": 200, "body": body });
    Ok(match ask {
        Ask::List => yes(listed(store, &holder)),
        Ask::Get { id, from } => match piece(store, &holder, &id, from, DOWN) {
            Some((id, bytes, size)) => {
                yes(json!({ "id": id, "data": STANDARD.encode(bytes), "size": size }))
            }
            None => no(404, NONE),
        },
        Ask::Put {
            name,
            from,
            data,
            done,
        } => {
            let key = (holder.agent.clone(), name.clone());
            let mut coming = locked(&kept().coming);
            // A file sent anew drops what never arrived of it.
            if from == 0 {
                coming.remove(&key);
            }
            let whole = coming.entry(key.clone()).or_default();
            let piece = STANDARD.decode(&data).map_err(|_| invalid())?;
            if whole.len() != from || from + piece.len() > MAX_BYTES {
                coming.remove(&key);
                return Ok(no(409, "The file did not arrive whole, send it again."));
            }
            whole.extend(piece);
            if !done {
                return Ok(yes(json!({})));
            }
            let whole = coming.remove(&key).unwrap_or_default();
            drop(coming);
            match keep(store, &holder, &name, &whole) {
                Ok(body) => yes(body),
                Err((status, words)) => no(status, words),
            }
        }
    })
}

const NONE: &str = "No such file among yours.";

fn app() -> Router {
    Router::new()
        .route("/", get(list))
        .route("/get", get(read))
        .route("/put", post(put))
        .layer(DefaultBodyLimit::disable())
}

fn said(status: u16, body: Value) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
    (status, axum::Json(body)).into_response()
}
fn no(status: u16, words: &str) -> Response {
    said(status, json!({ "error": words }))
}

fn holder(headers: &HeaderMap) -> Result<Holder, Response> {
    let found = kept().open.holder(headers);
    found
        .map(|(holder, _)| current(holder))
        .ok_or_else(|| no(401, "This line's token does not work."))
}

/// What the ship answers a joined computer's line; `None` when this installation joined no ship.
async fn ship(holder: &Holder, file: Value) -> Option<Result<Value, Response>> {
    let ask = json!({ "agent": holder.agent, "file": file });
    let (status, body) = app_platform::ports::ship_vault::ask(ask)?.await;
    Some(match status {
        200 => Ok(body),
        refused => Err(said(refused, body)),
    })
}

/// The work of this computer's store, off the async thread.
async fn here<T: Send + 'static>(
    work: impl FnOnce(&SliceStore) -> T + Send + 'static,
) -> Result<T, Response> {
    let done = tokio::task::spawn_blocking(move || work(&api::configured_store())).await;
    done.map_err(|_| no(500, "The file could not be read."))
}

async fn list(headers: HeaderMap) -> Result<Response, Response> {
    let holder = holder(&headers)?;
    if let Some(told) = ship(&holder, json!({ "do": "list" })).await {
        return Ok(said(200, told?));
    }
    Ok(said(200, here(move |store| listed(store, &holder)).await?))
}

#[derive(Deserialize)]
struct Which {
    id: String,
}

async fn read(headers: HeaderMap, Query(Which { id }): Query<Which>) -> Result<Response, Response> {
    let holder = holder(&headers)?;
    let ask = |id: &str, from: usize| json!({ "do": "get", "id": id, "from": from });
    if let Some(told) = ship(&holder, ask(&id, 0)).await {
        let mut told = told?;
        let found = told["id"].as_str().unwrap_or(&id).to_owned();
        let mut whole = Vec::new();
        loop {
            let broken = || no(502, "The ship did not send the file whole.");
            let data = told["data"].as_str().ok_or_else(broken)?;
            let piece = STANDARD.decode(data).map_err(|_| broken())?;
            let size = told["size"].as_u64().unwrap_or(0);
            whole.extend_from_slice(&piece);
            if whole.len() as u64 >= size {
                return Ok(Body::from(whole).into_response());
            }
            if piece.is_empty() || size > MAX_BYTES as u64 {
                return Err(broken());
            }
            let next = ask(&found, whole.len());
            told = ship(&holder, next).await.ok_or_else(broken)??;
        }
    }
    let found = here(move |store| piece(store, &holder, &id, 0, MAX_BYTES)).await?;
    let (_, bytes, _) = found.ok_or_else(|| no(404, NONE))?;
    Ok(Body::from(bytes).into_response())
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

async fn put(
    headers: HeaderMap,
    Query(Named { name }): Query<Named>,
    body: Body,
) -> Result<Response, Response> {
    let holder = holder(&headers)?;
    let bytes: Bytes = axum::body::to_bytes(body, MAX_BYTES).await.map_err(|_| {
        no(
            413,
            "The file did not arrive whole, or is bigger than 50 MB.",
        )
    })?;
    if bytes.is_empty() {
        return Err(no(413, "The file is empty."));
    }
    let mut from = 0;
    let mut pieces = bytes.chunks(UP).peekable();
    while let Some(piece) = pieces.next() {
        let done = pieces.peek().is_none();
        let file = json!({ "do": "put", "name": name, "from": from, "data": STANDARD.encode(piece), "done": done });
        let Some(told) = ship(&holder, file).await else {
            break;
        };
        let told = told?;
        if done {
            return Ok(said(200, told));
        }
        from += piece.len();
    }
    match here(move |store| keep(store, &holder, &name, &bytes)).await? {
        Ok(body) => Ok(said(200, body)),
        Err((status, words)) => Err(no(status, words)),
    }
}

#[cfg(test)]
#[path = "../tests/lines.rs"]
mod tests;
