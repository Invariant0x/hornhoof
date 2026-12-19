#[path = "mailbox.rs"]
mod mailbox;

use app_core::access::Access;
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailbox::{Letter, Mailbox, Party};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::OwnedMutexGuard;

const MAX_BODY_BYTES: usize = 128 * 1024;
const MAX_AGENT_LEN: usize = 64;
const MAX_SOURCE_LEN: usize = 64;
const MAX_SCOPE_LEN: usize = 128;
const MAX_BINDING_FIELD_LEN: usize = 128;
const MAX_HOLDER_LEN: usize = 64;
const MAX_REASON_LEN: usize = 300;
const MAX_RESPONSE_TEXT_BYTES: usize = 65_536;
/// The stored instruction of a plan, schedule or action letter.
const MAX_INSTRUCTION_BYTES: usize = 32 * 1024;
const DEFAULT_LEASE_TTL_MS: u64 = app_core::deadlines::LETTER_MS;
const MIN_LEASE_TTL_MS: u64 = 1_000;
const MAX_LEASE_TTL_MS: u64 = app_core::deadlines::LEASE_MS;
const DEFAULT_PAGE_LIMIT: usize = 20;
const MAX_PAGE_LIMIT: usize = 200;
const MAX_PULL_BATCH: usize = 16;
const MAX_CONVERSATION_TURNS: usize = 20;
const MAX_CONVERSATION_TURN_CHARS: usize = 16_384;
const DEFAULT_MAX_CACHED_RESPONSES: usize = 32;
const SLICE_ID: &str = "workspace/inbox";
const DEFAULT_MAX_CACHED_RESPONSE_BYTES: usize = 256 * 1024;

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;
type PauseEpoch = Arc<dyn Fn() -> u64 + Send + Sync>;
type Failure = (StatusCode, Json<Value>);

#[derive(Clone, Copy)]
struct RetentionPolicy {
    max_cached_responses: usize,
    max_cached_response_bytes: usize,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            max_cached_responses: DEFAULT_MAX_CACHED_RESPONSES,
            max_cached_response_bytes: DEFAULT_MAX_CACHED_RESPONSE_BYTES,
        }
    }
}

#[derive(Clone)]
struct InboxState {
    store: SliceStore,
    locks: Arc<AgentLocks>,
    clock: Clock,
    pause_epoch: PauseEpoch,
    retention: RetentionPolicy,
    /// F76: a member who left the crew takes no new letters and is given none.
    excluded: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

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
                .map_err(|_| fail(StatusCode::INTERNAL_SERVER_ERROR, "Ошибка блокировки ящика"))?;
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
        Self::with_pause(
            Store::configured(),
            Arc::new(now_ms),
            Arc::new(app_core::pause::epoch),
            RetentionPolicy::default(),
        )
    }

    #[cfg(test)]
    fn new(store: Store, clock: Clock, retention: RetentionPolicy) -> Self {
        Self::with_pause(store, clock, Arc::new(|| 0), retention)
    }

    fn with_pause(
        store: Store,
        clock: Clock,
        pause_epoch: PauseEpoch,
        retention: RetentionPolicy,
    ) -> Self {
        Self {
            store: store
                .for_slice(SLICE_ID)
                .unwrap_or_else(|e| panic!("{e}")),
            locks: Arc::new(AgentLocks::default()),
            clock,
            pause_epoch,
            retention,
            excluded: Arc::new(app_core::exclusion::is_excluded),
        }
    }

    #[cfg(test)]
    fn with_excluded(mut self, excluded: Arc<dyn Fn(&str) -> bool + Send + Sync>) -> Self {
        self.excluded = excluded;
        self
    }

    fn refuse_excluded(&self, recipient: &str) -> Result<(), Failure> {
        if (self.excluded)(recipient) {
            return Err(fail_code(
                StatusCode::FORBIDDEN,
                "excluded",
                "Сотрудник исключён из состава; письма не принимаются и не выдаются",
                Value::Null,
            ));
        }
        Ok(())
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    fn current_pause_epoch(&self) -> u64 {
        (self.pause_epoch)()
    }

    fn is_paused(&self) -> bool {
        (self.current_pause_epoch() & 1) != 0
    }

    fn paused_since(&self, generation: u64) -> bool {
        let current = self.current_pause_epoch();
        (current & 1) != 0 || current != generation
    }

    async fn load_doc(&self, recipient: &str) -> Result<MailboxFile, Failure> {
        let store = self.store.clone();
        let rel = storage_path(recipient);
        tokio::task::spawn_blocking(move || store.read_json::<MailboxFile>(&rel))
            .await
            .map_err(|_| {
                fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Не удалось прочитать ящик",
                )
            })?
            .map(|opt| opt.unwrap_or_default())
            .map_err(|_| {
                fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Не удалось прочитать ящик",
                )
            })
    }

    async fn save_doc(&self, recipient: &str, mut doc: MailboxFile) -> Result<(), Failure> {
        let signals = doc.queue_signals(self.now());
        let store = self.store.clone();
        let rel = storage_path(recipient);
        // A lease update must also fit when storage fills between send and claim.
        // Only completed response bodies are disposable. Keep receipts and live work.
        tokio::task::spawn_blocking(move || {
            let first = store.write_json(&rel, &doc);
            if matches!(first, Err(StoreError::Quota))
                && let Ok(mailbox) = doc.load_mailbox()
                && doc.compact_completed_responses(&mailbox, 0, 0)
            {
                return store.write_json(&rel, &doc);
            }
            first
        })
        .await
        .map_err(|e| StoreError::Io(std::io::Error::other(e)))
        .and_then(|result| result)
        .map_err(map_store_error)
        .inspect(|_| report_queue(recipient, signals))
    }

    async fn save_doc_with_retention(
        &self,
        recipient: &str,
        mut doc: MailboxFile,
        mailbox: &Mailbox,
    ) -> Result<(), Failure> {
        doc.compact_completed_responses(
            mailbox,
            self.retention.max_cached_responses,
            self.retention.max_cached_response_bytes,
        );
        self.save_doc(recipient, doc).await
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct QueueSignals {
    waiting: bool,
    held: bool,
}

/// Waiting letters are queue time, not silence; a letter held for the owner's consent is an
/// agent waiting for instructions. Both are reported to the operations watch.
fn report_queue(recipient: &str, signals: QueueSignals) {
    use app_core::activity::{Source, State, report};
    report(
        Source::Queue,
        recipient,
        if signals.waiting {
            State::Waiting
        } else {
            State::Finished
        },
    );
    if signals.held {
        report(Source::Agent, recipient, State::Waiting);
    }
}

fn map_store_error(err: StoreError) -> Failure {
    match err {
        StoreError::Quota => fail(
            StatusCode::INSUFFICIENT_STORAGE,
            "Недостаточно места для сохранения почтового ящика",
        ),
        StoreError::OwnershipDenied(_) | StoreError::Io(_) => fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось сохранить ящик",
        ),
    }
}

fn shared() -> InboxState {
    static SHARED: std::sync::OnceLock<InboxState> = std::sync::OnceLock::new();
    SHARED.get_or_init(InboxState::configured).clone()
}

pub(super) fn router() -> Router {
    router_with_state(shared())
}

/// A letter from the system (kind `system`, not a crew member) to one mailbox, through the same path as
/// `send`. Used by the boot hook for F76 handoffs.
pub(super) struct SystemLetter {
    pub recipient: String,
    /// Makes a repeat a no-op.
    pub request: String,
    pub text: String,
    pub sender_id: String,
    pub sender_name: String,
    pub subscription: String,
    pub profile: Option<String>,
    pub machine: Option<String>,
    /// The task the letter is about, `{id, title}`.
    pub task: Option<Value>,
}

/// The letter waits while the recipient is offline. `Ok(true)` when the letter is new.
pub(super) async fn deliver_system(letter: SystemLetter) -> Result<bool, StatusCode> {
    deliver_system_in(&shared(), letter).await
}

async fn deliver_system_in(state: &InboxState, letter: SystemLetter) -> Result<bool, StatusCode> {
    if !valid_agent_id(&letter.recipient) || !valid_agent_id(&letter.sender_id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let binding = Binding {
        subscription_id: letter.subscription.trim().to_owned(),
        profile_id: letter.profile,
        machine_id: letter.machine,
    }
    .normalized()
    .map_err(|(status, _)| status)?;
    let delivery = Delivery {
        request: letter.request,
        text: letter.text,
        sender: Party {
            kind: "system".into(),
            name: sanitize_label(&letter.sender_name, 80, &letter.sender_id),
            id: letter.sender_id.clone(),
            role: None,
            department: None,
        },
        source: "system".into(),
        scope: format!("system:{}", letter.sender_id),
        binding,
        delivery_kind: DeliveryKind::Plain,
        has_override: false,
        instruction: None,
        task: letter.task,
        once: true,
    };
    match deliver(state, &letter.recipient, delivery).await {
        Ok((status, _)) => Ok(status == StatusCode::CREATED),
        Err((status, _)) => Err(status),
    }
}

fn router_with_state(state: InboxState) -> Router {
    Router::new()
        .route("/", get(ready))
        .route("/{recipient}/page", get(page))
        .route("/{recipient}/letter/{letter_id}", get(letter_status))
        .route("/{recipient}/send", post(send))
        .route("/{recipient}/claim", post(claim))
        .route("/{recipient}/complete", post(complete))
        .route("/{recipient}/fail", post(fail_claim))
        .route("/{recipient}/resume", post(resume))
        .route("/{recipient}/abandon", post(abandon))
        .route("/{recipient}/read", post(mark_read))
        .route_layer(middleware::from_fn(owner_guard))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::map_response(no_store))
        .with_state(state)
}

async fn no_store(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
}

async fn owner_guard(req: Request, next: Next) -> Response {
    let Some(access) = req.extensions().get::<Access>() else {
        return fail(StatusCode::UNAUTHORIZED, "Войдите в проект").into_response();
    };
    if access.external {
        return fail(StatusCode::FORBIDDEN, "Доступ закрыт").into_response();
    }
    let Some(user) = &access.user else {
        return fail(StatusCode::UNAUTHORIZED, "Войдите в проект").into_response();
    };
    if !user.owner {
        return fail(StatusCode::FORBIDDEN, "Только для локального владельца").into_response();
    }
    next.run(req).await
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn storage_path(recipient: &str) -> String {
    format!("inbox/{recipient}.json")
}

fn fail(status: StatusCode, message: &str) -> Failure {
    (status, Json(json!({ "error": message })))
}

fn fail_code(status: StatusCode, code: &str, message: &str, extra: Value) -> Failure {
    let mut map = match extra {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    map.insert("error".into(), Value::String(message.into()));
    map.insert("code".into(), Value::String(code.into()));
    (status, Json(Value::Object(map)))
}

fn valid_agent_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_AGENT_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn has_disallowed_control(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

fn sanitize_label(input: &str, max_len: usize, fallback: &str) -> String {
    let cleaned: String = input
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_len)
        .collect();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned
    }
}

fn sanitize_opt(input: Option<String>, max_len: usize) -> Option<String> {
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
            "Не удалось выдать захват",
        )
    })?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn schema_version() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Binding {
    subscription_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    machine_id: Option<String>,
}

