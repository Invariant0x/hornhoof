//! F08/F93: group conversations. The crew lounge and custom groups share the existing group journal.
//!
//! One history per group, kept here and nowhere else. WorkChat reads and writes it over HTTP, the Telegram
//! slice (F89) through the ports this slice declares. Both use the key `group:<departmentId>`. Who belongs is
//! read from the department's roster on every call, so a person taken off a department loses the history at
//! once. A person's message becomes one ordinary letter per addressee (scope `group:<id>`); the agent's
//! answer is appended when the letter is completed. F93: a colleague named in an agent's line gets it as a
//! letter too, and the colleague's answer goes back to the asker.
//!
//! The history is append-only, so a reader that remembers the id of the last line it saw (`after`) never misses
//! an answer that arrives later.

use super::{
    Binding, Delivery, DeliveryKind, DeliveryState, Failure, InboxState, MailboxFile, Party,
    attachments, deliver, fail_code, has_disallowed_control, sanitize_label, valid_agent_id,
};
use app_core::access::{Access, Principal};
use app_core::relay::LineAuthor;
use app_platform::documents::{crew_actor, crew_principal};
use app_platform::work::written_machine;
#[path = "group_roster.rs"]
mod roster;
#[path = "crew_turn.rs"]
pub(super) mod turn;
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use roster::{CREW_ID, agents, group};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::OwnedMutexGuard;

/// Lines kept per group, as the F08 journal keeps per meeting.
/// The lines a group keeps; a personal talk keeps and shows as much.
pub(super) const MAX_LINES: usize = 240;
/// Remembered client ids per group: enough to answer any repeat a client can still make.
const MAX_CLIENTS: usize = 512;
const MAX_TEXT_BYTES: usize = app_platform::TEXT_BYTES;
const MAX_CLIENT_ID: usize = 80;
const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;
/// The scope of every letter of a group, and the key of the group in WorkChat and Telegram.
pub(super) const SCOPE_PREFIX: &str = "group:";
pub(super) use app_core::relay::LOUNGE;
/// The owner of the departments and of their rosters.
const DEPARTMENTS: &str = "shared/departments";

/// A department as its roster gives it. `lead_id` belongs to the group when it names an agent of the crew.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Department {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub lead_id: Option<String>,
    #[serde(default)]
    pub agent_ids: Vec<String>,
    #[serde(default)]
    pub person_ids: Vec<String>,
}

/// The departments with their members, asked on behalf of the person who calls (any signed-in person may ask).
pub(super) type Roster =
    Arc<dyn Fn(&Principal) -> Result<Vec<Department>, StatusCode> + Send + Sync>;
pub(super) type Crew = Arc<dyn Fn() -> Value + Send + Sync>;

/// Where a group learns who belongs (the departments' roster) and how to reach an agent (the crew record).
#[derive(Clone)]
pub(super) struct Sources {
    roster: Roster,
    crew: Crew,
}

impl InboxState {
    #[cfg(test)]
    pub(super) fn with_groups(mut self, sources: Sources) -> Self {
        self.groups = sources;
        self
    }
}

impl Sources {
    /// The roster is the operation `roster` of `shared/departments`, asked for the calling person. A build
    /// without that slice still has the team lounge and custom groups.
    /// Any other failure, or an answer of another shape, is 503: nothing is shown that the roster did not say.
    pub(super) fn configured() -> Self {
        Self {
            roster: Arc::new(|who| {
                roster_from(app_platform::operations::call(
                    DEPARTMENTS,
                    who,
                    "roster",
                    json!({}),
                    super::super::resources(),
                ))
            }),
            crew: Arc::new(|| {
                app_platform::documents::read_records(&["shared/crew"])
                    .and_then(|r| r.values.get("shared/crew").cloned())
                    .unwrap_or_default()
            }),
        }
    }

    #[cfg(test)]
    pub(super) fn fixed(roster: Vec<Department>, crew: Value) -> Self {
        Self {
            roster: Arc::new(move |_| Ok(roster.clone())),
            crew: Arc::new(move || crew.clone()),
        }
    }
}

/// The departments in an answer of `roster`; see [`Sources::configured`].
pub(super) fn roster_from(
    answer: Result<Value, app_platform::operations::OperationError>,
) -> Result<Vec<Department>, StatusCode> {
    match answer {
        Ok(answer) => serde_json::from_value(answer).map_err(|_| StatusCode::SERVICE_UNAVAILABLE),
        Err(app_platform::operations::OperationError::UnknownOwner) => Ok(Vec::new()),
        Err(_) => Err(StatusCode::SERVICE_UNAVAILABLE),
    }
}

pub(super) fn routes() -> Router<InboxState> {
    Router::new()
        .route("/groups", get(roster::list).post(roster::create))
        .route("/groups/{id}/messages", get(history).post(post_message))
        .route("/groups/{id}/feed", post(feed))
        .route_layer(middleware::from_fn(person_guard))
}

/// Visibility is decided by membership, whether the signed-in person uses the public or local address.
async fn person_guard(req: Request, next: Next) -> Response {
    match req.extensions().get::<Access>() {
        None => failure(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Sign in to the project",
        )
        .into_response(),
        Some(access) if access.user.as_ref().is_none_or(|u| u.id.is_empty()) => failure(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Sign in to the project",
        )
        .into_response(),
        Some(_) => next.run(req).await,
    }
}

