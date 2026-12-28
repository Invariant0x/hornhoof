#[path = "aboard.rs"]
mod aboard;
#[path = "attachments.rs"]
mod attachments;
#[path = "core_turn.rs"]
pub(super) mod core_turn;
#[path = "groups.rs"]
mod groups;
#[path = "mailbox.rs"]
mod mailbox;
#[path = "memory.rs"]
mod memory;
#[path = "off_tab.rs"]
pub(super) mod off_tab;
#[path = "off_tab_worker.rs"]
pub(super) mod off_tab_worker;
#[cfg(test)]
#[path = "../tests/pins_tests.rs"]
mod pins_tests;
#[path = "port.rs"]
mod port;
#[path = "reminders.rs"]
mod reminders;
#[path = "turn_start.rs"]
pub(super) mod turn_start;
pub(super) use port::operation;
#[path = "read.rs"]
mod read;
#[path = "records.rs"]
mod records;
#[path = "recover.rs"]
mod recover;
pub(super) use recover::late as late_answers;

use app_core::access::Access;
use app_core::clock::now_ms;
use app_platform::documents::{CrewSnapshot, agent_owner};
use app_platform::ports::incoming::{MAX_FILES, trailing};
use app_platform::storage::{FileStamp, SliceStore, Store, StoreError};
use app_platform::turn_rules::{End, Fact, Next, Report};
use app_platform::words::said_from;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::StatusCode,
    middleware::{self, Next as Onward},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailbox::{Letter, Mailbox, Party};
use off_tab::Seat;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use tokio::sync::OwnedMutexGuard;

const MAX_BODY_BYTES: usize = app_platform::BODY_BYTES;
const MAX_AGENT_LEN: usize = 64;
const MAX_SOURCE_LEN: usize = 64;
const MAX_SCOPE_LEN: usize = 128;
const MAX_BINDING_FIELD_LEN: usize = 128;
const MAX_REASON_LEN: usize = 300;
/// The private instruction stored until delivery.
const MAX_INSTRUCTION_BYTES: usize = 32 * 1024;
/// The term of a tab's lease. The server's carries one only for an older version to read.
const LEASE_TTL_MS: u64 = 290_000;
const DEFAULT_PAGE_LIMIT: usize = 20;
const MAX_PAGE_LIMIT: usize = 200;
/// The most letter text of one request.
const MAX_BATCH_CHARS: usize = 4_000;
/// The most letters of one request.
const MAX_BATCH_LETTERS: usize = 32;
const MAX_CONVERSATION_TURNS: usize = groups::MAX_LINES;
/// The turns of it a model is told.
const MAX_MODEL_HISTORY: usize = 20;
/// And their characters, as providers takes them: a long answer pushes older turns out, not the letter.
const MAX_MODEL_HISTORY_CHARS: usize = 32_000;
const MAX_CONVERSATION_TURN_CHARS: usize = 16_384;
/// Done letters a box keeps of one conversation: what the chat shows, a letter and its answer being two turns.
const KEPT_PER_CONVERSATION: usize = MAX_CONVERSATION_TURNS / 2;
const SLICE_ID: &str = "shared/inbox";

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;
type PauseEpoch = Arc<dyn Fn() -> u64 + Send + Sync>;
pub(super) type Failure = (StatusCode, Json<Value>);

/// By recipient: the stamp of the box's file, the memory reset it was read under, and the box. Messengers and open
/// pages ask after every box about once a second, and parsing them all each time took half a processor.
type Boxes = Arc<std::sync::Mutex<HashMap<String, (FileStamp, u64, MailboxFile)>>>;

#[derive(Clone)]
pub(super) struct InboxState {
    pub(super) store: SliceStore,
    locks: Arc<AgentLocks>,
    clock: Clock,
    pause_epoch: PauseEpoch,
    /// F76: a member who left the crew takes no new letters and is given none.
    excluded: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    /// READ: mailboxes already in the index of `read::summary`.
    indexed: Arc<std::sync::Mutex<HashSet<String>>>,
    /// The boxes as they were last read, so that one that did not change is not read again.
    boxes: Boxes,
    /// F45: the crew as the platform sees it, with what each agent is bound to.
    seats: Seats,
    /// The server's own instruction blocks for a turn the tab takes.
    tab_blocks: TabBlocks,
    /// F76: who the first officer is, as crew answers it.
    officer: Officer,
    /// The crew's `hire_step`: hiring is the crew's rule, the mailbox carries its answers and its letter.
    hiring: Hiring,
    /// F08: the rosters of the departments and the crew, for the group chats.
    groups: groups::Sources,
    /// MEDIA: how an operation of shared/message-media is called (a stand-in in tests).
    media: attachments::Call,
    /// F72: pending recipients and cancellation of active server deliveries.
    off_tab: Arc<off_tab::OffTabRuntime>,
    /// F72: how a begun turn ended, as providers tells it (a stand-in in tests).
    outcomes: recover::Outcomes,
    /// Whether another computer still has an order of an agent, as machines tells it (a stand-in in tests).
    holds: recover::Outcomes,
    /// The `hand_in` operation of `shared/providers`.
    hand_ins: recover::Outcomes,
    /// The turns the core's program runs.
    core: core_turn::Core,
    /// Whether this server is going, for a new version or on a signal (a stand-in in tests).
    leaving: Arc<dyn Fn() -> bool + Send + Sync>,
    /// When this process took up the mailboxes.
    started_ms: u64,
    /// Counts what is written to any box, from the time of the start on, so that a new start counts anew.
    changed: Arc<tokio::sync::watch::Sender<u64>>,
}

type Seats = Arc<dyn Fn() -> Option<app_platform::documents::CrewSnapshot> + Send + Sync>;
type Officer = Arc<dyn Fn() -> Option<String> + Send + Sync>;
type Hiring = Arc<dyn Fn(&Value) -> Value + Send + Sync>;
type TabBlocks = Arc<dyn Fn(&Value) -> Vec<String> + Send + Sync>;

#[derive(Default)]
struct AgentLocks {
    map: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl AgentLocks {
    async fn lock(&self, recipient: &str) -> Result<OwnedMutexGuard<()>, Failure> {
        let mutex = {
            let mut guard = self
                .map
                .lock()
                .map_err(|_| fail(StatusCode::INTERNAL_SERVER_ERROR, "Mailbox lock failed"))?;
            if guard.len() > 256 {
                guard.retain(|_, v| Arc::strong_count(v) > 1);
            }
            guard
                .entry(recipient.to_owned())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone()
        };
        Ok(mutex.lock_owned().await)
    }
}

impl InboxState {
    fn configured() -> Self {
        let mut state = Self::with_pause(
            Store::configured(),
            Arc::new(now_ms),
            Arc::new(app_core::pause::epoch),
        );
        state.hiring = Arc::new(crew_hire_step);
        state.tab_blocks = Arc::new(app_platform::work::tab_instructions);
        state.core.program = app_platform::aicore::ship();
        state
    }

    #[cfg(test)]
    fn new(store: Store, clock: Clock) -> Self {
        Self::with_pause(store, clock, Arc::new(|| 0))
    }

    fn with_pause(store: Store, clock: Clock, pause_epoch: PauseEpoch) -> Self {
        Self {
            started_ms: clock(),
            changed: Arc::new(tokio::sync::watch::channel(clock()).0),
            store: store.for_slice(SLICE_ID).unwrap_or_else(|e| panic!("{e}")),
            locks: Arc::new(AgentLocks::default()),
            clock,
            pause_epoch,
            seats: Arc::new(|| {
                app_platform::documents::crew_snapshot(&Store::configured())
                    .ok()
                    .flatten()
            }),
            tab_blocks: Arc::new(|_| Vec::new()),
            officer: Arc::new(officer_now),
            hiring: Arc::new(|_| json!({})),
            excluded: Arc::new(app_core::exclusion::is_excluded),
            indexed: Arc::default(),
            boxes: Boxes::default(),
            groups: groups::Sources::configured(),
            media: attachments::media_op,
            off_tab: Arc::new(off_tab::OffTabRuntime::default()),
            outcomes: Arc::new(recover::turn_outcome),
            hand_ins: Arc::new(|agent, input| recover::providers("hand_in", agent, input)),
            holds: Arc::new(|agent, input| recover::machines("holds_turn", agent, input)),
            core: core_turn::Core {
                kinds: app_platform::aicore::MOVED,
                program: None,
                providers: Arc::new(recover::providers),
                machines: Arc::new(recover::machines),
            },
            leaving: Arc::new(app_platform::activity::leaving),
        }
    }

    #[cfg(test)]
    fn with_media(mut self, media: attachments::Call) -> Self {
        self.media = media;
        self
    }

    #[cfg(test)]
    fn with_excluded(mut self, excluded: Arc<dyn Fn(&str) -> bool + Send + Sync>) -> Self {
        self.excluded = excluded;
        self
    }

    pub(super) fn officer(&self) -> Option<String> {
        (self.officer)()
    }

    /// F102: who keeps the board.
    pub(super) fn keeper(&self) -> Option<String> {
        let officer = self.officer();
        let members = (self.seats)().map(|crew| crew.members).unwrap_or_default();
        let gone = |id: &str| self.is_excluded(id);
        app_platform::documents::keeper_of(&members, gone, officer.as_deref()).map(str::to_owned)
    }

    pub(super) fn is_excluded(&self, recipient: &str) -> bool {
        (self.excluded)(recipient)
    }

    fn refuse_excluded(&self, recipient: &str) -> Result<(), Failure> {
        if (self.excluded)(recipient) {
            return Err(fail_code(
                StatusCode::FORBIDDEN,
                "excluded",
                "The member was removed from the team; letters are neither taken nor given out",
                Value::Null,
            ));
        }
        Ok(())
    }

    pub(super) fn now(&self) -> u64 {
        (self.clock)()
    }

    fn stamp(&self, recipient: &str, binding: &Binding) -> off_tab::Stamp {
        let reset = app_core::exclusion::memory_reset_at(recipient);
        (self.current_pause_epoch(), reset, binding.clone())
    }

    fn current_pause_epoch(&self) -> u64 {
        (self.pause_epoch)()
    }

    pub(super) fn is_paused(&self) -> bool {
        (self.current_pause_epoch() & 1) != 0
    }

    fn paused_since(&self, generation: u64) -> bool {
        let current = self.current_pause_epoch();
        (current & 1) != 0 || current != generation
    }

    async fn load_doc(&self, recipient: &str) -> Result<MailboxFile, Failure> {
        // Best effort: a mailbox missing from the index now is added on its next load.
        let _ = read::index(self, recipient).await;
        self.read_doc(recipient).await
    }

    async fn read_doc(&self, recipient: &str) -> Result<MailboxFile, Failure> {
        let (store, boxes) = (self.store.clone(), self.boxes.clone());
        let name = recipient.to_owned();
        tokio::task::spawn_blocking(move || read_box(&store, &boxes, name))
            .await
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| {
                fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Could not read the mailbox",
                )
            })
    }

    async fn save_doc(&self, recipient: &str, doc: MailboxFile) -> Result<(), Failure> {
        if doc.memory.since < app_core::exclusion::memory_reset_at(recipient) {
            return Err(fail(StatusCode::CONFLICT, "Agent memory was reset"));
        }
        let ready = doc.ready_for_worker();
        let owes = !doc.answers_owed.is_empty();
        let late = !doc.late_turns().is_empty();
        let store = self.store.clone();
        let rel = storage_path(recipient);
        tokio::task::spawn_blocking(move || store.write_json(&rel, &doc))
            .await
            .map_err(|e| StoreError::Io(std::io::Error::other(e)))
            .and_then(|result| result)
            .map_err(map_store_error)
            .inspect(|_| {
                self.off_tab.observe(recipient, ready, owes, late);
                self.changed.send_modify(|count| *count += 1);
            })
    }
}

fn read_box(store: &SliceStore, boxes: &Boxes, recipient: String) -> std::io::Result<MailboxFile> {
    let rel = storage_path(&recipient);
    let reset = app_core::exclusion::memory_reset_at(&recipient);
    // Looked at before it is read: a write in between is read again next time.
    let stamp = store.stamp(&rel)?;
    if let (Some(stamp), Ok(known)) = (stamp, boxes.lock())
        && let Some((of, under, doc)) = known.get(&recipient)
        && (*of, *under) == (stamp, reset)
    {
        return Ok(doc.clone());
    }
    let doc = store
        .read_json::<MailboxFile>(&rel)?
        .unwrap_or_default()
        .for_generation(reset)
        .requeue_old()
        .upgrade()?
        .pruned(KEPT_PER_CONVERSATION);
    if let (Some(stamp), Ok(mut known)) = (stamp, boxes.lock()) {
        known.insert(recipient, (stamp, reset, doc.clone()));
    }
    Ok(doc)
}

fn map_store_error(err: StoreError) -> Failure {
    match err {
        StoreError::Quota => fail(
            StatusCode::INSUFFICIENT_STORAGE,
            "Not enough space to save the mailbox",
        ),
        StoreError::OwnershipDenied(_) | StoreError::Io(_) => fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not save the mailbox",
        ),
    }
}

pub(super) fn shared() -> InboxState {
    static SHARED: std::sync::OnceLock<InboxState> = std::sync::OnceLock::new();
    SHARED.get_or_init(InboxState::configured).clone()
}

pub(super) fn router() -> Router {
    router_with_state(shared())
}

fn router_with_state(state: InboxState) -> Router {
    Router::new()
        .route("/", get(ready))
        .route("/{recipient}/letter/{letter_id}", get(letter_status))
        .route("/{recipient}/claim", post(claim))
        .route("/{recipient}/complete", post(complete))
        .route("/{recipient}/fail", post(fail_claim))
        .route_layer(middleware::from_fn(owner_guard))
        // A person writes to their own agents, reads what became of the letter and their own letters of the
        // box: the handlers check it.
        .route("/{recipient}/page", get(page))
        .route("/{recipient}/letters/{request_id}", get(letter_by_request))
        .route("/{recipient}/send", post(send))
        // READ: a signed-in person's own read marks; they check the person and the conversation.
        .merge(read::routes())
        // F08 groups: any signed-in person, each group by its roster; not behind the owner's guard.
        .merge(groups::routes())
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
}

