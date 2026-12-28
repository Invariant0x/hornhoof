//! shared/message-media (MEDIA, F08): the files, photos, videos and voice messages a person
//! attaches to a conversation in the work chat.
//!
//! - `POST   /{thread}/media`      the bytes of one file → `201 {id,name,type,size}`
//! - `GET    /{thread}/media/{id}` the file, streamed (`Range` → 206), never executed
//! - `DELETE /{thread}/media/{id}` a draft is removed and its space freed (a repeat is `204` too)
//! - `GET    /{thread}/media/{id}/delivery` what the agent's CLI made of a sent file:
//!   `{delivery: null | {cli, outcome, atMs}}` (operation `delivered`, written by providers)
//! - `GET    /files`               the sent files of the project → `{files:[{thread,id,name,type,size,atMs}]}`
//! - `POST   /{thread}/media/take` `{thread,id}` of a sent file → `201 {id,name,type,size}`: a draft here that
//!   points at the same bytes, no second copy
//!
//! `thread` is `direct:<agentId>`, `group:<departmentId>` or `meeting:<scope>`. Only the captain
//! uses it, here and in `facts.rs`. A new file needs the other side of the
//! conversation to exist; reading and removing do not, so the history of an excluded agent still
//! opens. The type comes from the bytes; the name and the declared MIME of the request are never
//! trusted. Files live in the slice's own folder of the project storage:
//! `message-media/<thread>/<id>.bin` plus the record `<id>.json`. A draft nobody sent is removed
//! after a day.
#[path = "library.rs"]
mod library;
#[path = "media.rs"]
pub(super) mod media;
#[path = "speech.rs"]
pub(super) mod speech;
#[path = "store.rs"]
pub(super) mod store;

pub(super) use app_core::clock::now_ms;
use std::sync::Arc;

use super::operations::lines;
use app_core::access::Access;
use app_platform::documents::{CrewSnapshot, agent_owner, crew_snapshot};
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use media::{MAX_BYTES, Thread};
use serde::{Deserialize, Serialize};
use serde_json::json;
use store::{Part, Pending, write_new};

const SLICE_ID: &str = "shared/message-media";
/// The board: who does a task.
const TASKS: &str = "shared/assignments";

type Known = Arc<dyn Fn(&Thread) -> bool + Send + Sync>;
type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;
type Mine = Arc<dyn Fn(&str, &str) -> bool + Send + Sync>;

#[derive(Clone)]
struct MediaState {
    store: SliceStore,
    /// Whether the other side of a conversation exists for a new file: an agent of the crew
    /// who was not excluded.
    known: Known,
    now: Clock,
    /// Whether this agent is this person's own.
    mine: Mine,
    /// Whether this person does this task.
    does: Mine,
}

impl MediaState {
    fn configured() -> Self {
        let mut state = Self::new(
            Store::configured(),
            Arc::new(known_in_project),
            Arc::new(now_ms),
        );
        state.mine = Arc::new(|person, agent| {
            let own = |crew: CrewSnapshot| {
                agent_owner(&crew.members, &crew.subscriptions, agent) == Some(person)
            };
            !app_core::exclusion::is_excluded(agent)
                && crew_snapshot(&Store::configured())
                    .ok()
                    .flatten()
                    .is_some_and(own)
        });
        state.does = Arc::new(|person, task| {
            app_platform::documents::read_records(&[TASKS])
                .and_then(|mut records| records.values.remove(TASKS))
                .is_some_and(|board| {
                    let mut tasks = board["items"].as_array().into_iter().flatten();
                    tasks
                        .find(|row| row["id"] == task)
                        .and_then(|row| row["ownerIds"].as_array())
                        .is_some_and(|who| who.iter().any(|id| id == person))
                })
        });
        state
    }

    fn new(store: Store, known: Known, now: Clock) -> Self {
        Self {
            store: store.for_slice(SLICE_ID).unwrap_or_else(|e| panic!("{e}")),
            known,
            now,
            mine: Arc::new(|_, _| false),
            does: Arc::new(|_, _| false),
        }
    }
}