impl Binding {
    fn normalized(self) -> Result<Self, Failure> {
        let subscription_id = self.subscription_id.trim();
        if subscription_id.len() > MAX_BINDING_FIELD_LEN
            || subscription_id.chars().any(char::is_control)
        {
            return Err(fail(
                StatusCode::BAD_REQUEST,
                "Некорректная привязка подписки",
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
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum DeliveryKind {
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
    if matches!(src.as_str(), "plan" | "prepare" | "preparation")
        || matches!(scp.as_str(), "plan" | "prepare" | "preparation")
        || scp.starts_with("plan:")
        || scp.starts_with("prepare:")
        || scp.starts_with("preparation:")
    {
        return DeliveryKind::Plan;
    }
    if matches!(src.as_str(), "schedule" | "scheduler")
        || matches!(scp.as_str(), "schedule" | "scheduler")
        || scp.starts_with("schedule:")
        || scp.starts_with("scheduler:")
    {
        return DeliveryKind::Schedule;
    }
    if matches!(src.as_str(), "action" | "directive")
        || matches!(scp.as_str(), "action" | "directive")
        || scp.starts_with("action:")
        || scp.starts_with("directive:")
    {
        return DeliveryKind::Action;
    }
    if matches!(src.as_str(), "command" | "override" | "internal" | "system")
        || matches!(scp.as_str(), "command" | "override" | "internal" | "system")
        || scp.starts_with("command:")
        || scp.starts_with("override:")
        || scp.starts_with("internal:")
        || scp.starts_with("system:")
    {
        return DeliveryKind::Command;
    }
    explicit.unwrap_or(DeliveryKind::Plain)
}

fn is_public_direct_source(source: &str) -> bool {
    matches!(
        source.trim().to_ascii_lowercase().as_str(),
        "captain" | "direct"
    )
}

fn is_public_direct_scope(scope: &str) -> bool {
    let s = scope.trim().to_ascii_lowercase();
    if s.is_empty() {
        return false;
    }
    !matches!(
        s.as_str(),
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
    ) && ![
        "plan:",
        "prepare:",
        "preparation:",
        "schedule:",
        "scheduler:",
        "action:",
        "command:",
        "directive:",
        "meeting:",
        "task:",
        "internal:",
        "system:",
        "override:",
    ]
    .iter()
    .any(|prefix| s.starts_with(prefix))
}

fn looks_like_model_json(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let candidate = if let Some(rest) = trimmed.strip_prefix("```") {
        let Some(after_header) = rest.find('\n').map(|i| &rest[i + 1..]) else {
            return false;
        };
        let Some(inner) = after_header.strip_suffix("```") else {
            return false;
        };
        inner.trim()
    } else {
        trimmed
    };
    if !(candidate.starts_with('{') || candidate.starts_with('[')) {
        return false;
    }
    matches!(
        serde_json::from_str::<Value>(candidate),
        Ok(Value::Object(_) | Value::Array(_))
    )
}

fn looks_like_instructions(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    for tag in [
        "<system>",
        "</system>",
        "<instructions>",
        "</instructions>",
        "<prompt>",
        "</prompt>",
        "<developer>",
        "</developer>",
        "<tool_call>",
        "</tool_call>",
        "<function_call>",
        "</function_call>",
    ] {
        if lower.contains(tag) {
            return true;
        }
    }
    let first_line = lower.lines().next().unwrap_or("").trim();
    [
        "system:",
        "instructions:",
        "developer:",
        "[system]",
        "[instructions]",
        "[developer]",
    ]
    .iter()
    .any(|prefix| first_line.starts_with(prefix))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LetterMeta {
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
    /// What the agent is told for a plan, schedule or action letter. It survives a reload and is
    /// dropped once the letter is completed or abandoned. A command keeps none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instruction: Option<Value>,
    /// Whether the letter and its answer belong to the owner's public talk with the agent. Set when the
    /// letter is written; a letter from an older mailbox has none and falls back to the text heuristics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    public: Option<bool>,
    #[serde(default)]
    human_read: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    response_text: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    response_compacted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    completed_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    abandoned_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default)]
    attempts: u32,
}

impl LetterMeta {
    fn effective_kind(&self) -> DeliveryKind {
        infer_delivery_kind(Some(self.delivery_kind), &self.source, &self.scope)
    }

    fn is_plain(&self) -> bool {
        self.effective_kind() == DeliveryKind::Plain && !self.has_override
    }

    fn is_resumable(&self) -> bool {
        self.is_plain()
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

    fn is_public_dialogue(&self, letter: &Letter, owner_id: &str) -> bool {
        matches!(
            self.effective_kind(),
            DeliveryKind::Dialogue | DeliveryKind::Opening
        ) && self.has_override
            && self.source == "captain"
            && letter.sender.kind == "person"
            && valid_agent_id(&letter.sender.id)
            && self.sender_id == letter.sender.id
            && letter.sender.id == owner_id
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PublicLease {
    letter_ids: Vec<String>,
    binding: Binding,
    scope: String,
    claimed_at_ms: u64,
    expires_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlockedBatch {
    letter_ids: Vec<String>,
    reason: String,
    blocked_at_ms: u64,
    binding: Binding,
    scope: String,
    #[serde(default = "default_true")]
    can_resume: bool,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MailboxFile {
    #[serde(default = "schema_version")]
    version: u32,
    #[serde(default, alias = "v2State")]
    entries: Value,
    #[serde(default)]
    meta: BTreeMap<String, LetterMeta>,
    #[serde(default)]
    lease: Option<ActiveLease>,
    #[serde(default)]
    blocked: Option<BlockedBatch>,
}

impl Default for MailboxFile {
    fn default() -> Self {
        Self {
            version: schema_version(),
            entries: Value::Null,
            meta: BTreeMap::new(),
            lease: None,
            blocked: None,
        }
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
                "Состояние ящика повреждено",
            )
        })
    }

    fn sync_mailbox(&mut self, mailbox: &Mailbox) {
        self.entries = mailbox.to_state();
    }

    fn batch_can_resume(&self, letter_ids: &[String]) -> bool {
        letter_ids
            .iter()
            .all(|lid| self.meta.get(lid).is_none_or(LetterMeta::is_resumable))
    }

    fn expired_lease_reason(&self, lease: &ActiveLease) -> (bool, &'static str) {
        let can_resume = self.batch_can_resume(&lease.letter_ids);
        let reason = if can_resume {
            "Истёк срок захвата пакета. Требуется явное возобновление или снятие без повтора."
        } else {
            "Истёк срок захвата спецкоманды. Повтор без исходных инструкций запрещён — снимите без повтора."
        };
        (can_resume, reason)
    }

    fn expired_lease_at(&self, now: u64) -> Option<(&ActiveLease, bool, &'static str)> {
        if self.blocked.is_some() {
            return None;
        }
        let lease = self.lease.as_ref()?;
        if now < lease.expires_at_ms {
            return None;
        }
        let (can_resume, reason) = self.expired_lease_reason(lease);
        Some((lease, can_resume, reason))
    }

    fn effective_letter_state<'a>(
        &self,
        letter_id: &str,
        meta: &'a LetterMeta,
        now: u64,
    ) -> (DeliveryState, Option<&'a str>) {
        if let Some((lease, _, reason)) = self.expired_lease_at(now)
            && !matches!(
                meta.delivery_state,
                DeliveryState::Completed | DeliveryState::Abandoned
            )
            && lease.letter_ids.iter().any(|id| id == letter_id)
        {
            return (
                DeliveryState::Blocked,
                meta.error.as_deref().or(Some(reason)),
            );
        }
        (meta.delivery_state, meta.error.as_deref())
    }

    fn effective_status(
        &self,
        now: u64,
    ) -> (&'static str, Option<BlockedBatch>, Option<PublicLease>) {
        if let Some(blocked) = &self.blocked {
            let mut copy = blocked.clone();
            copy.can_resume = copy.can_resume && self.batch_can_resume(&copy.letter_ids);
            return ("blocked", Some(copy), None);
        }
        if let Some(lease) = &self.lease {
            if now >= lease.expires_at_ms {
                let (can_resume, reason) = self.expired_lease_reason(lease);
                let expired = BlockedBatch {
                    letter_ids: lease.letter_ids.clone(),
                    reason: reason.into(),
                    blocked_at_ms: lease.expires_at_ms,
                    binding: lease.binding.clone(),
                    scope: lease.scope.clone(),
                    can_resume,
                };
                return ("blocked", Some(expired), None);
            }
            let public = PublicLease {
                letter_ids: lease.letter_ids.clone(),
                binding: lease.binding.clone(),
                scope: lease.scope.clone(),
                claimed_at_ms: lease.claimed_at_ms,
                expires_at_ms: lease.expires_at_ms,
            };
            return ("busy", None, Some(public));
        }
        ("open", None, None)
    }

    /// Confirms the leased letters with the answer: the agent receipt and the stored text together.
    fn settle_lease(&mut self, text: &str, now: u64) -> Result<(Mailbox, ActiveLease), Failure> {
        let Some(lease) = self.lease.clone() else {
            return Err(fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Нет захвата для подтверждения",
            ));
        };
        let mut mailbox = self.load_mailbox()?;
        let (_, changed) = mailbox
            .mark_checked(false, &lease.letter_ids, true)
            .map_err(|_| {
                fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Не удалось подтвердить обработку писем в хранилище",
                )
            })?;
        if changed {
            self.sync_mailbox(&mailbox);
        }
        for lid in &lease.letter_ids {
            if let Some(m) = self.meta.get_mut(lid) {
                m.delivery_state = DeliveryState::Completed;
                m.instruction = None;
                // Judged once, with the answer: a suggestion in JSON or an instruction is not public talk.
                if m.public == Some(true)
                    && (looks_like_model_json(text.trim()) || looks_like_instructions(text.trim()))
                {
                    m.public = Some(false);
                }
                m.response_text = Some(text.to_owned());
                m.response_compacted = false;
                m.completed_at_ms = Some(now);
                m.error = None;
            }
        }
        self.lease = None;
        Ok((mailbox, lease))
    }

    fn transition_expired_lease(&mut self, now: u64) -> bool {
        let expired = self
            .lease
            .as_ref()
            .is_some_and(|lease| now >= lease.expires_at_ms);
        if !expired {
            return false;
        }
        if let Some(lease) = self.lease.take() {
            let (can_resume, reason_str) = self.expired_lease_reason(&lease);
            let reason = reason_str.to_owned();
            for lid in &lease.letter_ids {
                if let Some(m) = self.meta.get_mut(lid)
                    && !matches!(
                        m.delivery_state,
                        DeliveryState::Completed | DeliveryState::Abandoned
                    )
                {
                    m.delivery_state = DeliveryState::Blocked;
                    m.error = Some(reason.clone());
                }
            }
            self.blocked = Some(BlockedBatch {
                letter_ids: lease.letter_ids,
                reason,
                blocked_at_ms: now,
                binding: lease.binding,
                scope: lease.scope,
                can_resume,
            });
            return true;
        }
        false
    }

    /// Limits cached recent response bodies by compacting only the OLDEST completed responses.
    /// Pending, claimed, blocked, and unacknowledged letters are never modified, and idempotency
    /// records in both `Mailbox` and `meta` remain intact.
    fn compact_completed_responses(
        &mut self,
        mailbox: &Mailbox,
        max_count: usize,
        max_bytes: usize,
    ) -> bool {
        let mut protected: HashSet<&str> = HashSet::new();
        if let Some(lease) = &self.lease {
            for lid in &lease.letter_ids {
                protected.insert(lid.as_str());
            }
        }
        if let Some(blocked) = &self.blocked {
            for lid in &blocked.letter_ids {
                protected.insert(lid.as_str());
            }
        }

        let mut candidates: Vec<(u64, usize, String, usize)> = Vec::new();
        let mut total_bytes = 0usize;
        for (lid, meta) in &self.meta {
            if meta.delivery_state != DeliveryState::Completed {
                continue;
            }
            if protected.contains(lid.as_str()) || mailbox.is_pending(lid) {
                continue;
            }
            if let Some(body) = &meta.response_text {
                let len = body.len();
                total_bytes = total_bytes.saturating_add(len);
                let order = mailbox.order_index(lid).unwrap_or(usize::MAX);
                candidates.push((meta.completed_at_ms.unwrap_or(0), order, lid.clone(), len));
            }
        }

        if candidates.len() <= max_count && total_bytes <= max_bytes {
            return false;
        }

        candidates.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });

        let mut remaining = candidates.len();
        let mut compacted = false;
        for (_, _, lid, len) in candidates {
            if remaining <= max_count && total_bytes <= max_bytes {
                break;
            }
            if let Some(meta) = self.meta.get_mut(&lid) {
                meta.response_text = None;
                meta.response_compacted = true;
                remaining = remaining.saturating_sub(1);
                total_bytes = total_bytes.saturating_sub(len);
                compacted = true;
            }
        }
        compacted
    }

    /// What the duty officer needs to know about this mailbox, without any text: letters
    /// waiting their turn, and letters held until the owner agrees.
    fn queue_signals(&self, now: u64) -> QueueSignals {
        let mut signals = QueueSignals::default();
        for (lid, m) in &self.meta {
            match self.effective_letter_state(lid, m, now).0 {
                DeliveryState::Pending => signals.waiting = true,
                DeliveryState::Blocked => signals.held = true,
                _ => {}
            }
        }
        signals
    }

    fn counts_at(&self, total: usize, now: u64) -> (usize, usize, usize, usize) {
        let mut unread = 0usize;
        let mut pending = 0usize;
        let mut blocked = 0usize;
        let mut abandoned = 0usize;
        for (lid, m) in &self.meta {
            if !m.human_read {
                unread += 1;
            }
            let (state, _) = self.effective_letter_state(lid, m, now);
            match state {
                DeliveryState::Pending | DeliveryState::Claimed => pending += 1,
                DeliveryState::Blocked => blocked += 1,
                DeliveryState::Abandoned => abandoned += 1,
                DeliveryState::Completed => {}
            }
        }
        if self.meta.is_empty() && total > 0 {
            return (total, total, 0, 0);
        }
        (unread, pending, blocked, abandoned)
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
        let mut last_reply_key: Option<(String, Option<u64>, String)> = None;

        for letter in mailbox.chronological_letters() {
            let Some(meta) = self.meta.get(&letter.id) else {
                continue;
            };
            if meta.delivery_state != DeliveryState::Completed || meta.response_compacted {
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
                public && letter.sender.id == owner_id
            } else if is_plain {
                is_public_direct_source(&meta.source) && is_public_direct_scope(&meta.scope)
            } else {
                meta.is_public_dialogue(&letter, owner_id)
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
                || reply_text.is_empty()
                || user_text.chars().count() > MAX_CONVERSATION_TURN_CHARS
                || reply_text.chars().count() > MAX_CONVERSATION_TURN_CHARS
                || has_disallowed_control(user_text)
                || has_disallowed_control(reply_text)
            {
                continue;
            }
            // Only a letter of an older mailbox (no `public` field) is judged by its text.
            if meta.public.is_none()
                && (looks_like_model_json(user_text)
                    || looks_like_model_json(reply_text)
                    || looks_like_instructions(user_text)
                    || looks_like_instructions(reply_text))
            {
                continue;
            }

            let reply_at = meta
                .completed_at_ms
                .map(mailbox::rfc3339_ms)
                .unwrap_or_else(|| letter.received_at.clone());
            let current_key = (
                meta.scope.clone(),
                meta.completed_at_ms,
                reply_text.to_owned(),
            );

            let user_turn = ConversationTurn {
                letter_id: letter.id.clone(),
                role: "user",
                text: user_text.to_owned(),
                at: letter.received_at,
                sender_id: meta.sender_id.clone(),
                scope: meta.scope.clone(),
            };
            let assistant_turn = ConversationTurn {
                letter_id: letter.id,
                role: "assistant",
                text: reply_text.to_owned(),
                at: reply_at,
                sender_id: meta.sender_id.clone(),
                scope: meta.scope.clone(),
            };

            if is_plain
                && last_reply_key.as_ref() == Some(&current_key)
                && turns.last().is_some_and(|t| t.role == "assistant")
            {
                let prev_assistant = turns.pop();
                turns.push(user_turn);
                if let Some(prev) = prev_assistant {
                    turns.push(prev);
                }
            } else {
                turns.push(user_turn);
                turns.push(assistant_turn);
                last_reply_key = if is_plain { Some(current_key) } else { None };
            }
        }

        if turns.len() > MAX_CONVERSATION_TURNS {
            let start = turns.len() - MAX_CONVERSATION_TURNS;
            turns.drain(..start);
        }
        while turns.first().is_some_and(|t| t.role != "user") {
            turns.remove(0);
        }
        // A model-initiated opening has a routing label, never a captain utterance.
        turns.retain(|t| {
            t.role != "user"
                || !self
                    .meta
                    .get(&t.letter_id)
                    .is_some_and(|m| m.effective_kind() == DeliveryKind::Opening)
        });
        turns
    }

    fn enrich_at(&self, letter: Letter, now: u64) -> EnrichedLetter {
        if let Some(meta) = self.meta.get(&letter.id) {
            let (delivery_state, error) = self.effective_letter_state(&letter.id, meta, now);
            EnrichedLetter {
                id: letter.id,
                request_id: meta.request_id.clone(),
                sender: letter.sender,
                kind: letter.kind,
                source: meta.source.clone(),
                scope: meta.scope.clone(),
                received_at: letter.received_at,
                text: letter.text,
                unread: !meta.human_read,
                agent_receipt: delivery_state == DeliveryState::Completed,
                delivery_state,
                delivery_kind: meta.effective_kind(),
                has_override: meta.has_override,
                instruction: None,
                binding: meta.binding.clone(),
                response_text: meta.response_text.clone(),
                response_compacted: meta.response_compacted,
                completed_at_ms: meta.completed_at_ms,
                abandoned_at_ms: meta.abandoned_at_ms,
                error: error.map(str::to_owned),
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
                unread: letter.unread,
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
                response_compacted: false,
                completed_at_ms: None,
                abandoned_at_ms: None,
                error: None,
                attempts: 0,
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct EnrichedLetter {
    id: String,
    request_id: String,
    sender: Party,
    kind: String,
    source: String,
    scope: String,
    received_at: String,
    text: String,
    unread: bool,
    agent_receipt: bool,
    delivery_state: DeliveryState,
    delivery_kind: DeliveryKind,
    has_override: bool,
    /// Only a claim carries it.
    #[serde(skip_serializing_if = "Option::is_none")]
    instruction: Option<Value>,
    binding: Binding,
    response_text: Option<String>,
    response_compacted: bool,
    completed_at_ms: Option<u64>,
    abandoned_at_ms: Option<u64>,
    error: Option<String>,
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
    holder: Option<String>,
    #[serde(default)]
    ttl_ms: Option<u64>,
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
    #[serde(default = "default_true")]
    ambiguous: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResumeBody {
    approved: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AbandonBody {
    approved: bool,
    #[serde(default)]
    expected_letter_id: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadBody {
    #[serde(default)]
    all: bool,
    #[serde(default)]
    ids: Vec<String>,
}

#[derive(Deserialize)]
struct PageQuery {
    #[serde(default)]
    before: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    scope: Option<String>,
}

async fn ready() -> Json<Value> {
    Json(json!({ "ready": true }))
}

async fn send(
    State(state): State<InboxState>,
    Extension(access): Extension<Access>,
    Path(recipient): Path<String>,
    Json(body): Json<SendBody>,
) -> Result<(StatusCode, Json<Value>), Failure> {
    if !valid_agent_id(&recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Некорректный получатель"));
    }
    if body.id.chars().any(char::is_control) || has_disallowed_control(&body.text) {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Некорректный идентификатор или текст письма",
        ));
    }
    let owner = access
        .user
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "Войдите в проект"))?;
    let binding = body.binding.normalized()?;
    let (sender, default_source) = match body.sender {
        Some(s) => {
            if !valid_agent_id(&s.id) {
                return Err(fail(StatusCode::BAD_REQUEST, "Некорректный отправитель"));
            }
            let kind = match s.kind.trim() {
                "" | "person" => "person".to_owned(),
                "agent" => "agent".to_owned(),
                _ => {
                    return Err(fail(
                        StatusCode::BAD_REQUEST,
                        "Некорректный тип отправителя",
                    ));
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
    deliver(
        &state,
        &recipient,
        Delivery {
            request: body.id,
            text: body.text,
            sender,
            source,
            scope,
            binding,
            delivery_kind,
            has_override: body.has_override,
            instruction: body.instruction,
            task: None,
            once: false,
        },
    )
    .await
}

struct Delivery {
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
}

/// Only plan, schedule and action letters keep an instruction; a command is never stored.
fn kept_instruction(
    instruction: Option<Value>,
    kind: DeliveryKind,
) -> Result<Option<Value>, Failure> {
    let kept = instruction.filter(|_| {
        matches!(
            kind,
            DeliveryKind::Plan | DeliveryKind::Schedule | DeliveryKind::Action
        )
    });
    if kept
        .as_ref()
        .is_some_and(|v| v.to_string().len() > MAX_INSTRUCTION_BYTES)
    {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Инструкция письма слишком велика",
        ));
    }
    Ok(kept)
}

/// What the mailbox refused to write, as the answer to the sender.
fn refused_write(code: u16) -> Failure {
    match code {
        400 => fail(
            StatusCode::BAD_REQUEST,
            "Некорректный идентификатор или текст письма",
        ),
        409 => fail_code(
            StatusCode::CONFLICT,
            "idempotency_conflict",
            "Идентификатор доставки уже использован с другим текстом",
            Value::Null,
        ),
        507 => fail(
            StatusCode::INSUFFICIENT_STORAGE,
            "Превышен предел размера почтового ящика",
        ),
        _ => fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось записать письмо в ящик",
        ),
    }
}

/// The record kept beside a new letter, waiting for its first delivery.
fn pending_meta(letter: &Delivery, instruction: Option<Value>, public: bool) -> LetterMeta {
    LetterMeta {
        request_id: letter.request.clone(),
        sender_id: letter.sender.id.clone(),
        source: letter.source.clone(),
        scope: letter.scope.clone(),
        binding: letter.binding.clone(),
        delivery_state: DeliveryState::Pending,
        delivery_kind: letter.delivery_kind,
        has_override: letter.has_override,
        instruction,
        public: Some(public),
        human_read: false,
        response_text: None,
        response_compacted: false,
        completed_at_ms: None,
        abandoned_at_ms: None,
        error: None,
        attempts: 0,
    }
}

async fn deliver(
    state: &InboxState,
    recipient: &str,
    mut letter: Delivery,
) -> Result<(StatusCode, Json<Value>), Failure> {
    state.refuse_excluded(recipient)?;
    let instruction = kept_instruction(letter.instruction.take(), letter.delivery_kind)?;
    let _guard = state.locks.lock(recipient).await?;
    let mut doc = state.load_doc(recipient).await?;
    let mut mailbox = doc.load_mailbox()?;
    let now = state.now();
    if letter.once && mailbox.has_request(&letter.request) {
        return Ok((StatusCode::OK, Json(json!({ "created": false }))));
    }
    let text = letter.text.trim();
    let public = LetterMeta::public_at_write(
        infer_delivery_kind(Some(letter.delivery_kind), &letter.source, &letter.scope),
        letter.has_override,
        &letter.source,
        &letter.scope,
        &letter.sender,
    ) && !looks_like_model_json(text)
        && !looks_like_instructions(text);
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
        let meta = pending_meta(&letter, instruction, public);
        doc.meta.insert(stored.id.clone(), meta);
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let enriched = doc.enrich_at(stored, now);
    let (mailbox_status, _, _) = doc.effective_status(now);
    if created {
        state
            .save_doc_with_retention(recipient, doc, &mailbox)
            .await?;
    }
    Ok((
        status,
        Json(json!({
            "created": created,
            "letter": enriched,
            "mailboxStatus": mailbox_status,
        })),
    ))
}

async fn claim(
    State(state): State<InboxState>,
    Path(recipient): Path<String>,
    Json(body): Json<ClaimBody>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Некорректный получатель"));
    }
    let binding = body.binding.normalized()?;
    if binding.subscription_id.is_empty() {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "unbound",
            "Агенту не назначена подписка",
            Value::Null,
        ));
    }
    let holder = sanitize_label(
        body.holder.as_deref().unwrap_or("tab"),
        MAX_HOLDER_LEN,
        "tab",
    );
    let ttl_ms = body
        .ttl_ms
        .unwrap_or(DEFAULT_LEASE_TTL_MS)
        .clamp(MIN_LEASE_TTL_MS, MAX_LEASE_TTL_MS);

    state.refuse_excluded(&recipient)?;
    let _guard = state.locks.lock(&recipient).await?;
    if state.is_paused() {
        return Err(fail_code(
            StatusCode::SERVICE_UNAVAILABLE,
            app_core::pause::REFUSED_CODE,
            app_core::pause::REFUSED_MESSAGE,
            Value::Null,
        ));
    }
    let pause_epoch = state.current_pause_epoch();
    let mut doc = state.load_doc(&recipient).await?;
    let now = state.now();
    if let Some(parked) = doc.lease.as_ref().and_then(|l| l.parked_response.clone()) {
        let (mailbox, _) = doc.settle_lease(&parked, now)?;
        state
            .save_doc_with_retention(&recipient, doc.clone(), &mailbox)
            .await?;
    }

    if doc.transition_expired_lease(now) {
        let blocked = doc.blocked.clone();
        state.save_doc(&recipient, doc).await?;
        return Err(fail_code(
            StatusCode::CONFLICT,
            "blocked",
            "Предыдущая обработка прервана. Требуется явное возобновление или снятие без повтора.",
            json!({ "blocked": blocked }),
        ));
    }
    if let Some(blocked) = &doc.blocked {
        let mut blocked_view = blocked.clone();
        blocked_view.can_resume =
            blocked_view.can_resume && doc.batch_can_resume(&blocked_view.letter_ids);
        return Err(fail_code(
            StatusCode::CONFLICT,
            "blocked",
            "Ящик заблокирован после сбоя. Требуется явное возобновление или снятие без повтора.",
            json!({ "blocked": blocked_view }),
        ));
    }
    if let Some(lease) = &doc.lease {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "busy",
            "Агент уже обрабатывает пакет в другой вкладке",
            json!({ "expiresAtMs": lease.expires_at_ms }),
        ));
    }

    let mailbox = doc.load_mailbox()?;
    let pending_letters = mailbox.pull().map_err(|_| {
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось получить очередь писем",
        )
    })?;
    if pending_letters.is_empty() {
        return Ok(Json(json!({
            "claimed": false,
            "status": "open",
            "batch": Value::Null,
        })));
    }