fn failure(status: StatusCode, code: &str, message: &str) -> Failure {
    fail_code(status, code, message, Value::Null)
}

fn person(access: &Access) -> Result<Principal, Failure> {
    access.user.clone().ok_or_else(|| {
        failure(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Sign in to the project",
        )
    })
}

/// The id of the department `name` as `agent` may say where it works: its head, or the first officer.
fn headed(
    departments: &[Department],
    name: &str,
    agent: &str,
    officer: bool,
) -> Result<String, &'static str> {
    let name = name.trim().to_lowercase();
    let found = departments.iter().find(|d| d.name.to_lowercase() == name);
    let found = found.ok_or("there is no department of that name")?;
    if officer || found.lead_id.as_deref() == Some(agent) {
        Ok(found.id.clone())
    } else {
        Err("only the department's head or the first officer says where it works")
    }
}

/// The answer without its `{"action":"repository",…}` blocks, and what the agent is to be told about them.
pub(super) async fn name_repositories(
    state: &InboxState,
    agent: &str,
    officer: bool,
    member: bool,
    answer: &str,
) -> Option<(String, Option<String>)> {
    let ours = |v: &Value| v["action"] == "repository";
    let (words, blocks) = app_platform::blocks::cut(answer, ours, &["\"repository\""])?;
    let mut told = Vec::new();
    for block in blocks {
        let done = match block {
            Ok(mut block) => {
                // The vault's entry is the captain's to name.
                if let Some(block) = block.as_object_mut().filter(|_| member) {
                    block.remove("entry");
                }
                name_repository(state, agent, officer, block).await
            }
            Err(_) => Err("the repository block is not valid JSON".to_owned()),
        };
        match done {
            Ok(None) => {}
            Ok(Some(note)) => told.push(note),
            Err(why) => told.push(format!("A repository block of your last answer was not taken: {why}. Send only that one again.")),
        }
    }
    Some((words, (!told.is_empty()).then(|| told.join(" "))))
}

async fn name_repository(
    state: &InboxState,
    agent: &str,
    officer: bool,
    block: Value,
) -> Result<Option<String>, String> {
    let who = app_platform::documents::crew_principal(agent, agent);
    let rows = departments(state, &who)
        .await
        .map_err(|_| "the departments cannot be read now")?;
    let name = block["department"].as_str().unwrap_or_default().to_owned();
    let mut input = block.clone();
    let id = headed(&rows, &name, agent, officer)?;
    input["department"] = json!(id);
    let done = tokio::task::spawn_blocking(move || {
        let who = app_platform::documents::crew_principal("inbox", "Service");
        app_platform::operations::call(
            "shared/repository",
            &who,
            "name",
            input,
            super::super::resources(),
        )
    })
    .await;
    let Ok(Ok(said)) = done else {
        return Err("the repository cannot be named now".to_owned());
    };
    if let Some(why) = said["message"].as_str() {
        return Err(why.to_owned());
    }
    // Made now if it is kept on the ship: another department may push into it before its own line has. Not
    // waited for, since a step on the mirrors can be long.
    tokio::task::spawn_blocking(move || {
        let who = app_platform::documents::crew_principal("inbox", "Service");
        let _ = app_platform::operations::call(
            "shared/task-copies",
            &who,
            "own",
            json!({ "department": id }),
            super::super::resources(),
        );
    });
    Ok((said["outcome"] == "keyless").then(|| format!(
        "The address for {name} has no key, so it is not taken up: until then the department works in the repository it had, or in one of its own on the ship. The captain adds the key: then name the address again with the id of the vault entry."
    )))
}

async fn departments(state: &InboxState, user: &Principal) -> Result<Vec<Department>, Failure> {
    let (roster, user) = (state.groups.roster.clone(), user.clone());
    tokio::task::spawn_blocking(move || roster(&user))
        .await
        .map_err(|_| {
            failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "roster",
                "The department rosters are unavailable",
            )
        })?
        .map_err(|_| {
            failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "roster",
                "The department rosters are unavailable",
            )
        })
}

async fn crew(state: &InboxState) -> Value {
    let crew = state.groups.crew.clone();
    tokio::task::spawn_blocking(move || crew())
        .await
        .unwrap_or_default()
}

/// The outside service a call says it comes from, in one spelling (`telegram`, `slack`); `Err` for a source
/// that is not one; `None` for the app itself.
fn service(user: &Principal, via: Option<&str>) -> Result<Option<String>, Failure> {
    if crew_actor(user).is_some() {
        return match via {
            Some("crew") | None => Ok(None),
            _ => Err(failure(
                StatusCode::FORBIDDEN,
                "not_member",
                "Invalid sender",
            )),
        };
    }
    match via {
        None => Ok(None),
        Some(v) if super::is_service_source(v) => Ok(Some(v.trim().to_ascii_lowercase())),
        Some(_) => Err(failure(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "Unknown source",
        )),
    }
}