async fn owner_guard(req: Request, next: Onward) -> Response {
    let Some(access) = req.extensions().get::<Access>() else {
        return fail(StatusCode::UNAUTHORIZED, "Sign in to the project").into_response();
    };
    let Some(user) = &access.user else {
        return fail(StatusCode::UNAUTHORIZED, "Sign in to the project").into_response();
    };
    if !user.owner {
        return fail(StatusCode::FORBIDDEN, "Only for the owner").into_response();
    }
    next.run(req).await
}

fn storage_path(recipient: &str) -> String {
    format!("inbox/{recipient}.json")
}

pub(super) fn fail(status: StatusCode, message: &str) -> Failure {
    (status, Json(json!({ "error": message })))
}

fn require_lease(doc: &MailboxFile, claim_id: &str) -> Result<ActiveLease, Failure> {
    if let Some(lease) = doc.held(claim_id) {
        return Ok(lease.clone());
    }
    let (code, message) = match doc.leases().next() {
        None => ("no_lease", "No batch is claimed now"),
        Some(_) => ("invalid_claim", "The batch is claimed by another handler"),
    };
    Err(fail_code(StatusCode::CONFLICT, code, message, Value::Null))
}

pub(super) fn fail_code(status: StatusCode, code: &str, message: &str, extra: Value) -> Failure {
    let mut map = match extra {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    map.insert("error".into(), Value::String(message.into()));
    map.insert("code".into(), Value::String(code.into()));
    (status, Json(Value::Object(map)))
}

/// Letters, digits, `-` and `_`, from 1 to `max` bytes.
fn plain_token(id: &str, max: usize) -> bool {
    !id.is_empty()
        && id.len() <= max
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(super) fn valid_agent_id(id: &str) -> bool {
    plain_token(id, MAX_AGENT_LEN)
}

/// A request id a caller may look a letter up by (F89 Telegram: `tg-<hex>`).
pub(super) fn valid_request_token(id: &str) -> bool {
    plain_token(id, 128)
}

/// The outside messengers whose people write through the `send` port: Telegram (F89) and Slack (F90).
/// The spelling of the source does not matter, so no variant of it slips past the rule below.
pub(super) fn is_service_source(source: &str) -> bool {
    matches!(
        source.trim().to_ascii_lowercase().as_str(),
        "telegram" | "slack"
    )
}

/// A letter that came in through an outside service (Telegram, Slack) is a person's own conversation with
/// the agent and goes nowhere else. A department's group is not a letter: it is the group's shared history
/// (its own route, which checks who is in the department), so a `group:` letter from a service would bypass both.
fn refuse_foreign_conversation(letter: &Delivery) -> Result<(), Failure> {
    let own = format!("direct:{}", letter.sender.id);
    if !is_service_source(&letter.source) || (letter.sender.kind == "person" && letter.scope == own)
    {
        return Ok(());
    }
    Err(fail_code(
        StatusCode::BAD_REQUEST,
        "conversation_not_allowed",
        "A letter from an outside service can only go to its author's conversation",
        Value::Null,
    ))
}

fn disallowed(c: char) -> bool {
    c.is_control() && !matches!(c, '\n' | '\r' | '\t')
}

fn has_disallowed_control(text: &str) -> bool {
    text.chars().any(disallowed)
}

fn sanitize_label(input: &str, max_len: usize, fallback: &str) -> String {
    sanitize_opt(Some(input.to_owned()), max_len).unwrap_or_else(|| fallback.to_owned())
}

pub(super) fn sanitize_opt(input: Option<String>, max_len: usize) -> Option<String> {
    input.and_then(|s| {
        let cleaned: String = s
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(max_len)
            .collect();
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned)
        }
    })
}

fn sanitize_department(input: Option<Value>) -> Option<Value> {
    match input {
        Some(Value::String(s)) => sanitize_opt(Some(s), 64).map(Value::String),
        _ => None,
    }
}

fn new_claim_id() -> Result<String, Failure> {
    let mut bytes = [0u8; 24];
    OsRng.try_fill_bytes(&mut bytes).map_err(|_| {
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not claim the batch",
        )
    })?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Binding {
    pub(super) subscription_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) machine_id: Option<String>,
}