/// The record kept beside the bytes.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Attachment {
    pub id: String,
    pub thread: String,
    pub name: String,
    #[serde(rename = "type")]
    pub mime: String,
    pub size: u64,
    pub created_at_ms: u64,
    /// The letter this file was sent with; from then on it is part of the conversation and is
    /// no longer a draft that can be removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached_to: Option<String>,
    /// Set while the letter that took the file is being written (attach); cleared once it is
    /// (confirm). A file still pending after ten minutes is a draft again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_since_ms: Option<u64>,
    /// When the owner last looked at the draft (GET/HEAD): a draft lives a day from then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at_ms: Option<u64>,
    /// What the receiving agent's CLI made of the file in its last turn with it (`delivered`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<Delivery>,
    /// A group's or meeting's file: the line it was sent with (`group:<dept>/<line>`,
    /// `meeting:<scope>/<parent>`). One file belongs to one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The agents a letter took the file for (`attach`); a letter written for one is also in `confirmed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recipients: Vec<Seat>,
    /// The agents whose letter was written (`confirm`): only they are sent the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confirmed: Vec<Seat>,
    /// A file taken from the project: the sent original whose bytes this record shows. It has none of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// The person who brought the file from outside, when not the owner: it is theirs alone to send, and no
    /// file of the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// The person an agent passed this file to in their talk: they open it, whoever's the agent is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// Where the bytes of a taken file are: always an original, never another taken record.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    pub thread: String,
    pub id: String,
}

/// Writes `found` of `from` as a file of `to`, the same bytes. The mark says what took it; none leaves a draft.
pub(super) fn refer(
    store: &SliceStore,
    from: &Thread,
    found: &Attachment,
    to: &Thread,
    now: u64,
    mark: Option<&str>,
) -> Result<Attachment, StoreError> {
    let mut copy = Attachment::draft(
        to,
        found.name.clone(),
        found.mime.clone(),
        found.size,
        now,
        Some(found.original(from)),
    );
    copy.attached_to = mark.map(str::to_owned);
    store.write_json(&paths(to, &copy.id).1, &copy)?;
    Ok(copy)
}

/// The path of a record's bytes: its own file, or the original it points at.
pub(super) fn blob_of(a: &Attachment, thread: &Thread) -> Option<String> {
    let Some(source) = &a.source else {
        return Some(paths(thread, &a.id).0);
    };
    let from = Thread::parse(&source.thread)?;
    media::valid_id(&source.id).then(|| paths(&from, &source.id).0)
}

/// One agent's letter that took a file of a group or a meeting.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Seat {
    pub agent: String,
    pub letter: String,
    pub since_ms: u64,
}

impl Attachment {
    /// A new file of a conversation that no letter has taken yet.
    pub(super) fn draft(
        thread: &Thread,
        name: String,
        mime: String,
        size: u64,
        now: u64,
        source: Option<Source>,
    ) -> Self {
        Self {
            id: media::new_id(),
            thread: thread.key(),
            name,
            mime,
            size,
            created_at_ms: now,
            attached_to: None,
            pending_since_ms: None,
            seen_at_ms: None,
            delivery: None,
            key: None,
            recipients: Vec::new(),
            confirmed: Vec::new(),
            source,
            by: None,
            to: None,
        }
    }

    /// Where its bytes really are: itself, or what it already points at.
    pub(super) fn original(&self, at: &Thread) -> Source {
        self.source.clone().unwrap_or_else(|| Source {
            thread: at.key(),
            id: self.id.clone(),
        })
    }

    /// Whether the file is part of a conversation: a letter with it was written. It is never removed from then on.
    pub(crate) fn is_sent(&self) -> bool {
        match self.key {
            Some(_) => !self.confirmed.is_empty(),
            None => self.attached_to.is_some() && self.pending_since_ms.is_none(),
        }
    }

    /// Whether this agent's letter was written.
    pub(crate) fn is_confirmed(&self, seat: &Seat) -> bool {
        self.confirmed
            .iter()
            .any(|c| c.agent == seat.agent && c.letter == seat.letter)
    }