/// The binding the agent's letters carry: its current subscription, profile and machine, as for a direct letter.
fn binding_of(crew: &Value, agent: &str) -> Binding {
    let text = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let member = crew["members"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["id"].as_str() == Some(agent))
        .cloned()
        .unwrap_or_default();
    let subscription = text(&member["subscriptionId"]).unwrap_or_default();
    let link = crew["subscriptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| !subscription.is_empty() && s["id"].as_str() == Some(subscription.as_str()))
        .cloned()
        .unwrap_or_default();
    Binding {
        machine_id: written_machine(&link, &member),
        profile_id: text(&link["profileId"]),
        subscription_id: subscription,
    }
}

// ---- the history --------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Sent,
    Answered,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Author {
    kind: String,
    id: String,
    name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    id: String,
    at: u64,
    author: Author,
    body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    via: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reply_to: Option<String>,
    status: Status,
}

/// An agent's answer the group still waits for: the letter (by its request id) and the message it answers.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Waiting {
    agent: String,
    request: String,
    reply_to: String,
    /// How many letters between agents led to this one.
    #[serde(default)]
    step: u8,
    /// A colleague's question: the answer goes back to the author of the line `reply_to`.
    #[serde(default)]
    ask: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Client {
    id: String,
    person: String,
    digest: String,
    line: String,
    pending: Vec<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct GroupFile {
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    lines: Vec<Line>,
    #[serde(default)]
    waiting: Vec<Waiting>,
    #[serde(default)]
    clients: Vec<Client>,
}

impl GroupFile {
    /// Zero-padded so that ids compare in the order they were written.
    fn id_of(seq: u64) -> String {
        format!("g-{seq:010}")
    }

    /// The id the next line will get: the files of a message are bound to it before it is written.
    fn next_id(&self) -> String {
        Self::id_of(self.seq + 1)
    }

    fn push(
        &mut self,
        at: u64,
        author: Author,
        body: String,
        via: Option<String>,
        reply_to: Option<String>,
        status: Status,
    ) -> Line {
        self.seq += 1;
        let line = Line {
            id: Self::id_of(self.seq),
            at,
            author,
            body,
            via,
            reply_to,
            status,
        };
        self.lines.push(line.clone());
        if self.lines.len() > MAX_LINES {
            let drop = self.lines.len() - MAX_LINES;
            self.lines.drain(..drop);
        }
        line
    }
}

/// Line numbers only grow, so a number tells what a person was shown also after the line left the history.
fn number(id: &str) -> usize {
    id.strip_prefix("g-")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// READ: a group as one person has read it. Where they stopped is their cursor, kept with their other ones
/// (`read.rs`).
pub(super) struct Shown {
    file: GroupFile,
    person: String,
    /// Lines said before the groups were counted here are read.
    since_ms: u64,
}

impl Shown {
    /// What others said after the line numbered `seen`. One's own lines, a refusal (a line with no words) and
    /// the lines of an excluded agent never count.
    pub(super) fn unread(&self, state: &InboxState, seen: usize) -> usize {
        let counts = |line: &&Line| {
            let author = &line.author;
            number(&line.id) > seen
                && line.at >= self.since_ms
                && line.status != Status::Failed
                && match author.kind.as_str() {
                    "agent" => !state.is_excluded(&author.id),
                    _ => author.id != self.person,
                }
        };
        self.file.lines.iter().filter(counts).count()
    }
}

/// The number of the line `through` of a group the person may open, and the group as they have read it.
pub(super) async fn shown(
    state: &InboxState,
    who: &Principal,
    dept: &str,
    through: &str,
    since_ms: u64,
) -> Result<(usize, Shown), Failure> {
    group(state, dept, who).await?;
    let file = load(state, dept).await?;
    if !file.lines.iter().any(|l| l.id == through) {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            "bad_through",
            "No such line was shown in this conversation",
        ));
    }
    let person = who.id.clone();
    Ok((
        number(through),
        Shown {
            file,
            person,
            since_ms,
        },
    ))
}

/// Every group the person may open that has something unread, by its conversation key. `seen` gives the number
/// their cursor stands at.
pub(super) async fn unread(
    state: &InboxState,
    who: &Principal,
    since_ms: u64,
    seen: impl Fn(&str) -> usize,
) -> Result<Vec<(String, usize)>, Failure> {
    let mut out = Vec::new();
    for dept in roster::visible(state, who).await? {
        let key = format!("{SCOPE_PREFIX}{}", dept.id);
        let shown = Shown {
            file: load(state, &dept.id).await?,
            person: who.id.clone(),
            since_ms,
        };
        let count = shown.unread(state, seen(&key));
        if count > 0 {
            out.push((key, count));
        }
    }
    Ok(out)
}

/// Under the slice's own folder (`inbox/`), beside the mailboxes (`inbox/<agent>.json`), never in their way.
fn path(dept: &str) -> String {
    format!("inbox/groups/{:x}.json", Sha256::digest(dept.as_bytes()))
}

fn locks() -> &'static Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>> {
    static LOCKS: std::sync::OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
        std::sync::OnceLock::new();
    LOCKS.get_or_init(Mutex::default)
}