impl Binding {
    pub(super) fn normalized(self) -> Result<Self, Failure> {
        let subscription_id = self.subscription_id.trim();
        if subscription_id.len() > MAX_BINDING_FIELD_LEN
            || subscription_id.chars().any(char::is_control)
        {
            return Err(fail(
                StatusCode::BAD_REQUEST,
                "Invalid subscription binding",
            ));
        }
        Ok(Self {
            subscription_id: subscription_id.to_owned(),
            profile_id: sanitize_opt(self.profile_id, MAX_BINDING_FIELD_LEN),
            machine_id: sanitize_opt(self.machine_id, MAX_BINDING_FIELD_LEN),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum DeliveryState {
    Pending,
    Claimed,
    Blocked,
    Completed,
    Abandoned,
    /// F72: its turn ended with an unknown outcome. It is never sent again by itself and does not hold up the
    /// letters after it.
    Deferred,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum DeliveryKind {
    #[default]
    Plain,
    Dialogue,
    Opening,
    Plan,
    Schedule,
    Action,
    Command,
}

fn infer_delivery_kind(explicit: Option<DeliveryKind>, source: &str, scope: &str) -> DeliveryKind {
    if let Some(kind) = explicit
        && kind != DeliveryKind::Plain
    {
        return kind;
    }
    let src = source.trim().to_ascii_lowercase();
    let scp = scope.trim().to_ascii_lowercase();
    let head = scope_head(&scp);
    let named = |names: &[&str]| names.contains(&src.as_str()) || names.contains(&head);
    if named(&["plan", "prepare", "preparation"]) {
        DeliveryKind::Plan
    } else if named(&["schedule", "scheduler"]) {
        DeliveryKind::Schedule
    } else if named(&["action", "directive"]) {
        DeliveryKind::Action
    } else if named(&["command", "override", "internal", "system"]) {
        DeliveryKind::Command
    } else {
        explicit.unwrap_or(DeliveryKind::Plain)
    }
}

/// What a scope is of: the whole of it, or what stands before its first `:`.
fn scope_head(scope: &str) -> &str {
    scope.split_once(':').map_or(scope, |(head, _)| head)
}

fn is_public_direct_source(source: &str) -> bool {
    // A messenger letter is the same person talking to the same agent; `send` lets it only into their own.
    is_service_source(source)
        || matches!(
            source.trim().to_ascii_lowercase().as_str(),
            "captain" | "direct"
        )
}

fn is_public_direct_scope(scope: &str) -> bool {
    let s = scope.trim().to_ascii_lowercase();
    !s.is_empty()
        && !matches!(
            scope_head(&s),
            "plan"
                | "prepare"
                | "preparation"
                | "schedule"
                | "scheduler"
                | "action"
                | "command"
                | "directive"
                | "meeting"
                | "task"
                | "internal"
                | "system"
                | "override"
        )
}

/// An answer as its words and its commands: the objects with an `action`, read by [`app_platform::blocks::cut`].
/// With no command there is nothing to stand beside. Every reader of an answer's commands takes it from here.
fn commands_of(answer: &str) -> (String, Vec<Value>) {
    let ours = |v: &Value| v["action"].is_string();
    let Some((words, blocks)) = app_platform::blocks::cut(answer, ours, &[]) else {
        return Default::default();
    };
    let mut commands: Vec<Value> = blocks.into_iter().flatten().collect();
    // A model that repeats its block means it once.
    commands.dedup();
    (words, commands)
}

/// A command for the server. A group line or a letter to a colleague that is one is not words to show; any other
/// text is the agent's to say.
fn is_action(text: &str) -> bool {
    !commands_of(text).1.is_empty()
}

/// A command the page carries out itself, off the answer it is shown.
fn is_for_page(command: &Value) -> bool {
    matches!(
        command["action"].as_str(),
        Some("gather" | "invite" | "ask" | "decision" | "project_tool" | "board")
    )
}

/// What stands beside a letter's record (`records.rs`): when it is tried next, and what a version before the
/// records reads after a rollback.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Retry {
    /// Not tried before this time, unless the binding changes or a pause ends.
    at_ms: Option<u64>,
    epoch: u64,
    /// Its turn is still to be asked about.
    check: bool,
    /// Times given again after a turn that may have worked; part of the turn's request id.
    again: u32,
    /// Its instruction is gone: it closes unless the answer is found.
    lost: bool,
    /// When the attempt now out was handed over.
    sent_ms: u64,
    /// Of a box from before the records, read once.
    #[serde(skip_serializing)]
    failures: u32,
    #[serde(skip_serializing)]
    unsent: u32,
}

/// A refusal before anything was sent: the agent is busy elsewhere, not the letter bad.
const AGENT_PAUSE_MS: u64 = 60_000;
/// Before a turn that never reached a client is given again, and the unit of the pauses after turns that are
/// over without an answer: the first of those goes at once, then doubled, up to a day.
const RETRY_MS: u64 = 300_000;
const RETRY_MAX_MS: u64 = 86_400_000;
/// Between two questions about a turn that still runs.
const CHECK_MS: u64 = 5_000;
/// Said to the agent with a letter whose earlier turn a pause or a restart of the ship broke off.
const CUT_NOTE: &str = "The previous turn on this letter was cut off.";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LetterMeta {
    #[serde(default)]
    retry: Retry,
    /// The turn on it was stopped for a pause: the next one is told that it was cut off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cut: bool,
    /// The turn of the core's program that was closed as unknown while its answer may still come.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn: Option<String>,
    /// The record of what was last asked about this letter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    action: Option<String>,
    request_id: String,
    sender_id: String,
    source: String,
    scope: String,
    binding: Binding,
    delivery_state: DeliveryState,
    #[serde(default)]
    delivery_kind: DeliveryKind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    has_override: bool,
    /// A private instruction for a durable turn. It survives a reload and is
    /// dropped once the letter is completed or abandoned. A command keeps none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instruction: Option<Value>,
    /// Whether the letter and its answer belong to the owner's public talk with the agent. Set when the
    /// letter is written; a letter from an older mailbox has none and is judged by its source and scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    public: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    response_text: Option<String>,
    /// The plan the first officer put beside the words of this answer: the page draws it as a card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plan: Option<String>,
    /// The captain said yes to this plan: it and the plans before it are closed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    plan_started: bool,
    /// What a work turn on a task handed in, beside its answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hand_in: Option<Value>,
    /// Written by the signed-in captain as themselves into their own direct talk. Only an answer to such
    /// words takes the captain's yes to a plan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    owners_word: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    completed_at_ms: Option<u64>,
    /// When the letter reached the box; an older mailbox has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    received_ms: Option<u64>,
    /// Claim identifier linking every letter answered by the same batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    batch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    abandoned_at_ms: Option<u64>,
    /// §29: the stable code of why it waits or was closed, which the client shows in the interface language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
    /// What the client or the provider said of a turn that failed or waits, in its own words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error_said: Option<String>,
    #[serde(default)]
    attempts: u32,
    /// F93: a private letter between agents counts the chain: an odd step asks, an even one answers.
    #[serde(default, skip_serializing_if = "is_zero")]
    step: u8,
    /// F93: the person's letter, in the asker's box, whose answer gets what the colleague's answer leads to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
    /// F93: a letter of the board whose turn asked a colleague, named here: the answer is still to come.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    awaits: Option<String>,
    /// When the letter was first claimed: it may have reached a model only after this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_claimed_at_ms: Option<u64>,
}

impl LetterMeta {
    /// The plan shown with this letter's answer that can still be started. A letter without the time it was
    /// received is from a version whose page started plans itself and never told the server: its plan is done.
    fn shown_plan(&self) -> Option<&String> {
        self.plan.as_ref().filter(|_| self.received_ms.is_some())
    }

    /// A letter of the machinery in the captain's talk, never the captain's own words: an opening's label, or
    /// why something of the officer's did not pass.
    fn unsaid(&self) -> bool {
        self.effective_kind() == DeliveryKind::Opening || self.request_id.starts_with(REPAIR)
    }

    fn effective_kind(&self) -> DeliveryKind {
        infer_delivery_kind(Some(self.delivery_kind), &self.source, &self.scope)
    }

    fn is_plain(&self) -> bool {
        self.effective_kind() == DeliveryKind::Plain && !self.has_override
    }

    /// Written once with the letter: a person's plain letter from the captain or direct, or an opening or
    /// dialogue turn of the owner with this agent. The text is judged here and once more with the answer,
    /// never again when the conversation is read.
    fn public_at_write(
        kind: DeliveryKind,
        has_override: bool,
        source: &str,
        scope: &str,
        sender: &Party,
    ) -> bool {
        if sender.kind != "person" {
            return false;
        }
        match kind {
            DeliveryKind::Plain if !has_override => {
                is_public_direct_source(source) && is_public_direct_scope(scope)
            }
            DeliveryKind::Dialogue | DeliveryKind::Opening => {
                has_override && source == "captain" && scope == format!("direct:{}", sender.id)
            }
            _ => false,
        }
    }

    /// An opening or dialogue turn of an older mailbox; whose letter it is the caller has checked.
    fn is_public_dialogue(&self, letter: &Letter) -> bool {
        matches!(
            self.effective_kind(),
            DeliveryKind::Dialogue | DeliveryKind::Opening
        ) && self.has_override
            && self.source == "captain"
            && valid_agent_id(&letter.sender.id)
            && self.scope == format!("direct:{}", letter.sender.id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActiveLease {
    claim_id: String,
    holder: String,
    letter_ids: Vec<String>,
    binding: Binding,
    scope: String,
    claimed_at_ms: u64,
    expires_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pause_epoch: Option<u64>,
    /// The model answered while work was paused. The answer is kept here (the lease does not expire)
    /// and confirmed after the pause ends, without asking the model again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parked_response: Option<String>,
    /// The core's program has said that it has this turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    accepted: bool,
}

impl ActiveLease {
    /// The server's lease has no term: it ends with the task of its turn.
    fn over(&self, now: u64) -> bool {
        self.holder != off_tab::HOLDER && now >= self.expires_at_ms
    }

    /// A turn that is being worked: not over, and its answer not written already (held back by a pause).
    fn under_way(&self, now: u64) -> bool {
        !self.over(now) && self.parked_response.is_none()
    }
}

/// The block of an older version: read, never written.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldBlock {
    letter_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConversationTurn {
    letter_id: String,
    role: &'static str,
    text: String,
    at: String,
    sender_id: String,
    scope: String,
    /// The messenger the exchange came from, so that its handler does not send it back.
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MailboxFile {
    #[serde(default)]
    memory: memory::Memory,
    #[serde(default, alias = "v2State")]
    entries: Value,
    #[serde(default)]
    meta: BTreeMap<String, LetterMeta>,
    /// What was asked of a model and what is known of each attempt (`records.rs`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    records: records::Records,
    #[serde(default)]
    lease: Option<ActiveLease>,
    /// The turn on what colleagues, the board and the ship wrote, beside `lease`, which holds what people
    /// wrote: a person does not wait for the crew.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crew: Option<ActiveLease>,
    /// The turn on a task's work. It holds only such letters, beside the two others: the
    /// talk does not wait for the work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    work: Option<ActiveLease>,
    #[serde(default)]
    blocked: Option<OldBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waiting_owner_action: Option<String>,
    /// The officer's kept answers the crew has not heard yet (`apply` of `hire_step`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    answers_owed: Vec<Value>,
}

impl Default for MailboxFile {
    fn default() -> Self {
        Self {
            memory: memory::Memory::default(),
            entries: Value::Null,
            meta: BTreeMap::new(),
            records: BTreeMap::new(),
            lease: None,
            crew: None,
            work: None,
            blocked: None,
            waiting_owner_action: None,
            answers_owed: Vec::new(),
        }
    }
}

#[derive(PartialEq, Eq)]
enum ReplyKey {
    Batch(String),
    Legacy(String, Option<u64>, String),
}

fn reply_key_for(meta: &LetterMeta, reply_text: &str) -> ReplyKey {
    match &meta.batch_id {
        Some(bid) => ReplyKey::Batch(bid.clone()),
        None => ReplyKey::Legacy(
            meta.scope.clone(),
            meta.completed_at_ms,
            reply_text.to_owned(),
        ),
    }
}

impl MailboxFile {
    fn load_mailbox(&self) -> Result<Mailbox, Failure> {
        let state = if self.entries.is_null() {
            None
        } else {
            Some(&self.entries)
        };
        Mailbox::load(state).map_err(|_| {
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The mailbox state is damaged",
            )
        })
    }

    fn sync_mailbox(&mut self, mailbox: &Mailbox) {
        self.entries = mailbox.to_state();
    }

    /// The world's letter for a moment of one's own: no talk and no work.
    fn of_the_world(&self, letter_id: &str) -> bool {
        self.meta
            .get(letter_id)
            .is_some_and(|m| m.scope == port::WORLD)
    }

    fn waits(&self, letter_id: &str, now: u64) -> bool {
        self.meta
            .get(letter_id)
            .is_some_and(|m| m.retry.at_ms.is_some_and(|at| at > now))
    }

    /// The end of a pause or another binding of the agent clears the time of the next try.
    fn clear_waits(&mut self, epoch: u64, binding: &Binding) {
        // A turn still to be asked about keeps the time of the next question.
        for m in self.meta.values_mut().filter(|m| !m.retry.check) {
            if m.retry.epoch != epoch || !off_tab_worker::bindings_match(&m.binding, binding) {
                m.retry.at_ms = None;
            }
        }
    }

    /// The turns that run now.
    fn leases(&self) -> impl Iterator<Item = &ActiveLease> {
        [&self.lease, &self.crew, &self.work].into_iter().flatten()
    }

    /// Where the turn of the line `of` is held.
    fn place(&mut self, of: Seat) -> &mut Option<ActiveLease> {
        match of {
            Seat::Talk => &mut self.lease,
            Seat::Crew => &mut self.crew,
            Seat::Work => &mut self.work,
        }
    }

    fn places(&mut self) -> [&mut Option<ActiveLease>; 3] {
        [&mut self.lease, &mut self.crew, &mut self.work]
    }

    /// The task the turn on a task's work is on now, unless that turn is `claim_id`'s own.
    fn at_work(&self, claim_id: &str, now: u64) -> Option<String> {
        let lease = self.work.as_ref();
        let lease = lease.filter(|l| l.claim_id != claim_id && !l.over(now))?;
        let letters = self.load_mailbox().ok()?.chronological_letters();
        let mut held = letters.iter().filter(|l| lease.letter_ids.contains(&l.id));
        held.find_map(work_task).map(str::to_owned)
    }

    fn held(&self, claim_id: &str) -> Option<&ActiveLease> {
        self.leases().find(|lease| lease.claim_id == claim_id)
    }

    fn held_mut(&mut self, claim_id: &str) -> Option<&mut ActiveLease> {
        let mut leases = self.places().into_iter().flatten();
        leases.find(|lease| lease.claim_id == claim_id)
    }

    fn drop_lease(&mut self, claim_id: &str) {
        for place in self.places() {
            if place.as_ref().is_some_and(|l| l.claim_id == claim_id) {
                *place = None;
            }
        }
    }

    /// What became of the hand-in of a task's turn, kept beside its letters for the board.
    /// The turns of `LetterMeta::turn` with their letters.
    fn late_turns(&self) -> Vec<(String, Vec<String>)> {
        let mut turns: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (id, m) in &self.meta {
            if m.delivery_state == DeliveryState::Abandoned
                && let Some(turn) = &m.turn
            {
                turns.entry(turn).or_default().push(id.clone());
            }
        }
        let owned = |(turn, ids): (&str, _)| (turn.to_owned(), ids);
        turns.into_iter().map(owned).collect()
    }

    fn forget_turn(&mut self, turn: &str) {
        for m in self.meta.values_mut() {
            if m.turn.as_deref() == Some(turn) {
                m.turn = None;
            }
        }
    }

    fn keep_hand_in(&mut self, letters: &[String], hand_in: &Value) {
        for id in letters {
            if let Some(m) = self.meta.get_mut(id) {
                m.hand_in = Some(hand_in.clone());
            }
        }
    }

    /// Puts the letters of a lease back in their old place, to be tried later. A turn cut by a pause is no
    /// failed try: whenever that is noticed, its letters wait only for the end of the pause.
    fn requeue(&mut self, lease: &ActiveLease, now: u64, epoch: u64, begun: bool) {
        let cut = lease.pause_epoch.filter(|claimed| *claimed != epoch);
        for id in &lease.letter_ids {
            if let Some(m) = self.meta.get_mut(id)
                && !matches!(
                    m.delivery_state,
                    DeliveryState::Completed | DeliveryState::Abandoned
                )
            {
                m.delivery_state = DeliveryState::Pending;
                m.error_code = None;
                m.error_said = None;
                m.batch_id = Some(lease.claim_id.clone());
                // A begun turn is asked about at once; the time to send it again is set with the answer.
                m.retry.at_ms =
                    (!begun && cut.is_none()).then(|| now.saturating_add(AGENT_PAUSE_MS));
                m.retry.epoch = cut.unwrap_or(epoch);
                m.retry.check |= begun;
            }
        }
        self.drop_claim(&lease.letter_ids, &lease.claim_id);
    }

    /// Blocked and set-aside letters of older versions wait like any other; their turn had begun.
    fn requeue_old(mut self) -> Self {
        let block = self
            .blocked
            .take()
            .map(|b| b.letter_ids)
            .unwrap_or_default();
        let old = |m: &LetterMeta| {
            matches!(
                m.delivery_state,
                DeliveryState::Blocked | DeliveryState::Deferred
            )
        };
        if !self.meta.values().any(old) {
            return self;
        }
        let letters = self
            .load_mailbox()
            .map(|mailbox| mailbox.chronological_letters())
            .unwrap_or_default();
        for letter in letters {
            if let Some(m) = self.meta.get_mut(&letter.id)
                && old(m)
            {
                m.delivery_state = DeliveryState::Pending;
                m.error_code = None;
                m.error_said = None;
                m.retry.check = true;
                m.retry.lost = !off_tab_worker::can_deliver(m, &letter);
                if block.contains(&letter.id) {
                    m.batch_id = Some("old-block".into());
                }
            }
        }
        self
    }

    /// The state as it is now: a claim that ran out is a letter that waits.
    fn shown_state(&self, letter_id: &str, meta: &LetterMeta, now: u64) -> DeliveryState {
        let expired = self
            .leases()
            .any(|lease| lease.over(now) && lease.letter_ids.iter().any(|id| id == letter_id));
        if expired && meta.delivery_state == DeliveryState::Claimed {
            DeliveryState::Pending
        } else {
            meta.delivery_state
        }
    }

    /// The conversation whose letter the agent is at now: taken and not yet answered. A task's work holds no
    /// conversation. An answer held back by a pause is written already.
    fn held_by(&self, now: u64) -> Option<&str> {
        self.lease
            .as_ref()
            .filter(|lease| lease.under_way(now))
            .map(|lease| lease.scope.as_str())
    }

    /// Whether the agent is at a letter of this conversation now, on either line.
    fn writing(&self, scope: &str, now: u64) -> bool {
        let mut held = [&self.lease, &self.crew].into_iter().flatten();
        held.any(|lease| lease.under_way(now) && lease.scope == scope)
    }

    /// The turn of the talk, while it lasts: the agent is busy with it.
    fn talk_turn(&self, now: u64) -> Option<&ActiveLease> {
        self.lease.as_ref().filter(|lease| !lease.over(now))
    }

    /// Confirms the leased letters with the answer: the agent receipt and the stored text together.
    fn settle_lease(
        &mut self,
        lease: &ActiveLease,
        text: &str,
        now: u64,
    ) -> Result<Mailbox, Failure> {
        let mut mailbox = self.load_mailbox()?;
        let changed = mailbox.mark_checked(&lease.letter_ids).map_err(|_| {
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not confirm the letters as processed in storage",
            )
        })?;
        if changed {
            self.sync_mailbox(&mailbox);
        }
        for lid in &lease.letter_ids {
            if let Some(m) = self.meta.get_mut(lid) {
                m.delivery_state = DeliveryState::Completed;
                m.instruction = None;
                m.response_text = Some(text.to_owned());
                m.completed_at_ms = Some(now);
                m.batch_id = Some(lease.claim_id.clone());
                m.error_code = None;
                m.error_said = None;
            }
        }
        self.drop_lease(&lease.claim_id);
        self.waiting_owner_action = None;
        Ok(mailbox)
    }

    fn transition_expired_lease(&mut self, now: u64, epoch: u64) -> bool {
        let mut any = false;
        for of in Seat::ALL {
            if self.place(of).as_ref().is_some_and(|l| l.over(now)) {
                self.release(of, now, epoch);
                any = true;
            }
        }
        any
    }

    /// The turn of the lease is lost: its letters wait to be asked about.
    fn release(&mut self, of: Seat, now: u64, epoch: u64) {
        if let Some(lease) = self.place(of).take() {
            self.requeue(&lease, now, epoch, true);
            self.waiting_owner_action = None;
        }
    }

    /// Anything not dealt with, for the worker of each line: the time of the next try is judged
    /// at the claim.
    fn ready_for_worker(&self) -> [bool; 3] {
        let open: Vec<&String> = self
            .meta
            .iter()
            .filter(|(_, m)| {
                matches!(
                    m.delivery_state,
                    DeliveryState::Pending | DeliveryState::Claimed
                )
            })
            .map(|(id, _)| id)
            .collect();
        if open.is_empty() {
            return [false; 3];
        }
        let lines: HashMap<String, Seat> = self
            .load_mailbox()
            .map(|mailbox| mailbox.chronological_letters())
            .unwrap_or_default()
            .iter()
            .map(|letter| (letter.id.clone(), line_of(letter)))
            .collect();
        // A letter the box no longer holds is looked at on the talk's line.
        Seat::ALL.map(|of| {
            open.iter()
                .any(|id| lines.get(*id).copied().unwrap_or(Seat::Talk) == of)
        })
    }

    /// Whether a letter is of the conversation `only`; every letter is, without one.
    fn within(&self, letter_id: &str, only: Option<&str>) -> bool {
        only.is_none_or(|scope| self.meta.get(letter_id).is_some_and(|m| m.scope == scope))
    }

    fn counts_at(&self, total: usize, now: u64, only: Option<&str>) -> usize {
        let mut pending = 0usize;
        let counted = |id: &str| self.within(id, only) && !self.of_the_world(id);
        for (lid, m) in self.meta.iter().filter(|(id, _)| counted(id)) {
            if matches!(
                self.shown_state(lid, m, now),
                DeliveryState::Pending | DeliveryState::Claimed
            ) {
                pending += 1;
            }
        }
        if only.is_none() && self.meta.is_empty() && total > 0 {
            return total;
        }
        pending
    }

    fn public_direct_conversation(
        &self,
        mailbox: &Mailbox,
        owner_id: Option<&str>,
        scope_filter: Option<&str>,
    ) -> Vec<ConversationTurn> {
        let Some(owner_id) = owner_id.filter(|id| !id.is_empty()) else {
            return Vec::new();
        };
        let mut turns: Vec<ConversationTurn> = Vec::new();
        // The reply of each request shown so far, by the letter its turn stands under.
        let mut replies: Vec<(ReplyKey, String)> = Vec::new();

        for letter in mailbox.chronological_letters() {
            let Some(meta) = self.meta.get(&letter.id) else {
                continue;
            };
            if meta.delivery_state != DeliveryState::Completed {
                continue;
            }
            if letter.sender.kind != "person"
                || meta.sender_id != letter.sender.id
                || letter.sender.id != owner_id
            {
                continue;
            }
            let is_plain = meta.is_plain();
            let allowed = if let Some(public) = meta.public {
                public
            } else if is_plain {
                is_public_direct_source(&meta.source) && is_public_direct_scope(&meta.scope)
            } else {
                meta.is_public_dialogue(&letter)
            };
            if !allowed {
                continue;
            }
            if let Some(wanted_scope) = scope_filter
                && meta.scope != wanted_scope
            {
                continue;
            }
            let Some(raw_reply) = meta.response_text.as_deref() else {
                continue;
            };
            let user_text = letter.text.trim();
            let reply_text = raw_reply.trim();
            if user_text.is_empty()
                || has_disallowed_control(user_text)
                || has_disallowed_control(reply_text)
            {
                continue;
            }

            let reply_at = meta
                .completed_at_ms
                .map(mailbox::rfc3339_ms)
                .unwrap_or_else(|| letter.received_at.clone());
            let current_key = reply_key_for(meta, reply_text);

            let source =
                is_service_source(&meta.source).then(|| meta.source.trim().to_ascii_lowercase());
            let user_turn = ConversationTurn {
                source: source.clone(),
                letter_id: letter.id.clone(),
                role: "user",
                text: user_text.to_owned(),
                at: letter.received_at,
                sender_id: meta.sender_id.clone(),
                scope: meta.scope.clone(),
            };
            let assistant_turn = ConversationTurn {
                source,
                letter_id: letter.id,
                role: "assistant",
                text: reply_text.to_owned(),
                at: reply_at,
                sender_id: meta.sender_id.clone(),
                scope: meta.scope.clone(),
            };

            // One reply stands after the last of its letters, even with other letters between them.
            let shown = replies
                .iter()
                .find(|(key, _)| is_plain && *key == current_key)
                .and_then(|(_, under)| {
                    turns
                        .iter()
                        .position(|t| t.role == "assistant" && t.letter_id == *under)
                });
            turns.push(user_turn);
            // An answer that was only a decision is no message.
            if reply_text.is_empty() {
                continue;
            }
            match shown {
                Some(at) => {
                    let mut reply = turns.remove(at);
                    // A messenger whose letter it answers too has it already.
                    reply.source = reply.source.or(assistant_turn.source);
                    turns.push(reply);
                }
                None => {
                    replies.push((current_key, assistant_turn.letter_id.clone()));
                    turns.push(assistant_turn);
                }
            }
        }

        if turns.len() > MAX_CONVERSATION_TURNS {
            let start = turns.len() - MAX_CONVERSATION_TURNS;
            turns.drain(..start);
        }
        while turns.first().is_some_and(|t| t.role != "user") {
            turns.remove(0);
        }
        turns.retain(|t| {
            t.role != "user" || !self.meta.get(&t.letter_id).is_some_and(LetterMeta::unsaid)
        });
        turns
    }

    /// The same talk as the chat and a messenger show it: every line at its own time, an answer never before
    /// what it answers. The model keeps its pairs (`public_direct_conversation`).
    fn direct_talk_by_time(
        &self,
        mailbox: &Mailbox,
        owner_id: Option<&str>,
        scope_filter: Option<&str>,
    ) -> Vec<ConversationTurn> {
        let mut asked = 0;
        let mut timed: Vec<(u64, ConversationTurn)> = self
            .public_direct_conversation(mailbox, owner_id, scope_filter)
            .into_iter()
            .map(|turn| {
                let at = read::received_ms(&turn.at).unwrap_or(0);
                if turn.role == "user" {
                    asked = at;
                }
                (at.max(asked), turn)
            })
            .collect();
        timed.sort_by_key(|(at, _)| *at);
        timed.into_iter().map(|(_, turn)| turn).collect()
    }

    fn enrich_at(&self, letter: Letter, now: u64) -> EnrichedLetter {
        if let Some(meta) = self.meta.get(&letter.id) {
            let delivery_state = self.shown_state(&letter.id, meta, now);
            EnrichedLetter {
                id: letter.id,
                request_id: meta.request_id.clone(),
                sender: letter.sender,
                kind: letter.kind,
                source: meta.source.clone(),
                scope: meta.scope.clone(),
                received_at: letter.received_at,
                text: letter.text,
                agent_receipt: delivery_state == DeliveryState::Completed,
                delivery_state,
                delivery_kind: meta.effective_kind(),
                has_override: meta.has_override,
                instruction: None,
                binding: meta.binding.clone(),
                response_text: meta.response_text.clone(),
                completed_at_ms: meta.completed_at_ms,
                error_code: meta.error_code.clone(),
                error_said: meta.error_said.clone(),
                attempts: meta.attempts,
            }
        } else {
            let sender_id = letter.sender.id.clone();
            let source = letter.source.unwrap_or_else(|| "direct".into());
            let scope = format!("direct:{sender_id}");
            EnrichedLetter {
                id: letter.id,
                request_id: String::new(),
                sender: letter.sender,
                kind: letter.kind,
                delivery_kind: infer_delivery_kind(None, &source, &scope),
                has_override: false,
                instruction: None,
                source,
                scope,
                received_at: letter.received_at,
                text: letter.text,
                agent_receipt: !letter.unread,
                delivery_state: if letter.unread {
                    DeliveryState::Pending
                } else {
                    DeliveryState::Completed
                },
                binding: Binding {
                    subscription_id: String::new(),
                    profile_id: None,
                    machine_id: None,
                },
                response_text: None,
                completed_at_ms: None,
                error_code: None,
                error_said: None,
                attempts: 0,
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EnrichedLetter {
    pub(super) id: String,
    pub(super) request_id: String,
    pub(super) sender: Party,
    kind: String,
    pub(super) source: String,
    scope: String,
    received_at: String,
    pub(super) text: String,
    agent_receipt: bool,
    delivery_state: DeliveryState,
    pub(super) delivery_kind: DeliveryKind,
    pub(super) has_override: bool,
    /// Only a claim carries it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) instruction: Option<Value>,
    binding: Binding,
    response_text: Option<String>,
    completed_at_ms: Option<u64>,
    /// §29: the stable code of why, for the client's own words.
    #[serde(skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_said: Option<String>,
    attempts: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendBody {
    id: String,
    text: String,
    #[serde(default)]
    sender: Option<Party>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    delivery_kind: Option<DeliveryKind>,
    #[serde(default)]
    has_override: bool,
    #[serde(default)]
    instruction: Option<Value>,
    binding: Binding,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaimBody {
    binding: Binding,
    #[serde(default)]
    prefer_server: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CompleteBody {
    claim_id: String,
    response_text: String,
    binding: Binding,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FailBody {
    claim_id: String,
    #[serde(default)]
    reason: Option<String>,
    /// §29: the stable code of `reason`; an invalid one is dropped, the text stays.
    #[serde(default)]
    reason_code: Option<String>,
    #[serde(default = "default_true")]
    ambiguous: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct PageQuery {
    #[serde(default)]
    queue: bool,
    #[serde(default)]
    before: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    scope: Option<String>,
    /// The `revision` the page holds: it is answered when a box has changed since.
    #[serde(default)]
    after: Option<u64>,
}

/// How long a page that has nothing new to tell is held, as a computer's poll is.
const PAGE_HELD: std::time::Duration = std::time::Duration::from_secs(20);

/// A slice with a screen answers at its root: the catalog's check asks it.
async fn ready() -> Json<Value> {
    Json(json!({ "ready": true }))
}

async fn send(
    State(state): State<InboxState>,
    Extension(access): Extension<Access>,
    Path(recipient): Path<String>,
    Json(mut body): Json<SendBody>,
) -> Result<(StatusCode, Json<Value>), Failure> {
    if !valid_agent_id(&recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid recipient"));
    }
    if body.id.chars().any(char::is_control) || has_disallowed_control(&body.text) {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid letter id or text"));
    }
    let owner = access
        .user
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "Sign in to the project"))?;
    if !owner.owner {
        read::own_talk(&state, &owner, &recipient).await?;
        // A member's letter is their own word in their own conversation: nothing else of it is the caller's.
        (body.sender, body.scope, body.instruction) = (None, None, None);
        // The messenger it came through stays, or its handler sends the member's own words back to them.
        body.source = body.source.filter(|source| is_service_source(source));
        body.source.get_or_insert_with(|| "direct".into());
        body.delivery_kind = None;
        body.has_override = false;
    }
    let binding = body.binding.normalized()?;
    let (sender, default_source) = match body.sender {
        Some(s) => {
            if !valid_agent_id(&s.id) {
                return Err(fail(StatusCode::BAD_REQUEST, "Invalid sender"));
            }
            let kind = match s.kind.trim() {
                "" | "person" => "person".to_owned(),
                "agent" => "agent".to_owned(),
                _ => {
                    return Err(fail(StatusCode::BAD_REQUEST, "Invalid sender type"));
                }
            };
            let fallback_src = if kind == "agent" {
                "colleague"
            } else {
                "direct"
            };
            let name = sanitize_label(&s.name, 80, &s.id);
            (
                Party {
                    kind,
                    id: s.id,
                    name,
                    role: sanitize_opt(s.role, 64),
                    department: sanitize_department(s.department),
                },
                fallback_src,
            )
        }
        None => (
            Party {
                kind: "person".into(),
                id: sanitize_label(&owner.id, MAX_AGENT_LEN, "user"),
                name: sanitize_label(&owner.name, 80, &owner.id),
                role: None,
                department: None,
            },
            "captain",
        ),
    };
    let source = sanitize_label(
        body.source.as_deref().unwrap_or(default_source),
        MAX_SOURCE_LEN,
        default_source,
    );
    let default_scope = format!("direct:{}", sender.id);
    let scope = sanitize_label(
        body.scope.as_deref().unwrap_or(&default_scope),
        MAX_SCOPE_LEN,
        &default_scope,
    );
    let delivery_kind = infer_delivery_kind(body.delivery_kind, &source, &scope);
    let owners_word = owner.owner
        && sender.kind == "person"
        && sender.id == owner.id
        && scope == default_scope
        && matches!(source.as_str(), "captain" | "direct" | "telegram" | "slack")
        && matches!(delivery_kind, DeliveryKind::Plain | DeliveryKind::Dialogue);
    // MEDIA: files named at the end of the text are checked and bound to this letter first.
    let call = state.media;
    let place = attachments::Place::sent(&recipient, &source, &scope);
    let (text, bound) = attachments::bind_at(call, &owner, &place, &body.id, body.text)?;
    let delivered = deliver(
        &state,
        &recipient,
        Delivery {
            step: 0,
            origin: None,
            request: body.id,
            text,
            sender,
            source,
            scope,
            binding,
            delivery_kind,
            has_override: body.has_override,
            instruction: body.instruction,
            task: None,
            once: false,
            owners_word,
        },
    )
    .await;
    if let Some(bound) = bound {
        attachments::settle(call, &owner, bound, delivered.is_ok());
    }
    delivered
}

struct Delivery {
    step: u8,
    origin: Option<String>,
    request: String,
    text: String,
    sender: Party,
    source: String,
    scope: String,
    binding: Binding,
    delivery_kind: DeliveryKind,
    has_override: bool,
    instruction: Option<Value>,
    task: Option<Value>,
    /// Delivered once per request id, whoever sent it and whatever the text (system letters).
    once: bool,
    /// See `LetterMeta::owners_word`: only the send route can say it.
    owners_word: bool,
}

/// Never persist a complete prompt, response schema or browser-only command.
fn kept_instruction(
    instruction: Option<Value>,
    kind: DeliveryKind,
) -> Result<Option<Value>, Failure> {
    let kept = instruction.filter(|v| match kind {
        DeliveryKind::Plan | DeliveryKind::Schedule | DeliveryKind::Action => true,
        DeliveryKind::Dialogue => {
            v["kind"] == "dialogue"
                && v.as_object().is_some_and(|o| o.len() == 2)
                && v["instructions"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty() && !has_disallowed_control(s))
        }
        _ => false,
    });
    if kept
        .as_ref()
        .is_some_and(|v| v.to_string().len() > MAX_INSTRUCTION_BYTES)
    {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "The letter's instruction is too large",
        ));
    }
    Ok(kept)
}

/// What the mailbox refused to write, as the answer to the sender.
fn refused_write(code: u16) -> Failure {
    match code {
        400 => fail(StatusCode::BAD_REQUEST, "Invalid letter id or text"),
        409 => fail_code(
            StatusCode::CONFLICT,
            "idempotency_conflict",
            "The delivery id is already used with another text",
            Value::Null,
        ),
        507 => fail(
            StatusCode::INSUFFICIENT_STORAGE,
            "The mailbox size limit is exceeded",
        ),
        _ => fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not write the letter to the mailbox",
        ),
    }
}

fn is_zero(step: &u8) -> bool {
    *step == 0
}

/// The record kept beside a new letter, waiting for its first delivery.
fn pending_meta(letter: &Delivery, instruction: Option<Value>, public: bool) -> LetterMeta {
    LetterMeta {
        turn: None,
        cut: false,
        action: None,
        step: letter.step,
        origin: letter.origin.clone(),
        awaits: None,
        request_id: letter.request.clone(),
        sender_id: letter.sender.id.clone(),
        source: letter.source.clone(),
        scope: letter.scope.clone(),
        binding: letter.binding.clone(),
        delivery_state: DeliveryState::Pending,
        delivery_kind: letter.delivery_kind,
        has_override: letter.has_override,
        instruction,
        owners_word: letter.owners_word,
        public: Some(public),
        response_text: None,
        plan: None,
        plan_started: false,
        hand_in: None,
        completed_at_ms: None,
        received_ms: None,
        batch_id: None,
        retry: Retry::default(),
        abandoned_at_ms: None,
        error_code: None,
        error_said: None,
        attempts: 0,
        first_claimed_at_ms: None,
    }
}

async fn deliver(
    state: &InboxState,
    recipient: &str,
    mut letter: Delivery,
) -> Result<(StatusCode, Json<Value>), Failure> {
    state.refuse_excluded(recipient)?;
    refuse_foreign_conversation(&letter)?;
    let crew = (state.seats)();
    letter.binding = off_tab_worker::as_bound(crew.as_ref(), recipient, letter.binding);
    let instruction = kept_instruction(letter.instruction.take(), letter.delivery_kind)?;
    let _guard = state.locks.lock(recipient).await?;
    let mut doc = state.load_doc(recipient).await?;
    let mut mailbox = doc.load_mailbox()?;
    let now = state.now();
    if letter.once && mailbox.has_request(&letter.request) {
        return Ok((StatusCode::OK, Json(json!({ "created": false }))));
    }
    let public = LetterMeta::public_at_write(
        infer_delivery_kind(Some(letter.delivery_kind), &letter.source, &letter.scope),
        letter.has_override,
        &letter.source,
        &letter.scope,
        &letter.sender,
    );
    // The greeting's text follows the interface language, its id does not: the same opening asked
    // again in another language is the same letter (nothing is created or rewritten, the model is
    // not asked a second time). Any other kind keeps the strict check.
    let opened = (letter.delivery_kind == DeliveryKind::Opening)
        .then(|| mailbox.by_request(&letter.request, &letter.sender))
        .flatten()
        .filter(|found| {
            doc.meta
                .get(&found.id)
                .is_some_and(|m| m.effective_kind() == DeliveryKind::Opening)
        })
        .cloned();
    let written = match opened {
        Some(found) => Ok((found, false)),
        None => mailbox.send_about(
            &letter.request,
            &letter.text,
            letter.sender.clone(),
            letter.task.take(),
        ),
    };
    let (stored, created) = written.map_err(refused_write)?;
    let status = if created {
        doc.sync_mailbox(&mailbox);
        let mut meta = pending_meta(&letter, instruction, public);
        meta.received_ms = Some(now);
        doc.meta.insert(stored.id.clone(), meta);
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let enriched = doc.enrich_at(stored, now);
    if created {
        state.save_doc(recipient, doc).await?;
        state.off_tab.arrived.notify_one();
    }
    Ok((
        status,
        Json(json!({ "created": created, "letter": enriched })),
    ))
}

impl ClaimedBatch {
    /// What the agent reads: several letters each with the name of its sender, and the files of them all at the
    /// end, where a letter's files are looked for.
    pub(super) fn message(&self) -> String {
        if let [only] = self.letters.as_slice() {
            return only.text.clone();
        }
        let mut files = Vec::new();
        let mut parts: Vec<String> = Vec::new();
        for letter in &self.letters {
            let (words, lines) = trailing(&letter.text);
            files.extend(lines);
            parts.push(format!("{}: {words}", letter.sender.name));
        }
        if !files.is_empty() {
            parts.push(files.join("\n"));
        }
        parts.join("\n\n")
    }

    /// Said beside the letters a member wrote: otherwise the agent takes every word for the captain's.
    pub(super) fn member_writing(&self) -> Option<String> {
        let from = &self.letters.first()?.sender;
        members_talk(&self.scope, from).then(|| {
            format!(
                "This letter is from a member of the crew, {}, not from the captain.",
                from.name
            )
        })
    }

    /// The person who wrote every letter of the batch, if one did: only then is their history and memory theirs.
    pub(super) fn one_person(&self) -> Option<&str> {
        let first = &self.letters.first()?.sender;
        self.letters
            .iter()
            .all(|l| l.sender.kind == "person" && l.sender.id == first.id)
            .then_some(first.id.as_str())
    }
}

/// Whose word a letter is when it is not the captain's: the person who wrote it, or who pays for the agent
/// that did.
fn asker(crew: Option<&CrewSnapshot>, from: &mailbox::Party) -> Option<String> {
    let whose = match from.kind.as_str() {
        "person" => Some(from.id.as_str()),
        _ => crew.and_then(|c| agent_owner(&c.members, &c.subscriptions, &from.id)),
    };
    whose.filter(|id| *id != "captain").map(str::to_owned)
}

/// What the agent is told of whose word the turn is; the first officer also what a hire of theirs goes on.
pub(super) async fn writer_note(
    state: &InboxState,
    recipient: &str,
    batch: &ClaimedBatch,
) -> Option<String> {
    if state.officer().as_deref() == Some(recipient)
        && let Some(letter) = batch.letters.first()
        && let Some(asker) = asker((state.seats)().as_ref(), &letter.sender)
    {
        let told = hire_step(state, json!({ "do": "asker", "asker": asker })).await;
        if let Some(note) = told["note"].as_str() {
            return Some(note.to_owned());
        }
    }
    batch.member_writing()
}

/// A person of the crew who is not the captain, writing in their own talk.
fn members_talk(scope: &str, from: &mailbox::Party) -> bool {
    scope.starts_with("direct:") && from.kind == "person" && from.id != "captain"
}

pub(super) struct ClaimedBatch {
    /// The request id of the turn, a new one when the letters are given again with an unknown outcome.
    pub(super) request_id: String,
    /// What the agent is told then.
    pub(super) note: Option<&'static str>,
    pub(super) claim_id: String,
    pub(super) expires_at_ms: u64,
    pub(super) binding: Binding,
    pub(super) scope: String,
    pub(super) letters: Vec<EnrichedLetter>,
    /// A turn on a task, which the server delivers as such.
    pub(super) task: Option<String>,
    /// The line the turn is held on.
    pub(super) line: Seat,
    /// The core's program runs it.
    pub(super) core: bool,
}

async fn claim(
    State(state): State<InboxState>,
    Path(recipient): Path<String>,
    Json(body): Json<ClaimBody>,
) -> Result<Json<Value>, Failure> {
    let mode = if body.prefer_server {
        ClaimMode::PreferServer
    } else {
        ClaimMode::Client
    };
    match claim_inner(&state, &recipient, body.binding, mode).await? {
        None => Ok(Json(json!({
            "claimed": false,
            "status": "open",
            "batch": Value::Null,
        }))),
        Some(batch) => {
            let mut result = json!({
                "claimId": batch.claim_id,
                "expiresAtMs": batch.expires_at_ms,
                "binding": batch.binding,
                "scope": batch.scope,
                "letters": batch.letters,
            });
            result["requestId"] = json!(batch.request_id);
            let crew = groups::turn::context(&state, &recipient, &batch).await;
            let writer = writer_note(&state, &recipient, &batch).await;
            let member = (state.seats)().and_then(|c| {
                c.members
                    .into_iter()
                    .find(|m| m["id"] == recipient.as_str())
            });
            let own = member.map_or_else(Vec::new, |m| (state.tab_blocks)(&m));
            let own: Vec<String> = own
                .iter()
                .filter(|b| !b.is_empty())
                .map(|b| app_core::standing::mark(b))
                .collect();
            let context: Vec<&str> = batch
                .note
                .into_iter()
                .chain(writer.as_deref())
                .chain(crew.as_deref())
                .chain(own.iter().map(String::as_str))
                .collect();
            if !context.is_empty() {
                result["crewContext"] = json!(context.join("\n\n"));
            }
            Ok(Json(
                json!({ "claimed": true, "status": "busy", "batch": result }),
            ))
        }
    }
}

/// The task whose work the letter asks for; such a letter goes alone.
fn work_task(letter: &Letter) -> Option<&str> {
    let task = letter.task.as_ref().filter(|task| task["turn"] == "work")?;
    task["id"].as_str()
}

/// A voice message still being recognized keeps its place, and what came after it in its conversation stays behind
/// it: the agent reads the words. Nothing new is kept for this, so after a restart the letter goes as it is.
fn hold_unheard(
    state: &InboxState,
    recipient: &str,
    doc: &MailboxFile,
    pending: &mut Vec<Letter>,
) -> bool {
    let me = app_platform::documents::crew_principal(recipient, recipient);
    let scope = |l: &Letter| doc.meta.get(&l.id).map(|m| m.scope.as_str());
    let before = pending.len();
    let mut waiting = Vec::new();
    pending.retain(|letter| {
        let of = scope(letter);
        let source = letter.source.as_deref().unwrap_or_default();
        let named = of.unwrap_or_default();
        if attachments::unheard(state.media, &me, recipient, source, named, &letter.text) {
            waiting.push(of);
        }
        !waiting.contains(&of)
    });
    pending.len() != before
}

/// The head's batch as it was first given: the head, and the letters that went with it.
fn batch_of<'a>(
    doc: &MailboxFile,
    letters: &'a [Letter],
    head_id: &str,
    batch: Option<&str>,
) -> impl Iterator<Item = &'a Letter> {
    letters.iter().filter(move |l| {
        l.id == head_id
            || batch.is_some()
                && doc
                    .meta
                    .get(&l.id)
                    .is_some_and(|m| m.batch_id.as_deref() == batch)
    })
}

fn select_claim_batch(
    doc: &MailboxFile,
    pending_letters: Vec<Letter>,
    binding: &Binding,
    whose: &dyn Fn(&mailbox::Party) -> Option<String>,
) -> Result<(Vec<Letter>, String), Failure> {
    let head = &pending_letters[0];
    let head_meta = &doc.meta[&head.id];
    let head_binding = &head_meta.binding;
    // No machine and "local" are one machine; the lease keeps what the claimer says.
    if !off_tab_worker::bindings_match(head_binding, binding) {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "binding_mismatch",
            "The agent's profile or machine has changed. Automatic transfer is not allowed.",
            json!({ "expected": head_binding, "actual": binding }),
        ));
    }
    let head_scope = head_meta.scope.clone();
    // A letter of the board is answered by itself: one answer cannot serve two.
    let head_is_plain =
        head_meta.is_plain() && work_task(head).is_none() && head.sender.id != "task-turns";
    // A turn that may have begun is given again as it was: the same letters, no others.
    if doc.begun(&head.id) {
        let batch = head_meta.batch_id.as_deref();
        let chosen = batch_of(doc, &pending_letters, &head.id, batch);
        return Ok((chosen.cloned().collect(), head_scope));
    }
    // A plain letter takes every other waiting one of its conversation with it, whoever wrote it but for the
    // first officer, whose answer is one person's word; any other letter goes alone.
    let size = |l: &Letter| l.sender.name.chars().count() + l.text.chars().count() + 4;
    let mut rest = pending_letters.into_iter();
    let mut chosen: Vec<Letter> = rest.next().into_iter().collect();
    let head_sender = chosen[0].sender.clone();
    let head_line = line_of(&chosen[0]);
    let mut total: usize = chosen.iter().map(size).sum();
    let files = |l: &Letter| trailing(&l.text).1.len();
    let mut attached = files(&chosen[0]);
    for letter in rest.filter(|_| head_is_plain) {
        let same = doc.meta.get(&letter.id).is_some_and(|m| {
            m.delivery_state == DeliveryState::Pending
                && m.is_plain()
                && !doc.begun(&letter.id)
                && line_of(&letter) == head_line
                && off_tab_worker::bindings_match(&m.binding, head_binding)
                && m.scope == head_scope
                && whose(&letter.sender) == whose(&head_sender)
                // Answers to different letters of the board never go together.
                && m.origin == head_meta.origin
        });
        if !same {
            continue;
        }
        total += size(&letter);
        attached += files(&letter);
        if total > MAX_BATCH_CHARS || chosen.len() == MAX_BATCH_LETTERS || attached > MAX_FILES {
            break;
        }
        chosen.push(letter);
    }
    Ok((chosen, head_scope))
}

/// The line a letter is taken on.
fn line_of(letter: &Letter) -> Seat {
    if work_task(letter).is_some() {
        Seat::Work
    } else if letter.sender.kind == "person" {
        Seat::Talk
    } else {
        Seat::Crew
    }
}

enum ClaimMode {
    Client,
    PreferServer,
    /// The server's worker of one line.
    Worker(Seat),
}

async fn claim_inner(
    state: &InboxState,
    recipient: &str,
    binding: Binding,
    mode: ClaimMode,
) -> Result<Option<ClaimedBatch>, Failure> {
    if !valid_agent_id(recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid recipient"));
    }
    let binding = binding.normalized()?;
    if binding.subscription_id.is_empty() {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "unbound",
            "No subscription is assigned to the agent",
            Value::Null,
        ));
    }
    // A server that is going takes no letter, and asks nothing of one: the next start does.
    if (state.leaving)() {
        return Ok(None);
    }
    let seat = match mode {
        ClaimMode::Worker(of) => Some(of),
        _ => None,
    };
    let holder = match seat {
        Some(_) if state.through_core(&binding.subscription_id) => core_turn::HOLDER,
        Some(_) => off_tab::HOLDER,
        None => "tab",
    }
    .to_owned();

    state.refuse_excluded(recipient)?;
    let _guard = state.locks.lock(recipient).await?;
    if state.is_paused() {
        return Err(fail_code(
            StatusCode::SERVICE_UNAVAILABLE,
            app_core::pause::REFUSED_CODE,
            app_core::pause::REFUSED_MESSAGE,
            Value::Null,
        ));
    }
    let pause_epoch = state.current_pause_epoch();
    let mut doc = state.load_doc(recipient).await?;
    let now = state.now();
    for of in Seat::ALL {
        let parked = doc.place(of).as_ref().and_then(|lease| {
            let answer = lease.parked_response.clone()?;
            Some((lease.claim_id.clone(), answer))
        });
        if let Some((claim, answer)) = parked {
            // Also when the agent was moved during the pause: the answer is paid for, and unconfirmed it would
            // lock the box.
            settle_complete(state, recipient, doc, &claim, &answer, now).await?;
            doc = state.load_doc(recipient).await?;
        }
    }
    // A lease of the server whose task is gone (a restart, a turn that could not be settled) is released.
    // A worker is the one task of its agent and place, so any lease of the server it finds there is such. A
    // lease from before this start is nobody's, a tab's too: its turn ran in the process that has ended.
    let mut freed = false;
    for of in Seat::ALL {
        let running = state.off_tab.is_running(&off_tab::seat(recipient, of));
        // A turn the core's program has outlives this process.
        let orphan = doc.place(of).as_ref().is_some_and(|l| {
            l.holder != core_turn::HOLDER
                && (l.claimed_at_ms < state.started_ms
                    || l.holder == off_tab::HOLDER && (seat == Some(of) || !running))
        });
        if orphan {
            doc.release(of, now, pause_epoch);
            freed = true;
        }
    }
    if doc.transition_expired_lease(now, pause_epoch) || freed {
        state.save_doc(recipient, doc.clone()).await?;
    }
    let crew = (state.seats)();
    let officer = state.officer().as_deref() == Some(recipient);
    loop {
        doc.clear_waits(pause_epoch, &binding);
        let mailbox = doc.load_mailbox()?;
        let mut pending_letters = mailbox.pull_where(|id| !doc.waits(id, now));
        // A letter only a tab can deliver keeps its place and stands in nobody's way.
        // Each line takes its own letters, and only when it is free.
        let mut free = Seat::ALL.map(|of| doc.place(of).is_none());
        // A person's letter told "busy" is not overtaken by their next one: both go when it is asked again.
        let busy = |l: &Letter| {
            line_of(l) == Seat::Talk
                && doc.meta.get(&l.id).is_some_and(|m| {
                    m.delivery_state == DeliveryState::Pending
                        && m.error_code.as_deref() == Some("busy")
                })
        };
        let letters = mailbox.chronological_letters();
        free[Seat::Talk as usize] &= !letters.iter().any(|l| busy(l) && doc.waits(&l.id, now));
        // Where there is one session for both lines, a person told "busy" goes before the crew's next letter.
        free[Seat::Crew as usize] &= !letters.iter().any(busy);
        pending_letters.retain(|l| {
            let of = line_of(l);
            free[of as usize] && seat.is_none_or(|seat| seat == of)
        });
        let unheard = hold_unheard(state, recipient, &doc, &mut pending_letters);
        if let Some(seat) = seat {
            // Only what the server can deliver, under whatever binding: a tab's letter has only its label here.
            let own = |l: &Letter| {
                doc.meta
                    .get(&l.id)
                    .is_some_and(|m| m.retry.lost || off_tab_worker::can_deliver(m, l))
            };
            pending_letters.retain(own);
            if pending_letters.is_empty()
                && !mailbox
                    .pull_where(|_| true)
                    .iter()
                    .any(|l| line_of(l) == seat && own(l))
            {
                state.off_tab.observe_seat(recipient, seat, false);
            }
        }
        // A moment of one's own goes after every letter this claim could take; one that cannot go holds none.
        if pending_letters.iter().any(|l| !doc.of_the_world(&l.id)) {
            pending_letters.retain(|l| !doc.of_the_world(&l.id));
        }
        // Nothing is due: the worker does not read the box again before the next try.
        if let Some(seat) = seat
            && !unheard
            && pending_letters.is_empty()
        {
            let next = doc
                .meta
                .values()
                .filter(|m| m.delivery_state == DeliveryState::Pending)
                .filter_map(|m| m.retry.at_ms)
                .filter(|at| *at > now)
                .min();
            if let Some(at) = next {
                let key = off_tab::seat(recipient, seat);
                state
                    .off_tab
                    .wait_until(&key, at, state.stamp(recipient, &binding));
            }
        }
        // A tab that takes any line takes a person's letter first; the others stay in the order they came.
        pending_letters.sort_by_key(|l| line_of(l) != Seat::Talk);
        // A tab with an ephemeral prompt still owns that turn. New clients leave durable
        // letters to the server and wait for the receipt, so closing the tab cannot cut the call.
        let Some(head) = pending_letters.first() else {
            // Nothing for a free place while the talk's is held: the caller comes back.
            if let Some(lease) = doc.lease.as_ref().or(doc.crew.as_ref()) {
                return Err(fail_code(
                    StatusCode::CONFLICT,
                    "busy",
                    "The agent is already processing a batch",
                    json!({ "expiresAtMs": lease.expires_at_ms }),
                ));
            }
            return Ok(None);
        };
        let Some(meta) = doc.meta.get(&head.id) else {
            return Ok(None);
        };
        let moved = !off_tab_worker::bindings_match(&meta.binding, &binding);
        let rebound = moved && off_tab_worker::crew_runs(crew.as_ref(), recipient, &binding);
        let mut given = binding.clone();
        if !moved || rebound {
            let ready = meta.retry.lost || off_tab_worker::can_deliver(meta, head);
            match mode {
                ClaimMode::PreferServer if ready => return Ok(None),
                ClaimMode::Worker(_) if !moved => given = meta.binding.clone(),
                _ => {}
            }
        }
        let open = doc.out(&head.id);
        let mut by_hand = false;
        if open || meta.retry.lost {
            let batch = meta.batch_id.as_deref();
            // From the whole box: an older version gave letters of both lines as one turn.
            let all = mailbox.pull_where(|_| true);
            let ids: Vec<String> = batch_of(&doc, &all, &head.id, batch)
                .map(|l| l.id.clone())
                .collect();
            let (head, lost, scope) = (head.id.clone(), meta.retry.lost, meta.scope.clone());
            let moment = doc.of_the_world(&head);
            if open {
                match recover::ask(state, recipient, &doc, &ids).await {
                    recover::Turn::Answered(reply) => {
                        recover::answer(state, recipient, doc, &ids, &reply).await?;
                        doc = state.load_doc(recipient).await?;
                        continue;
                    }
                    recover::Turn::Wait => {
                        for id in &ids {
                            if let Some(m) = doc.meta.get_mut(id) {
                                m.retry.at_ms = Some(now.saturating_add(CHECK_MS));
                            }
                        }
                        state.save_doc(recipient, doc).await?;
                        return Ok(None);
                    }
                    recover::Turn::Ended(report) => doc.report(&ids, report)?,
                    recover::Turn::CutByHand => {
                        by_hand = true;
                        doc.report(&ids, Report::Interrupted)?;
                    }
                }
            }
            // A turn that never reached a client is none of the tries.
            let unsent = doc.unsent(&head);
            match doc.next_of(&head) {
                Some(Next::Ready | Next::Held) if !lost && (!moment || unsent) => {
                    let pause = if unsent || by_hand {
                        Some(RETRY_MS)
                    } else {
                        // The first failure goes at once.
                        let again = doc.failed(&head).checked_sub(2);
                        again.map(|n| (RETRY_MS << n.min(9)).min(RETRY_MAX_MS))
                    };
                    for id in &ids {
                        if let Some(m) = doc.meta.get_mut(id) {
                            m.retry.check = false;
                            // A pause that ended or another binding since the loss leaves no wait, as in `clear_waits`.
                            let stays = m.retry.epoch == pause_epoch && !moved;
                            m.retry.at_ms = pause.filter(|_| stays).map(|p| now.saturating_add(p));
                            m.retry.epoch = pause_epoch;
                        }
                    }
                    state.save_doc(recipient, doc.clone()).await?;
                }
                // Nobody can tell, its tries are spent, its moment has passed or its instruction is gone.
                next => {
                    let mut mailbox = mailbox;
                    let why = match next {
                        _ if lost || moment => None,
                        Some(Next::Stuck(_)) => Some("outcome_unknown"),
                        Some(Next::Over(End::Spent)) => Some("turns_lost"),
                        _ => None,
                    };
                    close(&mut doc, &mut mailbox, &ids, now, why)?;
                    state.save_doc(recipient, doc).await?;
                    groups::settled(state, &scope);
                    groups::turn::bounce_later(state, recipient);
                    doc = state.load_doc(recipient).await?;
                }
            }
            continue;
        }
        if rebound {
            for m in doc.meta.values_mut() {
                if m.delivery_state == DeliveryState::Pending && !m.retry.check {
                    m.binding = binding.clone();
                }
            }
        }
        let (chosen, head_scope) = select_claim_batch(&doc, pending_letters, &given, &|from| {
            asker(crew.as_ref(), from).filter(|_| officer)
        })?;
        let batch = record_claim(
            &mut doc,
            chosen,
            given,
            head_scope,
            holder,
            now,
            pause_epoch,
        )?;
        state.save_doc(recipient, doc).await?;
        return Ok(Some(batch));
    }
}

fn record_claim(
    doc: &mut MailboxFile,
    chosen: Vec<Letter>,
    binding: Binding,
    scope: String,
    holder: String,
    now: u64,
    pause_epoch: u64,
) -> Result<ClaimedBatch, Failure> {
    let claim_id = new_claim_id()?;
    // A turn the core's program has ends by what the program says, never by a term.
    let core = holder == core_turn::HOLDER;
    let expires_at_ms = match core {
        true => u64::MAX,
        false => now.saturating_add(LEASE_TTL_MS),
    };
    let task = chosen.first().and_then(work_task).map(str::to_owned);
    let line = chosen.first().map_or(Seat::Talk, line_of);
    let letter_ids: Vec<String> = chosen.iter().map(|l| l.id.clone()).collect();
    for lid in &letter_ids {
        if let Some(m) = doc.meta.get_mut(lid) {
            m.delivery_state = DeliveryState::Claimed;
            m.attempts = m.attempts.saturating_add(1);
            m.first_claimed_at_ms.get_or_insert(now);
            m.error_code = None;
            m.error_said = None;
        }
    }
    // On the disk, with the box, before anything is handed over.
    let request_id = match core {
        // The program keeps the record of its turns.
        true => claim_id.clone(),
        false => {
            doc.send_record(&letter_ids, &claim_id, now)
                .map_err(records::unruled)?;
            recover::turn_id(doc, &letter_ids)
        }
    };
    let mut repeats = false;
    for id in &letter_ids {
        if let Some(m) = doc.meta.get_mut(id) {
            repeats |= m.retry.again > 0 || std::mem::take(&mut m.cut);
        }
    }
    let note = repeats.then_some(CUT_NOTE);
    *doc.place(line) = Some(ActiveLease {
        claim_id: claim_id.clone(),
        holder,
        letter_ids,
        binding: binding.clone(),
        scope: scope.clone(),
        claimed_at_ms: now,
        expires_at_ms,
        pause_epoch: Some(pause_epoch),
        parked_response: None,
        accepted: false,
    });
    let letters = chosen
        .into_iter()
        .map(|l| {
            let held = doc.meta.get(&l.id).and_then(|m| m.instruction.clone());
            let mut e = doc.enrich_at(l, now);
            e.instruction = held;
            e
        })
        .collect();
    Ok(ClaimedBatch {
        core,
        task,
        line,
        request_id,
        note,
        claim_id,
        expires_at_ms,
        binding,
        scope,
        letters,
    })
}

async fn complete(
    State(state): State<InboxState>,
    Path(recipient): Path<String>,
    Json(body): Json<CompleteBody>,
) -> Result<Json<Value>, Failure> {
    complete_inner(
        &state,
        &recipient,
        &body.claim_id,
        &body.response_text,
        body.binding,
    )
    .await
    .map(Json)
}

/// The answer as a letter keeps it, stray control characters left out; `None` when it cannot be kept.
fn usable_reply(raw: &str) -> Option<String> {
    let kept = raw.replace(disallowed, "");
    let text = kept.trim();
    (!text.is_empty() && text.len() <= app_platform::TEXT_BYTES).then(|| text.to_owned())
}

pub(super) async fn complete_inner(
    state: &InboxState,
    recipient: &str,
    claim_id: &str,
    raw_response_text: &str,
    binding: Binding,
) -> Result<Value, Failure> {
    if !valid_agent_id(recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid recipient"));
    }
    let binding = binding.normalized()?;
    let Some(response_text) = usable_reply(raw_response_text) else {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "The agent's answer cannot be empty or too long",
        ));
    };

    state.refuse_excluded(recipient)?;
    let _guard = state.locks.lock(recipient).await?;
    let mut doc = state.load_doc(recipient).await?;
    let now = state.now();

    let lease = require_lease(&doc, claim_id)?;
    if lease.over(now) {
        doc.transition_expired_lease(now, state.current_pause_epoch());
        state.save_doc(recipient, doc).await?;
        return Err(fail_code(
            StatusCode::CONFLICT,
            "lease_expired",
            "The claim expired before confirmation",
            Value::Null,
        ));
    }
    if let Some(parked) = lease.parked_response.clone() {
        if state.is_paused() {
            return Err(fail_code(
                StatusCode::SERVICE_UNAVAILABLE,
                "paused",
                "Work is paused; the answer is saved and will be confirmed after work resumes",
                json!({ "parked": true }),
            ));
        }
        return settle_complete(state, recipient, doc, claim_id, &parked, now).await;
    }
    if state.is_paused() || lease.pause_epoch.is_some_and(|g| state.paused_since(g)) {
        return park_on_pause(state, recipient, doc, &lease, &response_text, &binding).await;
    }
    if lease.binding != binding {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "binding_mismatch",
            "The profile or machine has changed; the letter is not confirmed",
            json!({ "expected": lease.binding, "actual": binding }),
        ));
    }
    settle_complete(state, recipient, doc, claim_id, &response_text, now).await
}

/// The crew takes `member` off on the captain's word: the name, or why not.
async fn dismiss(agent: &str, member: &str) -> Result<String, String> {
    let who = app_platform::documents::crew_principal(agent, agent);
    let input = json!({ "member": member });
    let done = tokio::task::spawn_blocking(move || {
        app_platform::operations::call("shared/crew", &who, "dismiss", input, super::resources())
    })
    .await;
    match done {
        Ok(Ok(done)) if done["outcome"] == "dismissed" => {
            Ok(done["name"].as_str().unwrap_or_default().to_owned())
        }
        Ok(Ok(done)) => Err(done["reason"].as_str().unwrap_or("refused").to_owned()),
        _ => Err("the crew cannot be reached now".to_owned()),
    }
}

/// An agent's change of the board: whether it was written, and what the board refused, empty when it
/// took all.
async fn change_board(agent: &str, act: &str, member: bool) -> (bool, String) {
    let who = app_platform::documents::crew_principal(agent, agent);
    let input = json!({ "agent": agent, "answer": act, "member": member });
    let done = tokio::task::spawn_blocking(move || {
        app_platform::operations::call(
            "shared/assignments",
            &who,
            "officer",
            input,
            super::resources(),
        )
    })
    .await;
    match done {
        Ok(Ok(done)) => (
            done["outcome"] == "written",
            done["refused"].as_str().unwrap_or_default().to_owned(),
        ),
        _ => (false, "the board cannot be reached now".to_owned()),
    }
}

/// Unit tests keep no crew record: theirs is the officer of the default crew.
fn officer_now() -> Option<String> {
    if cfg!(test) {
        return Some("mira".to_owned());
    }
    app_platform::documents::first_officer("shared/crew")
}

fn crew_hire_step(input: &Value) -> Value {
    let who = app_platform::documents::crew_principal("inbox", "inbox");
    let (input, from) = (input.clone(), super::resources());
    if input["do"] == "schedule" {
        let mut input = input;
        input.as_object_mut().map(|fields| fields.remove("do"));
        return app_platform::ports::timers::set(input);
    }
    let done = if input["do"] == "approve" {
        app_platform::operations::call("shared/plan-start", &who, "approve", input, from)
    } else if input["do"] == "fail" {
        app_platform::operations::call("shared/goals", &who, "failed", json!({}), from)
    } else {
        app_platform::operations::call("shared/crew", &who, "hire_step", input, from)
    };
    done.unwrap_or_default()
}

/// The crew's step, off the runtime's own threads: it reads the crew and may ask a client for its models.
async fn hire_step(state: &InboxState, input: Value) -> Value {
    let step = Arc::clone(&state.hiring);
    tokio::task::spawn_blocking(move || step(&input))
        .await
        .unwrap_or_default()
}

async fn park_on_pause(
    state: &InboxState,
    recipient: &str,
    mut doc: MailboxFile,
    lease: &ActiveLease,
    response_text: &str,
    binding: &Binding,
) -> Result<Value, Failure> {
    let parked = lease.binding == *binding;
    if parked && let Some(held) = doc.held_mut(&lease.claim_id) {
        held.parked_response = Some(response_text.to_owned());
        held.expires_at_ms = u64::MAX;
        state.save_doc(recipient, doc).await?;
    }
    Err(fail_code(
        StatusCode::SERVICE_UNAVAILABLE,
        "paused",
        "Work is paused; the letter is not confirmed",
        json!({ "parked": parked }),
    ))
}

/// The request id of the letter that tells the officer why no card opened; its words are never shown.
const REPAIR: &str = "refused-";

async fn settle_complete(
    state: &InboxState,
    recipient: &str,
    mut doc: MailboxFile,
    claim_id: &str,
    text: &str,
    now: u64,
) -> Result<Value, Failure> {
    let lease = require_lease(&doc, claim_id)?;
    let leased = &lease.letter_ids;
    // An answer of a memory that was reset since is not told, and nobody is asked for it again.
    if !doc.may_tell(leased, state.is_excluded(recipient))? {
        let mut mailbox = doc.load_mailbox()?;
        close(&mut doc, &mut mailbox, leased, now, None)?;
        doc.drop_lease(claim_id);
        state.save_doc(recipient, doc).await?;
        return Ok(json!({}));
    }
    // The turn itself is over, its letters and tasks are not yet out: the server does not leave between.
    let settling = app_platform::activity::turn();
    // What a person decided aboard leaves the answer here, whoever reads it next.
    let (mut words, acts) = aboard::take(text);
    // Every letter of the batch: one that is not the captain's own word takes the mark from the whole answer.
    let owners = leased
        .iter()
        .all(|id| doc.meta.get(id).is_some_and(|m| m.owners_word));
    let say = |english: &str, values: &[&str]| {
        let locale = (state.seats)().and_then(|crew| crew.locale);
        said_from(
            port::SAID,
            english,
            locale.as_deref().unwrap_or_default(),
            values,
        )
    };
    let no_words = || say("No words.", &[]);
    // An agent is taken off the crew on that word alone, at once: no vote, no second word.
    let (rest, leaving) = aboard::dismissals(&words);
    let mut not_dismissed = Vec::new();
    if !leaving.is_empty() {
        words = rest;
        // What did not happen is said whatever the answer says, before its words: its blocks stay at its end.
        let silent = words.is_empty();
        let mut lines = Vec::new();
        for member in leaving {
            let member = match member {
                Ok(member) => member,
                Err(head) => {
                    not_dismissed.push(format!(
                        "About your dismissal beginning `{head}`: it was not done, the block could not be read."
                    ));
                    continue;
                }
            };
            let done = match owners {
                true => dismiss(recipient, &member).await,
                false => Err("it takes the captain's own word to you".to_owned()),
            };
            match done {
                Ok(name) if silent => lines.push(say("{} is no longer in the crew.", &[&name])),
                Ok(_) => {}
                Err(why) => {
                    lines.push(say("{}: not removed from the crew.", &[&member]));
                    not_dismissed.push(format!(
                        "About your dismissal of {member}: it was not done, {why}."
                    ));
                }
            }
        }
        if !words.is_empty() {
            lines.push(words);
        }
        words = lines.join("\n\n");
    }
    // A work turn's result is read from its words; with none the board would take the reply for a lost one.
    let work = doc.work.as_ref().is_some_and(|l| l.claim_id == claim_id);
    if words.is_empty() && work {
        words = no_words();
    }
    let text = words.as_str();
    let scope = lease.scope.as_str();
    // A member's own talk changes the board's tasks and never its goals; their word to the officer hires on their
    // own subscription alone.
    let letters = doc.load_mailbox()?.chronological_letters();
    let guest = letters
        .iter()
        .find(|l| leased.contains(&l.id) && members_talk(scope, &l.sender))
        .map(|l| l.sender.name.clone());
    let member = guest.is_some();
    let officer = state.officer().as_deref() == Some(recipient);
    let crew = (state.seats)();
    let asker = letters
        .iter()
        .filter(|l| officer && leased.contains(&l.id))
        .find_map(|l| asker(crew.as_ref(), &l.sender));
    // Kept with the answer itself, whichever way it came: the round of hiring tells the crew, outside this lock.
    let owed = officer.then(|| {
        let requests: Vec<&str> = leased
            .iter()
            .filter_map(|id| doc.meta.get(id))
            .map(|m| m.request_id.as_str())
            .collect();
        let mut owed = json!({
            "do": "apply",
            "agent": recipient,
            "requestId": off_tab_worker::batch_request_id(&requests),
            "text": text,
        });
        if let Some(asker) = asker {
            owed["asker"] = json!(asker);
        }
        owed
    });
    // The officer's acts are cut out of any answer of theirs in one place: the chat, the history and a
    // messenger keep the words.
    let mut said = Value::Null;
    if officer {
        let mut step = json!({ "do": "said", "text": text, "ownersWord": owners });
        if let Some(owed) = &owed {
            step["asker"] = owed["asker"].clone();
        }
        said = hire_step(state, step).await;
    }
    let work = letters
        .iter()
        .any(|l| leased.contains(&l.id) && work_task(l).is_some());
    // Anybody who is not the officer changes the board too; on the turn of a task what they add is the task's own,
    // and only the board's keeper changes it from there.
    if !officer
        && (!work || state.keeper().as_deref() == Some(recipient))
        && let Some((words, _)) =
            app_platform::blocks::cut(text, |v| v["action"] == "tasks", &["\"tasks\""])
    {
        said = json!({ "text": words, "tasks": text });
    }
    // Outside the captain's own talk an answer of which nothing can be taken is left as written.
    if !scope.starts_with("direct:") && said["refused"].is_string() && said["partly"] != true {
        said = Value::Null;
    }
    let mut text = said["text"].as_str().unwrap_or(text);
    let mut unread = said["refused"].as_str().filter(|_| !member);
    // The plan the captain's yes starts.
    let mut start = None;
    // What the agent is told when what they asked did not happen.
    let mut idle = None;
    // The plan of this answer is started already: it is told once more, not to be started again.
    let again = said["plan"].as_str().is_some_and(|plan| {
        let mut told = doc.meta.values();
        told.any(|m| m.plan_started && m.plan.as_deref() == Some(plan))
    });
    if said["go"] == true {
        // The plan of this very answer goes before the one shown last.
        let open = match said["plan"].as_str() {
            Some(_) if again => Some(None),
            Some(plan) => Some(leased.iter().max().map(|id| (id.clone(), plan.to_owned()))),
            None => read::plan_open(state, &doc, scope).await?,
        };
        match open {
            // The server starts it, told like a hire until it is done: no page need be open.
            Some(Some((id, plan))) => {
                if text.is_empty() {
                    text = said["started"].as_str().unwrap_or_default();
                }
                start = Some(json!({
                    "do": "approve", "requestId": format!("approve-{id}"), "id": id, "plan": plan,
                }));
            }
            // A second yes starts nothing: the officer's words stay, they are true.
            Some(None) => {}
            None => unread = Some("no plan is shown yet"),
        }
    }
    // The captain's word that the goal failed for good: `said` carries it for their own word alone. The chat
    // says it is marked only when it is.
    if let Some(marked) = said["failed"].as_str() {
        let done = hire_step(state, json!({ "do": "fail" })).await;
        if done.is_object() && done["message"].is_null() {
            if text.is_empty() {
                text = marked;
            }
        } else {
            let why = done["message"].as_str();
            let why = why.unwrap_or("the goal cannot be reached now");
            idle = Some(format!(
                "About your word that the goal failed: it was not recorded. {why}"
            ));
        }
    }
    let mut refused = String::new();
    // On the turn of a task what it asks others to do is the task's own.
    let (act, adds) = match said["tasks"].as_str() {
        Some(act) if work => groups::turn::apart(act),
        act => (act.map(str::to_owned), None),
    };
    let asking;
    // A newcomer the same answer takes on stands in the crew before its tasks name them; the round of
    // hiring tells the crew again, to no effect.
    if act.is_some()
        && let Some(owed) = &owed
    {
        hire_step(state, owed.clone()).await;
    }
    if let Some(act) = act.as_deref() {
        let (written, why) = change_board(recipient, act, member).await;
        // An act without words still answers: an empty answer would hide the letter it answers.
        if text.is_empty() {
            let word = if written && why.is_empty() {
                "done"
            } else {
                "kept"
            };
            text = said[word].as_str().unwrap_or_default();
        }
        refused = why;
    }
    if let Some(adds) = adds {
        asking = format!("{text}\n{adds}");
        text = asking.trim();
    }
    // What was not taken goes back once. That letter is the machinery's own and hidden: a block alone
    // answers it, and the talk gets no line.
    let repair = leased.iter().any(|id| {
        doc.meta
            .get(id)
            .is_some_and(|m| m.request_id.starts_with(REPAIR))
    });
    // A head or the officer says where a department works.
    let named = groups::name_repositories(state, recipient, officer, member, text).await;
    let (unnamed, no_text);
    if let Some((words, why)) = &named {
        unnamed = why.clone();
        no_text = (words.is_empty() && !repair).then(no_words);
        text = no_text.as_deref().unwrap_or(words);
    } else {
        unnamed = None;
    }
    // An agent's timers are set here, whatever turn asked: no page need be open.
    let asked = letters.iter().find(|l| leased.contains(&l.id));
    let timers = reminders::set(
        state,
        recipient,
        guest.as_deref(),
        asked.map_or("", |l| l.text.as_str()),
        &lease
            .letter_ids
            .iter()
            .filter_map(|id| Some(doc.meta.get(id)?.request_id.as_str()))
            .collect::<Vec<_>>(),
        text,
    )
    .await;
    let (kept, unscheduled);
    if let Some((words, why)) = timers {
        unscheduled = why;
        kept = if words.is_empty() && !repair {
            no_words()
        } else {
            words
        };
        text = &kept;
    } else {
        unscheduled = None;
    }
    // Blocks alone that nothing above could tell of still answer.
    let silent;
    // To a letter of the machinery itself nobody waits for a word.
    if text.is_empty()
        && said["text"] == ""
        && !words.is_empty()
        && (!(scope.starts_with("system:") || repair) || said["plan"].is_string())
    {
        silent = no_words();
        text = &silent;
    }
    // A plan shown in a moment of one's own goes where a word to the captain goes: the letter itself is hidden.
    let moment = said["plan"].is_string()
        && !is_action(text)
        && leased.iter().any(|id| doc.of_the_world(id));
    let told = moment.then(|| json!({ "action": "captain", "text": text }).to_string());
    let crew = (state.seats)().map(|crew| json!({ "members": crew.members }));
    let people: Vec<String> = groups::turn::humans(crew.as_ref().unwrap_or(&Value::Null))
        .flat_map(|(id, name)| [id.to_lowercase(), name.to_lowercase()])
        .collect();
    let mut post = groups::turn::split(&doc, leased, told.as_deref().unwrap_or(text), &people);
    if let Some(post) = post.as_mut() {
        post.reach(state, recipient).await;
        post.attach(state.media, recipient, scope);
    }
    let text = post.as_ref().map_or(text, |p| p.reply.trim());
    let mailbox = doc.settle_lease(&lease, text, now)?;
    doc.remember(&mailbox, &lease, text, now);
    doc.answers_owed.extend(owed);
    // Lost only if the box cannot take it: the turn itself stands.
    let concluded = post
        .as_ref()
        .and_then(|p| p.conclude(&mut doc, &lease.letter_ids, now));
    for id in lease.letter_ids.iter().chain(&concluded) {
        if let Some(meta) = doc.meta.get_mut(id) {
            meta.plan = said["plan"].as_str().map(str::to_owned);
            // An older letter answered once more without a plan keeps its mark; a new plan on it is open.
            meta.plan_started = again || (meta.plan_started && meta.plan.is_none());
        }
    }
    let captain = scope.strip_prefix("direct:").and_then(|person| {
        let letters = mailbox.chronological_letters();
        let asked = letters
            .into_iter()
            .find(|l| lease.letter_ids.contains(&l.id) && l.sender.id == person)?;
        Some(asked.sender)
    });
    // Whoever said yes is whose talk hears why it could not start.
    if let (Some(start), Some(captain)) = (start.as_mut(), captain.as_ref()) {
        start["captain"] = json!(captain);
    }
    // A new start takes the place of one that could not pass: both must not be carried out later. Its plan is
    // marked started by the same write that owes the start.
    if let Some(plan) = start.as_ref().and_then(|start| start["plan"].as_str()) {
        doc.answers_owed.retain(|owed| owed["do"] != "approve");
        // One turn may have answered several letters: the plan stands with each.
        for meta in doc.meta.values_mut().filter(|m| m.scope == scope) {
            meta.plan_started |= meta.plan.as_deref() == Some(plan);
        }
    }
    doc.answers_owed.extend(start.clone());
    let board = (!refused.is_empty())
        .then(|| format!("The board did not take this of what you asked: {refused}"));
    let unread = unread.map(|why| format!("A block of your last answer was not taken: {why}."));
    let unread: Vec<String> = unread
        .into_iter()
        .chain(idle)
        .chain(not_dismissed)
        .chain(unnamed)
        .chain(unscheduled)
        .collect();
    // The captain's talk carries word of a block; with none, and of the board alone, it is a letter of the board.
    let captain = captain.filter(|_| !unread.is_empty());
    let unread: Vec<String> = unread.into_iter().chain(board).collect();
    let unread = (!repair && !unread.is_empty()).then(|| unread.join(" "));
    let told = format!("{REPAIR}{}", lease.claim_id);
    state.save_doc(recipient, doc).await?;
    decided(recipient, acts);
    groups::settled(state, &lease.scope);
    if let Some(why) = unread {
        // Apart: this agent's lock is still held here.
        let (state, agent) = (state.clone(), recipient.to_owned());
        let settling = app_platform::activity::turn();
        tokio::spawn(async move {
            let _settling = settling;
            let sent = match captain {
                Some(captain) => state.put_repair_letter(&agent, captain, &told, &why).await,
                None => port::send(&state, "task-turns", &agent, &told, &why, None)
                    .await
                    .is_ok(),
            };
            if !sent {
                eprintln!("[inbox] the officer could not be told what was not taken");
            }
        });
    }
    let result = json!({
        "status": "open",
        "letterIds": lease.letter_ids,
        "responseText": text,
        "completedAtMs": now,
    });
    if let Some(post) = post {
        // Apart: it writes into another mailbox, and this agent's lock is still held here.
        let (state, agent) = (state.clone(), recipient.to_owned());
        tokio::spawn(async move {
            let _settling = settling;
            post.publish(&state, &agent, &lease.letter_ids).await;
        });
    }
    Ok(result)
}

/// The world hears a decision once: with the answer it came in, when that is saved.
fn decided(agent: &str, acts: Vec<String>) {
    for act in acts {
        app_core::living::decide(agent, act);
    }
}

/// Notes what a work turn handed in beside the letters of its claim, before they are answered.
async fn keep_hand_in(
    state: &InboxState,
    recipient: &str,
    claim_id: &str,
    hand_in: Value,
) -> Result<(), Failure> {
    let _guard = state.locks.lock(recipient).await?;
    let mut doc = state.load_doc(recipient).await?;
    let letters = require_lease(&doc, claim_id)?.letter_ids;
    doc.keep_hand_in(&letters, &hand_in);
    state.save_doc(recipient, doc).await
}

async fn fail_claim(
    State(state): State<InboxState>,
    Path(recipient): Path<String>,
    Json(body): Json<FailBody>,
) -> Result<Json<Value>, Failure> {
    fail_inner(
        &state,
        &recipient,
        &body.claim_id,
        body.reason.as_deref(),
        body.reason_code.as_deref(),
        body.ambiguous,
    )
    .await
    .map(Json)
}

pub(super) async fn fail_inner(
    state: &InboxState,
    recipient: &str,
    claim_id: &str,
    raw_reason: Option<&str>,
    raw_reason_code: Option<&str>,
    ambiguous: bool,
) -> Result<Value, Failure> {
    if !valid_agent_id(recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid recipient"));
    }
    let reason = sanitize_label(
        raw_reason.unwrap_or("The delivery failed for an unknown reason"),
        MAX_REASON_LEN,
        "The delivery failed for an unknown reason",
    );
    let reason_code = raw_reason_code
        .filter(|code| app_core::protocol::valid_refusal_code(code))
        .map(str::to_owned);

    let _guard = state.locks.lock(recipient).await?;
    let mut doc = state.load_doc(recipient).await?;
    let now = state.now();

    let lease = require_lease(&doc, claim_id)?;
    // A turn that may have begun and fails as the server goes was broken off by it: the claim stays, and the
    // next start judges it.
    if ambiguous && (state.leaving)() {
        return Ok(json!({ "status": "open", "letterIds": lease.letter_ids, "reason": reason }));
    }
    doc.drop_lease(claim_id);
    let epoch = state.current_pause_epoch();
    doc.requeue(&lease, now, epoch, ambiguous);
    if !ambiguous {
        // Said by whoever was asked: it never reached a model.
        doc.report(&lease.letter_ids, Report::NotSent)?;
    } else if reason_code.as_deref() == Some("outcome_unknown") {
        doc.report(&lease.letter_ids, Report::Unknown)?;
    }
    for id in &lease.letter_ids {
        let Some(m) = doc.meta.get_mut(id) else {
            continue;
        };
        match reason_code.as_deref() {
            // F96: a letter that met the closed door of a server leaving for a new version has not failed:
            // the next start takes it at once, before the ones that came after it. Nor has one whose computer
            // is away: it keeps no time of its own, so it leaves together with those written after it.
            Some("restarting" | "away") => m.retry.at_ms = None,
            // A busy line frees by itself, soon.
            Some("busy") => m.retry.at_ms = Some(now.saturating_add(CHECK_MS)),
            Some("instructions_lost") => m.retry.lost = true,
            _ => {}
        }
        // Why it waits, told beside the waiting letter until it is taken again.
        m.error_code.clone_from(&reason_code);
        m.error_said = None;
    }
    doc.waiting_owner_action = reason_code.filter(|c| c.starts_with("owner_action_"));
    let payload = json!({ "status": "open", "letterIds": lease.letter_ids, "reason": reason });
    state.save_doc(recipient, doc).await?;
    Ok(payload)
}

/// A task's turn that did not start: its letter leaves with why, and the board asks again with a new one.
pub(super) async fn give_up(
    state: &InboxState,
    recipient: &str,
    claim_id: &str,
    why: &str,
) -> Result<(), Failure> {
    let _guard = state.locks.lock(recipient).await?;
    let mut doc = state.load_doc(recipient).await?;
    let now = state.now();
    let lease = require_lease(&doc, claim_id)?;
    doc.report(&lease.letter_ids, Report::NotSent)?;
    doc.drop_lease(claim_id);
    let mut mailbox = doc.load_mailbox()?;
    close(&mut doc, &mut mailbox, &lease.letter_ids, now, Some(why))?;
    state.save_doc(recipient, doc).await?;
    groups::settled(state, &lease.scope);
    Ok(())
}

/// Letters that will not be given again leave the queue unanswered, with why where there is a code for it.
fn close(
    doc: &mut MailboxFile,
    mailbox: &mut Mailbox,
    ids: &[String],
    now: u64,
    why: Option<&str>,
) -> Result<(), Failure> {
    let changed = mailbox.abandon(ids).map_err(|_| {
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not take the letters off processing in storage",
        )
    })?;
    if changed {
        doc.sync_mailbox(mailbox);
    }
    // Taken off by a person or done with: nothing late is told. Of an unknown end it may still be.
    let fact = match why {
        Some("outcome_unknown") => Fact::GivenUp,
        _ => Fact::Stopped,
    };
    doc.end_records(ids, &fact);
    for lid in ids {
        if let Some(m) = doc.meta.get_mut(lid) {
            m.delivery_state = DeliveryState::Abandoned;
            m.instruction = None;
            m.abandoned_at_ms = Some(now);
            if let Some(why) = why {
                m.error_code = Some(why.to_owned());
            }
        }
    }
    Ok(())
}