    /// Takes the seats `gone` names off; with none left the file is a draft again, with a new day.
    pub(crate) fn drop_seats(&mut self, gone: impl Fn(&Seat) -> bool, now: u64) {
        self.recipients.retain(|s| !gone(s));
        if self.recipients.is_empty() {
            self.attached_to = None;
            self.key = None;
            self.created_at_ms = now;
        }
    }
}

/// The last turn's outcome for one sent file: which CLI, and `received` / `voice_file` /
/// `not_delivered`. providers writes it as the receiving agent, from the agent's profile.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Delivery {
    pub cli: String,
    pub outcome: String,
    pub at_ms: u64,
}

#[derive(Serialize)]
struct MediaRef<'a> {
    id: &'a str,
    name: &'a str,
    #[serde(rename = "type")]
    mime: &'a str,
    size: u64,
}

/// The slice's storage in the running project, for the operations other slices call.
pub(super) fn configured_store() -> SliceStore {
    Store::configured()
        .for_slice(SLICE_ID)
        .unwrap_or_else(|e| panic!("{e}"))
}

pub(super) fn router() -> Router {
    app_platform::access::lines::ship().serve("files", lines::app());
    routes(MediaState::configured())
}

fn routes(state: MediaState) -> Router {
    Router::new()
        .route("/files", get(library::list))
        .route("/{thread}/media", post(upload).get(of_thread))
        .route("/{thread}/media/{id}/keep", post(keep))
        .route("/{thread}/media/take", post(library::take))
        .route("/{thread}/media/{id}", get(read).delete(remove))
        .route("/{thread}/media/{id}/delivery", get(delivery))
        .route("/{thread}/media/{id}/words", get(words))
        // The handler reads the body itself and answers an oversized one with its own code.
        .layer(DefaultBodyLimit::disable())
        .layer(middleware::map_response(safe_headers))
        .with_state(state)
}

async fn safe_headers(mut res: Response) -> Response {
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'; img-src 'self'; media-src 'self'"),
    );
    h.insert(
        "Cross-Origin-Resource-Policy",
        HeaderValue::from_static("same-origin"),
    );
    res
}

fn fail(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": message, "code": code }))).into_response()
}

fn denied() -> Response {
    fail(
        StatusCode::FORBIDDEN,
        "media_denied",
        "Only the captain has access to attachments",
    )
}

fn not_found() -> Response {
    fail(
        StatusCode::NOT_FOUND,
        "media_not_found",
        "Attachment not found",
    )
}

fn broken(message: &str) -> Response {
    fail(StatusCode::INTERNAL_SERVER_ERROR, "media_failed", message)
}

fn too_large() -> Response {
    fail(
        StatusCode::PAYLOAD_TOO_LARGE,
        "media_too_large",
        "The file is larger than 50 MB",
    )
}

fn storage_failed(err: &StoreError) -> Response {
    if err.is_quota() {
        return fail(
            StatusCode::INSUFFICIENT_STORAGE,
            "quota_exceeded",
            "Not enough space in the project for the attachment",
        );
    }
    eprintln!("[message-media] storage: {err}");
    broken("Could not save the attachment")
}

/// The owner only (the gateway already checks it; the handler does not rely on that).
fn owner(access: Option<Extension<Access>>) -> Result<(), Response> {
    let Some(Extension(access)) = access else {
        return Err(fail(
            StatusCode::UNAUTHORIZED,
            "media_denied",
            "Sign in to the project",
        ));
    };
    match &access.user {
        Some(user) if user.owner => Ok(()),
        Some(_) => Err(denied()),
        None => Err(fail(
            StatusCode::UNAUTHORIZED,
            "media_denied",
            "Sign in to the project",
        )),
    }
}

/// The files of a task, not of a talk.
fn of_task(thread: &Thread) -> bool {
    matches!(thread, Thread::Meeting(scope) if scope.starts_with("task/"))
}

/// Who is at a conversation's files.
#[derive(PartialEq)]
enum Viewer {
    Captain,
    /// Whoever sees the task reads its files (any signed-in member); the person who does it puts theirs on it.
    Task(Option<String>),
    /// A person in a direct talk: their own files, and with `true` (their own agent) all that was sent there.
    /// A file of theirs reaches the agent only with a letter, which the mailbox takes or refuses.
    Talk(String, bool),
}