/// One writer per group file. A mailbox lock is never taken while this one is held.
async fn lock(dept: &str) -> OwnedMutexGuard<()> {
    let mutex = {
        let mut map = locks().lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 256 {
            map.retain(|_, v| Arc::strong_count(v) > 1);
        }
        map.entry(dept.to_owned()).or_default().clone()
    };
    mutex.lock_owned().await
}

fn storage() -> Failure {
    failure(
        StatusCode::SERVICE_UNAVAILABLE,
        "storage",
        "Storage is unavailable",
    )
}

async fn load(state: &InboxState, dept: &str) -> Result<GroupFile, Failure> {
    let store = state.store.clone();
    let rel = path(dept);
    tokio::task::spawn_blocking(move || store.read_json::<GroupFile>(&rel))
        .await
        .map_err(|_| storage())?
        .map(Option::unwrap_or_default)
        .map_err(|_| storage())
}

async fn save(state: &InboxState, dept: &str, file: GroupFile) -> Result<(), Failure> {
    let store = state.store.clone();
    let rel = path(dept);
    tokio::task::spawn_blocking(move || store.write_json(&rel, &file))
        .await
        .map_err(|_| storage())?
        .map_err(|e| match e {
            app_platform::storage::StoreError::Quota => failure(
                StatusCode::INSUFFICIENT_STORAGE,
                "limit",
                "The group's history does not fit in storage",
            ),
            _ => storage(),
        })
}

/// The line as the WorkChat component takes it (`GroupMessage`), with the id, time, answer and status beside.
/// `me` is the person who asks: their own lines come as `who: "me"`. A Telegram reader passes `None` and gets
/// every person with a name.
fn view(line: &Line, me: Option<&str>) -> Value {
    let (id, name) = (line.author.id.as_str(), line.author.name.as_str());
    let author = match line.author.kind.as_str() {
        "agent" => LineAuthor::Agent(id),
        _ if me == Some(id) => LineAuthor::Me,
        _ => LineAuthor::Person { id, name },
    };
    let fields = author.fields().into_iter();
    let mut out = Value::Object(fields.map(|(key, v)| (key.into(), json!(v))).collect());
    out["body"] = json!(line.body);
    out["id"] = json!(line.id);
    out["at"] = json!(line.at);
    out["status"] = json!(line.status);
    if let Some(via) = &line.via {
        out["via"] = json!(via);
    }
    if let Some(reply_to) = &line.reply_to {
        out["replyTo"] = json!(reply_to);
    }
    out
}

/// One answer of an agent: who, when the letter was completed, and the text.
type Answer = (String, Option<u64>, String);

/// What became of the letters the group waits for: an answer or a refusal is appended, the rest keep waiting.
/// One answer that covers several messages of the same person (the mailbox hands an agent its queued letters in
/// one batch) is appended once, as the answer to the last of them.
async fn settle(state: &InboxState, dept: &str, file: &mut GroupFile) -> bool {
    if file.waiting.is_empty() {
        return false;
    }
    let mut docs: HashMap<String, Option<MailboxFile>> = HashMap::new();
    for agent in file.waiting.iter().map(|w| w.agent.clone()) {
        if !docs.contains_key(&agent) {
            docs.insert(agent.clone(), state.load_doc(&agent).await.ok());
        }
    }
    let scope = format!("{SCOPE_PREFIX}{dept}");
    let now = state.now();
    let mut changed = false;
    let mut kept = Vec::new();
    // The answers appended in this pass (agent, completed at, text) and the line each was appended as.
    let mut appended: Vec<(Answer, String)> = Vec::new();
    // What each appended line answers.
    let mut heard: HashMap<String, Heard> = HashMap::new();
    for wait in std::mem::take(&mut file.waiting) {
        let meta = docs
            .get(&wait.agent)
            .and_then(Option::as_ref)
            .and_then(|doc| {
                doc.meta
                    .values()
                    .find(|m| m.request_id == wait.request && m.scope == scope)
            });
        let Some(meta) = meta else {
            kept.push(wait);
            continue;
        };
        let author = Author {
            kind: "agent".into(),
            id: wait.agent.clone(),
            name: wait.agent.clone(),
        };
        match meta.delivery_state {
            // An answer that was only a decision is no line.
            DeliveryState::Completed if meta.response_text.as_deref() == Some("") => {
                changed = true;
            }
            DeliveryState::Completed => {
                let raw = meta.response_text.as_deref().unwrap_or_default();
                let body = if dept == CREW_ID {
                    turn::lounge_answer(raw, &wait.agent, meta.completed_at_ms.unwrap_or(0)).await
                } else {
                    turn::public_answer(raw)
                };
                let key = (wait.agent.clone(), meta.completed_at_ms, body.clone());
                let from = file
                    .lines
                    .iter()
                    .find(|l| l.id == wait.reply_to && l.author.kind == "agent")
                    .map(|l| l.author.id.clone());
                let id = if let Some((_, id)) = appended.iter().find(|(k, _)| *k == key) {
                    // The same answer to a later message of the batch: it answers the last one.
                    if let Some(line) = file.lines.iter_mut().find(|l| l.id == *id) {
                        line.reply_to = Some(wait.reply_to.clone());
                    }
                    id.clone()
                } else {
                    // A file the agent wrote into its words lies in its own talk: it is passed on into the group.
                    let who = crew_principal(&wait.agent, &wait.agent);
                    let body = attachments::placed(state.media, &who, &wait.agent, &scope, &body);
                    let line = file.push(
                        now,
                        author,
                        body,
                        None,
                        Some(wait.reply_to),
                        Status::Answered,
                    );
                    appended.push((key, line.id.clone()));
                    line.id
                };
                let about = heard.entry(id).or_default();
                about.step = about.step.max(wait.step);
                if wait.ask {
                    about.askers.extend(from);
                }
                changed = true;
            }
            // Blocked waits: the owner may still resume it. Only an abandoned letter is a refusal.
            DeliveryState::Abandoned => {
                file.push(
                    now,
                    author,
                    String::new(),
                    None,
                    Some(wait.reply_to),
                    Status::Failed,
                );
                changed = true;
            }
            DeliveryState::Pending
            | DeliveryState::Claimed
            | DeliveryState::Blocked
            | DeliveryState::Deferred => kept.push(wait),
        }
    }
    file.waiting = kept;
    for (_, id) in appended {
        if let Some(about) = heard.remove(&id) {
            ask(state, dept, file, &id, about).await;
        }
    }
    changed
}