async fn page(
    State(state): State<InboxState>,
    Extension(access): Extension<Access>,
    Path(recipient): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid recipient"));
    }
    let person = access
        .user
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "Sign in to the project"))?;
    if (state.excluded)(&person.id) {
        return Err(fail(StatusCode::FORBIDDEN, "No access"));
    }
    // A member sees their own letters of the box and nothing of its work for others.
    let only = (!person.owner).then(|| format!("direct:{}", person.id));
    let limit = query
        .limit
        .unwrap_or(DEFAULT_PAGE_LIMIT)
        .clamp(1, MAX_PAGE_LIMIT);
    let before = query.before.as_deref().unwrap_or("");
    let scope_filter = only
        .clone()
        .or_else(|| sanitize_opt(query.scope, MAX_SCOPE_LEN));
    let only = only.as_deref();

    if let Some(after) = query.after {
        let mut count = state.changed.subscribe();
        let news = count.wait_for(|now| *now != after);
        let _ = tokio::time::timeout(PAGE_HELD, news).await;
    }
    // Before the box is read: what is written after it answers the next request at once.
    let revision = *state.changed.borrow();
    let _guard = state.locks.lock(&recipient).await?;
    let doc = state.load_doc(&recipient).await?;
    let mut mailbox = doc.load_mailbox()?;
    // The screen is of talks and work: the world's letters are neither.
    let moments: HashSet<String> = doc
        .meta
        .keys()
        .filter(|id| doc.of_the_world(id))
        .cloned()
        .collect();
    mailbox.remove(&moments);
    let now = state.now();
    let shown = |id: &str| {
        doc.within(id, only)
            && (!query.queue
                || doc.meta.get(id).is_none_or(|m| {
                    matches!(
                        doc.shown_state(id, m, now),
                        DeliveryState::Pending | DeliveryState::Claimed
                    )
                }))
    };
    let mailbox_page = mailbox
        .page_where(before, limit, shown)
        .map_err(|_| fail(StatusCode::BAD_REQUEST, "Invalid cursor or limit"))?;
    let turn = doc.talk_turn(now);
    let pending_count = doc.counts_at(mailbox_page.total, now, only);
    let letters: Vec<EnrichedLetter> = mailbox_page
        .letters
        .into_iter()
        .map(|l| doc.enrich_at(l, now))
        .collect();
    let conversation = if query.queue {
        Vec::new()
    } else {
        doc.direct_talk_by_time(&mailbox, Some(&person.id), scope_filter.as_deref())
    };
    let mut payload = json!({
        "recipientId": recipient,
        "status": if turn.is_some() { "busy" } else { "open" },
        "letters": letters,
        "total": mailbox_page.total,
        "pendingCount": pending_count,
        "more": mailbox_page.more,
        "activeLease": turn.map(|t| json!({ "letterIds": t.letter_ids, "claimedAtMs": t.claimed_at_ms })),
        "conversation": conversation,
        "revision": revision,
    });
    if only.is_some() {
        // The size of the whole box would count the letters of others.
        payload.as_object_mut().map(|p| p.remove("total"));
        payload["activeLease"] = Value::Null;
    } else if let Some(waiting) = &doc.waiting_owner_action {
        payload["waitingReasonCode"] = json!(waiting);
    }
    Ok(Json(payload))
}