fn viewer(
    state: &MediaState,
    access: Option<Extension<Access>>,
    thread: &Thread,
) -> Result<Viewer, Response> {
    let user = access.as_ref().and_then(|Extension(a)| a.user.as_ref());
    let member = user.map(|u| u.id.clone());
    match (owner(access), member, thread) {
        (Ok(()), ..) => Ok(Viewer::Captain),
        (Err(_), Some(id), Thread::Meeting(scope)) if of_task(thread) => {
            let task = scope.trim_start_matches("task/");
            let does = !app_core::exclusion::is_excluded(&id) && (state.does)(&id, task);
            Ok(Viewer::Task(does.then_some(id)))
        }
        (Err(_), Some(id), Thread::Direct(agent)) if !app_core::exclusion::is_excluded(&id) => {
            let own = (state.mine)(&id, agent);
            Ok(Viewer::Talk(id, own))
        }
        (Err(r), ..) => Err(r),
    }
}

/// The conversation of the address, checked by its form; a new file also needs the other side.
fn thread_of(state: &MediaState, raw: &str, new_file: bool) -> Result<Thread, Response> {
    let Some(thread) = Thread::parse(raw) else {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "invalid_thread",
            "The conversation is not valid",
        ));
    };
    if new_file && !(state.known)(&thread) {
        return Err(denied());
    }
    Ok(thread)
}

fn id_of(raw: &str) -> Result<&str, Response> {
    if media::valid_id(raw) {
        Ok(raw)
    } else {
        Err(fail(
            StatusCode::BAD_REQUEST,
            "invalid_media_id",
            "The attachment id is not valid",
        ))
    }
}

pub(super) fn paths(thread: &Thread, id: &str) -> (String, String) {
    let folder = thread.folder();
    (format!("{folder}/{id}.bin"), format!("{folder}/{id}.json"))
}

fn load(state: &MediaState, thread: &Thread, id: &str) -> Result<Option<Attachment>, Response> {
    store::record(&state.store, thread, id).map_err(|e| {
        eprintln!("[message-media] read record: {:?}", e.kind());
        broken("Could not read the attachment")
    })
}

/// Everything about a new file that is known before its bytes are read.
fn admit(
    state: &MediaState,
    access: Option<Extension<Access>>,
    raw: &str,
    headers: &HeaderMap,
) -> Result<(Thread, Viewer), Response> {
    let thread = thread_of(state, raw, true)?;
    let who = viewer(state, access, &thread)?;
    if who == Viewer::Task(None) {
        return Err(denied());
    }
    let declared_len = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if declared_len.is_some_and(|n| n > MAX_BYTES as u64) {
        return Err(too_large());
    }
    Ok((thread, who))
}

async fn upload(
    State(state): State<MediaState>,
    access: Option<Extension<Access>>,
    Path(raw): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (thread, who) = match admit(&state, access, &raw, &headers) {
        Ok(admitted) => admitted,
        Err(r) => return r,
    };
    let bytes = match axum::body::to_bytes(body, MAX_BYTES).await {
        Ok(b) if b.is_empty() => {
            return fail(
                StatusCode::BAD_REQUEST,
                "invalid_media",
                "The file is empty",
            );
        }
        Ok(b) => b,
        Err(e) if is_length_limit(&e) => return too_large(),
        Err(_) => {
            return fail(
                StatusCode::BAD_REQUEST,
                "invalid_media",
                "The file was not received in full",
            );
        }
    };
    let name = media::clean_name(
        &headers
            .get("x-file-name")
            .and_then(|v| v.to_str().ok())
            .and_then(media::decode_name)
            .unwrap_or_default(),
    );
    let declared = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let mime = media::sniff(&bytes, declared, &name);
    let now = (state.now)();
    let mut attachment = Attachment::draft(
        &thread,
        name,
        mime.to_owned(),
        bytes.len() as u64,
        now,
        None,
    );
    // A person's file is theirs alone to send, as one brought through a messenger.
    if let Viewer::Talk(person, _) | Viewer::Task(Some(person)) = who {
        attachment.by = Some(person);
    }
    save(&state, thread, attachment, bytes).await
}