/// What a line of an agent answers: the step of its letter and the colleagues who asked.
#[derive(Default)]
struct Heard {
    step: u8,
    askers: Vec<String>,
}

/// What the group now waits for after an agent's line: the answer to a colleague's question goes back to who
/// asked, and whoever the line names is asked.
async fn ask(state: &InboxState, dept: &str, file: &mut GroupFile, id: &str, heard: Heard) {
    let Heard { step, askers } = heard;
    let step = step.saturating_add(1);
    let Some(line) = file.lines.iter().find(|l| l.id == id) else {
        return;
    };
    let (author, body) = (line.author.id.clone(), line.body.clone());
    if body.is_empty() || (askers.is_empty() && !body.contains('@')) {
        return;
    }
    let Ok((d, crew)) = group(state, dept, &crew_principal(&author, &author)).await else {
        return;
    };
    let members = agents(&d, &crew);
    let text = attachments::caption(&body).unwrap_or_default();
    // F93: an answer to a colleague calls nobody by @all.
    let named = roster::named(text, &members, &crew, askers.is_empty()).unwrap_or_default();
    let to = askers
        .iter()
        .map(|agent| (agent.clone(), false))
        .chain(named.into_iter().map(|agent| (agent, true)));
    let mut asked = Vec::new();
    for (agent, question) in to {
        if agent != author && members.contains(&agent) && !asked.contains(&agent) {
            asked.push(agent.clone());
            file.waiting.push(Waiting {
                request: request_id(dept, id, &author, &agent),
                agent,
                reply_to: id.into(),
                step,
                ask: question,
            });
        }
    }
}

/// An agent as the sender of a letter to a colleague.
fn colleague(crew: &Value, id: &str) -> Party {
    let name = app_platform::documents::member_name(crew, id).unwrap_or(id);
    Party {
        kind: "agent".into(),
        id: id.into(),
        name: sanitize_label(name, 80, id),
        role: None,
        department: None,
    }
}

/// The letters of the lines of agents: written once each, so calling again after a restart or a pause sends
/// only what never reached a mailbox. Never under the group lock.
async fn send_asks(state: &InboxState, dept: &str, file: &GroupFile) {
    if state.is_paused() {
        return;
    }
    let asked: Vec<(&Waiting, &Line)> = file
        .waiting
        .iter()
        .filter_map(|w| {
            let line = file.lines.iter().find(|l| l.id == w.reply_to)?;
            (line.author.kind == "agent").then_some((w, line))
        })
        .collect();
    if asked.is_empty() {
        return;
    }
    let crew = crew(state).await;
    let scope = format!("{SCOPE_PREFIX}{dept}");
    for (wait, line) in asked {
        let author = &line.author.id;
        let user = crew_principal(author, author);
        let round = Round {
            call: state.media,
            user: &user,
            crew: &crew,
            sender: colleague(&crew, author),
            scope: &scope,
            text: &line.body,
        };
        let to = std::slice::from_ref(&wait.agent);
        let request = |_: &str| wait.request.clone();
        dispatch(state, dept, &line.id, &round, to, HashMap::new(), request).await;
    }
}

/// Sends the letters of a line. An agent that takes none (excluded, mailbox full) answers nothing: the group
/// says so at once.
async fn dispatch(
    state: &InboxState,
    dept: &str,
    line: &str,
    round: &Round<'_>,
    pending: &[String],
    bounds: HashMap<String, attachments::Bound>,
    request: impl Fn(&str) -> String,
) {
    let refused = send_letters(state, round, pending, bounds, request).await;
    if refused.is_empty() {
        return;
    }
    let _guard = lock(dept).await;
    let Ok(mut file) = load(state, dept).await else {
        return;
    };
    let before = file.waiting.len();
    file.waiting
        .retain(|w| !(w.reply_to == line && refused.contains(&w.agent)));
    if file.waiting.len() == before {
        return;
    }
    for agent in &refused {
        let author = Author {
            kind: "agent".into(),
            id: agent.clone(),
            name: agent.clone(),
        };
        let reply_to = Some(line.to_owned());
        file.push(
            state.now(),
            author,
            String::new(),
            None,
            reply_to,
            Status::Failed,
        );
    }
    let _ = save(state, dept, file).await;
}