/// The beginning of a turn, for who takes only so much: a model's history and a messenger's port. The chat shows
/// every turn whole.
fn shortened(text: &str) -> &str {
    match text.char_indices().nth(MAX_CONVERSATION_TURN_CHARS) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

pub(super) async fn public_history_for(
    state: &InboxState,
    recipient: &str,
    owner_id: &str,
    scope: &str,
) -> Vec<app_platform::work::ChatTurn> {
    let Ok(_guard) = state.locks.lock(recipient).await else {
        return Vec::new();
    };
    let Ok(doc) = state.load_doc(recipient).await else {
        return Vec::new();
    };
    let Ok(mailbox) = doc.load_mailbox() else {
        return Vec::new();
    };
    let turns = doc.public_direct_conversation(&mailbox, Some(owner_id), Some(scope));
    let older = turns.len().saturating_sub(MAX_MODEL_HISTORY);
    let mut chars = 0;
    let fit = turns
        .iter()
        .rev()
        .take_while(|turn| {
            chars += shortened(&turn.text).chars().count();
            chars <= MAX_MODEL_HISTORY_CHARS
        })
        .count();
    let older = older.max(turns.len() - fit);
    turns
        .into_iter()
        .skip(older)
        .skip_while(|turn| turn.role != "user")
        .map(|turn| app_platform::work::ChatTurn {
            role: if turn.role == "assistant" {
                app_platform::work::ChatRole::Assistant
            } else {
                app_platform::work::ChatRole::User
            },
            text: shortened(&turn.text).to_owned(),
        })
        .collect()
}

async fn letter_status(
    State(state): State<InboxState>,
    Path((recipient, letter_id)): Path<(String, String)>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) || letter_id.is_empty() || letter_id.len() > 128 {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid request."));
    }
    let _guard = state.locks.lock(&recipient).await?;
    let doc = state.load_doc(&recipient).await?;
    let now = state.now();

    let Some(meta) = doc.meta.get(&letter_id) else {
        return Err(fail(StatusCode::NOT_FOUND, "Letter not found"));
    };
    let delivery_state = doc.shown_state(&letter_id, meta, now);
    Ok(Json(json!({
        "id": letter_id,
        "requestId": meta.request_id,
        "source": meta.source,
        "scope": meta.scope,
        "binding": meta.binding,
        "agentReceipt": delivery_state == DeliveryState::Completed,
        "deliveryState": delivery_state,
        "deliveryKind": meta.effective_kind(),
        "hasOverride": meta.has_override,
        "responseText": meta.response_text,
        "completedAtMs": meta.completed_at_ms,
        "errorCode": meta.error_code,
        "errorSaid": meta.error_said,
        "attempts": meta.attempts,
    })))
}