fn is_length_limit(err: &axum::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = source {
        if e.to_string().contains("length limit exceeded") {
            return true;
        }
        source = e.source();
    }
    false
}

/// Writes the file and its record. If the request goes away meanwhile (the person cancelled,
/// the connection broke, a pause began), what was written is removed again.
async fn save(
    state: &MediaState,
    thread: Thread,
    attachment: Attachment,
    bytes: axum::body::Bytes,
) -> Response {
    let (blob, record) = paths(&thread, &attachment.id);
    let (pending, writer) = Pending::new(state.store.clone(), blob, record);
    let store = state.store.clone();
    let saved = tokio::task::spawn_blocking(move || {
        let written = write_new(&store, &thread, &attachment, &bytes);
        writer.finish(written.is_ok());
        written.map(|()| attachment)
    })
    .await;
    match saved {
        Ok(Ok(a)) => {
            pending.keep();
            (
                StatusCode::CREATED,
                Json(MediaRef {
                    id: &a.id,
                    name: &a.name,
                    mime: &a.mime,
                    size: a.size,
                }),
            )
                .into_response()
        }
        Ok(Err(e)) => storage_failed(&e),
        Err(_) => broken("Could not save the attachment"),
    }
}

async fn remove(
    State(state): State<MediaState>,
    access: Option<Extension<Access>>,
    Path((raw, id)): Path<(String, String)>,
) -> Response {
    let thread = match thread_of(&state, &raw, false) {
        Ok(t) => t,
        Err(r) => return r,
    };
    let who = match viewer(&state, access, &thread) {
        Ok(Viewer::Task(_)) => return denied(),
        Ok(who) => who,
        Err(r) => return r,
    };
    let id = match id_of(&id) {
        Ok(id) => id.to_owned(),
        Err(r) => return r,
    };
    let (blob, record) = paths(&thread, &id);
    let slice = state.store.clone();
    // Under the records lock: a letter never takes a file while it is being removed.
    let done = tokio::task::spawn_blocking(move || -> Result<bool, StoreError> {
        let _one = store::RECORDS.lock().unwrap_or_else(|e| e.into_inner());
        // A record that cannot be read may be of a sent file: nothing is removed.
        if let Some(a) = store::record(&slice, &thread, &id)? {
            if a.attached_to.is_some() {
                return Ok(false);
            }
            if let Viewer::Talk(person, _) = &who
                && a.by.as_ref() != Some(person)
            {
                return Ok(false);
            }
        }
        slice.remove(&blob)?;
        slice.remove(&record)?;
        Ok(true)
    })
    .await;
    match done {
        Ok(Ok(true)) => StatusCode::NO_CONTENT.into_response(),
        Ok(Ok(false)) => fail(
            StatusCode::CONFLICT,
            "media_attached",
            "The attachment is already sent and is part of the conversation",
        ),
        Ok(Err(e)) => storage_failed(&e),
        Err(_) => broken("Could not delete the attachment"),
    }
}

/// Whether this viewer is shown the file: the one rule of its bytes and of its words.
fn shown(who: &Viewer, attachment: &Attachment) -> bool {
    match who {
        Viewer::Captain => true,
        // A draft is still its own person's: the conversation does not have it yet.
        Viewer::Task(_) => attachment.is_sent(),
        Viewer::Talk(person, own) => {
            (*own && attachment.is_sent())
                || attachment.by.as_ref() == Some(person)
                || attachment.to.as_ref() == Some(person)
        }
    }
}