/// Called when a letter of a group scope is settled in an agent's mailbox, after the mailbox lock is released:
/// the answer goes into the history at once, not only when somebody next reads the group.
pub(super) fn settled(state: &InboxState, scope: &str) {
    let Some(dept) = scope
        .strip_prefix(SCOPE_PREFIX)
        .filter(|d| valid_agent_id(d))
    else {
        return;
    };
    let (state, dept) = (state.clone(), dept.to_owned());
    tokio::spawn(async move {
        let _ = read(&state, &dept).await;
    });
}

/// Read a group: settle what can be settled, send what agents asked, then hand out the lines.
async fn read(state: &InboxState, dept: &str) -> Result<GroupFile, Failure> {
    let file = {
        let _guard = lock(dept).await;
        let mut file = load(state, dept).await?;
        if settle(state, dept, &mut file).await {
            save(state, dept, file.clone()).await?;
        }
        file
    };
    send_asks(state, dept, &file).await;
    Ok(file)
}

/// The lines after `after` (oldest first), or the last `limit` lines before `before`. A cursor that is no longer
/// in the history (pushed out by the limit) is `410 cursor_gone`: the reader starts again from the end.
fn page<'a>(
    file: &'a GroupFile,
    after: Option<&str>,
    before: Option<&str>,
    limit: usize,
) -> Result<(Vec<&'a Line>, bool), Failure> {
    let position = |id: &str| {
        file.lines.iter().position(|l| l.id == id).ok_or_else(|| {
            failure(
                StatusCode::GONE,
                "cursor_gone",
                "The cursor is no longer in the history",
            )
        })
    };
    let limit = limit.clamp(1, MAX_LIMIT);
    if let Some(after) = after {
        let from = position(after)? + 1;
        let to = (from + limit).min(file.lines.len());
        return Ok((file.lines[from..to].iter().collect(), to < file.lines.len()));
    }
    let to = match before {
        Some(before) => position(before)?,
        None => file.lines.len(),
    };
    let from = to.saturating_sub(limit);
    Ok((file.lines[from..to].iter().collect(), from > 0))
}

// ---- handlers -----------------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct HistoryQuery {
    after: Option<String>,
    before: Option<String>,
    limit: Option<usize>,
}

async fn history(
    State(state): State<InboxState>,
    Extension(access): Extension<Access>,
    Path(id): Path<String>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Value>, Failure> {
    let user = person(&access)?;
    group(&state, &id, &user).await?;
    let file = read(&state, &id).await?;
    let (lines, more) = page(
        &file,
        query.after.as_deref(),
        query.before.as_deref(),
        query.limit.unwrap_or(DEFAULT_LIMIT),
    )?;
    let waiting: Vec<Value> = file
        .waiting
        .iter()
        .map(|w| json!({ "agentId": w.agent, "replyTo": w.reply_to }))
        .collect();
    let writing = writing(&state, &id, &file).await;
    Ok(Json(json!({
        "messages": lines.into_iter().map(|l| view(l, Some(&user.id))).collect::<Vec<_>>(),
        "more": more,
        "waiting": waiting,
        "writing": writing,
    })))
}

/// Who has a turn on this group right now.
async fn writing<'a>(state: &InboxState, id: &str, file: &'a GroupFile) -> Vec<&'a str> {
    let (scope, now) = (format!("{SCOPE_PREFIX}{id}"), state.now());
    let mut writing: Vec<&str> = Vec::new();
    for wait in &file.waiting {
        if !writing.contains(&wait.agent.as_str())
            && state
                .load_doc(&wait.agent)
                .await
                .is_ok_and(|doc| doc.writing(&scope, now))
        {
            writing.push(&wait.agent);
        }
    }
    writing
}