/// The state of a letter and its answer, found by the request id its sender gave it (F89 I2: the
/// Telegram handler takes the answer back to the chat it came from).
async fn letter_by_request(
    State(state): State<InboxState>,
    Extension(access): Extension<Access>,
    Path((recipient, request)): Path<(String, String)>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) || !valid_request_token(&request) {
        return Err(fail_code(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "Invalid request.",
            Value::Null,
        ));
    }
    let person = access
        .user
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "Sign in to the project"))?;
    if !person.owner {
        read::own_talk(&state, &person, &recipient).await?;
    }
    let own = format!("direct:{}", person.id);
    let _guard = state.locks.lock(&recipient).await?;
    let doc = state.load_doc(&recipient).await?;
    let now = state.now();
    let mut found = doc
        .meta
        .iter()
        .filter(|(_, m)| m.request_id == request && (person.owner || m.scope == own));
    let Some((letter_id, meta)) = found.next() else {
        return Err(fail_code(
            StatusCode::NOT_FOUND,
            "not_found",
            "Letter not found",
            Value::Null,
        ));
    };
    if found.next().is_some() {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "ambiguous_request",
            "Several letters have this id",
            Value::Null,
        ));
    }
    let delivery_state = doc.shown_state(letter_id, meta, now);
    let mut out = json!({ "letterId": letter_id, "deliveryState": delivery_state });
    // A messenger tells its person why they hear nothing: not yet, or never.
    if delivery_state != DeliveryState::Completed
        && let Some(why @ ("limit" | "outcome_unknown")) = meta.error_code.as_deref()
    {
        out["errorCode"] = json!(why);
    }
    if delivery_state == DeliveryState::Completed
        && let Some(text) = &meta.response_text
        && !text.is_empty()
    {
        // Letters one turn took have one answer: a messenger gets it once, with the last of its letters there.
        let answered_later = meta.batch_id.is_some()
            && doc
                .load_mailbox()?
                .chronological_letters()
                .iter()
                .skip_while(|l| l.id != *letter_id)
                .skip(1)
                .filter_map(|l| doc.meta.get(&l.id))
                .any(|m| m.batch_id == meta.batch_id && m.source == meta.source);
        if !answered_later {
            let locale = (state.seats)().and_then(|crew| crew.locale);
            let whole = read::with_plan(text, Some(meta), locale.as_deref());
            out["responseText"] = json!(whole);
        }
    }
    Ok(Json(out))
}

#[cfg(test)]
#[path = "../tests/api_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/telegram_tests.rs"]
mod telegram_tests;

#[cfg(test)]
#[path = "../tests/off_tab_tests.rs"]
mod off_tab_tests;

#[cfg(test)]
#[path = "../tests/waiting_tests.rs"]
mod waiting_tests;

#[cfg(test)]
#[path = "../tests/recovery_tests.rs"]
mod recovery_tests;

#[cfg(test)]
#[path = "../tests/port_tests.rs"]
mod port_tests;

#[cfg(test)]
#[path = "../tests/conduct_tests.rs"]
mod conduct_tests;

#[cfg(test)]
#[path = "../tests/core_turn_tests.rs"]
mod core_turn_tests;