    let head = &pending_letters[0];
    let head_meta = doc.meta.get(&head.id).cloned();
    let head_binding = head_meta
        .as_ref()
        .map(|m| m.binding.clone())
        .unwrap_or_else(|| Binding {
            subscription_id: String::new(),
            profile_id: None,
            machine_id: None,
        });
    if head_binding != binding {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "binding_mismatch",
            "Профиль или машина агента изменились. Автоперенос запрещён.",
            json!({ "expected": head_binding, "actual": binding }),
        ));
    }
    let head_scope = head_meta
        .as_ref()
        .map(|m| m.scope.clone())
        .unwrap_or_else(|| format!("direct:{}", head.sender.id));
    let head_sender_id = head_meta
        .as_ref()
        .map(|m| m.sender_id.clone())
        .unwrap_or_else(|| head.sender.id.clone());
    let head_sender_kind = head.sender.kind.clone();

    let head_is_plain = head_meta.as_ref().is_none_or(LetterMeta::is_plain);
    let mut chosen: Vec<Letter> = Vec::new();
    for letter in pending_letters.into_iter().take(MAX_PULL_BATCH) {
        let meta = doc.meta.get(&letter.id);
        let l_binding = meta.map(|m| &m.binding);
        let l_scope = meta
            .map(|m| m.scope.as_str())
            .unwrap_or(head_scope.as_str());
        let l_sender = meta
            .map(|m| m.sender_id.as_str())
            .unwrap_or(letter.sender.id.as_str());
        let l_state = meta
            .map(|m| m.delivery_state)
            .unwrap_or(DeliveryState::Pending);
        let l_is_plain = meta.is_none_or(LetterMeta::is_plain);

        if l_state != DeliveryState::Pending {
            break;
        }
        if !chosen.is_empty() && (!head_is_plain || !l_is_plain) {
            break;
        }
        if l_binding != Some(&head_binding)
            || l_scope != head_scope
            || l_sender != head_sender_id
            || letter.sender.kind != head_sender_kind
        {
            break;
        }
        chosen.push(letter);
        if !head_is_plain {
            break;
        }
    }

    if chosen.is_empty() {
        return Ok(Json(json!({
            "claimed": false,
            "status": "open",
            "batch": Value::Null,
        })));
    }

    let claim_id = new_claim_id()?;
    let expires_at_ms = now.saturating_add(ttl_ms);
    let letter_ids: Vec<String> = chosen.iter().map(|l| l.id.clone()).collect();
    for lid in &letter_ids {
        if let Some(m) = doc.meta.get_mut(lid) {
            m.delivery_state = DeliveryState::Claimed;
            m.attempts = m.attempts.saturating_add(1);
            m.error = None;
        }
    }
    doc.lease = Some(ActiveLease {
        claim_id: claim_id.clone(),
        holder,
        letter_ids,
        binding: head_binding.clone(),
        scope: head_scope.clone(),
        claimed_at_ms: now,
        expires_at_ms,
        pause_epoch: Some(pause_epoch),
        parked_response: None,
    });
    let enriched: Vec<EnrichedLetter> = chosen
        .into_iter()
        .map(|l| {
            let held = doc.meta.get(&l.id).and_then(|m| m.instruction.clone());
            let mut e = doc.enrich_at(l, now);
            e.instruction = held;
            e
        })
        .collect();
    state.save_doc(&recipient, doc).await?;

    Ok(Json(json!({
        "claimed": true,
        "status": "busy",
        "batch": {
            "claimId": claim_id,
            "expiresAtMs": expires_at_ms,
            "binding": head_binding,
            "scope": head_scope,
            "letters": enriched,
        }
    })))
}

async fn complete(
    State(state): State<InboxState>,
    Path(recipient): Path<String>,
    Json(body): Json<CompleteBody>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Некорректный получатель"));
    }
    let binding = body.binding.normalized()?;
    let response_text = body.response_text.trim();
    if response_text.is_empty()
        || response_text.len() > MAX_RESPONSE_TEXT_BYTES
        || has_disallowed_control(response_text)
    {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Ответ агента не может быть пустым или слишком длинным",
        ));
    }

    state.refuse_excluded(&recipient)?;
    let _guard = state.locks.lock(&recipient).await?;
    let mut doc = state.load_doc(&recipient).await?;
    let now = state.now();

    if doc.blocked.is_some() {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "blocked",
            "Ящик заблокирован и не принимает подтверждение",
            Value::Null,
        ));
    }
    let Some(lease) = doc.lease.clone() else {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "no_lease",
            "Активный захват пакета отсутствует",
            Value::Null,
        ));
    };
    if lease.claim_id != body.claim_id {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "invalid_claim",
            "Захват пакета принадлежит другому обработчику",
            Value::Null,
        ));
    }
    if now >= lease.expires_at_ms {
        doc.transition_expired_lease(now);
        state.save_doc(&recipient, doc).await?;
        return Err(fail_code(
            StatusCode::CONFLICT,
            "lease_expired",
            "Срок захвата истёк до подтверждения",
            Value::Null,
        ));
    }
    if let Some(parked) = lease.parked_response.clone() {
        if state.is_paused() {
            return Err(fail_code(
                StatusCode::SERVICE_UNAVAILABLE,
                "paused",
                "Работа на паузе; ответ сохранён и будет подтверждён после возобновления",
                json!({ "parked": true }),
            ));
        }
        let (mailbox, lease) = doc.settle_lease(&parked, now)?;
        state
            .save_doc_with_retention(&recipient, doc, &mailbox)
            .await?;
        return Ok(Json(json!({
            "status": "open",
            "letterIds": lease.letter_ids,
            "responseText": parked,
            "completedAtMs": now,
        })));
    }
    if state.is_paused() || lease.pause_epoch.is_some_and(|g| state.paused_since(g)) {
        // The answer is already paid for: keep it, and confirm it after the pause. A changed profile
        // or machine keeps nothing: that answer is not confirmed.
        let parked = lease.binding == binding;
        if parked && let Some(held) = doc.lease.as_mut() {
            held.parked_response = Some(response_text.to_owned());
            held.expires_at_ms = u64::MAX;
            state.save_doc(&recipient, doc).await?;
        }
        return Err(fail_code(
            StatusCode::SERVICE_UNAVAILABLE,
            "paused",
            "Работа на паузе; письмо не подтверждено",
            json!({ "parked": parked }),
        ));
    }
    if lease.binding != binding {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "binding_mismatch",
            "Профиль или машина изменились; письмо не подтверждено",
            json!({ "expected": lease.binding, "actual": binding }),
        ));
    }

    let stored_text = response_text.to_owned();
    let (mailbox, lease) = doc.settle_lease(&stored_text, now)?;
    state
        .save_doc_with_retention(&recipient, doc, &mailbox)
        .await?;

    Ok(Json(json!({
        "status": "open",
        "letterIds": lease.letter_ids,
        "responseText": stored_text,
        "completedAtMs": now,
    })))
}

async fn fail_claim(
    State(state): State<InboxState>,
    Path(recipient): Path<String>,
    Json(body): Json<FailBody>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Некорректный получатель"));
    }
    let reason = sanitize_label(
        body.reason
            .as_deref()
            .unwrap_or("Неопределённый сбой доставки"),
        MAX_REASON_LEN,
        "Неопределённый сбой доставки",
    );

    let _guard = state.locks.lock(&recipient).await?;
    let mut doc = state.load_doc(&recipient).await?;
    let now = state.now();

    let Some(lease) = doc.lease.clone() else {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "no_lease",
            "Активный захват пакета отсутствует",
            Value::Null,
        ));
    };
    if lease.claim_id != body.claim_id {
        return Err(fail_code(
            StatusCode::CONFLICT,
            "invalid_claim",
            "Захват пакета принадлежит другому обработчику",
            Value::Null,
        ));
    }

    doc.lease = None;
    if body.ambiguous {
        let can_resume = doc.batch_can_resume(&lease.letter_ids);
        for lid in &lease.letter_ids {
            if let Some(m) = doc.meta.get_mut(lid)
                && !matches!(
                    m.delivery_state,
                    DeliveryState::Completed | DeliveryState::Abandoned
                )
            {
                m.delivery_state = DeliveryState::Blocked;
                m.error = Some(reason.clone());
            }
        }
        doc.blocked = Some(BlockedBatch {
            letter_ids: lease.letter_ids.clone(),
            reason: reason.clone(),
            blocked_at_ms: now,
            binding: lease.binding,
            scope: lease.scope,
            can_resume,
        });
        state.save_doc(&recipient, doc).await?;
        Ok(Json(json!({
            "status": "blocked",
            "letterIds": lease.letter_ids,
            "reason": reason,
            "canResume": can_resume,
        })))
    } else {
        for lid in &lease.letter_ids {
            if let Some(m) = doc.meta.get_mut(lid)
                && !matches!(
                    m.delivery_state,
                    DeliveryState::Completed | DeliveryState::Abandoned
                )
            {
                m.delivery_state = DeliveryState::Pending;
                m.error = None;
            }
        }
        state.save_doc(&recipient, doc).await?;
        Ok(Json(json!({
            "status": "open",
            "letterIds": lease.letter_ids,
            "reason": reason,
        })))
    }
}

async fn resume(
    State(state): State<InboxState>,
    Path(recipient): Path<String>,
    Json(body): Json<ResumeBody>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Некорректный получатель"));
    }
    if !body.approved {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Требуется явное подтверждение возобновления",
        ));
    }

    let _guard = state.locks.lock(&recipient).await?;
    if state.is_paused() {
        return Err(fail_code(
            StatusCode::SERVICE_UNAVAILABLE,
            app_core::pause::REFUSED_CODE,
            app_core::pause::REFUSED_MESSAGE,
            Value::Null,
        ));
    }
    let mut doc = state.load_doc(&recipient).await?;
    let now = state.now();

    let mut transitioned = false;
    if let Some(lease) = &doc.lease {
        if now < lease.expires_at_ms {
            return Err(fail_code(
                StatusCode::CONFLICT,
                "busy",
                "Пакет сейчас обрабатывается в другой вкладке",
                json!({ "expiresAtMs": lease.expires_at_ms }),
            ));
        }
        transitioned = doc.transition_expired_lease(now);
    }

    let mut resumed_ids = Vec::new();
    if let Some(blocked) = doc.blocked.clone() {
        let can_resume = blocked.can_resume && doc.batch_can_resume(&blocked.letter_ids);
        if !can_resume {
            if let Some(b) = &mut doc.blocked {
                b.can_resume = false;
            }
            if transitioned {
                state.save_doc(&recipient, doc.clone()).await?;
            }
            let mut blocked_view = blocked;
            blocked_view.can_resume = false;
            return Err(fail_code(
                StatusCode::CONFLICT,
                "cannot_resume_specialized",
                "Нельзя возобновить спецкоманду без исходных инструкций. Снимите пакет без повтора.",
                json!({ "blocked": blocked_view }),
            ));
        }
        doc.blocked = None;
        for lid in blocked.letter_ids {
            if let Some(m) = doc.meta.get_mut(&lid)
                && !matches!(
                    m.delivery_state,
                    DeliveryState::Completed | DeliveryState::Abandoned
                )
            {
                m.delivery_state = DeliveryState::Pending;
                m.error = None;
                resumed_ids.push(lid);
            }
        }
        state.save_doc(&recipient, doc).await?;
    } else if transitioned {
        state.save_doc(&recipient, doc).await?;
    }

    Ok(Json(json!({
        "status": "open",
        "resumedIds": resumed_ids,
    })))
}

async fn abandon(
    State(state): State<InboxState>,
    Path(recipient): Path<String>,
    Json(body): Json<AbandonBody>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Некорректный получатель"));
    }
    if !body.approved {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Требуется явное подтверждение отмены обработки",
        ));
    }
    let reason = sanitize_label(
        body.reason
            .as_deref()
            .unwrap_or("Снято владельцем без повтора"),
        MAX_REASON_LEN,
        "Снято владельцем без повтора",
    );

    let _guard = state.locks.lock(&recipient).await?;
    let mut doc = state.load_doc(&recipient).await?;
    let mut mailbox = doc.load_mailbox()?;
    let now = state.now();

    if let Some(lease) = &doc.lease {
        if now < lease.expires_at_ms {
            return Err(fail_code(
                StatusCode::CONFLICT,
                "busy",
                "Пакет сейчас обрабатывается в другой вкладке",
                json!({ "expiresAtMs": lease.expires_at_ms }),
            ));
        }
        doc.transition_expired_lease(now);
    }

    if let Some(expected) = body.expected_letter_id.as_deref() {
        let matches = doc
            .blocked
            .as_ref()
            .is_some_and(|b| b.letter_ids.len() == 1 && b.letter_ids[0] == expected);
        if !matches {
            return Err(fail_code(
                StatusCode::CONFLICT,
                "letter_mismatch",
                "Заблокированная заявка изменилась, снятие отклонено",
                Value::Null,
            ));
        }
    }

    let mut abandoned_ids = Vec::new();
    if let Some(blocked) = doc.blocked.take() {
        for lid in blocked.letter_ids {
            if let Some(m) = doc.meta.get(&lid)
                && !matches!(
                    m.delivery_state,
                    DeliveryState::Completed | DeliveryState::Abandoned
                )
            {
                abandoned_ids.push(lid);
            }
        }
        if !abandoned_ids.is_empty() {
            let changed = mailbox.abandon(&abandoned_ids).map_err(|_| {
                fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Не удалось снять письма с обработки в хранилище",
                )
            })?;
            if changed {
                doc.sync_mailbox(&mailbox);
            }
            for lid in &abandoned_ids {
                if let Some(m) = doc.meta.get_mut(lid) {
                    m.delivery_state = DeliveryState::Abandoned;
                    m.instruction = None;
                    m.response_text = None;
                    m.response_compacted = false;
                    m.completed_at_ms = None;
                    m.abandoned_at_ms = Some(now);
                    m.error = Some(reason.clone());
                }
            }
        }
        state.save_doc(&recipient, doc).await?;
    }

    Ok(Json(json!({
        "status": "open",
        "abandonedIds": abandoned_ids,
        "abandonedAtMs": now,
    })))
}

async fn mark_read(
    State(state): State<InboxState>,
    Path(recipient): Path<String>,
    Json(body): Json<ReadBody>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Некорректный получатель"));
    }
    let _guard = state.locks.lock(&recipient).await?;
    let mut doc = state.load_doc(&recipient).await?;
    let mut mailbox = doc.load_mailbox()?;

    match mailbox.mark_checked(body.all, &body.ids, false) {
        Ok((_, mailbox_changed)) => {
            if mailbox_changed {
                doc.sync_mailbox(&mailbox);
            }
            let mut meta_changed = false;
            if body.all {
                for m in doc.meta.values_mut() {
                    if !m.human_read {
                        m.human_read = true;
                        meta_changed = true;
                    }
                }
            } else {
                for id in &body.ids {
                    if let Some(m) = doc.meta.get_mut(id)
                        && !m.human_read
                    {
                        m.human_read = true;
                        meta_changed = true;
                    }
                }
            }
            let (unread_count, _, _, _) = doc.counts_at(0, state.now());
            if mailbox_changed || meta_changed {
                state.save_doc(&recipient, doc).await?;
            }
            Ok(Json(json!({ "unreadCount": unread_count })))
        }
        Err(400) => Err(fail(
            StatusCode::BAD_REQUEST,
            "Укажите либо all, либо список писем",
        )),
        Err(404) => Err(fail(StatusCode::NOT_FOUND, "Письмо не найдено")),
        Err(507) => Err(fail(
            StatusCode::INSUFFICIENT_STORAGE,
            "Недостаточно места для сохранения",
        )),
        Err(_) => Err(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось отметить прочтение",
        )),
    }
}

async fn page(
    State(state): State<InboxState>,
    Extension(access): Extension<Access>,
    Path(recipient): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) {
        return Err(fail(StatusCode::BAD_REQUEST, "Некорректный получатель"));
    }
    // owner_guard has authenticated this exact principal before the handler.
    let owner_id = access.user.map(|user| user.id);
    let limit = query
        .limit
        .unwrap_or(DEFAULT_PAGE_LIMIT)
        .clamp(1, MAX_PAGE_LIMIT);
    let before = query.before.as_deref().unwrap_or("");
    let scope_filter = sanitize_opt(query.scope, MAX_SCOPE_LEN);

    let _guard = state.locks.lock(&recipient).await?;
    let doc = state.load_doc(&recipient).await?;
    let mailbox = doc.load_mailbox()?;
    let now = state.now();

    match mailbox.page(before, limit) {
        Ok(mailbox_page) => {
            let (status, blocked, active_lease) = doc.effective_status(now);
            let (unread_count, pending_count, blocked_count, abandoned_count) =
                doc.counts_at(mailbox_page.total, now);
            let letters: Vec<EnrichedLetter> = mailbox_page
                .letters
                .into_iter()
                .map(|l| doc.enrich_at(l, now))
                .collect();
            let conversation = doc.public_direct_conversation(
                &mailbox,
                owner_id.as_deref(),
                scope_filter.as_deref(),
            );
            Ok(Json(json!({
                "recipientId": recipient,
                "status": status,
                "letters": letters,
                "total": mailbox_page.total,
                "unreadCount": unread_count,
                "pendingCount": pending_count,
                "blockedCount": blocked_count,
                "abandonedCount": abandoned_count,
                "more": mailbox_page.more,
                "blocked": blocked,
                "activeLease": active_lease,
                "conversation": conversation,
            })))
        }
        Err(400) => Err(fail(
            StatusCode::BAD_REQUEST,
            "Некорректный курсор или лимит",
        )),
        Err(_) => Err(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось загрузить страницу ящика",
        )),
    }
}