async fn read(
    State(state): State<MediaState>,
    access: Option<Extension<Access>>,
    Path((raw, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let thread = match thread_of(&state, &raw, false) {
        Ok(t) => t,
        Err(r) => return r,
    };
    let who = match viewer(&state, access, &thread) {
        Ok(who) => who,
        Err(r) => return r,
    };
    let id = match id_of(&id) {
        Ok(id) => id.to_owned(),
        Err(r) => return r,
    };
    let attachment = match load(&state, &thread, &id) {
        Ok(Some(a)) => a,
        Ok(None) => return not_found(),
        Err(r) => return r,
    };
    if !shown(&who, &attachment) {
        return not_found();
    }
    if attachment.attached_to.is_none() {
        // A draft the owner looks at is still wanted: it lives a day from now.
        let (slice, thread, id, now) = (
            state.store.clone(),
            thread.clone(),
            id.clone(),
            (state.now)(),
        );
        let _ = tokio::task::spawn_blocking(move || store::seen(&slice, &thread, &id, now)).await;
    }
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let Some(blob) = blob_of(&attachment, &thread) else {
        return not_found();
    };
    let opened = match store::open(&state.store, &blob, range.as_deref()).await {
        Ok(Some(found)) => found,
        Ok(None) => return not_found(),
        Err(e) => {
            eprintln!("[message-media] read: {:?}", e.kind());
            return broken("Could not read the attachment");
        }
    };
    respond(&attachment, opened)
}

/// `GET /{thread}/media`: the files of this conversation that are there for good, the newest first; `from` says
/// whether an agent made the file or it was passed on. A task's card shows these.
async fn of_thread(
    State(state): State<MediaState>,
    access: Option<Extension<Access>>,
    Path(raw): Path<String>,
) -> Response {
    let thread = match thread_of(&state, &raw, false) {
        Ok(t) => t,
        Err(r) => return r,
    };
    match viewer(&state, access, &thread) {
        Ok(Viewer::Talk(..)) => return denied(),
        Ok(_) => {}
        Err(r) => return r,
    }
    let slice = state.store.clone();
    let found = tokio::task::spawn_blocking(move || store::records_of(&slice, &thread)).await;
    let Ok(mut found) = found else {
        return broken("Could not read the files");
    };
    found.retain(Attachment::is_sent);
    found.sort_by_key(|a| std::cmp::Reverse(a.created_at_ms));
    let files: Vec<_> = found
        .iter()
        .map(|a| {
            let from = if made(a) { "made" } else { "used" };
            json!({ "id": a.id, "name": a.name, "type": a.mime, "size": a.size, "from": from })
        })
        .collect();
    Json(json!({ "files": files })).into_response()
}

/// Made by an agent, not brought by a person.
pub(crate) fn made(a: &Attachment) -> bool {
    a.attached_to
        .as_deref()
        .is_some_and(|m| m.starts_with(lines::MADE))
}

/// `POST /{thread}/media/{id}/keep`: a draft put on a task stays with it: the owner's any, a person's their own.
async fn keep(
    State(state): State<MediaState>,
    access: Option<Extension<Access>>,
    Path((raw, id)): Path<(String, String)>,
) -> Response {
    let thread = match thread_of(&state, &raw, false) {
        Ok(thread) if of_task(&thread) => thread,
        Ok(_) => return not_found(),
        Err(r) => return r,
    };
    let person = match viewer(&state, access, &thread) {
        Ok(Viewer::Captain) => None,
        Ok(Viewer::Task(Some(person))) => Some(person),
        Ok(_) => return denied(),
        Err(r) => return r,
    };
    let id = match id_of(&id) {
        Ok(id) => id.to_owned(),
        Err(r) => return r,
    };
    let slice = state.store.clone();
    let done = tokio::task::spawn_blocking(move || -> Result<bool, StoreError> {
        let _one = store::RECORDS.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(Some(mut a)) = store::record(&slice, &thread, &id) else {
            return Ok(false);
        };
        if a.attached_to.is_none() {
            if person.is_some() && a.by != person {
                return Ok(false);
            }
            // From here on it is the task's, not one person's.
            a.by = None;
            a.attached_to = Some("task".to_owned());
            slice.write_json(&paths(&thread, &id).1, &a)?;
        }
        Ok(true)
    })
    .await;
    match done {
        Ok(Ok(true)) => StatusCode::NO_CONTENT.into_response(),
        Ok(Ok(false)) => not_found(),
        Ok(Err(e)) => storage_failed(&e),
        Err(_) => broken("Could not save the attachment"),
    }
}

/// What the agent's CLI made of a sent file, for the owner's chat (asked once a turn has answered).
async fn delivery(
    State(state): State<MediaState>,
    access: Option<Extension<Access>>,
    Path((raw, id)): Path<(String, String)>,
) -> Response {
    let thread = match thread_of(&state, &raw, false) {
        Ok(t) => t,
        Err(r) => return r,
    };
    let who = match viewer(&state, access, &thread) {
        Ok(Viewer::Task(_)) => return denied(),
        Ok(who) => who,
        Err(r) => return r,
    };
    let id = match id_of(&id) {
        Ok(id) => id.to_owned(),
        Err(r) => return r,
    };
    match load(&state, &thread, &id) {
        Ok(Some(a)) if !matches!(&who, Viewer::Talk(person, _) if a.by.as_ref() != Some(person)) => {
            Json(json!({ "delivery": a.delivery })).into_response()
        }
        Ok(_) => not_found(),
        Err(r) => r,
    }
}

/// What is said in a voice message, under its player: `{text, hearing}`; `hearing` while words may still come.
async fn words(
    State(state): State<MediaState>,
    access: Option<Extension<Access>>,
    Path((raw, id)): Path<(String, String)>,
) -> Response {
    let thread = match thread_of(&state, &raw, false) {
        Ok(t) => t,
        Err(r) => return r,
    };
    let who = match viewer(&state, access, &thread) {
        Ok(who) => who,
        Err(r) => return r,
    };
    let id = match id_of(&id) {
        Ok(id) => id.to_owned(),
        Err(r) => return r,
    };
    match load(&state, &thread, &id) {
        Ok(Some(a)) if shown(&who, &a) => {
            let blob = blob_of(&a, &thread);
            // Asked before the words are read: they are written before the recording leaves the queue.
            let queued = blob.as_deref().is_some_and(speech::holds);
            let text = blob.and_then(|blob| speech::words(&state.store, &blob));
            let hearing = text.is_none() && queued;
            Json(json!({ "text": text, "hearing": hearing })).into_response()
        }
        Ok(_) => not_found(),
        Err(r) => r,
    }
}

fn respond(attachment: &Attachment, (body, len, part): (Body, u64, Part)) -> Response {
    let content_type = if attachment.mime.starts_with("text/") {
        format!("{}; charset=utf-8", attachment.mime)
    } else {
        attachment.mime.clone()
    };
    let builder = Response::builder()
        .header(header::CONTENT_TYPE, content_type)
        .header(
            header::CONTENT_DISPOSITION,
            media::disposition(&attachment.mime, &attachment.name),
        )
        .header(header::ACCEPT_RANGES, "bytes");
    let built = match part {
        Part::Unsatisfiable => builder
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{len}"))
            .body(Body::empty()),
        Part::Range(start, end) => builder
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"))
            .header(header::CONTENT_LENGTH, end - start + 1)
            .body(body),
        Part::Whole => builder
            .status(StatusCode::OK)
            .header(header::CONTENT_LENGTH, len)
            .body(body),
    };
    built.unwrap_or_else(|_| broken("Could not read the attachment"))
}

/// The other side of a conversation in the project: an agent of the crew who was not excluded; a group or a
/// meeting has no one side.
pub(super) fn known_in_project(thread: &Thread) -> bool {
    let Thread::Direct(agent) = thread else {
        // A draft of a group or a meeting is only a draft: who is in it is asked when a letter takes the file.
        return true;
    };
    if app_core::exclusion::is_excluded(agent) {
        return false;
    }
    let Ok(Some(crew)) = app_platform::documents::crew_snapshot(&Store::configured()) else {
        return false;
    };
    crew.members
        .iter()
        .any(|m| m["id"].as_str() == Some(agent.as_str()) && m["kind"].as_str() == Some("agent"))
}

#[cfg(test)]
#[path = "../tests/letters.rs"]
mod letters;
#[cfg(test)]
#[path = "../tests/rooms.rs"]
mod rooms;
#[cfg(test)]
#[path = "../tests/rooms_world.rs"]
mod rooms_world;
#[cfg(test)]
#[path = "../tests/library.rs"]
mod taking;
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