/// The port `groups/<id>/feed` of the Telegram slice: what came after its cursor, every person with a name.
async fn feed(
    State(state): State<InboxState>,
    Extension(access): Extension<Access>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, Failure> {
    let user = person(&access)?;
    service(&user, body["via"].as_str())?;
    group(&state, &id, &user).await?;
    let file = read(&state, &id).await?;
    let limit = body["limit"].as_u64().map_or(MAX_LIMIT, |n| n as usize);
    let (lines, _) = match body["after"].as_str() {
        Some(after) => page(&file, Some(after), None, limit)?,
        None => page(&file, None, None, limit)?,
    };
    // What one answer carries; the rest comes after this cursor.
    let mut size = 0;
    let mut fit = lines
        .iter()
        .take_while(|line| {
            size += 2 * line.body.len();
            size <= app_platform::BODY_BYTES / 2
        })
        .count();
    fit = fit.max(1);
    let lines = &lines[..fit.min(lines.len())];
    let cursor = lines
        .last()
        .map(|l| l.id.clone())
        .or_else(|| body["after"].as_str().map(str::to_owned))
        .or_else(|| file.lines.last().map(|l| l.id.clone()));
    Ok(Json(json!({
        "messages": lines.iter().map(|l| view(l, None)).collect::<Vec<_>>(),
        "cursor": cursor,
        "writing": writing(&state, &id, &file).await,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PostBody {
    text: String,
    client_id: String,
    #[serde(default)]
    to: Option<Vec<String>>,
    #[serde(default)]
    via: Option<String>,
    /// Set by the server only: the line comes of a turn that answered a colleague.
    #[serde(skip)]
    answers: bool,
}

/// A line in the lounge that is only read: nobody is woken and no model is called. The same id again adds none.
pub(in super::super) async fn note(
    state: &InboxState,
    sender: &str,
    name: &str,
    id: &str,
    text: &str,
) -> Result<(), Failure> {
    let _guard = lock(CREW_ID).await;
    let mut file = load(state, CREW_ID).await?;
    if file
        .clients
        .iter()
        .any(|c| c.id == id && c.person == sender)
    {
        return Ok(());
    }
    let author = Author {
        kind: "person".into(),
        id: sender.into(),
        name: name.into(),
    };
    let line = file.push(state.now(), author, text.into(), None, None, Status::Sent);
    file.clients.push(Client {
        id: id.into(),
        person: sender.into(),
        digest: String::new(),
        line: line.id,
        pending: Vec::new(),
    });
    if file.clients.len() > MAX_CLIENTS {
        let drop = file.clients.len() - MAX_CLIENTS;
        file.clients.drain(..drop);
    }
    save(state, CREW_ID, file).await
}

fn request_id(dept: &str, client: &str, person: &str, agent: &str) -> String {
    let mut hash = Sha256::new();
    for part in [dept, client, person, agent] {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    format!("grp-{}", &format!("{:x}", hash.finalize())[..32])
}

/// A repeat mends what the first try left: the files of its line are bound again to the same keys, which
/// message-media answers as the same, and its letters carry the line as it was written.
fn rebind(
    call: attachments::Call,
    user: &Principal,
    scope: &str,
    line: Option<&Line>,
    pending: &[String],
    letter_of: impl Fn(&str) -> String,
) -> Result<HashMap<String, attachments::Bound>, Failure> {
    let Some(line) = line else {
        return Ok(HashMap::new());
    };
    Ok(attachments::bind_group(call, user, pending, scope, &line.id, &line.body, letter_of)?.1)
}

/// What one message of a group is sent with: the person, the crew's records and the files' operations.
struct Round<'a> {
    call: attachments::Call,
    user: &'a Principal,
    crew: &'a Value,
    sender: Party,
    scope: &'a str,
    text: &'a str,
}

/// One letter per agent. The files of a letter are confirmed once it is written and let go if it is not. The agents
/// that took no letter (a binding that does not hold, an excluded agent, a full mailbox) are returned.
async fn send_letters(
    state: &InboxState,
    round: &Round<'_>,
    pending: &[String],
    mut bounds: HashMap<String, attachments::Bound>,
    request: impl Fn(&str) -> String,
) -> Vec<String> {
    let mut refused = Vec::new();
    for agent in pending {
        let bound = bounds.remove(agent);
        let Ok(binding) = binding_of(round.crew, agent).normalized() else {
            if let Some(bound) = bound {
                attachments::settle(round.call, round.user, bound, false);
            }
            refused.push(agent.clone());
            continue;
        };
        let letter = Delivery {
            step: 0,
            origin: None,
            request: request(agent),
            text: round.text.to_owned(),
            sender: round.sender.clone(),
            source: "group".into(),
            scope: round.scope.to_owned(),
            binding,
            delivery_kind: DeliveryKind::Plain,
            has_override: false,
            instruction: None,
            task: None,
            // The same request again is the same letter: a repeat or a restart writes nothing twice.
            once: true,
            owners_word: false,
        };
        let delivered = deliver(state, agent, letter).await;
        if let Some(bound) = bound {
            attachments::settle(round.call, round.user, bound, delivered.is_ok());
        }
        if delivered.is_err() {
            refused.push(agent.clone());
        }
    }
    refused
}

async fn post_message(
    State(state): State<InboxState>,
    Extension(access): Extension<Access>,
    Path(id): Path<String>,
    Json(body): Json<PostBody>,
) -> Result<(StatusCode, Json<Value>), Failure> {
    post_as(state, person(&access)?, id, body).await
}

/// The same journal, attachments and client-id handling for a direct crew publication and the HTTP port.
async fn post_as(
    state: InboxState,
    user: Principal,
    id: String,
    body: PostBody,
) -> Result<(StatusCode, Json<Value>), Failure> {
    let via = service(&user, body.via.as_deref())?;
    let (dept, crew) = group(&state, &id, &user).await?;
    let actor = crew_actor(&user);
    let text = body.text.trim().to_owned();
    let client = body.client_id.trim().to_owned();
    if text.is_empty()
        || text.len() > MAX_TEXT_BYTES
        || has_disallowed_control(&text)
        || client.is_empty()
        || client.len() > MAX_CLIENT_ID
        || client.chars().any(char::is_control)
    {
        return Err(failure(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "The message is empty or too long",
        ));
    }
    if state.is_paused() {
        return Err(failure(StatusCode::LOCKED, "paused", "Work is paused"));
    }
    let members = agents(&dept, &crew);
    let to = match &body.to {
        // An agent's line wakes only the colleagues it names.
        _ if actor.is_some() => {
            roster::named(attachments::caption(&text)?, &members, &crew, !body.answers)
                .unwrap_or_default()
                .into_iter()
                .filter(|a| actor != Some(a.as_str()))
                .collect()
        }
        None => roster::addressed(attachments::caption(&text)?, &members, &crew),
        Some(to) if to.iter().all(|a| members.contains(a)) => {
            members.iter().filter(|a| to.contains(a)).cloned().collect()
        }
        Some(_) => {
            return Err(failure(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid",
                "The addressee is not in the group",
            ));
        }
    };
    let digest = format!(
        "{:x}",
        Sha256::digest(json!([text, to, via]).to_string().as_bytes())
    );
    let name = sanitize_label(&user.name, 80, &user.id);
    let call = state.media;
    let scope = format!("{SCOPE_PREFIX}{id}");
    let letter_of = |agent: &str| request_id(&id, &client, &user.id, agent);
    // An agent's files were passed into the thread already, as those of its answers are. Only in the lounge does
    // message-media let an agent bind them to letters; a department's group would refuse the whole line.
    let binds = actor.is_none() || id == CREW_ID;

    // Under the group lock: the person's line, what the group now waits for, the client id. No mailbox is
    // touched here, so the lock order is always group, then (later and separately) mailbox.
    let (line, pending, status, bounds) = {
        let _guard = lock(&id).await;
        let mut file = load(&state, &id).await?;
        if let Some(seen) = file
            .clients
            .iter()
            .find(|c| c.id == client && c.person == user.id)
        {
            if seen.digest != digest {
                return Err(failure(
                    StatusCode::CONFLICT,
                    "client_id_reused",
                    "This clientId has already sent another message",
                ));
            }
            let line = file.lines.iter().find(|l| l.id == seen.line).cloned();
            let pending = seen.pending.clone();
            let bounds = match binds {
                true => rebind(call, &user, &scope, line.as_ref(), &pending, letter_of)?,
                false => HashMap::new(),
            };
            (line, pending, StatusCode::OK, bounds)
        } else {
            // The files of the message are bound to each agent's letter first: a refusal writes nothing.
            let (body, bounds) = match binds {
                true => attachments::bind_group(
                    call,
                    &user,
                    if to.is_empty() { &members } else { &to },
                    &scope,
                    &file.next_id(),
                    &text,
                    letter_of,
                )?,
                false => (text.clone(), HashMap::new()),
            };
            let author = Author {
                kind: if actor.is_some() { "agent" } else { "person" }.into(),
                id: actor.unwrap_or(&user.id).to_owned(),
                name: name.clone(),
            };
            let line = file.push(state.now(), author, body, via.clone(), None, Status::Sent);
            for agent in &to {
                file.waiting.push(Waiting {
                    agent: agent.clone(),
                    request: request_id(&id, &client, &user.id, agent),
                    reply_to: line.id.clone(),
                    step: u8::from(actor.is_some()),
                    ask: actor.is_some(),
                });
            }
            file.clients.push(Client {
                id: client.clone(),
                person: user.id.clone(),
                digest,
                line: line.id.clone(),
                pending: to.clone(),
            });
            if file.clients.len() > MAX_CLIENTS {
                let drop = file.clients.len() - MAX_CLIENTS;
                file.clients.drain(..drop);
            }
            if let Err(error) = save(&state, &id, file).await {
                attachments::release_all(call, &user, bounds);
                return Err(error);
            }
            (Some(line), to.clone(), StatusCode::ACCEPTED, bounds)
        }
    };
    let Some(line) = line else {
        // The message was pushed out of the history by the limit: the repeat changes nothing.
        return Ok((
            status,
            Json(json!({ "message": Value::Null, "pending": pending })),
        ));
    };

    // The journal line itself commits these files. An agent's letters to colleagues leave apart, as those of
    // its answers do: its own mailbox may be locked here.
    if pending.is_empty() || actor.is_some() {
        for bound in bounds.into_values() {
            attachments::settle(call, &user, bound, true);
        }
        settled(&state, &scope);
        return Ok((
            status,
            Json(json!({ "message": view(&line, Some(&user.id)), "pending": pending })),
        ));
    }

    // One letter per agent. A repeat writes the same request ids again, which the mailbox takes as the same letter,
    // so a crash between the history and the letters is mended by the repeat and nothing is sent twice.
    let sender = Party {
        kind: "person".into(),
        id: sanitize_label(&user.id, 64, "user"),
        name,
        role: None,
        department: None,
    };
    let round = Round {
        call,
        user: &user,
        crew: &crew,
        sender,
        scope: &scope,
        text: &line.body,
    };
    dispatch(&state, &id, &line.id, &round, &pending, bounds, letter_of).await;
    Ok((
        status,
        Json(json!({ "message": view(&line, Some(&user.id)), "pending": pending })),
    ))
}

#[cfg(test)]
#[path = "../tests/groups_files_tests.rs"]
mod files_tests;
#[cfg(test)]
#[path = "../tests/groups_tests.rs"]
mod tests;