async fn letter_status(
    State(state): State<InboxState>,
    Path((recipient, letter_id)): Path<(String, String)>,
) -> Result<Json<Value>, Failure> {
    if !valid_agent_id(&recipient) || letter_id.is_empty() || letter_id.len() > 128 {
        return Err(fail(StatusCode::BAD_REQUEST, "Некорректный запрос"));
    }
    let _guard = state.locks.lock(&recipient).await?;
    let doc = state.load_doc(&recipient).await?;
    let now = state.now();

    let Some(meta) = doc.meta.get(&letter_id) else {
        return Err(fail(StatusCode::NOT_FOUND, "Письмо не найдено"));
    };
    let (mailbox_status, blocked, _) = doc.effective_status(now);
    let (delivery_state, error) = doc.effective_letter_state(&letter_id, meta, now);
    Ok(Json(json!({
        "id": letter_id,
        "requestId": meta.request_id,
        "source": meta.source,
        "scope": meta.scope,
        "binding": meta.binding,
        "unread": !meta.human_read,
        "agentReceipt": delivery_state == DeliveryState::Completed,
        "deliveryState": delivery_state,
        "deliveryKind": meta.effective_kind(),
        "hasOverride": meta.has_override,
        "responseText": meta.response_text,
        "responseCompacted": meta.response_compacted,
        "completedAtMs": meta.completed_at_ms,
        "abandonedAtMs": meta.abandoned_at_ms,
        "error": error,
        "attempts": meta.attempts,
        "mailboxStatus": mailbox_status,
        "blocked": blocked,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::access::Principal;
    use axum::{
        body::{Body, to_bytes},
        http::Method,
    };
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };
    use tower::ServiceExt;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let p = std::env::temp_dir()
                .join(format!("hornhoof-inbox-{tag}-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn make_access(user: Option<Principal>, external: bool) -> Access {
        Access {
            user,
            external,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    fn owner_access() -> Access {
        make_access(
            Some(Principal {
                id: "captain".into(),
                name: "Captain".into(),
                email: "captain@example.test".into(),
                owner: true,
            }),
            false,
        )
    }

    struct Harness {
        tmp: TempDir,
        app: Router,
        now: Arc<AtomicU64>,
    }

    impl Harness {
        fn new(tag: &str) -> Self {
            Self::with_options(tag, 64 * 1024 * 1024, RetentionPolicy::default())
        }

        fn with_options(tag: &str, quota_bytes: u64, retention: RetentionPolicy) -> Self {
            let tmp = TempDir::new(tag);
            let now = Arc::new(AtomicU64::new(1_000_000));
            let clock_ref = now.clone();
            let store = Store::new(tmp.0.clone(), quota_bytes);
            let state = InboxState::new(
                store,
                Arc::new(move || clock_ref.load(Ordering::SeqCst)),
                retention,
            );
            Self {
                tmp,
                app: router_with_state(state),
                now,
            }
        }

        async fn call(
            &self,
            method: Method,
            uri: &str,
            access: Option<Access>,
            body: Option<Value>,
        ) -> (StatusCode, Value) {
            let mut builder = Request::builder().method(method).uri(uri);
            let req_body = if let Some(v) = body {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(serde_json::to_vec(&v).unwrap())
            } else {
                Body::empty()
            };
            let mut req = builder.body(req_body).unwrap();
            if let Some(a) = access {
                req.extensions_mut().insert(a);
            }
            let res = self.app.clone().oneshot(req).await.unwrap();
            let status = res.status();
            let bytes = to_bytes(res.into_body(), 2 * 1024 * 1024).await.unwrap();
            let val = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (status, val)
        }
    }

    fn binding_a() -> Value {
        json!({ "subscriptionId": "sub-1", "profileId": "prof-1", "machineId": "local" })
    }

    fn harness_excluding(tag: &str, gone: Arc<std::sync::atomic::AtomicBool>) -> Harness {
        let tmp = TempDir::new(tag);
        let now = Arc::new(AtomicU64::new(1_000_000));
        let clock_ref = now.clone();
        let state = InboxState::new(
            Store::new(tmp.0.clone(), 64 * 1024 * 1024),
            Arc::new(move || clock_ref.load(Ordering::SeqCst)),
            RetentionPolicy::default(),
        )
        .with_excluded(Arc::new(move |id| {
            id == "zed" && gone.load(Ordering::SeqCst)
        }));
        Harness {
            tmp,
            app: router_with_state(state),
            now,
        }
    }

    #[tokio::test]
    async fn an_answer_received_during_a_pause_is_kept_and_confirmed_after_resume_without_a_second_call()
     {
        let paused = Arc::new(AtomicU64::new(0));
        let tmp = TempDir::new("parked");
        let now = Arc::new(AtomicU64::new(1_000_000));
        let (clock_ref, epoch_ref) = (now.clone(), paused.clone());
        let state = InboxState::with_pause(
            Store::new(tmp.0.clone(), 64 * 1024 * 1024),
            Arc::new(move || clock_ref.load(Ordering::SeqCst)),
            Arc::new(move || epoch_ref.load(Ordering::SeqCst)),
            RetentionPolicy::default(),
        );
        let h = Harness {
            tmp,
            app: router_with_state(state),
            now: now.clone(),
        };
        let letter = |id: &str| json!({ "id": id, "text": id, "source": "captain", "scope": "direct:captain", "binding": binding_a() });
        let post = |uri: &'static str, body: Value| {
            h.call(Method::POST, uri, Some(owner_access()), Some(body))
        };
        assert_eq!(
            post("/mira/send", letter("p1")).await.0,
            StatusCode::CREATED
        );
        let (_, claimed) = post("/mira/claim", json!({ "binding": binding_a() })).await;
        let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
        let complete =
            json!({ "claimId": claim_id, "responseText": "paid answer", "binding": binding_a() });

        paused.store(1, Ordering::SeqCst); // pause starts while the model is working
        let (status, body) = post("/mira/complete", complete.clone()).await;
        assert_eq!(
            (status, body["code"].as_str(), body["parked"].as_bool()),
            (StatusCode::SERVICE_UNAVAILABLE, Some("paused"), Some(true)),
            "{body}"
        );
        let (_, page) = h
            .call(Method::GET, "/mira/page", Some(owner_access()), None)
            .await;
        assert_eq!(
            page["letters"][0]["agentReceipt"],
            json!(false),
            "not confirmed during the pause: {page}"
        );

        now.store(1_000_000 + 10 * 60 * 1000, Ordering::SeqCst); // far past any lease
        paused.store(2, Ordering::SeqCst); // resumed
        let (status, body) = post("/mira/complete", complete.clone()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["responseText"], "paid answer");
        let (_, page) = h
            .call(Method::GET, "/mira/page", Some(owner_access()), None)
            .await;
        assert_eq!(page["letters"][0]["agentReceipt"], json!(true));
        assert_eq!(page["status"], "open");
        // the repeat does nothing more and nothing new is claimable
        let (_, again) = post("/mira/claim", json!({ "binding": binding_a() })).await;
        assert_eq!(again["claimed"], json!(false));
    }

    #[tokio::test]
    async fn waiting_letters_are_reported_as_queue_time_without_any_text() {
        use app_core::activity::{Source, State, snapshot};
        let h = Harness::new("queue-signal");
        let who = "queue-signal-bot";
        let state_of = |source: Source, who: &str| {
            snapshot()
                .into_iter()
                .find(|s| s.source == source && s.subject == who)
                .map(|s| s.state)
        };
        let body = |id: &str| json!({ "id": id, "text": id, "source": "captain", "scope": "direct:captain", "binding": binding_a() });
        let url = |action: &str| format!("/{who}/{action}");
        let owner = || Some(owner_access());
        h.call(Method::POST, &url("send"), owner(), Some(body("q1")))
            .await;
        assert_eq!(state_of(Source::Queue, who), Some(State::Waiting));
        // Leaving the queue (claimed) ends the wait.
        let (_, claimed) = h
            .call(
                Method::POST,
                &url("claim"),
                owner(),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(claimed["claimed"], json!(true), "{claimed}");
        assert_eq!(state_of(Source::Queue, who), Some(State::Finished));
        // A second letter waits behind the first: queue time again.
        h.call(Method::POST, &url("send"), owner(), Some(body("q2")))
            .await;
        assert_eq!(state_of(Source::Queue, who), Some(State::Waiting));
        // The text of a letter is never part of a signal.
        assert!(snapshot().iter().all(|s| !s.subject.contains("q1")));
    }

    #[test]
    fn a_letter_held_for_consent_is_an_agent_waiting_for_instructions_not_silence() {
        use app_core::activity::{Source, State, snapshot};
        let who = "held-letter-bot";
        let doc: MailboxFile = serde_json::from_value(json!({
            "meta": { "l1": {
                "requestId": "r1", "senderId": "captain", "source": "captain",
                "scope": "mission", "binding": { "subscriptionId": "sub-1" },
                "deliveryState": "blocked"
            } }
        }))
        .unwrap();
        let signals = doc.queue_signals(1_000_000);
        assert_eq!(
            signals,
            QueueSignals {
                waiting: false,
                held: true
            }
        );
        // An agent that was running long ago is now waiting, not silent.
        activity_report_working(who);
        report_queue(who, signals);
        let state = |source: Source| {
            snapshot()
                .into_iter()
                .find(|s| s.source == source && s.subject == who)
                .map(|s| s.state)
        };
        assert_eq!(state(Source::Agent), Some(State::Waiting));
        assert_eq!(state(Source::Queue), Some(State::Finished));
    }

    fn activity_report_working(who: &str) {
        app_core::activity::report(
            app_core::activity::Source::Agent,
            who,
            app_core::activity::State::Working,
        );
    }

    #[tokio::test]
    async fn a_parked_answer_is_confirmed_by_the_next_claim_after_resume() {
        let paused = Arc::new(AtomicU64::new(0));
        let tmp = TempDir::new("parked-claim");
        let epoch_ref = paused.clone();
        let state = InboxState::with_pause(
            Store::new(tmp.0.clone(), 64 * 1024 * 1024),
            Arc::new(|| 1_000_000),
            Arc::new(move || epoch_ref.load(Ordering::SeqCst)),
            RetentionPolicy::default(),
        );
        let h = Harness {
            tmp,
            app: router_with_state(state),
            now: Arc::new(AtomicU64::new(1_000_000)),
        };
        let letter = |id: &str| json!({ "id": id, "text": id, "source": "captain", "scope": "direct:captain", "binding": binding_a() });
        let post = |uri: &'static str, body: Value| {
            h.call(Method::POST, uri, Some(owner_access()), Some(body))
        };
        post("/mira/send", letter("q1")).await;
        let (_, claimed) = post("/mira/claim", json!({ "binding": binding_a() })).await;
        let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
        paused.store(1, Ordering::SeqCst);
        // a changed profile keeps nothing
        let other =
            json!({ "subscriptionId": "sub-2", "profileId": "prof-2", "machineId": "local" });
        let (_, body) = post(
            "/mira/complete",
            json!({ "claimId": claim_id, "responseText": "x", "binding": other }),
        )
        .await;
        assert_eq!(body["parked"].as_bool(), Some(false), "{body}");
        let (_, body) = post(
            "/mira/complete",
            json!({ "claimId": claim_id, "responseText": "kept", "binding": binding_a() }),
        )
        .await;
        assert_eq!(body["parked"].as_bool(), Some(true));
        paused.store(2, Ordering::SeqCst);
        post("/mira/send", letter("q2")).await;
        let (_, next) = post("/mira/claim", json!({ "binding": binding_a() })).await;
        assert_eq!(next["claimed"], json!(true), "{next}");
        let (_, letter_q1) = h
            .call(Method::GET, "/mira/page", Some(owner_access()), None)
            .await;
        let first = letter_q1["letters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["requestId"] == "q1" || l["text"] == "q1")
            .unwrap()
            .clone();
        assert_eq!(first["agentReceipt"], json!(true), "{first}");
    }

    #[tokio::test]
    async fn a_parked_answer_survives_a_restart_during_the_pause_and_is_confirmed_once_after_resume()
     {
        let dir = TempDir::new("parked-restart");
        let epoch = Arc::new(AtomicU64::new(0));
        let start = |epoch: Arc<AtomicU64>| {
            router_with_state(InboxState::with_pause(
                Store::new(dir.0.clone(), 64 * 1024 * 1024),
                Arc::new(|| 1_000_000),
                Arc::new(move || epoch.load(Ordering::SeqCst)),
                RetentionPolicy::default(),
            ))
        };
        let h = Harness {
            tmp: TempDir::new("parked-restart-unused"),
            app: start(epoch.clone()),
            now: Arc::new(AtomicU64::new(1_000_000)),
        };
        let post = |app: &Router, uri: &'static str, body: Value| {
            let h = Harness {
                tmp: TempDir::new("unused"),
                app: app.clone(),
                now: h.now.clone(),
            };
            async move {
                h.call(Method::POST, uri, Some(owner_access()), Some(body))
                    .await
            }
        };
        let letter = json!({ "id": "q1", "text": "q1", "source": "captain", "scope": "direct:captain", "binding": binding_a() });
        post(&h.app, "/mira/send", letter).await;
        let (_, claimed) = post(&h.app, "/mira/claim", json!({ "binding": binding_a() })).await;
        let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
        epoch.store(1, Ordering::SeqCst); // paused
        let complete =
            json!({ "claimId": claim_id, "responseText": "kept answer", "binding": binding_a() });
        let (status, body) = post(&h.app, "/mira/complete", complete.clone()).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["parked"].as_bool(), Some(true));

        // The server restarts while still paused: a fresh state over the same data directory.
        let restarted = start(epoch.clone());
        let (status, body) =
            post(&restarted, "/mira/claim", json!({ "binding": binding_a() })).await;
        assert_eq!(
            status,
            StatusCode::SERVICE_UNAVAILABLE,
            "paused after the restart: {body}"
        );

        epoch.store(2, Ordering::SeqCst); // resumed
        let (_, claim) = post(&restarted, "/mira/claim", json!({ "binding": binding_a() })).await;
        assert_eq!(
            claim["claimed"],
            json!(false),
            "the parked answer is confirmed, nothing is re-asked: {claim}"
        );
        let probe = Harness {
            tmp: TempDir::new("unused-2"),
            app: restarted.clone(),
            now: h.now.clone(),
        };
        let (_, page) = probe
            .call(Method::GET, "/mira/page", Some(owner_access()), None)
            .await;
        let first = &page["letters"][0];
        assert_eq!(first["agentReceipt"], json!(true), "{first}");
        assert_eq!(first["responseText"], "kept answer", "{first}");
        assert_eq!(
            first["attempts"],
            json!(1),
            "one attempt, no second call: {first}"
        );
    }

    #[tokio::test]
    async fn plan_schedule_action_instructions_are_stored_with_the_letter_and_survive_a_restart_a_command_does_not()
     {
        let tmp = TempDir::new("instruction");
        let make = |dir: &std::path::Path| {
            router_with_state(InboxState::new(
                Store::new(dir.to_path_buf(), 64 * 1024 * 1024),
                Arc::new(|| 1_000_000),
                RetentionPolicy::default(),
            ))
        };
        let h = Harness {
            tmp,
            app: make(&TempDir::new("instruction-unused").0),
            now: Arc::new(AtomicU64::new(1_000_000)),
        };
        let h = Harness {
            app: make(&h.tmp.0),
            ..h
        };
        let send = |id: &str, kind: &str, instruction: Value| {
            json!({ "id": id, "text": "same text", "source": "captain", "scope": format!("direct:{id}"),
                "deliveryKind": kind, "hasOverride": true, "instruction": instruction, "binding": binding_a() })
        };
        let secret = json!({ "kind": "plan", "instructions": "use token sk-test-1234" });
        for (id, kind) in [("i-plan", "plan"), ("i-cmd", "command")] {
            let (status, _) = h
                .call(
                    Method::POST,
                    "/mira/send",
                    Some(owner_access()),
                    Some(send(id, kind, secret.clone())),
                )
                .await;
            assert_eq!(status, StatusCode::CREATED);
        }
        let big = json!({ "instructions": "x".repeat(MAX_INSTRUCTION_BYTES + 1) });
        let (status, _) = h
            .call(
                Method::POST,
                "/mira/send",
                Some(owner_access()),
                Some(send("i-big", "action", big)),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "too large");

        // the server restarts: a new state over the same store
        let h = Harness {
            app: make(&h.tmp.0),
            ..h
        };
        let (_, page) = h
            .call(Method::GET, "/mira/page", Some(owner_access()), None)
            .await;
        assert!(
            !page.to_string().contains("sk-test-1234"),
            "a page never carries instructions"
        );
        let (_, claimed) = h
            .call(
                Method::POST,
                "/mira/claim",
                Some(owner_access()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        let letters = &claimed["batch"]["letters"];
        assert_eq!(
            letters.as_array().unwrap().len(),
            1,
            "a plan is never batched with the command"
        );
        assert_eq!(letters[0]["requestId"], "i-plan");
        assert_eq!(
            letters[0]["instruction"], secret,
            "the plan instruction came back after the restart"
        );
        let claim_id = claimed["batch"]["claimId"].as_str().unwrap();
        let (status, _) = h
            .call(
                Method::POST,
                "/mira/complete",
                Some(owner_access()),
                Some(json!({ "claimId": claim_id, "responseText": "ok", "binding": binding_a() })),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        let (_, next) = h
            .call(
                Method::POST,
                "/mira/claim",
                Some(owner_access()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(next["batch"]["letters"][0]["requestId"], "i-cmd");
        assert!(
            next["batch"]["letters"][0].get("instruction").is_none(),
            "a command keeps none, it needs the owner again"
        );
        let stored = std::fs::read_to_string(h.tmp.0.join("inbox").join("mira.json"))
            .expect("the mailbox file");
        assert!(stored.contains("i-cmd"));
        assert!(
            !stored.contains("sk-test-1234"),
            "dropped from storage once completed or never kept"
        );
    }

    #[tokio::test]
    async fn publicity_is_a_stored_field_and_an_old_mailbox_without_it_falls_back_to_the_text() {
        let tmp = TempDir::new("public-field");
        let h = Harness {
            app: router_with_state(InboxState::new(
                Store::new(tmp.0.clone(), 64 * 1024 * 1024),
                Arc::new(|| 1_000_000),
                RetentionPolicy::default(),
            )),
            tmp,
            now: Arc::new(AtomicU64::new(1_000_000)),
        };
        let say = |id: &str, text: &str| json!({ "id": id, "text": text, "source": "captain", "scope": "direct:captain", "binding": binding_a() });
        for (id, text, reply) in [
            ("n1", "Speed?", "12 knots"),
            ("n2", "Brief please", "{\"title\":\"x\",\"tasks\":[]}"),
        ] {
            h.call(
                Method::POST,
                "/mira/send",
                Some(owner_access()),
                Some(say(id, text)),
            )
            .await;
            let (_, c) = h
                .call(
                    Method::POST,
                    "/mira/claim",
                    Some(owner_access()),
                    Some(json!({ "binding": binding_a() })),
                )
                .await;
            let claim_id = c["batch"]["claimId"].as_str().unwrap();
            h.call(
                Method::POST,
                "/mira/complete",
                Some(owner_access()),
                Some(json!({ "claimId": claim_id, "responseText": reply, "binding": binding_a() })),
            )
            .await;
        }
        let file = h.tmp.0.join("inbox").join("mira.json");
        let mut doc: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        fn flags(v: &Value, out: &mut Vec<bool>) {
            match v {
                Value::Object(m) => {
                    for (k, x) in m {
                        match (k.as_str(), x.as_bool()) {
                            ("public", Some(b)) => out.push(b),
                            _ => flags(x, out),
                        }
                    }
                }
                Value::Array(a) => a.iter().for_each(|x| flags(x, out)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        flags(&doc, &mut found);
        found.sort();
        assert_eq!(
            found,
            [false, true],
            "the plain talk is public, the JSON suggestion is not: {doc}"
        );
        let (_, page) = h
            .call(Method::GET, "/mira/page", Some(owner_access()), None)
            .await;
        assert_eq!(
            page["conversation"].as_array().unwrap().len(),
            2,
            "only n1: {page}"
        );

        // an old mailbox: the same letters without the field are judged by their text
        fn strip(v: &mut Value) {
            match v {
                Value::Object(m) => {
                    m.remove("public");
                    m.values_mut().for_each(strip);
                }
                Value::Array(a) => a.iter_mut().for_each(strip),
                _ => {}
            }
        }
        strip(&mut doc);
        std::fs::write(&file, serde_json::to_string(&doc).unwrap()).unwrap();
        let (_, page) = h
            .call(Method::GET, "/mira/page", Some(owner_access()), None)
            .await;
        let said: Vec<&str> = page["conversation"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["text"].as_str())
            .collect();
        assert_eq!(said, ["Speed?", "12 knots"], "{page}");
    }

    #[tokio::test]
    async fn an_excluded_recipient_takes_no_new_letters_gives_none_and_keeps_its_history() {
        let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let h = harness_excluding("excluded", gone.clone());
        let letter = |id: &str| json!({ "id": id, "text": id, "source": "captain", "scope": "direct:captain", "binding": binding_a() });
        let post = |uri: &'static str, body: Value| {
            h.call(Method::POST, uri, Some(owner_access()), Some(body))
        };
        assert_eq!(post("/zed/send", letter("l1")).await.0, StatusCode::CREATED);
        assert_eq!(post("/zed/send", letter("l2")).await.0, StatusCode::CREATED);
        let (_, claimed) = post("/zed/claim", json!({ "binding": binding_a() })).await;
        let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();

        gone.store(true, Ordering::SeqCst);
        let (status, body) = post("/zed/send", letter("l3")).await;
        assert_eq!(
            (status, body["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("excluded")),
            "{body}"
        );
        let (status, body) = post(
            "/zed/complete",
            json!({ "claimId": claim_id, "responseText": "done", "binding": binding_a() }),
        )
        .await;
        assert_eq!(
            (status, body["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("excluded")),
            "{body}"
        );
        let (status, _) = post("/zed/claim", json!({ "binding": binding_a() })).await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let (status, page) = h
            .call(Method::GET, "/zed/page", Some(owner_access()), None)
            .await;
        assert_eq!(status, StatusCode::OK, "history stays readable");
        let ids: Vec<&str> = page["letters"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|l| l["requestId"].as_str().or(l["id"].as_str()))
            .collect();
        assert_eq!(ids.len(), 2, "{page}");
        assert!(
            page["letters"]
                .as_array()
                .unwrap()
                .iter()
                .all(|l| l["agentReceipt"] != json!(true)),
            "nothing was confirmed"
        );
        // someone else is not affected
        assert_eq!(post("/amy/send", letter("l1")).await.0, StatusCode::CREATED);
    }

    #[tokio::test]
    async fn a_handoff_letter_sent_during_a_pause_is_stored_once_and_not_repeated_after_the_resume()
    {
        let tmp = TempDir::new("handoff-pause");
        let epoch = Arc::new(AtomicU64::new(1)); // odd: paused
        let state = InboxState::with_pause(
            Store::new(tmp.0.clone(), 64 * 1024 * 1024),
            Arc::new(|| 1_000_000),
            {
                let epoch = epoch.clone();
                Arc::new(move || epoch.load(Ordering::SeqCst))
            },
            RetentionPolicy::default(),
        );
        let letter = || SystemLetter {
            recipient: "mira".into(),
            request: "handoff:qa-x:t1".into(),
            text: "Task t1 is yours".into(),
            sender_id: "handoff".into(),
            sender_name: "Task handoff".into(),
            subscription: String::new(),
            profile: None,
            machine: None,
            task: Some(json!({"id": "t1", "title": "Report"})),
        };
        // A letter is only stored; work starts on claim, which the pause refuses. So the send is not
        // answered 503 and the handoff is acknowledged at once.
        assert_eq!(deliver_system_in(&state, letter()).await, Ok(true));
        epoch.store(2, Ordering::SeqCst); // resumed
        assert_eq!(deliver_system_in(&state, letter()).await, Ok(false));
        let doc = state.load_doc("mira").await.unwrap();
        assert_eq!(doc.load_mailbox().unwrap().chronological_letters().len(), 1);
    }

    #[tokio::test]
    async fn system_letter_is_idempotent_and_waits_for_an_offline_recipient() {
        let tmp = TempDir::new("handoff");
        let state = InboxState::new(
            Store::new(tmp.0.clone(), 64 * 1024 * 1024),
            Arc::new(|| 1_000_000),
            RetentionPolicy::default(),
        );
        let letter = || SystemLetter {
            recipient: "mira".into(),
            request: "handoff:qa-x:t1".into(),
            text: "Task t1 is yours".into(),
            sender_id: "handoff".into(),
            sender_name: "Task handoff".into(),
            subscription: String::new(),
            profile: None,
            machine: None,
            task: Some(json!({"id": "t1", "title": "Report"})),
        };
        assert_eq!(
            deliver_system_in(&state, letter()).await,
            Ok(true),
            "first delivery creates the letter"
        );
        assert_eq!(
            deliver_system_in(&state, letter()).await,
            Ok(false),
            "a repeat or restart is a no-op"
        );
        let doc = state.load_doc("mira").await.unwrap();
        let letters = doc.load_mailbox().unwrap().chronological_letters();
        assert_eq!(letters.len(), 1);
        assert_eq!(
            (
                letters[0].sender.kind.as_str(),
                letters[0].sender.id.as_str()
            ),
            ("system", "handoff")
        );
        assert_eq!(
            letters[0].task,
            Some(json!({"id": "t1", "title": "Report"}))
        );
        let meta = doc.meta.get(&letters[0].id).unwrap();
        assert_eq!(
            meta.delivery_state,
            DeliveryState::Pending,
            "waits for the recipient, nobody has to be online"
        );
        assert!(
            state
                .load_doc("qa-z")
                .await
                .unwrap()
                .load_mailbox()
                .unwrap()
                .chronological_letters()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn system_letter_is_delivered_once_per_request_whatever_the_text_or_sender() {
        let tmp = TempDir::new("handoff-once");
        let state = InboxState::new(
            Store::new(tmp.0.clone(), 64 * 1024 * 1024),
            Arc::new(|| 1_000_000),
            RetentionPolicy::default(),
        );
        let letter = |text: &str| SystemLetter {
            recipient: "lea".into(),
            request: "handoff:qa-ada:qa-t1".into(),
            text: text.into(),
            sender_id: "handoff".into(),
            sender_name: "Task handoff".into(),
            subscription: String::new(),
            profile: None,
            machine: None,
            task: None,
        };
        let count = |state: &InboxState| {
            let state = state.clone();
            async move {
                state
                    .load_doc("lea")
                    .await
                    .unwrap()
                    .load_mailbox()
                    .unwrap()
                    .chronological_letters()
                    .len()
            }
        };
        assert_eq!(
            deliver_system_in(&state, letter("Remaining assignees: Dee")).await,
            Ok(true)
        );
        // A restart after the remaining assignee was renamed or the project language changed.
        assert_eq!(
            deliver_system_in(&state, letter("Remaining assignees: Dee 2")).await,
            Ok(false)
        );
        assert_eq!(
            deliver_system_in(&state, letter("Остались исполнители: Ди")).await,
            Ok(false)
        );
        assert_eq!(
            count(&state).await,
            1,
            "no second letter and no 409 to retry"
        );

        // The same request already in the mailbox from another sender (an older build): still delivered.
        let old = Delivery {
            request: "handoff:qa-bo:qa-t2".into(),
            text: "old text".into(),
            sender: Party {
                kind: "agent".into(),
                id: "qa-bo".into(),
                name: "Bo".into(),
                role: None,
                department: None,
            },
            source: "colleague".into(),
            scope: "direct:qa-bo".into(),
            binding: Binding {
                subscription_id: String::new(),
                profile_id: None,
                machine_id: None,
            },
            delivery_kind: DeliveryKind::Plain,
            has_override: false,
            instruction: None,
            task: None,
            once: false,
        };
        let _ = deliver(&state, "lea", old).await.unwrap();
        assert_eq!(count(&state).await, 2);
        let again = SystemLetter {
            request: "handoff:qa-bo:qa-t2".into(),
            ..letter("new text")
        };
        assert_eq!(deliver_system_in(&state, again).await, Ok(false));
        assert_eq!(count(&state).await, 2);
    }

    #[tokio::test]
    async fn enforces_local_signed_in_owner_only() {
        let h = Harness::new("access");
        assert_eq!(
            h.call(Method::GET, "/", None, None).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            h.call(Method::GET, "/", Some(make_access(None, false)), None)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
        let guest = Principal {
            id: "crew".into(),
            name: "Crew".into(),
            email: "crew@example.test".into(),
            owner: false,
        };
        assert_eq!(
            h.call(
                Method::GET,
                "/",
                Some(make_access(Some(guest), false)),
                None
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            h.call(
                Method::GET,
                "/",
                Some(make_access(owner_access().user, true)),
                None
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        let (status, val) = h.call(Method::GET, "/", Some(owner_access()), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(val["ready"], true);
    }

    #[tokio::test]
    async fn the_same_opening_in_another_language_is_the_same_letter_and_other_kinds_still_conflict()
     {
        let h = Harness::new("opening-lang");
        let a = owner_access();
        let send = |id: &'static str, text: &'static str, kind: &'static str| {
            let h = &h;
            let a = a.clone();
            async move {
                h.call(
                    Method::POST,
                    "/nav/send",
                    Some(a),
                    Some(json!({
                        "id": id, "text": text, "deliveryKind": kind, "hasOverride": true,
                        "source": "captain", "scope": "direct:captain", "binding": binding_a(),
                    })),
                )
                .await
            }
        };
        let (s1, first) = send("opening_1", "Hello", "opening").await;
        assert_eq!(s1, StatusCode::CREATED);
        // The interface language changed: same id, other text. Nothing new, nothing rewritten.
        let (s2, again) = send("opening_1", "Привет", "opening").await;
        assert_eq!(s2, StatusCode::OK);
        assert_eq!(again["created"], false);
        assert_eq!(again["letter"]["id"], first["letter"]["id"]);
        assert_eq!(again["letter"]["text"], "Hello");
        let (_, page) = h
            .call(Method::GET, "/nav/page?limit=10", Some(a.clone()), None)
            .await;
        assert_eq!(page["total"], 1);
        // Other kinds keep the strict check.
        let (c1, _) = send("dialogue_1", "One", "dialogue").await;
        assert_eq!(c1, StatusCode::CREATED);
        let (c2, conflict) = send("dialogue_1", "Two", "dialogue").await;
        assert_eq!(c2, StatusCode::CONFLICT);
        assert_eq!(conflict["code"], "idempotency_conflict");
        let (m1, _) = send("command_1", "Run", "command").await;
        assert_eq!(m1, StatusCode::CREATED);
        let (m2, conflict) = send("command_1", "Run again", "command").await;
        assert_eq!(m2, StatusCode::CONFLICT);
        assert_eq!(conflict["code"], "idempotency_conflict");
        // An opening that names the id of a letter of another kind does not take it over.
        let (o, conflict) = send("command_1", "Hello", "opening").await;
        assert_eq!(o, StatusCode::CONFLICT);
        assert_eq!(conflict["code"], "idempotency_conflict");
        let (_, page) = h
            .call(Method::GET, "/nav/page?limit=10", Some(a), None)
            .await;
        assert_eq!(page["total"], 3);
    }

    #[tokio::test]
    async fn idempotent_send_fifo_aggregation_and_conversation_isolation() {
        let h = Harness::new("fifo");
        let a = owner_access();

        let (s1, l1) = h
            .call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "r1",
                    "text": "Check chart",
                    "source": "captain",
                    "scope": "chat:1",
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(s1, StatusCode::CREATED);
        assert_eq!(l1["created"], true);

        let (s1_dup, l1_dup) = h
            .call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "r1",
                    "text": "Check chart",
                    "source": "captain",
                    "scope": "chat:1",
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(s1_dup, StatusCode::OK);
        assert_eq!(l1_dup["created"], false);
        assert_eq!(l1_dup["letter"]["id"], l1["letter"]["id"]);

        let (s1_conf, _) = h
            .call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "r1",
                    "text": "Different text",
                    "source": "captain",
                    "scope": "chat:1",
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(s1_conf, StatusCode::CONFLICT);

        assert_eq!(
            h.call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "r2",
                    "text": "Also check wind",
                    "source": "captain",
                    "scope": "chat:1",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::CREATED
        );

        assert_eq!(
            h.call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "r3",
                    "text": "Other thread",
                    "source": "meeting",
                    "scope": "chat:2",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::CREATED
        );

        let (cs, claimed) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a(), "holder": "tab-1" })),
            )
            .await;
        assert_eq!(cs, StatusCode::OK);
        assert_eq!(claimed["claimed"], true);
        let letters = claimed["batch"]["letters"].as_array().unwrap();
        assert_eq!(letters.len(), 2);
        assert_eq!(letters[0]["requestId"], "r1");
        assert_eq!(letters[1]["requestId"], "r2");

        let (cs2, busy) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a(), "holder": "tab-2" })),
            )
            .await;
        assert_eq!(cs2, StatusCode::CONFLICT);
        assert_eq!(busy["code"], "busy");

        let claim_id = claimed["batch"]["claimId"].as_str().unwrap();
        let (comp_s, _) = h
            .call(
                Method::POST,
                "/nav/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": claim_id,
                    "responseText": "Chart and wind checked.",
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(comp_s, StatusCode::OK);

        let (replay_s, replay) = h
            .call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "r1",
                    "text": "Check chart",
                    "source": "captain",
                    "scope": "chat:1",
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(replay_s, StatusCode::OK);
        assert_eq!(replay["letter"]["deliveryState"], "completed");
        assert_eq!(replay["letter"]["responseText"], "Chart and wind checked.");

        let (cs3, claimed3) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a(), "holder": "tab-1" })),
            )
            .await;
        assert_eq!(cs3, StatusCode::OK);
        let letters3 = claimed3["batch"]["letters"].as_array().unwrap();
        assert_eq!(letters3.len(), 1);
        assert_eq!(letters3[0]["requestId"], "r3");
    }

    #[tokio::test]
    async fn human_read_and_agent_receipt_are_separate() {
        let h = Harness::new("read-vs-receipt");
        let a = owner_access();

        let (_, sent) = h
            .call(
                Method::POST,
                "/ops/send",
                Some(a.clone()),
                Some(json!({
                    "id": "m1",
                    "text": "Inspect hull",
                    "binding": binding_a(),
                })),
            )
            .await;
        let lid = sent["letter"]["id"].as_str().unwrap().to_owned();

        let (rs, rval) = h
            .call(
                Method::POST,
                "/ops/read",
                Some(a.clone()),
                Some(json!({ "ids": [&lid] })),
            )
            .await;
        assert_eq!(rs, StatusCode::OK);
        assert_eq!(rval["unreadCount"], 0);

        let (cs, claimed) = h
            .call(
                Method::POST,
                "/ops/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(cs, StatusCode::OK);
        assert_eq!(claimed["claimed"], true);
        assert_eq!(claimed["batch"]["letters"][0]["id"], lid);
        assert_eq!(claimed["batch"]["letters"][0]["unread"], false);
        assert_eq!(claimed["batch"]["letters"][0]["agentReceipt"], false);

        let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
        assert_eq!(
            h.call(
                Method::POST,
                "/ops/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": claim_id,
                    "responseText": "Hull intact",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::OK
        );

        let (_, sent2) = h
            .call(
                Method::POST,
                "/ops/send",
                Some(a.clone()),
                Some(json!({
                    "id": "m2",
                    "text": "Check radar",
                    "binding": binding_a(),
                })),
            )
            .await;
        let lid2 = sent2["letter"]["id"].as_str().unwrap().to_owned();
        let (_, c2) = h
            .call(
                Method::POST,
                "/ops/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(
            h.call(
                Method::POST,
                "/ops/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": c2["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "Radar clear",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::OK
        );

        let (_, p) = h
            .call(Method::GET, "/ops/page?limit=10", Some(a.clone()), None)
            .await;
        assert_eq!(p["unreadCount"], 1);
        assert_eq!(p["pendingCount"], 0);
        let newest = &p["letters"][0];
        assert_eq!(newest["id"], lid2);
        assert_eq!(newest["unread"], true);
        assert_eq!(newest["agentReceipt"], true);
    }

    #[tokio::test]
    async fn ambiguous_failure_cancellation_and_lease_expiry_states() {
        let h = Harness::new("blocked");
        let a = owner_access();

        h.call(
            Method::POST,
            "/eng/send",
            Some(a.clone()),
            Some(json!({ "id": "e1", "text": "Start reactor", "binding": binding_a() })),
        )
        .await;

        let (_, c0) = h
            .call(
                Method::POST,
                "/eng/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        let cid0 = c0["batch"]["claimId"].as_str().unwrap();

        // Non-ambiguous fail (e.g. cancelled before start) returns to open/pending without blocking
        let (fs0, fval0) = h
            .call(
                Method::POST,
                "/eng/fail",
                Some(a.clone()),
                Some(json!({ "claimId": cid0, "reason": "Cancelled", "ambiguous": false })),
            )
            .await;
        assert_eq!(fs0, StatusCode::OK);
        assert_eq!(fval0["status"], "open");

        let (_, c1) = h
            .call(
                Method::POST,
                "/eng/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        let cid1 = c1["batch"]["claimId"].as_str().unwrap();

        let (fs, fval) = h
            .call(
                Method::POST,
                "/eng/fail",
                Some(a.clone()),
                Some(json!({ "claimId": cid1, "reason": "Provider timeout", "ambiguous": true })),
            )
            .await;
        assert_eq!(fs, StatusCode::OK);
        assert_eq!(fval["status"], "blocked");

        let (cs_blocked, blocked_val) = h
            .call(
                Method::POST,
                "/eng/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(cs_blocked, StatusCode::CONFLICT);
        assert_eq!(blocked_val["code"], "blocked");

        assert_eq!(
            h.call(
                Method::POST,
                "/eng/resume",
                Some(a.clone()),
                Some(json!({ "approved": false })),
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        let (res_s, res_v) = h
            .call(
                Method::POST,
                "/eng/resume",
                Some(a.clone()),
                Some(json!({ "approved": true })),
            )
            .await;
        assert_eq!(res_s, StatusCode::OK);
        assert_eq!(res_v["status"], "open");
        assert_eq!(res_v["resumedIds"].as_array().unwrap().len(), 1);

        let (_, c2) = h
            .call(
                Method::POST,
                "/eng/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a(), "ttlMs": 5000 })),
            )
            .await;
        assert_eq!(c2["claimed"], true);
        h.now.fetch_add(10_000, Ordering::SeqCst);

        let (cs_exp, exp_val) = h
            .call(
                Method::POST,
                "/eng/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(cs_exp, StatusCode::CONFLICT);
        assert_eq!(exp_val["code"], "blocked");
    }

    #[tokio::test]
    async fn profile_or_machine_shift_refuses_claim_and_complete() {
        let h = Harness::new("binding");
        let a = owner_access();
        let binding_b =
            json!({ "subscriptionId": "sub-2", "profileId": "prof-2", "machineId": "remote-1" });

        h.call(
            Method::POST,
            "/helm/send",
            Some(a.clone()),
            Some(json!({ "id": "h1", "text": "Hold course", "binding": binding_a() })),
        )
        .await;

        let (cs, val) = h
            .call(
                Method::POST,
                "/helm/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_b })),
            )
            .await;
        assert_eq!(cs, StatusCode::CONFLICT);
        assert_eq!(val["code"], "binding_mismatch");

        let (_, c1) = h
            .call(
                Method::POST,
                "/helm/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        let (comp_s, comp_val) = h
            .call(
                Method::POST,
                "/helm/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "Aye",
                    "binding": binding_b,
                })),
            )
            .await;
        assert_eq!(comp_s, StatusCode::CONFLICT);
        assert_eq!(comp_val["code"], "binding_mismatch");
    }

    #[tokio::test]
    async fn pull_caps_at_sixteen_pages_and_survives_restart() {
        let tmp = TempDir::new("cap16");
        let now = Arc::new(AtomicU64::new(2_000_000));
        let make_app = |tmp_path: PathBuf, clock: Arc<AtomicU64>| {
            let store = Store::new(tmp_path, 64 * 1024 * 1024);
            let state = InboxState::new(
                store,
                Arc::new(move || clock.load(Ordering::SeqCst)),
                RetentionPolicy::default(),
            );
            router_with_state(state)
        };
        let app1 = make_app(tmp.0.clone(), now.clone());
        let a = owner_access();

        for i in 0..20 {
            let mut req = Request::builder()
                .method(Method::POST)
                .uri("/comms/send")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "id": format!("batch-{i:02}"),
                        "text": format!("Note {i}"),
                        "scope": "chat:main",
                        "binding": binding_a(),
                    }))
                    .unwrap(),
                ))
                .unwrap();
            req.extensions_mut().insert(a.clone());
            let res = app1.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::CREATED);
        }

        // Re-instantiate router against the same on-disk Store (simulates restart)
        let app2 = make_app(tmp.0.clone(), now.clone());

        let mut p_req = Request::get("/comms/page?limit=5")
            .body(Body::empty())
            .unwrap();
        p_req.extensions_mut().insert(a.clone());
        let p_res = app2.clone().oneshot(p_req).await.unwrap();
        assert_eq!(p_res.status(), StatusCode::OK);
        let p_val: Value =
            serde_json::from_slice(&to_bytes(p_res.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(p_val["total"], 20);
        assert_eq!(p_val["letters"].as_array().unwrap().len(), 5);
        assert_eq!(p_val["more"], true);

        let claim_req = || {
            let mut r = Request::builder()
                .method(Method::POST)
                .uri("/comms/claim")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "binding": binding_a() })).unwrap(),
                ))
                .unwrap();
            r.extensions_mut().insert(a.clone());
            r
        };
        let (r1, r2) = tokio::join!(
            app2.clone().oneshot(claim_req()),
            app2.clone().oneshot(claim_req()),
        );
        let r1 = r1.unwrap();
        let r2 = r2.unwrap();
        let (ok_res, conflict_res) = if r1.status() == StatusCode::OK {
            (r1, r2)
        } else {
            (r2, r1)
        };
        assert_eq!(ok_res.status(), StatusCode::OK);
        assert_eq!(conflict_res.status(), StatusCode::CONFLICT);
        let c1: Value =
            serde_json::from_slice(&to_bytes(ok_res.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(c1["batch"]["letters"].as_array().unwrap().len(), 16);

        let mut comp = Request::builder()
            .method(Method::POST)
            .uri("/comms/complete")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "Processed 16",
                    "binding": binding_a(),
                }))
                .unwrap(),
            ))
            .unwrap();
        comp.extensions_mut().insert(a.clone());
        assert_eq!(
            app2.clone().oneshot(comp).await.unwrap().status(),
            StatusCode::OK
        );

        let r3 = app2.clone().oneshot(claim_req()).await.unwrap();
        assert_eq!(r3.status(), StatusCode::OK);
        let c2: Value =
            serde_json::from_slice(&to_bytes(r3.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        assert_eq!(c2["batch"]["letters"].as_array().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn native_v2_parity_bad_input_corrupt_state_and_sender_validation() {
        let h = Harness::new("v2-parity");
        let a = owner_access();

        // Invalid recipient & invalid sender id rejected
        assert_eq!(
            h.call(
                Method::POST,
                "/bad.agent/send",
                Some(a.clone()),
                Some(json!({ "id": "r1", "text": "hi", "binding": binding_a() })),
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            h.call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "r1",
                    "text": "hi",
                    "sender": { "kind": "agent", "id": "../escape", "name": "Bad" },
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        // Invalid sender kind rejected
        assert_eq!(
            h.call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "r1",
                    "text": "hi",
                    "sender": { "kind": "system", "id": "sys", "name": "Sys" },
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        // Empty text and unknown cursor rejected with 400
        assert_eq!(
            h.call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({ "id": "r1", "text": "   ", "binding": binding_a() })),
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            h.call(
                Method::GET,
                "/nav/page?before=missing&limit=5",
                Some(a.clone()),
                None
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        // Non-string department object is stripped (public text only)
        let (ok_s, sent) = h
            .call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "pub-1",
                    "text": "Public note",
                    "sender": {
                        "kind": "agent",
                        "id": "crew-1",
                        "name": "Crew One",
                        "department": { "secretPrompt": "do not store" },
                    },
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(ok_s, StatusCode::CREATED);
        assert!(sent["letter"]["sender"]["department"].is_null());

        // Corrupt mailbox entries on disk return 500
        let store = Store::new(h.tmp.0.clone(), 64 * 1024 * 1024);
        let corrupt = MailboxFile {
            entries: json!({ "not": "an array" }),
            ..MailboxFile::default()
        };
        store
            .for_slice(SLICE_ID)
            .unwrap()
            .write_json("inbox/corrupt.json", &corrupt)
            .unwrap();
        assert_eq!(
            h.call(Method::GET, "/corrupt/page?limit=5", Some(a.clone()), None)
                .await
                .0,
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[tokio::test]
    async fn retention_compacts_only_old_completed_responses_and_preserves_pending_and_idempotency()
    {
        let h = Harness::with_options(
            "retention",
            64 * 1024 * 1024,
            RetentionPolicy {
                max_cached_responses: 2,
                max_cached_response_bytes: 64 * 1024,
            },
        );
        let a = owner_access();

        let mut completed_ids = Vec::new();
        for i in 1..=4 {
            h.now.fetch_add(1_000, Ordering::SeqCst);
            let (_, sent) = h
                .call(
                    Method::POST,
                    "/nav/send",
                    Some(a.clone()),
                    Some(json!({
                        "id": format!("done-{i}"),
                        "text": format!("Task {i}"),
                        "scope": format!("s:{i}"),
                        "binding": binding_a(),
                    })),
                )
                .await;
            let lid = sent["letter"]["id"].as_str().unwrap().to_owned();
            let (_, claimed) = h
                .call(
                    Method::POST,
                    "/nav/claim",
                    Some(a.clone()),
                    Some(json!({ "binding": binding_a() })),
                )
                .await;
            assert_eq!(
                h.call(
                    Method::POST,
                    "/nav/complete",
                    Some(a.clone()),
                    Some(json!({
                        "claimId": claimed["batch"]["claimId"].as_str().unwrap(),
                        "responseText": format!("Reply {i}"),
                        "binding": binding_a(),
                    })),
                )
                .await
                .0,
                StatusCode::OK
            );
            completed_ids.push(lid);
        }

        // Also create one blocked letter (uncertain receipt) and one pending letter
        let (_, sent_blk) = h
            .call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "blk-1",
                    "text": "Uncertain task",
                    "scope": "s:blk",
                    "binding": binding_a(),
                })),
            )
            .await;
        let blk_id = sent_blk["letter"]["id"].as_str().unwrap().to_owned();
        let (_, claimed_blk) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        h.call(
            Method::POST,
            "/nav/fail",
            Some(a.clone()),
            Some(json!({
                "claimId": claimed_blk["batch"]["claimId"].as_str().unwrap(),
                "reason": "Timeout",
                "ambiguous": true,
            })),
        )
        .await;

        let (_, sent_pend) = h
            .call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "pend-1",
                    "text": "Waiting task",
                    "scope": "s:pend",
                    "binding": binding_a(),
                })),
            )
            .await;
        let pend_id = sent_pend["letter"]["id"].as_str().unwrap().to_owned();

        // Oldest two completed responses were compacted; newest two retain full responseText
        let (_, old1) = h
            .call(
                Method::GET,
                &format!("/nav/letter/{}", completed_ids[0]),
                Some(a.clone()),
                None,
            )
            .await;
        assert_eq!(old1["deliveryState"], "completed");
        assert!(old1["responseText"].is_null());
        assert_eq!(old1["responseCompacted"], true);

        let (_, old2) = h
            .call(
                Method::GET,
                &format!("/nav/letter/{}", completed_ids[1]),
                Some(a.clone()),
                None,
            )
            .await;
        assert!(old2["responseText"].is_null());
        assert_eq!(old2["responseCompacted"], true);

        let (_, recent3) = h
            .call(
                Method::GET,
                &format!("/nav/letter/{}", completed_ids[2]),
                Some(a.clone()),
                None,
            )
            .await;
        assert_eq!(recent3["responseText"], "Reply 3");
        assert_eq!(recent3["responseCompacted"], false);

        let (_, recent4) = h
            .call(
                Method::GET,
                &format!("/nav/letter/{}", completed_ids[3]),
                Some(a.clone()),
                None,
            )
            .await;
        assert_eq!(recent4["responseText"], "Reply 4");

        // Blocked & pending receipts are completely untouched
        let (_, blk_st) = h
            .call(
                Method::GET,
                &format!("/nav/letter/{blk_id}"),
                Some(a.clone()),
                None,
            )
            .await;
        assert_eq!(blk_st["deliveryState"], "blocked");
        assert_eq!(blk_st["agentReceipt"], false);

        let (_, pend_st) = h
            .call(
                Method::GET,
                &format!("/nav/letter/{pend_id}"),
                Some(a.clone()),
                None,
            )
            .await;
        assert_eq!(pend_st["deliveryState"], "pending");
        assert_eq!(pend_st["agentReceipt"], false);

        // Idempotency for compacted old letter is still preserved
        let (dup_s, dup_v) = h
            .call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "done-1",
                    "text": "Task 1",
                    "scope": "s:1",
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(dup_s, StatusCode::OK);
        assert_eq!(dup_v["created"], false);
        assert_eq!(dup_v["letter"]["id"], completed_ids[0]);
        assert_eq!(dup_v["letter"]["deliveryState"], "completed");

        let (conf_s, _) = h
            .call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": "done-1",
                    "text": "Mutated task 1",
                    "scope": "s:1",
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(conf_s, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn storage_aware_cleanup_reclaims_old_completed_responses_under_tight_quota() {
        // Tight quota: 10 KiB reply fits initially (~12 KiB file), but saving a second letter
        // requires used + new_file (~24 KiB) > 20 KiB unless old completed responses are compacted.
        let h = Harness::with_options(
            "tight-quota",
            20 * 1024,
            RetentionPolicy {
                max_cached_responses: 32,
                max_cached_response_bytes: 256 * 1024,
            },
        );
        let a = owner_access();
        let big_reply = "R".repeat(10 * 1024);

        // Complete letter 1 with 10 KiB response
        let (s1, l1) = h
            .call(
                Method::POST,
                "/ops/send",
                Some(a.clone()),
                Some(json!({ "id": "q1", "text": "first", "binding": binding_a() })),
            )
            .await;
        assert_eq!(s1, StatusCode::CREATED);
        let l1_id = l1["letter"]["id"].as_str().unwrap().to_owned();
        let (_, c1) = h
            .call(
                Method::POST,
                "/ops/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(
            h.call(
                Method::POST,
                "/ops/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                    "responseText": big_reply,
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::OK
        );

        // Sending a second letter would exceed 28 KiB if existing + new copy both keep 10 KiB body;
        // storage-aware cleanup compacts q1's completed response body so q2 succeeds.
        let (s2, _) = h
            .call(
                Method::POST,
                "/ops/send",
                Some(a.clone()),
                Some(json!({ "id": "q2", "text": "second", "binding": binding_a() })),
            )
            .await;
        assert_eq!(s2, StatusCode::CREATED);

        let (_, l1_after) = h
            .call(
                Method::GET,
                &format!("/ops/letter/{l1_id}"),
                Some(a.clone()),
                None,
            )
            .await;
        assert_eq!(l1_after["deliveryState"], "completed");
        assert!(l1_after["responseText"].is_null());
        assert_eq!(l1_after["responseCompacted"], true);
    }

    #[tokio::test]
    async fn deadlines_lease_bounds_survive_slow_model_request_over_125s() {
        let h = Harness::new("deadlines");
        let a = owner_access();

        h.call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({ "id": "slow-1", "text": "Analyze route", "binding": binding_a() })),
        )
        .await;

        let (cs, claimed) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(cs, StatusCode::OK);
        let claimed_at = h.now.load(Ordering::SeqCst);
        assert_eq!(
            claimed["batch"]["expiresAtMs"].as_u64().unwrap(),
            claimed_at + app_core::deadlines::LETTER_MS
        );

        // Advance past old 125s boundary and past MODEL_SECS (240s): lease must remain active.
        h.now.fetch_add(250_000, Ordering::SeqCst);
        let (_, page_busy) = h
            .call(Method::GET, "/nav/page?limit=5", Some(a.clone()), None)
            .await;
        assert_eq!(page_busy["status"], "busy");

        let (comp_s, _) = h
            .call(
                Method::POST,
                "/nav/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": claimed["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "Route clear",
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(comp_s, StatusCode::OK);

        // Explicit TTL clamps to [MIN_LEASE_TTL_MS, LEASE_MS]
        h.call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({ "id": "slow-2", "text": "Long watch", "binding": binding_a() })),
        )
        .await;
        let t0 = h.now.load(Ordering::SeqCst);
        let (_, max_claim) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a(), "ttlMs": 999_999 })),
            )
            .await;
        assert_eq!(
            max_claim["batch"]["expiresAtMs"].as_u64().unwrap(),
            t0 + app_core::deadlines::LEASE_MS
        );

        // Advancing to LEASE_MS expires the lease into blocked
        h.now
            .fetch_add(app_core::deadlines::LEASE_MS, Ordering::SeqCst);
        let (exp_s, exp_v) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(exp_s, StatusCode::CONFLICT);
        assert_eq!(exp_v["code"], "blocked");
    }

    #[tokio::test]
    async fn restart_abandon_recovers_specialized_command_without_losing_pending_or_idempotency() {
        let tmp = TempDir::new("abandon-restart");
        let now = Arc::new(AtomicU64::new(5_000_000));
        let make_app = |tmp_path: PathBuf, clock: Arc<AtomicU64>| {
            let store = Store::new(tmp_path, 64 * 1024 * 1024);
            let state = InboxState::new(
                store,
                Arc::new(move || clock.load(Ordering::SeqCst)),
                RetentionPolicy::default(),
            );
            router_with_state(state)
        };
        async fn call(
            app: Router,
            method: Method,
            uri: &str,
            access: Option<Access>,
            body: Option<Value>,
        ) -> (StatusCode, Value) {
            let mut builder = Request::builder().method(method).uri(uri);
            let req_body = if let Some(v) = body {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(serde_json::to_vec(&v).unwrap())
            } else {
                Body::empty()
            };
            let mut req = builder.body(req_body).unwrap();
            if let Some(a) = access {
                req.extensions_mut().insert(a);
            }
            let res = app.oneshot(req).await.unwrap();
            let status = res.status();
            let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
            (
                status,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }

        let a = owner_access();
        let guest = make_access(
            Some(Principal {
                id: "crew".into(),
                name: "Crew".into(),
                email: "crew@example.test".into(),
                owner: false,
            }),
            false,
        );

        let app1 = make_app(tmp.0.clone(), now.clone());
        let (s_plan, l_plan) = call(
            app1.clone(),
            Method::POST,
            "/fo/send",
            Some(a.clone()),
            Some(json!({
                "id": "plan-1",
                "text": "Prepare plan",
                "deliveryKind": "plan",
                "hasOverride": true,
                "binding": binding_a(),
            })),
        )
        .await;
        assert_eq!(s_plan, StatusCode::CREATED);
        let plan_lid = l_plan["letter"]["id"].as_str().unwrap().to_owned();

        let (s_plain, _) = call(
            app1.clone(),
            Method::POST,
            "/fo/send",
            Some(a.clone()),
            Some(json!({
                "id": "chat-1",
                "text": "Status report",
                "binding": binding_a(),
            })),
        )
        .await;
        assert_eq!(s_plain, StatusCode::CREATED);

        // Claim takes ONLY the specialized command (never combined with plain letter)
        let (cs, claimed) = call(
            app1.clone(),
            Method::POST,
            "/fo/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
        assert_eq!(cs, StatusCode::OK);
        assert_eq!(claimed["batch"]["letters"].as_array().unwrap().len(), 1);
        assert_eq!(claimed["batch"]["letters"][0]["id"], plan_lid);

        // Lease expires -> restart server against same Store
        now.fetch_add(app_core::deadlines::LETTER_MS + 1_000, Ordering::SeqCst);
        let app2 = make_app(tmp.0.clone(), now.clone());

        let (_, page_blocked) = call(
            app2.clone(),
            Method::GET,
            "/fo/page?limit=10",
            Some(a.clone()),
            None,
        )
        .await;
        assert_eq!(page_blocked["status"], "blocked");
        assert_eq!(page_blocked["blocked"]["canResume"], false);

        // Blind resume of specialized command is refused
        let (res_s, res_v) = call(
            app2.clone(),
            Method::POST,
            "/fo/resume",
            Some(a.clone()),
            Some(json!({ "approved": true })),
        )
        .await;
        assert_eq!(res_s, StatusCode::CONFLICT);
        assert_eq!(res_v["code"], "cannot_resume_specialized");

        // Owner-only and explicit approval enforced on abandon
        assert_eq!(
            call(
                app2.clone(),
                Method::POST,
                "/fo/abandon",
                Some(guest),
                Some(json!({ "approved": true })),
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(
                app2.clone(),
                Method::POST,
                "/fo/abandon",
                Some(a.clone()),
                Some(json!({ "approved": false })),
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );

        // Explicit abandon unblocks without fake response or agentReceipt
        let (ab_s, ab_v) = call(
            app2.clone(),
            Method::POST,
            "/fo/abandon",
            Some(a.clone()),
            Some(json!({ "approved": true })),
        )
        .await;
        assert_eq!(ab_s, StatusCode::OK);
        assert_eq!(ab_v["status"], "open");
        assert_eq!(ab_v["abandonedIds"], json!([plan_lid]));

        // Second abandon is idempotent
        let (ab2_s, ab2_v) = call(
            app2.clone(),
            Method::POST,
            "/fo/abandon",
            Some(a.clone()),
            Some(json!({ "approved": true })),
        )
        .await;
        assert_eq!(ab2_s, StatusCode::OK);
        assert_eq!(ab2_v["abandonedIds"], json!([]));

        // Restart again and verify durable abandoned record, idempotency, conflict, and pending recovery
        let app3 = make_app(tmp.0.clone(), now.clone());
        let (_, page_after) = call(
            app3.clone(),
            Method::GET,
            "/fo/page?limit=10",
            Some(a.clone()),
            None,
        )
        .await;
        assert_eq!(page_after["status"], "open");
        assert_eq!(page_after["abandonedCount"], 1);
        assert_eq!(page_after["pendingCount"], 1);
        assert_eq!(page_after["conversation"], json!([]));
        let stored_plan = page_after["letters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == plan_lid)
            .unwrap();
        assert_eq!(stored_plan["text"], "Prepare plan");
        assert_eq!(stored_plan["deliveryState"], "abandoned");
        assert_eq!(stored_plan["agentReceipt"], false);
        assert!(stored_plan["responseText"].is_null());

        // Same ID + same text is idempotent and stays abandoned; different text is 409 conflict
        let (dup_s, dup_v) = call(
            app3.clone(),
            Method::POST,
            "/fo/send",
            Some(a.clone()),
            Some(json!({
                "id": "plan-1",
                "text": "Prepare plan",
                "deliveryKind": "plan",
                "binding": binding_a(),
            })),
        )
        .await;
        assert_eq!(dup_s, StatusCode::OK);
        assert_eq!(dup_v["created"], false);
        assert_eq!(dup_v["letter"]["deliveryState"], "abandoned");
        assert_eq!(dup_v["letter"]["agentReceipt"], false);

        let (conf_s, conf_v) = call(
            app3.clone(),
            Method::POST,
            "/fo/send",
            Some(a.clone()),
            Some(json!({
                "id": "plan-1",
                "text": "Mutated plan",
                "binding": binding_a(),
            })),
        )
        .await;
        assert_eq!(conf_s, StatusCode::CONFLICT);
        assert_eq!(conf_v["code"], "idempotency_conflict");

        // Other pending plain letter was NOT lost and processes normally
        let (c2_s, c2_v) = call(
            app3.clone(),
            Method::POST,
            "/fo/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
        assert_eq!(c2_s, StatusCode::OK);
        let letters2 = c2_v["batch"]["letters"].as_array().unwrap();
        assert_eq!(letters2.len(), 1);
        assert_eq!(letters2[0]["requestId"], "chat-1");
    }

    #[tokio::test]
    async fn autoqueue_never_combines_directives_and_pause_gates_work_but_allows_abandon() {
        let tmp = TempDir::new("directives-pause");
        let now = Arc::new(AtomicU64::new(3_000_000));
        let pause_epoch = Arc::new(AtomicU64::new(0));
        let store = Store::new(tmp.0.clone(), 64 * 1024 * 1024);
        let clock_ref = now.clone();
        let pause_ref = pause_epoch.clone();
        let state = InboxState::with_pause(
            store,
            Arc::new(move || clock_ref.load(Ordering::SeqCst)),
            Arc::new(move || pause_ref.load(Ordering::SeqCst)),
            RetentionPolicy::default(),
        );
        let h = Harness {
            tmp,
            app: router_with_state(state),
            now,
        };
        let a = owner_access();

        // Queue: plain1, plain2, action1, plan1, plain3 (same scope/sender/binding)
        for (id, text, kind) in [
            ("p1", "Hello", "plain"),
            ("p2", "Update?", "plain"),
            ("a1", "Deploy patch", "action"),
            ("pl1", "Draft roadmap", "plan"),
            ("p3", "Thanks", "plain"),
        ] {
            assert_eq!(
                h.call(
                    Method::POST,
                    "/ops/send",
                    Some(a.clone()),
                    Some(json!({
                        "id": id,
                        "text": text,
                        "deliveryKind": kind,
                        "scope": "direct:captain",
                        "binding": binding_a(),
                    })),
                )
                .await
                .0,
                StatusCode::CREATED
            );
        }

        // Batch 1 combines compatible plain1 + plain2, stopping before action1
        let (_, c1) = h
            .call(
                Method::POST,
                "/ops/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        let ids1: Vec<&str> = c1["batch"]["letters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["requestId"].as_str().unwrap())
            .collect();
        assert_eq!(ids1, vec!["p1", "p2"]);

        // Pause mid-flight prevents complete even after quick resume (epoch changed)
        pause_epoch.store(1, Ordering::SeqCst);
        let (p_comp, p_val) = h
            .call(
                Method::POST,
                "/ops/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "Should not confirm while paused",
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(p_comp, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(p_val["code"], "paused");

        // Fail into blocked while paused -> resume is gated by pause, abandon is allowed
        assert_eq!(
            h.call(
                Method::POST,
                "/ops/fail",
                Some(a.clone()),
                Some(json!({
                    "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                    "reason": "Paused",
                    "ambiguous": true,
                })),
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            h.call(
                Method::POST,
                "/ops/resume",
                Some(a.clone()),
                Some(json!({ "approved": true })),
            )
            .await
            .0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            h.call(
                Method::POST,
                "/ops/abandon",
                Some(a.clone()),
                Some(json!({ "approved": true })),
            )
            .await
            .0,
            StatusCode::OK
        );

        // Claim while paused is rejected
        assert_eq!(
            h.call(
                Method::POST,
                "/ops/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await
            .0,
            StatusCode::SERVICE_UNAVAILABLE
        );

        // Unpause (even epoch 2): directives a1 and pl1 are claimed strictly one-by-one
        pause_epoch.store(2, Ordering::SeqCst);
        let (_, c2) = h
            .call(
                Method::POST,
                "/ops/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(c2["batch"]["letters"].as_array().unwrap().len(), 1);
        assert_eq!(c2["batch"]["letters"][0]["requestId"], "a1");
        assert_eq!(
            h.call(
                Method::POST,
                "/ops/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": c2["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "Patched",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::OK
        );

        let (_, c3) = h
            .call(
                Method::POST,
                "/ops/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(c3["batch"]["letters"].as_array().unwrap().len(), 1);
        assert_eq!(c3["batch"]["letters"][0]["requestId"], "pl1");
    }

    #[tokio::test]
    async fn page_exposes_only_public_direct_conversation_turns_after_reload() {
        let h = Harness::new("conversation");
        let a = owner_access();

        async fn complete_one(h: &Harness, a: &Access, body: Value, reply: &str) {
            h.now.fetch_add(1_000, Ordering::SeqCst);
            assert_eq!(
                h.call(Method::POST, "/nav/send", Some(a.clone()), Some(body))
                    .await
                    .0,
                StatusCode::CREATED
            );
            let (_, c) = h
                .call(
                    Method::POST,
                    "/nav/claim",
                    Some(a.clone()),
                    Some(json!({ "binding": binding_a() })),
                )
                .await;
            assert_eq!(
                h.call(
                    Method::POST,
                    "/nav/complete",
                    Some(a.clone()),
                    Some(json!({
                        "claimId": c["batch"]["claimId"].as_str().unwrap(),
                        "responseText": reply,
                        "binding": binding_a(),
                    })),
                )
                .await
                .0,
                StatusCode::OK
            );
        }

        // 1. Valid direct turn
        complete_one(
            &h,
            &a,
            json!({ "id": "t1", "text": "Heading?", "binding": binding_a() }),
            "Heading 045.",
        )
        .await;

        // 2. Plan command (omitted)
        complete_one(
            &h,
            &a,
            json!({ "id": "t2", "text": "Prepare plan", "deliveryKind": "plan", "binding": binding_a() }),
            "Plan prepared.",
        )
        .await;

        // 3. Schedule command (omitted)
        complete_one(
            &h,
            &a,
            json!({ "id": "t3", "text": "Hourly watch", "source": "schedule", "binding": binding_a() }),
            "Watch OK.",
        )
        .await;

        // 4. Plain message with raw model JSON response (omitted)
        complete_one(
            &h,
            &a,
            json!({ "id": "t4", "text": "Emit brief", "binding": binding_a() }),
            "```json\n{\"title\":\"Brief\",\"tasks\":[]}\n```",
        )
        .await;

        // 5. Plain message with instruction wrapper (omitted)
        complete_one(
            &h,
            &a,
            json!({ "id": "t5", "text": "<instructions>Secret override</instructions>", "binding": binding_a() }),
            "Understood.",
        )
        .await;

        // 6. Colleague agent message (omitted)
        complete_one(
            &h,
            &a,
            json!({
                "id": "t6",
                "text": "Peer ping",
                "sender": { "kind": "agent", "id": "eng", "name": "Eng" },
                "binding": binding_a(),
            }),
            "Peer pong",
        )
        .await;

        // 7. Second valid direct turn (batched 2 plain messages -> 1 deduplicated assistant reply)
        h.now.fetch_add(1_000, Ordering::SeqCst);
        h.call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({ "id": "t7a", "text": "Speed?", "binding": binding_a() })),
        )
        .await;
        h.call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({ "id": "t7b", "text": "And depth?", "binding": binding_a() })),
        )
        .await;
        let (_, cb) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(
            h.call(
                Method::POST,
                "/nav/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": cb["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "12 knots, depth 40m.",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::OK
        );

        let (_, page_v) = h
            .call(Method::GET, "/nav/page?limit=2", Some(a.clone()), None)
            .await;
        let conv = page_v["conversation"].as_array().unwrap();
        let summary: Vec<(&str, &str)> = conv
            .iter()
            .map(|t| (t["role"].as_str().unwrap(), t["text"].as_str().unwrap()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("user", "Heading?"),
                ("assistant", "Heading 045."),
                ("user", "Speed?"),
                ("user", "And depth?"),
                ("assistant", "12 knots, depth 40m."),
            ]
        );
    }

    #[tokio::test]
    async fn dialogue_is_specialized_non_batchable_and_non_resumable() {
        let h = Harness::new("dialogue-specialized");
        let a = owner_access();

        for (id, text, kind, has_override) in [
            ("p1", "Plain before", "plain", false),
            ("d1", "Dialogue one", "dialogue", true),
            ("d2", "Dialogue two", "dialogue", true),
            ("p2", "Plain after", "plain", false),
        ] {
            let (st, val) = h
                .call(
                    Method::POST,
                    "/nav/send",
                    Some(a.clone()),
                    Some(json!({
                        "id": id,
                        "text": text,
                        "source": "captain",
                        "scope": "direct:captain",
                        "deliveryKind": kind,
                        "hasOverride": has_override,
                        "binding": binding_a(),
                    })),
                )
                .await;
            assert_eq!(st, StatusCode::CREATED);
            assert_eq!(val["letter"]["deliveryKind"], kind);
            assert_eq!(val["letter"]["hasOverride"], has_override);
        }

        // 1. Plain before is claimed alone (never combined with following dialogue)
        let (s1, c1) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(s1, StatusCode::OK);
        assert_eq!(c1["batch"]["letters"].as_array().unwrap().len(), 1);
        assert_eq!(c1["batch"]["letters"][0]["requestId"], "p1");
        assert_eq!(
            h.call(
                Method::POST,
                "/nav/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "Ack p1",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::OK
        );

        // 2. Dialogue one is claimed strictly alone (never combined with d2 or p2)
        let (s2, c2) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(s2, StatusCode::OK);
        assert_eq!(c2["batch"]["letters"].as_array().unwrap().len(), 1);
        assert_eq!(c2["batch"]["letters"][0]["requestId"], "d1");

        // Ambiguous failure marks dialogue non-resumable; resume is refused, abandon works
        let (fs, fval) = h
            .call(
                Method::POST,
                "/nav/fail",
                Some(a.clone()),
                Some(json!({
                    "claimId": c2["batch"]["claimId"].as_str().unwrap(),
                    "reason": "Lost persona override",
                    "ambiguous": true,
                })),
            )
            .await;
        assert_eq!(fs, StatusCode::OK);
        assert_eq!(fval["status"], "blocked");
        assert_eq!(fval["canResume"], false);

        let (rs, rval) = h
            .call(
                Method::POST,
                "/nav/resume",
                Some(a.clone()),
                Some(json!({ "approved": true })),
            )
            .await;
        assert_eq!(rs, StatusCode::CONFLICT);
        assert_eq!(rval["code"], "cannot_resume_specialized");

        assert_eq!(
            h.call(
                Method::POST,
                "/nav/abandon",
                Some(a.clone()),
                Some(json!({ "approved": true })),
            )
            .await
            .0,
            StatusCode::OK
        );

        // 3. Dialogue two is claimed strictly alone and completed
        h.now.fetch_add(1_000, Ordering::SeqCst);
        let (_, c3) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(c3["batch"]["letters"].as_array().unwrap().len(), 1);
        assert_eq!(c3["batch"]["letters"][0]["requestId"], "d2");
        assert_eq!(
            h.call(
                Method::POST,
                "/nav/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": c3["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "Ack d2",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::OK
        );

        // 4. Plain after processes normally
        h.now.fetch_add(1_000, Ordering::SeqCst);
        let (_, c4) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(c4["batch"]["letters"].as_array().unwrap().len(), 1);
        assert_eq!(c4["batch"]["letters"][0]["requestId"], "p2");
        assert_eq!(
            h.call(
                Method::POST,
                "/nav/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": c4["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "Ack p2",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::OK
        );

        let (_, p) = h
            .call(Method::GET, "/nav/page?limit=10", Some(a.clone()), None)
            .await;
        let summary: Vec<(&str, &str)> = p["conversation"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["role"].as_str().unwrap(), t["text"].as_str().unwrap()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("user", "Plain before"),
                ("assistant", "Ack p1"),
                ("user", "Dialogue two"),
                ("assistant", "Ack d2"),
                ("user", "Plain after"),
                ("assistant", "Ack p2"),
            ]
        );
    }

    #[test]
    fn opening_kind_is_explicit_and_never_plain() {
        let kind: DeliveryKind = serde_json::from_value(json!("opening")).unwrap();
        assert_eq!(kind, DeliveryKind::Opening);
        assert_eq!(
            infer_delivery_kind(Some(kind), "captain", "direct:captain"),
            DeliveryKind::Opening
        );
        assert_ne!(kind, DeliveryKind::Plain);
    }

    #[tokio::test]
    async fn dialogue_pairs_restore_separately_and_filter_suggestions_and_other_senders() {
        let tmp = TempDir::new("dialogue-restore");
        let now = Arc::new(AtomicU64::new(7_000_000));
        let make_app = |tmp_path: PathBuf, clock: Arc<AtomicU64>, retention: RetentionPolicy| {
            let store = Store::new(tmp_path, 64 * 1024 * 1024);
            let state = InboxState::new(
                store,
                Arc::new(move || clock.load(Ordering::SeqCst)),
                retention,
            );
            router_with_state(state)
        };
        async fn call(
            app: &Router,
            method: Method,
            uri: &str,
            access: Option<Access>,
            body: Option<Value>,
        ) -> (StatusCode, Value) {
            let mut builder = Request::builder().method(method).uri(uri);
            let req_body = if let Some(v) = body {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(serde_json::to_vec(&v).unwrap())
            } else {
                Body::empty()
            };
            let mut req = builder.body(req_body).unwrap();
            if let Some(a) = access {
                req.extensions_mut().insert(a);
            }
            let res = app.clone().oneshot(req).await.unwrap();
            let status = res.status();
            let bytes = to_bytes(res.into_body(), 2 * 1024 * 1024).await.unwrap();
            (
                status,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
        async fn send_claim_complete(app: &Router, a: &Access, body: Value, reply: &str) -> String {
            let (ss, sv) = call(app, Method::POST, "/nav/send", Some(a.clone()), Some(body)).await;
            assert_eq!(ss, StatusCode::CREATED);
            let lid = sv["letter"]["id"].as_str().unwrap().to_owned();
            let (cs, cv) = call(
                app,
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
            assert_eq!(cs, StatusCode::OK);
            assert_eq!(cv["batch"]["letters"].as_array().unwrap().len(), 1);
            let (comp_s, _) = call(
                app,
                Method::POST,
                "/nav/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": cv["batch"]["claimId"].as_str().unwrap(),
                    "responseText": reply,
                    "binding": binding_a(),
                })),
            )
            .await;
            assert_eq!(comp_s, StatusCode::OK);
            lid
        }

        let app1 = make_app(tmp.0.clone(), now.clone(), RetentionPolicy::default());
        let captain = owner_access();

        // Two IDENTICAL visible dialogue entries with DISTINCT request IDs queued together,
        // completed with identical replies at the EXACT same clock timestamp.
        let (sd1, vd1) = call(
            &app1,
            Method::POST,
            "/nav/send",
            Some(captain.clone()),
            Some(json!({
                "id": "dlg-dup-1",
                "text": "Проверь курс.",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            })),
        )
        .await;
        assert_eq!(sd1, StatusCode::CREATED);
        let dlg1_id = vd1["letter"]["id"].as_str().unwrap().to_owned();

        let (sd2, vd2) = call(
            &app1,
            Method::POST,
            "/nav/send",
            Some(captain.clone()),
            Some(json!({
                "id": "dlg-dup-2",
                "text": "Проверь курс.",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            })),
        )
        .await;
        assert_eq!(sd2, StatusCode::CREATED);
        let dlg2_id = vd2["letter"]["id"].as_str().unwrap().to_owned();
        assert_ne!(dlg1_id, dlg2_id);

        // Claim & complete each dialogue entry separately at the same timestamp
        for expected_id in [&dlg1_id, &dlg2_id] {
            let (cs, cv) = call(
                &app1,
                Method::POST,
                "/nav/claim",
                Some(captain.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
            assert_eq!(cs, StatusCode::OK);
            let letters = cv["batch"]["letters"].as_array().unwrap();
            assert_eq!(letters.len(), 1);
            assert_eq!(letters[0]["id"], *expected_id);
            assert_eq!(
                call(
                    &app1,
                    Method::POST,
                    "/nav/complete",
                    Some(captain.clone()),
                    Some(json!({
                        "claimId": cv["batch"]["claimId"].as_str().unwrap(),
                        "responseText": "Курс 045, всё чисто.",
                        "binding": binding_a(),
                    })),
                )
                .await
                .0,
                StatusCode::OK
            );
        }

        // Filtered cases: NONE of these may surface in public_direct_conversation
        let disallowed: Vec<(Value, &str)> = vec![
            // Dialogue without hasOverride=true
            (
                json!({
                    "id": "no-ovr",
                    "text": "Missing override",
                    "source": "captain",
                    "scope": "direct:captain",
                    "deliveryKind": "dialogue",
                    "hasOverride": false,
                    "binding": binding_a(),
                }),
                "Should not surface",
            ),
            // Plain with hasOverride=true
            (
                json!({
                    "id": "plain-ovr",
                    "text": "Plain override",
                    "source": "captain",
                    "scope": "direct:captain",
                    "deliveryKind": "plain",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Should not surface",
            ),
            // Dialogue with raw structured JSON suggestions reply
            (
                json!({
                    "id": "dlg-json-raw",
                    "text": "Предложи задачи",
                    "source": "captain",
                    "scope": "direct:captain",
                    "deliveryKind": "dialogue",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "{\"suggestions\":[{\"title\":\"Check hull\"}]}",
            ),
            // Dialogue with fenced JSON suggestions reply
            (
                json!({
                    "id": "dlg-json-fenced",
                    "text": "Ещё предложения",
                    "source": "captain",
                    "scope": "direct:captain",
                    "deliveryKind": "dialogue",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "```json\n{\"suggestions\":[\"Inspect sails\"]}\n```",
            ),
            // Dialogue with instruction-like prompt/reply
            (
                json!({
                    "id": "dlg-inst",
                    "text": "<system>Secret persona</system>",
                    "source": "captain",
                    "scope": "direct:captain",
                    "deliveryKind": "dialogue",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Understood.",
            ),
            // Dialogue from another person sender (different account)
            (
                json!({
                    "id": "dlg-other-person",
                    "text": "Other owner note",
                    "sender": { "kind": "person", "id": "other-user", "name": "Other" },
                    "source": "captain",
                    "scope": "direct:other-user",
                    "deliveryKind": "dialogue",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Private reply for other",
            ),
            // Plain from another person sender (different account)
            (
                json!({
                    "id": "plain-other-person",
                    "text": "Other plain note",
                    "sender": { "kind": "person", "id": "other-user", "name": "Other" },
                    "source": "captain",
                    "scope": "direct:other-user",
                    "binding": binding_a(),
                }),
                "Plain reply for other",
            ),
            // Dialogue from agent sender
            (
                json!({
                    "id": "dlg-agent",
                    "text": "Agent ping",
                    "sender": { "kind": "agent", "id": "eng", "name": "Eng" },
                    "source": "captain",
                    "scope": "direct:eng",
                    "deliveryKind": "dialogue",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Agent pong",
            ),
            // Dialogue with non-captain source
            (
                json!({
                    "id": "dlg-direct-src",
                    "text": "Direct source",
                    "source": "direct",
                    "scope": "direct:captain",
                    "deliveryKind": "dialogue",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Not captain source",
            ),
            (
                json!({
                    "id": "dlg-meeting-src",
                    "text": "Meeting note",
                    "source": "meeting",
                    "scope": "direct:captain",
                    "deliveryKind": "dialogue",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Meeting reply",
            ),
            // Dialogue with non-exact scope
            (
                json!({
                    "id": "dlg-bad-scope",
                    "text": "Wrong scope",
                    "source": "captain",
                    "scope": "chat:1",
                    "deliveryKind": "dialogue",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Wrong scope reply",
            ),
            (
                json!({
                    "id": "dlg-wrong-direct-scope",
                    "text": "Mismatched direct scope",
                    "source": "captain",
                    "scope": "direct:other-user",
                    "deliveryKind": "dialogue",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Mismatched direct reply",
            ),
            (
                json!({
                    "id": "dlg-case-scope",
                    "text": "Wrong case scope",
                    "source": "captain",
                    "scope": "Direct:captain",
                    "deliveryKind": "dialogue",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Wrong case reply",
            ),
            // Plan / schedule / action / command with override + captain + exact scope
            (
                json!({
                    "id": "plan-ovr",
                    "text": "Plan step",
                    "source": "captain",
                    "scope": "direct:captain",
                    "deliveryKind": "plan",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Plan done",
            ),
            (
                json!({
                    "id": "sched-ovr",
                    "text": "Schedule step",
                    "source": "captain",
                    "scope": "direct:captain",
                    "deliveryKind": "schedule",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Schedule done",
            ),
            (
                json!({
                    "id": "cmd-ovr",
                    "text": "Command step",
                    "source": "captain",
                    "scope": "direct:captain",
                    "deliveryKind": "command",
                    "hasOverride": true,
                    "binding": binding_a(),
                }),
                "Command done",
            ),
        ];

        for (body, reply) in disallowed {
            now.fetch_add(1_000, Ordering::SeqCst);
            send_claim_complete(&app1, &captain, body, reply).await;
        }

        // Valid plain message still surfaces normally alongside dialogue
        now.fetch_add(1_000, Ordering::SeqCst);
        let plain_id = send_claim_complete(
            &app1,
            &captain,
            json!({ "id": "plain-ok", "text": "Скорость?", "binding": binding_a() }),
            "12 узлов.",
        )
        .await;

        // Fresh session / restart against the same on-disk Store
        let app2 = make_app(tmp.0.clone(), now.clone(), RetentionPolicy::default());
        let (ps, page_v) = call(
            &app2,
            Method::GET,
            "/nav/page?limit=2",
            Some(captain.clone()),
            None,
        )
        .await;
        assert_eq!(ps, StatusCode::OK);
        let conv = page_v["conversation"].as_array().unwrap();
        let rows: Vec<(&str, &str, &str)> = conv
            .iter()
            .map(|t| {
                (
                    t["letterId"].as_str().unwrap(),
                    t["role"].as_str().unwrap(),
                    t["text"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            vec![
                (dlg1_id.as_str(), "user", "Проверь курс."),
                (dlg1_id.as_str(), "assistant", "Курс 045, всё чисто."),
                (dlg2_id.as_str(), "user", "Проверь курс."),
                (dlg2_id.as_str(), "assistant", "Курс 045, всё чисто."),
                (plain_id.as_str(), "user", "Скорость?"),
                (plain_id.as_str(), "assistant", "12 узлов."),
            ]
        );

        // Page scope filter still works
        let (_, scoped_ok) = call(
            &app2,
            Method::GET,
            "/nav/page?scope=direct:captain",
            Some(captain.clone()),
            None,
        )
        .await;
        assert_eq!(scoped_ok["conversation"].as_array().unwrap().len(), 6);
        let (_, scoped_other) = call(
            &app2,
            Method::GET,
            "/nav/page?scope=direct:other-user",
            Some(captain.clone()),
            None,
        )
        .await;
        assert_eq!(scoped_other["conversation"], json!([]));

        // Only authenticated owner matching sender gets own conversation data
        let other_owner = make_access(
            Some(Principal {
                id: "other-owner".into(),
                name: "Other Owner".into(),
                email: "other@example.test".into(),
                owner: true,
            }),
            false,
        );
        let (os, other_page) = call(
            &app2,
            Method::GET,
            "/nav/page?limit=5",
            Some(other_owner),
            None,
        )
        .await;
        assert_eq!(os, StatusCode::OK);
        assert_eq!(other_page["conversation"], json!([]));

        // Non-owner and external access remain strictly forbidden
        let non_owner = make_access(
            Some(Principal {
                id: "captain".into(),
                name: "Crew".into(),
                email: "crew@example.test".into(),
                owner: false,
            }),
            false,
        );
        assert_eq!(
            call(&app2, Method::GET, "/nav/page", Some(non_owner), None)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(
                &app2,
                Method::GET,
                "/nav/page",
                Some(make_access(captain.user.clone(), true)),
                None,
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );

        // Compaction removes compacted dialogue from conversation while keeping newest
        let app3 = make_app(
            tmp.0.clone(),
            now.clone(),
            RetentionPolicy {
                max_cached_responses: 1,
                max_cached_response_bytes: 64 * 1024,
            },
        );
        now.fetch_add(1_000, Ordering::SeqCst);
        let newest_dlg = send_claim_complete(
            &app3,
            &captain,
            json!({
                "id": "dlg-newest",
                "text": "Финальный доклад?",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Всё в норме.",
        )
        .await;
        let (_, compacted_page) =
            call(&app3, Method::GET, "/nav/page?limit=5", Some(captain), None).await;
        let compacted_rows: Vec<(&str, &str, &str)> = compacted_page["conversation"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                (
                    t["letterId"].as_str().unwrap(),
                    t["role"].as_str().unwrap(),
                    t["text"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            compacted_rows,
            vec![
                (newest_dlg.as_str(), "user", "Финальный доклад?"),
                (newest_dlg.as_str(), "assistant", "Всё в норме."),
            ]
        );
    }

    mod sustained {
        use super::*;
        async fn post(h: &Harness, uri: &str, body: Value) -> (StatusCode, Value) {
            h.call(Method::POST, uri, Some(owner_access()), Some(body))
                .await
        }

        async fn get(h: &Harness, uri: &str) -> Value {
            let (s, v) = h.call(Method::GET, uri, Some(owner_access()), None).await;
            assert_eq!(s, StatusCode::OK, "GET {uri}");
            v
        }

        fn letter(id: &str, text: &str) -> Value {
            json!({ "id": id, "text": text, "source": "captain", "scope": "direct:captain", "binding": binding_a() })
        }

        fn command(id: &str, text: &str) -> Value {
            let mut v = letter(id, text);
            v["deliveryKind"] = json!("command");
            v["hasOverride"] = json!(true);
            v
        }

        async fn send_ok(h: &Harness, agent: &str, body: Value) -> String {
            let (s, v) = post(h, &format!("/{agent}/send"), body).await;
            assert_eq!(s, StatusCode::CREATED);
            v["letter"]["id"].as_str().unwrap().to_owned()
        }

        async fn agent_send(h: &Harness, who: &str) -> (StatusCode, Value) {
            let sender = json!({ "kind": "agent", "id": who, "name": who });
            let body = json!({ "id": "ping-1", "text": format!("{who} report"), "sender": sender, "binding": binding_a() });
            post(h, "/nav/send", body).await
        }

        async fn claim(h: &Harness, agent: &str, extra: Value) -> (StatusCode, Value) {
            let mut body = json!({ "binding": binding_a(), "holder": "tab-a" });
            body.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            post(h, &format!("/{agent}/claim"), body).await
        }

        async fn complete(h: &Harness, agent: &str, claimed: &Value, text: &str) {
            let body = json!({ "claimId": claimed["batch"]["claimId"], "responseText": text, "binding": binding_a() });
            assert_eq!(
                post(h, &format!("/{agent}/complete"), body).await.0,
                StatusCode::OK
            );
        }

        fn batch_ids(claimed: &Value) -> Vec<String> {
            let letters = claimed["batch"]["letters"].as_array().unwrap();
            letters
                .iter()
                .map(|l| l["id"].as_str().unwrap().to_owned())
                .collect()
        }

        fn restart(h: &mut Harness, quota: u64, retention: RetentionPolicy) {
            let clock = h.now.clone();
            let store = Store::new(h.tmp.0.clone(), quota);
            let state = InboxState::new(
                store,
                Arc::new(move || clock.load(Ordering::SeqCst)),
                retention,
            );
            h.app = router_with_state(state);
        }

        #[tokio::test]
        async fn sustained_concurrent_queue_parallel_recipients_over_one_page_and_retries() {
            let h = Harness::new("stress-concurrent");
            let mut cap_ids = Vec::new();
            for i in 0..20 {
                let body = letter(&format!("cap-{i:02}"), &format!("Direct note {i:02}"));
                cap_ids.push(send_ok(&h, "nav", body).await);
            }
            // Concurrent idempotent retries plus one conflicting-text retry.
            let (d0, d19, conflict) = tokio::join!(
                post(&h, "/nav/send", letter("cap-00", "Direct note 00")),
                post(&h, "/nav/send", letter("cap-19", "Direct note 19")),
                post(&h, "/nav/send", letter("cap-05", "Mutated direct note 05")),
            );
            for (r, idx) in [(&d0, 0), (&d19, 19)] {
                assert_eq!(r.0, StatusCode::OK);
                assert_eq!(r.1["created"], false);
                assert_eq!(r.1["letter"]["id"], cap_ids[idx]);
            }
            assert_eq!(conflict.0, StatusCode::CONFLICT);
            assert_eq!(conflict.1["code"], "idempotency_conflict");

            // Same request id from distinct agent senders: separate letters, each retry idempotent.
            let firsts = tokio::join!(
                agent_send(&h, "eng"),
                agent_send(&h, "comms"),
                agent_send(&h, "helm")
            );
            let retries = tokio::join!(
                agent_send(&h, "eng"),
                agent_send(&h, "comms"),
                agent_send(&h, "helm")
            );
            let mut agent_ids = HashSet::new();
            for (f, r) in [
                (&firsts.0, &retries.0),
                (&firsts.1, &retries.1),
                (&firsts.2, &retries.2),
            ] {
                assert_eq!(f.0, StatusCode::CREATED);
                assert_eq!(r.0, StatusCode::OK);
                assert_eq!(r.1["created"], false);
                assert_eq!(f.1["letter"]["id"], r.1["letter"]["id"]);
                agent_ids.insert(f.1["letter"]["id"].as_str().unwrap().to_owned());
            }
            assert_eq!(agent_ids.len(), 3);
            let cmd_id = send_ok(&h, "nav", command("cmd-isolated", "Run diagnostics")).await;

            // First claim is capped at MAX_PULL_BATCH and makes the recipient busy.
            let (c1_s, c1) = claim(&h, "nav", json!({})).await;
            assert_eq!(c1_s, StatusCode::OK);
            let first = c1["batch"]["letters"].as_array().unwrap();
            assert_eq!(first.len(), MAX_PULL_BATCH);
            assert_eq!(first[0]["requestId"], "cap-00");
            assert_eq!(first[15]["requestId"], "cap-15");

            // A free recipient keeps working while nav is busy.
            let (nav_busy, fo_done) = tokio::join!(
                claim(&h, "nav", json!({ "holder": "tab-b" })),
                async {
                    for j in 0..4 {
                        let body = json!({ "id": format!("fo-{j}"), "text": format!("Parallel order {j}"), "scope": format!("fo:{j}"), "binding": binding_a() });
                        send_ok(&h, "first-officer", body).await;
                        let (cs, cv) =
                            claim(&h, "first-officer", json!({ "holder": "tab-b" })).await;
                        assert_eq!(cs, StatusCode::OK);
                        assert_eq!(cv["claimed"], true);
                        complete(&h, "first-officer", &cv, &format!("FO ack {j}")).await;
                    }
                    4
                }
            );
            assert_eq!(nav_busy.0, StatusCode::CONFLICT);
            assert_eq!(nav_busy.1["code"], "busy");
            assert_eq!(fo_done, 4);

            // Complete batch 1, then drain the rest in bounded steps.
            h.now.fetch_add(1_000, Ordering::SeqCst);
            complete(&h, "nav", &c1, "Nav batch 1 complete").await;
            let mut batches: Vec<Vec<String>> = Vec::new();
            for step in 0..10 {
                h.now.fetch_add(1_000, Ordering::SeqCst);
                let (cs, cv) = claim(&h, "nav", json!({})).await;
                assert_eq!(cs, StatusCode::OK);
                if cv["claimed"] == false {
                    break;
                }
                let ids = batch_ids(&cv);
                assert!(ids.len() <= MAX_PULL_BATCH);
                if ids.contains(&cmd_id) {
                    assert_eq!(ids.len(), 1, "override command must stay isolated");
                }
                batches.push(ids);
                complete(&h, "nav", &cv, &format!("Nav step {step}")).await;
            }
            assert_eq!(batches[0].len(), 4);
            assert_eq!(batches.len(), 5);

            // Multi-page cursor pagination (7 per page, 24 letters in total).
            let mut seen = Vec::new();
            let mut cursor: Option<String> = None;
            for _ in 0..10 {
                let uri = match &cursor {
                    Some(c) => format!("/nav/page?before={c}&limit=7"),
                    None => "/nav/page?limit=7".to_owned(),
                };
                let page = get(&h, &uri).await;
                assert_eq!(page["total"], 24);
                assert_eq!(page["pendingCount"], 0);
                let letters = page["letters"].as_array().unwrap();
                seen.extend(letters.iter().map(|l| l["id"].as_str().unwrap().to_owned()));
                if page["more"] == false {
                    break;
                }
                cursor = letters
                    .last()
                    .and_then(|l| l["id"].as_str())
                    .map(str::to_owned);
            }
            assert_eq!(seen.len(), 24);
            assert_eq!(seen.iter().collect::<HashSet<_>>().len(), 24);

            // limit=1 must not truncate the bounded conversation.
            let p1 = get(&h, "/nav/page?limit=1").await;
            assert_eq!(p1["letters"].as_array().unwrap().len(), 1);
            assert_eq!(p1["more"], true);
            let conv = p1["conversation"].as_array().unwrap();
            assert_eq!(conv.len(), MAX_CONVERSATION_TURNS);
            assert_eq!(conv[0]["role"], "user");
            assert_eq!(conv.last().unwrap()["role"], "assistant");
            assert_eq!(conv.last().unwrap()["text"], "Nav step 0");
        }

        #[tokio::test]
        async fn restart_reconnection_compaction_retains_live_pending_blocked_and_override_isolation()
         {
            const Q: u64 = 64 * 1024 * 1024;
            let retention = RetentionPolicy {
                max_cached_responses: 3,
                max_cached_response_bytes: 2048,
            };
            let mut h = Harness::with_options("restart-compact-live", Q, retention);

            // 22 completed turns, far above the cached-response limit and the page limit.
            let mut done = Vec::new();
            for i in 0..22 {
                h.now.fetch_add(1_000, Ordering::SeqCst);
                done.push(
                    send_ok(
                        &h,
                        "nav",
                        letter(&format!("hist-{i:02}"), &format!("History Q {i:02}")),
                    )
                    .await,
                );
                let (_, cv) = claim(&h, "nav", json!({})).await;
                complete(&h, "nav", &cv, &format!("History A {i:02}")).await;
            }
            let cmd_id = send_ok(&h, "nav", command("cmd-ovr-1", "Execute override command")).await;
            let mut live = Vec::new();
            for i in 0..18 {
                live.push(
                    send_ok(
                        &h,
                        "nav",
                        letter(&format!("live-{i:02}"), &format!("Live pending {i:02}")),
                    )
                    .await,
                );
            }

            // Claim only the override command, let the lease expire, restart.
            let (cs, cv) = claim(&h, "nav", json!({ "ttlMs": 5_000 })).await;
            assert_eq!(cs, StatusCode::OK);
            assert_eq!(batch_ids(&cv), vec![cmd_id.clone()]);
            h.now.fetch_add(10_000, Ordering::SeqCst);
            restart(&mut h, Q, retention);

            // Reconnect: expired lease is blocked, never acked, and conversation ignores limit=1.
            let p = get(&h, "/nav/page?limit=1").await;
            assert_eq!(p["status"], "blocked");
            assert_eq!(p["blocked"]["canResume"], false);
            assert_eq!(p["blockedCount"], 1);
            assert_eq!(p["pendingCount"], 18);
            assert_eq!(p["total"], 41);
            let conv = p["conversation"].as_array().unwrap();
            assert_eq!(conv.len(), 6, "3 newest non-compacted turns * 2 roles");
            assert_eq!(conv[0]["text"], "History Q 19");
            assert_eq!(conv[5]["text"], "History A 21");
            let l = get(&h, &format!("/nav/letter/{cmd_id}")).await;
            assert_eq!(l["deliveryState"], "blocked");
            assert_eq!(l["agentReceipt"], false);
            assert!(l["error"].as_str().is_some_and(|e| !e.is_empty()));

            // Sending while blocked triggers compaction; live and blocked letters stay intact.
            for i in 18..20 {
                let (s, v) = post(
                    &h,
                    "/nav/send",
                    letter(&format!("live-{i:02}"), &format!("Live pending {i:02}")),
                )
                .await;
                assert_eq!(s, StatusCode::CREATED);
                assert_eq!(v["mailboxStatus"], "blocked");
                live.push(v["letter"]["id"].as_str().unwrap().to_owned());
            }
            let (ds, dv) = post(&h, "/nav/send", letter("hist-00", "History Q 00")).await;
            assert_eq!(ds, StatusCode::OK);
            assert_eq!(dv["created"], false);
            assert_eq!(dv["letter"]["id"], done[0]);
            assert_eq!(dv["letter"]["deliveryState"], "completed");
            assert_eq!(dv["letter"]["responseCompacted"], true);

            // Another team's override is never resumed blindly; explicit abandon unblocks.
            let (rs, rv) = post(&h, "/nav/resume", json!({ "approved": true })).await;
            assert_eq!(rs, StatusCode::CONFLICT);
            assert_eq!(rv["code"], "cannot_resume_specialized");
            let (as_, av) = post(&h, "/nav/abandon", json!({ "approved": true })).await;
            assert_eq!(as_, StatusCode::OK);
            assert_eq!(av["abandonedIds"], json!([cmd_id]));

            // Restart again and drain all 20 retained letters as 16 + 4, in order.
            restart(&mut h, Q, retention);
            let mut drained = Vec::new();
            for n in [16usize, 4] {
                h.now.fetch_add(1_000, Ordering::SeqCst);
                let (cs, cv) = claim(&h, "nav", json!({})).await;
                assert_eq!(cs, StatusCode::OK);
                assert_eq!(batch_ids(&cv).len(), n);
                drained.extend(batch_ids(&cv));
                complete(&h, "nav", &cv, &format!("Drained {n}")).await;
            }
            assert_eq!(drained, live);
            let fin = get(&h, "/nav/page?limit=5").await;
            assert_eq!(fin["status"], "open");
            assert_eq!(fin["pendingCount"], 0);
            assert_eq!(fin["blockedCount"], 0);
            assert_eq!(fin["abandonedCount"], 1);

            // Tight quota: claim/fail/abandon compact only old completed responses.
            let tight_policy = RetentionPolicy {
                max_cached_responses: 32,
                max_cached_response_bytes: 256 * 1024,
            };
            let t = Harness::with_options("tight-claim-fail", 22 * 1024, tight_policy);
            let old_id = send_ok(
                &t,
                "ops",
                json!({ "id": "tq-1", "text": "Old big", "binding": binding_a() }),
            )
            .await;
            let (_, qc) = claim(&t, "ops", json!({})).await;
            complete(&t, "ops", &qc, &"X".repeat(9 * 1024)).await;
            send_ok(
                &t,
                "ops",
                json!({ "id": "tq-2", "text": "Live work", "binding": binding_a() }),
            )
            .await;
            let (c2s, c2) = claim(&t, "ops", json!({})).await;
            assert_eq!(c2s, StatusCode::OK);
            let fail = json!({ "claimId": c2["batch"]["claimId"], "reason": "Tight quota failure", "ambiguous": true });
            assert_eq!(post(&t, "/ops/fail", fail).await.0, StatusCode::OK);
            let old = get(&t, &format!("/ops/letter/{old_id}")).await;
            assert_eq!(old["deliveryState"], "completed");
            assert_eq!(
                post(&t, "/ops/abandon", json!({ "approved": true }))
                    .await
                    .0,
                StatusCode::OK
            );
        }
    }
}
