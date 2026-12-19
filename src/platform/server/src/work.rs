//! Internal in-process worker dispatch for scheduled and operations tasks.
//! Never exposes external HTTP routes or credential payloads.

use crate::{documents, storage::Store};
use app_core::{
    access::{Access, Principal, Publication},
    activity::{self, Source, State},
    pause,
};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::sync::watch;
use tower::ServiceExt;

const INSTALLATION_PATH: &str = "state/installation.json";
const BINDING_DOMAIN: &[u8] = b"hornhoof/work/binding/v1";
const OPS_WATCH_SKILL: &str = "ops-task-watch";
const MAX_ID_LEN: usize = 128;
const MAX_PROFILE_LEN: usize = 64;
const MAX_ORDER_CHARS: usize = 2_000;
const MAX_CHAT_MESSAGE_CHARS: usize = 16_000;
const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
const MAX_RESPONSE_BYTES: usize = 512 * 1024;
const ASK_TIMEOUT: Duration = Duration::from_secs(app_core::deadlines::JOB_SECS);
const INSPECT_TIMEOUT: Duration = Duration::from_secs(30);
const PAUSE_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Pure per-slice instruction compiler registered via the optional
/// `instructions.rs` feature build convention.
#[allow(dead_code)] // A single-feature build may omit slices with instructions.rs.
pub type InstructionCompiler = fn(&Value, &str) -> Result<String, &'static str>;

static INSTALL_LOCK: Mutex<()> = Mutex::new(());

fn pause_watch() -> &'static watch::Sender<u64> {
    static TX: OnceLock<watch::Sender<u64>> = OnceLock::new();
    TX.get_or_init(|| watch::channel(pause::epoch()).0)
}

/// Broadcasts any change to `app_core::pause::epoch()` so in-flight `select!`
/// branches wake immediately without waiting for the fallback tick.
pub fn sync_pause_watch() {
    let current = pause::epoch();
    pause_watch().send_if_modified(|seen| {
        if *seen != current {
            *seen = current;
            true
        } else {
            false
        }
    });
}

/// Resolves as soon as company work is paused or was paused since `generation`.
pub async fn wait_paused_since(generation: u64) {
    let mut rx = pause_watch().subscribe();
    if pause::paused_since(generation) {
        return;
    }
    let mut tick = tokio::time::interval(PAUSE_POLL_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    tick.tick().await;
    loop {
        if pause::paused_since(generation) {
            return;
        }
        tokio::select! {
            res = rx.changed() => {
                let _ = res;
                let _ = *rx.borrow_and_update();
            }
            _ = tick.tick() => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worker {
    pub id: String,
    pub name: String,
    pub role: String,
    pub binding: String,
    pub skills: Vec<String>,
}

#[derive(Clone)]
pub struct Dispatch {
    router: Router,
    store: Store,
    publication: Publication,
    ask_timeout: Duration,
    inspect_timeout: Duration,
    compile_instructions: Option<InstructionCompiler>,
    extra_compilers: Vec<InstructionCompiler>,
    in_flight: Arc<Mutex<HashSet<String>>>,
}

struct InFlightGuard {
    in_flight: Arc<Mutex<HashSet<String>>>,
    subject: String,
    finished: bool,
}

impl InFlightGuard {
    fn try_start(in_flight: &Arc<Mutex<HashSet<String>>>, subject: &str) -> Option<Self> {
        let mut active = in_flight
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !active.insert(subject.to_owned()) {
            return None;
        }
        drop(active);
        activity::report(Source::Agent, subject, State::Working);
        Some(Self {
            in_flight: in_flight.clone(),
            subject: subject.to_owned(),
            finished: false,
        })
    }

    fn finish(mut self, state: State) {
        self.finished = true;
        activity::report(Source::Agent, &self.subject, state);
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut active = self
            .in_flight
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        active.remove(&self.subject);
        drop(active);
        if !self.finished {
            activity::report(Source::Agent, &self.subject, State::Cancelled);
        }
    }
}

#[derive(Deserialize, Serialize)]
struct InstallationRecord {
    id: String,
}

struct SubscriptionInfo<'a> {
    id: &'a str,
    profile_id: &'a str,
    provider: &'a str,
    owner_id: &'a str,
    machine_id: Option<&'a str>,
}

struct BoundAgent {
    worker: Worker,
    member: Value,
    locale: Option<String>,
    machine_id: Option<String>,
    profile_id: String,
    model: Option<String>,
    effort: Option<String>,
}

/// The addresses the platform calls on behalf of agents are named by the slices that serve them.
fn agent_chat_route() -> String {
    crate::catalog::get()
        .any_named_route("agent-chat")
        .unwrap_or_default()
}

fn agent_chat_route_remote() -> String {
    crate::catalog::get()
        .any_named_route("agent-chat-remote")
        .unwrap_or_default()
}

fn operations_check_route() -> String {
    crate::catalog::get()
        .any_named_route("operations-check")
        .unwrap_or_default()
}

impl Dispatch {
    fn extra_instruction_compilers() -> Vec<InstructionCompiler> {
        crate::catalog::get().secondary_compilers()
    }

    pub fn new(router: Router, publication: Publication) -> Self {
        Self {
            router,
            store: Store::configured(),
            publication,
            ask_timeout: ASK_TIMEOUT,
            inspect_timeout: INSPECT_TIMEOUT,
            compile_instructions: crate::catalog::get().primary_compiler(),
            extra_compilers: Self::extra_instruction_compilers(),
            in_flight: Arc::default(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        router: Router,
        store: Store,
        ask_timeout: Duration,
        inspect_timeout: Duration,
    ) -> Self {
        Self {
            router,
            store,
            publication: Publication::default(),
            ask_timeout,
            inspect_timeout,
            compile_instructions: crate::catalog::get().primary_compiler(),
            extra_compilers: Self::extra_instruction_compilers(),
            in_flight: Arc::default(),
        }
    }

    #[cfg(test)]
    fn with_instruction_compiler(mut self, compiler: Option<InstructionCompiler>) -> Self {
        self.compile_instructions = compiler;
        self
    }

    /// Lists current AGENTS ONLY bound to real enabled profiles, including
    /// those on remote machines (profile binding preserved while offline).
    /// Returns an empty list on a fresh installation.
    #[allow(dead_code)]
    pub fn staff(&self) -> Result<Vec<Worker>, StatusCode> {
        Ok(self
            .load_agents()?
            .into_iter()
            .map(|agent| agent.worker)
            .collect())
    }

    /// Dispatches a single validated task order to a bound agent.
    /// Verifies identity/binding at dispatch time; never switches profiles or retries.
    #[allow(dead_code)]
    pub async fn ask(&self, agent: &str, binding: &str, order: &str) -> Result<String, StatusCode> {
        let generation = pause::epoch();
        if pause::paused_since(generation) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }

        let agent_id = valid_id(agent).ok_or(StatusCode::BAD_REQUEST)?;
        if !is_hex64(binding) {
            return Err(StatusCode::BAD_REQUEST);
        }
        let cleaned_order = clean_order(order).ok_or(StatusCode::BAD_REQUEST)?;

        let bound = self.resolve_bound(agent_id, binding)?;
        let (message, display_message) = self.store.scoped(|| {
            synthesize_job(
                &bound,
                &cleaned_order,
                self.compile_instructions,
                &self.extra_compilers,
            )
        })?;

        let mut payload = Map::new();
        payload.insert("expectedProfile".into(), json!(bound.profile_id));
        payload.insert("agentId".into(), json!(bound.worker.id));
        payload.insert("message".into(), json!(message));
        payload.insert("displayMessage".into(), json!(display_message));
        payload.insert("history".into(), json!([]));
        if let Some(model) = &bound.model {
            payload.insert("model".into(), json!(model));
        }
        if let Some(effort) = &bound.effort {
            payload.insert("effort".into(), json!(effort));
        }
        let body = Value::Object(payload).to_string();
        if body.len() > MAX_PAYLOAD_BYTES {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        if pause::paused_since(generation) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }

        let uri = match &bound.machine_id {
            None => agent_chat_route(),
            Some(machine_id) => agent_chat_route_remote().replace("{machine}", machine_id),
        };
        if uri.is_empty() {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        let remote_machine = bound.machine_id.is_some();

        let guard = InFlightGuard::try_start(&self.in_flight, &bound.worker.id)
            .ok_or(StatusCode::LOCKED)?;
        let outcome = self
            .send_internal(&uri, body, generation, self.ask_timeout)
            .await;

        match outcome {
            Ok((status, bytes)) => {
                if pause::paused_since(generation) {
                    guard.finish(State::Cancelled);
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
                if !status.is_success() {
                    guard.finish(state_for_error(status, remote_machine));
                    return Err(status);
                }
                let Ok(parsed) = serde_json::from_slice::<Value>(&bytes) else {
                    guard.finish(State::Failure);
                    return Err(StatusCode::BAD_GATEWAY);
                };
                let Some(reply) = parsed
                    .get("reply")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                else {
                    guard.finish(State::Failure);
                    return Err(StatusCode::BAD_GATEWAY);
                };
                if pause::paused_since(generation) {
                    guard.finish(State::Cancelled);
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
                guard.finish(State::Finished);
                Ok(reply)
            }
            Err(err) => Err(finish_dispatch_error(guard, err, remote_machine)),
        }
    }

    /// Runs internal `POST /api/workspace/operations/check` for an agent with
    /// the `ops-task-watch` skill. Never requires provider credentials.
    #[allow(dead_code)]
    pub async fn inspect(&self, agent: &str, binding: &str) -> Result<Value, StatusCode> {
        let generation = pause::epoch();
        if pause::paused_since(generation) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }

        let agent_id = valid_id(agent).ok_or(StatusCode::BAD_REQUEST)?;
        if !is_hex64(binding) {
            return Err(StatusCode::BAD_REQUEST);
        }

        let bound = self.resolve_bound(agent_id, binding)?;
        if !bound.worker.skills.iter().any(|s| s == OPS_WATCH_SKILL) {
            return Err(StatusCode::FORBIDDEN);
        }
        if pause::paused_since(generation) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }

        let uri = operations_check_route();
        if uri.is_empty() {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }

        let guard = InFlightGuard::try_start(&self.in_flight, &bound.worker.id)
            .ok_or(StatusCode::LOCKED)?;
        let outcome = self
            .send_internal(&uri, "{}".to_owned(), generation, self.inspect_timeout)
            .await;

        match outcome {
            Ok((status, bytes)) => {
                if pause::paused_since(generation) {
                    guard.finish(State::Cancelled);
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
                if !status.is_success() {
                    guard.finish(state_for_error(status, false));
                    return Err(status);
                }
                let value = if bytes.is_empty() {
                    json!({})
                } else {
                    match serde_json::from_slice(&bytes) {
                        Ok(value) => value,
                        Err(_) => {
                            guard.finish(State::Failure);
                            return Err(StatusCode::BAD_GATEWAY);
                        }
                    }
                };
                if pause::paused_since(generation) {
                    guard.finish(State::Cancelled);
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
                guard.finish(State::Finished);
                Ok(value)
            }
            Err(err) => Err(finish_dispatch_error(guard, err, false)),
        }
    }

    fn resolve_bound(&self, agent_id: &str, binding: &str) -> Result<BoundAgent, StatusCode> {
        let agents = self.load_agents()?;
        let bound = agents
            .into_iter()
            .find(|a| a.worker.id == agent_id)
            .ok_or(StatusCode::NOT_FOUND)?;
        if !ct_eq(bound.worker.binding.as_bytes(), binding.as_bytes()) {
            return Err(StatusCode::CONFLICT);
        }
        Ok(bound)
    }

    fn load_agents(&self) -> Result<Vec<BoundAgent>, StatusCode> {
        let Some(crew) = documents::crew_snapshot(&self.store)? else {
            return Ok(Vec::new());
        };

        let mut subscriptions = HashMap::new();
        for sub in &crew.subscriptions {
            if sub.get("enabled").and_then(Value::as_bool) != Some(true) {
                continue;
            }
            let Some(id) = sub.get("id").and_then(Value::as_str).and_then(valid_id) else {
                continue;
            };
            let Some(profile_id) = sub
                .get("profileId")
                .and_then(Value::as_str)
                .and_then(valid_profile_id)
            else {
                continue;
            };
            let machine_id = match parse_machine_id(sub.get("machineId")) {
                Ok(id) => id,
                Err(()) => continue,
            };
            let provider = sub
                .get("provider")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let owner_id = sub
                .get("ownerId")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            subscriptions.entry(id).or_insert(SubscriptionInfo {
                id,
                profile_id,
                provider,
                owner_id,
                machine_id,
            });
        }

        let mut install_id: Option<String> = None;
        let mut seen = HashSet::new();
        let mut bound = Vec::new();
        for member in &crew.members {
            if member.get("kind").and_then(Value::as_str) != Some("agent") {
                continue;
            }
            let Some(id) = member.get("id").and_then(Value::as_str).and_then(valid_id) else {
                continue;
            };
            if !seen.insert(id.to_owned()) {
                continue;
            }
            let Some(name) = member
                .get("name")
                .and_then(Value::as_str)
                .map(clean_line)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let Some(role) = member
                .get("role")
                .and_then(Value::as_str)
                .map(clean_line)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let Some(sub_id) = member
                .get("subscriptionId")
                .and_then(Value::as_str)
                .and_then(valid_id)
            else {
                continue;
            };
            let Some(sub) = subscriptions.get(sub_id) else {
                continue;
            };
            let member_machine = match parse_machine_id(member.get("machineId")) {
                Ok(id) => id,
                Err(()) => continue,
            };
            let machine_id = match (sub.machine_id, member_machine) {
                (Some(a), Some(b)) if a != b => continue,
                (Some(a), _) => Some(a.to_owned()),
                (None, Some(b)) => Some(b.to_owned()),
                (None, None) => None,
            };
            let model = member
                .get("model")
                .and_then(Value::as_str)
                .map(clean_line)
                .filter(|s| !s.is_empty() && s.chars().count() <= MAX_ID_LEN);
            let effort = member
                .get("effort")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| matches!(*s, "auto" | "low" | "medium" | "high" | "xhigh"))
                .map(str::to_owned);
            let locale = explicit_locale(member).or_else(|| crew.locale.clone());
            let skills = parse_skills(member.get("skills"));

            let install = match install_id.as_deref() {
                Some(id) => id,
                None => install_id.insert(installation_id(&self.store)?).as_str(),
            };
            let binding = compute_binding(
                install,
                machine_id.as_deref().unwrap_or("local"),
                sub.id,
                sub.profile_id,
                model.as_deref().unwrap_or(""),
                effort.as_deref().unwrap_or(""),
                id,
                &name,
                &role,
                sub.provider,
                sub.owner_id,
            );

            bound.push(BoundAgent {
                worker: Worker {
                    id: id.to_owned(),
                    name,
                    role,
                    binding,
                    skills,
                },
                member: member.clone(),
                locale,
                machine_id,
                profile_id: sub.profile_id.to_owned(),
                model,
                effort,
            });
        }
        Ok(bound)
    }

    async fn send_internal(
        &self,
        uri: &str,
        body: String,
        generation: u64,
        limit: Duration,
    ) -> Result<(StatusCode, Vec<u8>), DispatchError> {
        let mut request = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header("host", "127.0.0.1")
            .header("origin", "http://127.0.0.1")
            .header("x-hornhoof", "bridge")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .map_err(|_| DispatchError::Transport(StatusCode::BAD_REQUEST))?;

        request.extensions_mut().insert(local_owner_access());
        request.extensions_mut().insert(self.publication.clone());

        let deadline = tokio::time::sleep(limit);
        tokio::pin!(deadline);

        let router = self.router.clone();
        let response = tokio::select! {
            biased;
            _ = wait_paused_since(generation) => return Err(DispatchError::Paused),
            _ = &mut deadline => return Err(DispatchError::Timeout),
            res = router.oneshot(request) => {
                res.map_err(|_| DispatchError::Transport(StatusCode::BAD_GATEWAY))?
            }
        };

        let status = response.status();
        let bytes = tokio::select! {
            biased;
            _ = wait_paused_since(generation) => return Err(DispatchError::Paused),
            _ = &mut deadline => return Err(DispatchError::Timeout),
            res = to_bytes(response.into_body(), MAX_RESPONSE_BYTES) => {
                res.map_err(|_| DispatchError::Transport(StatusCode::BAD_GATEWAY))?
            }
        };

        Ok((status, bytes.to_vec()))
    }
}

enum DispatchError {
    Paused,
    Timeout,
    Transport(StatusCode),
}

fn finish_dispatch_error(
    guard: InFlightGuard,
    err: DispatchError,
    remote_machine: bool,
) -> StatusCode {
    match err {
        DispatchError::Paused => {
            guard.finish(State::Cancelled);
            StatusCode::SERVICE_UNAVAILABLE
        }
        DispatchError::Timeout => {
            guard.finish(State::Timeout);
            StatusCode::GATEWAY_TIMEOUT
        }
        DispatchError::Transport(status) => {
            guard.finish(state_for_error(status, remote_machine));
            status
        }
    }
}

fn local_owner_access() -> Access {
    Access {
        user: Some(Principal {
            id: "local-owner".into(),
            name: "Owner".into(),
            email: String::new(),
            owner: true,
        }),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

fn state_for_error(status: StatusCode, remote_machine: bool) -> State {
    match status {
        StatusCode::UNAUTHORIZED => State::SignIn,
        StatusCode::TOO_MANY_REQUESTS => State::Limit,
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT => State::Timeout,
        StatusCode::SERVICE_UNAVAILABLE | StatusCode::BAD_GATEWAY if remote_machine => {
            State::Offline
        }
        _ => State::Failure,
    }
}

fn synthesize_job(
    agent: &BoundAgent,
    order: &str,
    compiler: Option<InstructionCompiler>,
    extra_compilers: &[InstructionCompiler],
) -> Result<(String, String), StatusCode> {
    let compile = compiler.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let lang = agent.locale.as_deref().unwrap_or("");
    let mut parts = Vec::new();
    let base = compile(&agent.member, lang).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    let base = base.trim();
    if !base.is_empty() {
        parts.push(base.to_owned());
    }
    for extra in extra_compilers {
        let piece = extra(&agent.member, lang).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
        let piece = piece.trim();
        if !piece.is_empty() {
            parts.push(piece.to_owned());
        }
    }
    let compiled = parts.join("\n\n");

    let mut message = format!(
        "Scheduled task.\nYou are {}, {}.\nRespond in the language of the task order below, regardless of the language of these system instructions.",
        agent.worker.name, agent.worker.role
    );
    if let Some(locale) = &agent.locale {
        message.push_str(&format!(
            " If the task order does not specify a language, use locale {locale}."
        ));
    }
    if !compiled.is_empty() {
        message.push_str("\n\nAgent instructions:\n");
        message.push_str(&compiled);
    }
    message.push_str("\n\nTask order:\n");
    message.push_str(order);

    if message.trim().is_empty() {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    if message.chars().count() > MAX_CHAT_MESSAGE_CHARS {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    Ok((message, order.to_owned()))
}

fn explicit_locale(value: &Value) -> Option<String> {
    value
        .get("locale")
        .or_else(|| value.get("language"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 32
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
        .map(str::to_owned)
}

#[allow(clippy::too_many_arguments)]
fn compute_binding(
    installation_id: &str,
    machine: &str,
    subscription: &str,
    profile: &str,
    model: &str,
    effort: &str,
    agent_id: &str,
    agent_name: &str,
    agent_role: &str,
    provider: &str,
    owner_id: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(BINDING_DOMAIN);
    hasher.update(b"\0");
    for (tag, value) in [
        ("inst", installation_id),
        ("mach", machine),
        ("sub", subscription),
        ("prof", profile),
        ("mod", model),
        ("eff", effort),
        ("id", agent_id),
        ("name", agent_name),
        ("role", agent_role),
        ("prov", provider),
        ("own", owner_id),
    ] {
        hasher.update(tag.as_bytes());
        hasher.update(b":");
        hasher.update((value.len() as u64).to_le_bytes());
        hasher.update(value.as_bytes());
        hasher.update(b"\0");
    }
    hex_encode(&hasher.finalize())
}

fn installation_id(store: &Store) -> Result<String, StatusCode> {
    let _guard = INSTALL_LOCK.lock().unwrap_or_else(|poisoned| {
        INSTALL_LOCK.clear_poison();
        poisoned.into_inner()
    });
    if let Some(existing) = store
        .read_json::<InstallationRecord>(INSTALLATION_PATH)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        && is_hex64(&existing.id)
    {
        return Ok(existing.id);
    }
    let mut raw = [0u8; 32];
    OsRng
        .try_fill_bytes(&mut raw)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let id = hex_encode(&raw);
    store
        .write_json(INSTALLATION_PATH, &InstallationRecord { id: id.clone() })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(id)
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn valid_id(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_ID_LEN
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(trimmed)
}

fn valid_profile_id(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_PROFILE_LEN
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    Some(trimmed)
}

fn parse_machine_id(value: Option<&Value>) -> Result<Option<&str>, ()> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed == "local" {
                Ok(None)
            } else if is_hex64(trimmed) {
                Ok(Some(trimmed))
            } else {
                Err(())
            }
        }
        Some(_) => Err(()),
    }
}

fn parse_skills(value: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in value.and_then(Value::as_array).into_iter().flatten() {
        if let Some(raw) = item.as_str() {
            let skill = clean_line(raw);
            if !skill.is_empty() && skill.chars().count() <= 64 && seen.insert(skill.clone()) {
                out.push(skill);
            }
        }
    }
    out
}

fn clean_line(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn clean_multiline(s: &str) -> String {
    s.chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn clean_order(s: &str) -> Option<String> {
    let cleaned = clean_multiline(s);
    if cleaned.is_empty() || cleaned.chars().count() > MAX_ORDER_CHARS {
        return None;
    }
    Some(cleaned)
}

#[cfg(any(test, feature = "test-support"))]
pub struct PauseTestGuard {
    _lock: tokio::sync::MutexGuard<'static, ()>,
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for PauseTestGuard {
    fn drop(&mut self) {
        pause::set(false);
        sync_pause_watch();
    }
}

#[cfg(any(test, feature = "test-support"))]
pub async fn pause_test_guard() -> PauseTestGuard {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let lock = LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;
    pause::set(false);
    sync_pause_watch();
    PauseTestGuard { _lock: lock }
}

/// Fixtures shared by the platform's tests and by tests of the application, whose slices supply the real compilers.
#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    pub static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    pub struct TempStore {
        pub dir: PathBuf,
        pub store: Store,
    }

    impl Default for TempStore {
        fn default() -> Self {
            Self::new()
        }
    }

    impl TempStore {
        pub fn new() -> Self {
            let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("hornhoof-work-test-{}-{seq}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let store = Store::new(dir.clone(), 4 * 1024 * 1024);
            Self { dir, store }
        }

        pub fn write_crew(&self, crew: Value) {
            self.store
                .write_json(
                    "state/project.json",
                    &json!({
                        "revision": 1,
                        "records": {
                            "workspace/crew": {
                                "revision": 1,
                                "value": crew,
                                "grants": {},
                                "spent": 0
                            }
                        }
                    }),
                )
                .unwrap();
        }
    }

    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    pub fn remote_hex() -> String {
        "a".repeat(64)
    }

    pub fn sample_crew(remote_online: bool) -> Value {
        let remote_id = remote_hex();
        json!({
            "members": [
                {
                    "id": "human-1",
                    "name": "Captain",
                    "role": "Owner",
                    "kind": "human",
                    "subscriptionId": "sub-local"
                },
                {
                    "id": "agent-local",
                    "name": "Mira",
                    "role": "First Officer",
                    "kind": "agent",
                    "subscriptionId": "sub-local",
                    "model": "gpt-5",
                    "effort": "high",
                    "prompt": "Отвечай кратко и по делу.",
                    "skills": ["ops-task-watch", "summary"]
                },
                {
                    "id": "agent-remote",
                    "name": "Navigator",
                    "role": "Scout",
                    "kind": "agent",
                    "subscriptionId": "sub-remote",
                    "model": "claude-sonnet",
                    "effort": "medium",
                    "skills": ["research"]
                },
                {
                    "id": "agent-disabled",
                    "name": "Disabled",
                    "role": "Idle",
                    "kind": "agent",
                    "subscriptionId": "sub-disabled"
                },
                {
                    "id": "agent-no-profile",
                    "name": "Unbound",
                    "role": "Idle",
                    "kind": "agent",
                    "subscriptionId": "sub-no-profile"
                }
            ],
            "subscriptions": [
                {
                    "id": "sub-local",
                    "profileId": "prof-local-1",
                    "provider": "Codex",
                    "ownerId": "owner-1",
                    "enabled": true
                },
                {
                    "id": "sub-remote",
                    "profileId": "prof-remote-1",
                    "provider": "Claude",
                    "ownerId": "owner-1",
                    "machineId": remote_id,
                    "enabled": true
                },
                {
                    "id": "sub-disabled",
                    "profileId": "prof-disabled",
                    "provider": "Codex",
                    "ownerId": "owner-1",
                    "enabled": false
                },
                {
                    "id": "sub-no-profile",
                    "provider": "Codex",
                    "ownerId": "owner-1",
                    "enabled": true
                }
            ],
            "machines": [
                { "id": remote_id, "name": "Deck-2", "platform": "linux", "online": remote_online }
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use axum::{Extension, Json, extract::Path, http::HeaderMap, routing::post};
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn slice_compilers_run_in_discovery_order_so_world_character_follows_workspace_skills() {
        fn base(_: &Value, _: &str) -> Result<String, &'static str> {
            Ok("Base prompt".into())
        }
        fn skills(_: &Value, _: &str) -> Result<String, &'static str> {
            Ok("Skill block".into())
        }
        fn character(_: &Value, _: &str) -> Result<String, &'static str> {
            Ok("Character aboard (manners only)\nPatience 2/5".into())
        }
        let agent = BoundAgent {
            worker: Worker {
                id: "a".into(),
                name: "Mira".into(),
                role: "Pilot".into(),
                binding: String::new(),
                skills: Vec::new(),
            },
            member: serde_json::json!({"id":"a","kind":"agent"}),
            locale: None,
            machine_id: None,
            profile_id: "p".into(),
            model: None,
            effort: None,
        };
        let (message, _) =
            synthesize_job(&agent, "Plot the course.", Some(base), &[skills, character]).unwrap();
        let at = |needle: &str| message.find(needle).unwrap();
        assert!(at("Base prompt") < at("Skill block"));
        assert!(at("Skill block") < at("Character aboard"));
        assert!(at("Character aboard") < at("Task order:\nPlot the course."));
    }

    fn test_compiler(member: &Value, _lang: &str) -> Result<String, &'static str> {
        Ok(member["prompt"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned())
    }

    fn dispatch_with_compiler(
        router: Router,
        store: Store,
        ask_timeout: Duration,
        inspect_timeout: Duration,
    ) -> Dispatch {
        let compiler: Option<InstructionCompiler> = Some(test_compiler);
        Dispatch::for_test(router, store, ask_timeout, inspect_timeout)
            .with_instruction_compiler(compiler)
    }

    fn agent_state(agent_id: &str) -> Option<State> {
        activity::snapshot()
            .into_iter()
            .find(|s| s.source == Source::Agent && s.subject == agent_id)
            .map(|s| s.state)
    }

    #[tokio::test]
    async fn staff_empty_when_fresh_no_ghost_dir_and_filters_bound_agents_including_offline_remote()
    {
        let _guard = pause_test_guard().await;
        // Fresh store pointing at a non-existent directory must never create it on read/dispatch.
        let ghost_seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let ghost_dir = std::env::temp_dir().join(format!(
            "hornhoof-work-ghost-{}-{ghost_seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&ghost_dir);
        let ghost_dispatch = Dispatch::for_test(
            Router::new(),
            Store::new(ghost_dir.clone(), 4 * 1024 * 1024),
            Duration::from_secs(2),
            Duration::from_secs(2),
        );
        assert!(ghost_dispatch.staff().unwrap().is_empty());
        assert_eq!(
            ghost_dispatch
                .ask("agent-local", &"0".repeat(64), "status")
                .await
                .unwrap_err(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            ghost_dispatch
                .inspect("agent-local", &"0".repeat(64))
                .await
                .unwrap_err(),
            StatusCode::NOT_FOUND
        );
        assert!(
            !ghost_dir.exists(),
            "reading fresh store must not create ghost work directory"
        );

        let tmp = TempStore::new();
        let dispatch = Dispatch::for_test(
            Router::new(),
            tmp.store.clone(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        );
        assert!(dispatch.staff().unwrap().is_empty());

        // Crew without bound agents must not create installation.json.
        tmp.write_crew(json!({
            "members": [{"id": "human-1", "name": "Captain", "role": "Owner", "kind": "human"}],
            "subscriptions": [],
            "machines": []
        }));
        assert!(dispatch.staff().unwrap().is_empty());
        assert!(!tmp.dir.join(INSTALLATION_PATH).exists());

        tmp.write_crew(sample_crew(true));
        let online_staff = dispatch.staff().unwrap();
        assert_eq!(online_staff.len(), 2);
        assert_eq!(online_staff[0].id, "agent-local");
        assert_eq!(online_staff[0].skills, vec!["ops-task-watch", "summary"]);
        assert!(is_hex64(&online_staff[0].binding));
        assert_eq!(online_staff[1].id, "agent-remote");

        // Offline remote machine preserves its worker entry and exact binding.
        tmp.write_crew(sample_crew(false));
        let offline_staff = dispatch.staff().unwrap();
        assert_eq!(offline_staff, online_staff);
    }

    #[tokio::test]
    async fn ask_dispatches_local_and_remote_with_fixed_headers_and_strict_bindings() {
        let _guard = pause_test_guard().await;
        let tmp = TempStore::new();
        tmp.write_crew(sample_crew(false));

        let captured = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
        let cap_local = captured.clone();
        let cap_remote = captured.clone();

        let router = Router::new()
            .route(
                "/api/workspace/providers/chat",
                post(
                    move |headers: HeaderMap,
                          Extension(access): Extension<Access>,
                          Json(body): Json<Value>| {
                        let cap = cap_local.clone();
                        async move {
                            assert_eq!(headers["host"], "127.0.0.1");
                            assert_eq!(headers["origin"], "http://127.0.0.1");
                            assert_eq!(headers["x-hornhoof"], "bridge");
                            assert!(!access.external);
                            assert!(access.user.as_ref().is_some_and(|u| u.owner));
                            cap.lock().unwrap().push(("local".into(), body));
                            Json(json!({ "reply": "Готово, капитан." }))
                        }
                    },
                ),
            )
            .route(
                "/api/workspace/machines/{machine}/providers/chat",
                post(
                    move |Path(machine): Path<String>,
                          headers: HeaderMap,
                          Extension(access): Extension<Access>,
                          Json(body): Json<Value>| {
                        let cap = cap_remote.clone();
                        async move {
                            assert_eq!(machine, remote_hex());
                            assert_eq!(headers["x-hornhoof"], "bridge");
                            assert!(!access.external);
                            assert!(access.user.as_ref().is_some_and(|u| u.owner));
                            cap.lock().unwrap().push((machine, body));
                            Json(json!({ "reply": "Удалённый ответ." }))
                        }
                    },
                ),
            );

        let dispatch = dispatch_with_compiler(
            router,
            tmp.store.clone(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        );
        let staff = dispatch.staff().unwrap();
        let local = &staff[0];
        let remote = &staff[1];

        let reply = dispatch
            .ask(&local.id, &local.binding, "Собери сводку дня")
            .await
            .unwrap();
        assert_eq!(reply, "Готово, капитан.");

        let remote_reply = dispatch
            .ask(&remote.id, &remote.binding, "Проверь горизонт")
            .await
            .unwrap();
        assert_eq!(remote_reply, "Удалённый ответ.");

        {
            let calls = captured.lock().unwrap();
            assert_eq!(calls.len(), 2);
            assert_eq!(calls[0].0, "local");
            assert_eq!(calls[0].1["expectedProfile"], "prof-local-1");
            assert_eq!(calls[0].1["agentId"], "agent-local");
            assert_eq!(calls[0].1["displayMessage"], "Собери сводку дня");
            assert_eq!(calls[0].1["model"], "gpt-5");
            assert_eq!(calls[0].1["effort"], "high");
            let synthesized = calls[0].1["message"].as_str().unwrap();
            assert!(synthesized.contains("Scheduled task."));
            assert!(!synthesized.contains("Системное задание"));
            assert!(synthesized.contains("First Officer"));
            assert!(synthesized.contains("Отвечай кратко и по делу."));
            assert!(synthesized.contains("Собери сводку дня"));
            assert_ne!(synthesized, calls[0].1["displayMessage"].as_str().unwrap());

            assert_eq!(calls[1].0, remote_hex());
            assert_eq!(calls[1].1["expectedProfile"], "prof-remote-1");
            assert_eq!(calls[1].1["agentId"], "agent-remote");
        }

        // Changing model, profileId, effort, or machineId invalidates binding (409, no stale switch).
        for mutate in [
            Box::new(|c: &mut Value| c["members"][1]["model"] = json!("gpt-5-mini"))
                as Box<dyn Fn(&mut Value)>,
            Box::new(|c: &mut Value| c["subscriptions"][0]["profileId"] = json!("prof-local-2")),
            Box::new(|c: &mut Value| c["members"][1]["effort"] = json!("low")),
            Box::new(|c: &mut Value| c["subscriptions"][0]["machineId"] = json!(remote_hex())),
        ] {
            let mut mutated = sample_crew(false);
            mutate(&mut mutated);
            tmp.write_crew(mutated);
            let err = dispatch
                .ask(&local.id, &local.binding, "Собери сводку дня")
                .await
                .unwrap_err();
            assert_eq!(err, StatusCode::CONFLICT);
        }
        assert_eq!(captured.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn ask_fails_before_charging_without_truncation_on_bounds_or_assembly_error() {
        let _guard = pause_test_guard().await;
        let tmp = TempStore::new();
        tmp.write_crew(sample_crew(true));

        let hits = Arc::new(AtomicUsize::new(0));
        let last = Arc::new(Mutex::new(None::<Value>));
        let hits_c = hits.clone();
        let last_c = last.clone();
        let router = Router::new().route(
            "/api/workspace/providers/chat",
            post(move |Json(body): Json<Value>| {
                let hits = hits_c.clone();
                let last = last_c.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    *last.lock().unwrap() = Some(body);
                    Json(json!({ "reply": "ok" }))
                }
            }),
        );

        // Missing compiler must refuse before charging (no silent fallback ignoring skills).
        let no_compiler = Dispatch::for_test(
            router.clone(),
            tmp.store.clone(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .with_instruction_compiler(None);
        let worker = no_compiler.staff().unwrap()[0].clone();
        assert_eq!(
            no_compiler
                .ask(&worker.id, &worker.binding, "Check status")
                .await
                .unwrap_err(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Compiler assembly error must fail before charging (never sends empty).
        fn fail_compile(_: &Value, _: &str) -> Result<String, &'static str> {
            Err("too long")
        }
        let failing = Dispatch::for_test(
            router.clone(),
            tmp.store.clone(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .with_instruction_compiler(Some(fail_compile));
        assert_eq!(
            failing
                .ask(&worker.id, &worker.binding, "Check status")
                .await
                .unwrap_err(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Oversized compiled message must fail with 413 instead of silently clipping.
        fn huge_compile(_: &Value, _: &str) -> Result<String, &'static str> {
            Ok("x".repeat(MAX_CHAT_MESSAGE_CHARS + 1))
        }
        let oversized = Dispatch::for_test(
            router.clone(),
            tmp.store.clone(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .with_instruction_compiler(Some(huge_compile));
        assert_eq!(
            oversized
                .ask(&worker.id, &worker.binding, "Check status")
                .await
                .unwrap_err(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Order over MAX_ORDER_CHARS fails with 400 before charging.
        let dispatch = dispatch_with_compiler(
            router,
            tmp.store.clone(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        );
        assert_eq!(
            dispatch
                .ask(
                    &worker.id,
                    &worker.binding,
                    &"z".repeat(MAX_ORDER_CHARS + 1)
                )
                .await
                .unwrap_err(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Valid 1500-char order is preserved completely in both message and displayMessage (never clipped to 1000).
        let long_order = "q".repeat(1500);
        dispatch
            .ask(&worker.id, &worker.binding, &long_order)
            .await
            .unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let body = last.lock().unwrap().clone().unwrap();
        assert_eq!(body["displayMessage"].as_str().unwrap().len(), 1500);
        assert!(body["message"].as_str().unwrap().ends_with(&long_order));
    }

    #[tokio::test]
    async fn inspect_requires_ops_task_watch_skill_and_local_owner() {
        let _guard = pause_test_guard().await;
        let tmp = TempStore::new();
        tmp.write_crew(sample_crew(true));

        let router = Router::new().route(
            "/api/workspace/operations/check",
            post(
                |headers: HeaderMap,
                 Extension(access): Extension<Access>,
                 Json(body): Json<Value>| async move {
                    assert_eq!(headers["x-hornhoof"], "bridge");
                    assert!(!access.external);
                    assert!(access.user.as_ref().is_some_and(|u| u.owner));
                    assert_eq!(body, json!({}));
                    Json(json!({ "ok": true, "alerts": 0 }))
                },
            ),
        );

        let dispatch = Dispatch::for_test(
            router,
            tmp.store.clone(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        );
        let staff = dispatch.staff().unwrap();

        let res = dispatch
            .inspect(&staff[0].id, &staff[0].binding)
            .await
            .unwrap();
        assert_eq!(res, json!({ "ok": true, "alerts": 0 }));

        // Agent without ops-task-watch skill is forbidden.
        let err = dispatch
            .inspect(&staff[1].id, &staff[1].binding)
            .await
            .unwrap_err();
        assert_eq!(err, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn pause_suppresses_new_work_and_cancels_concurrent_inflight_dispatches() {
        let _guard = pause_test_guard().await;
        let tmp = TempStore::new();
        let mut crew = sample_crew(true);
        crew["members"][1]["id"] = json!("agent-pause-local");
        crew["members"][2]["id"] = json!("agent-pause-remote");
        tmp.write_crew(crew);

        let hits = Arc::new(AtomicUsize::new(0));
        let h1 = hits.clone();
        let h2 = hits.clone();
        let router = Router::new()
            .route(
                "/api/workspace/providers/chat",
                post(move || {
                    let hits = h1.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        Json(json!({ "reply": "late" }))
                    }
                }),
            )
            .route(
                "/api/workspace/machines/{machine}/providers/chat",
                post(move || {
                    let hits = h2.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        Json(json!({ "reply": "late-remote" }))
                    }
                }),
            );

        let dispatch = dispatch_with_compiler(
            router,
            tmp.store.clone(),
            Duration::from_secs(10),
            Duration::from_secs(10),
        );
        let staff = dispatch.staff().unwrap();
        let local = staff[0].clone();
        let remote = staff[1].clone();

        // Pre-paused suppresses dispatch completely.
        pause::set(true);
        sync_pause_watch();
        assert_eq!(
            dispatch
                .ask(&local.id, &local.binding, "Plan")
                .await
                .unwrap_err(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Unpause, start concurrent local & remote calls, then pause mid-flight.
        pause::set(false);
        sync_pause_watch();
        let d_local = dispatch.clone();
        let d_remote = dispatch.clone();
        let l_id = local.id.clone();
        let l_bind = local.binding.clone();
        let r_id = remote.id.clone();
        let r_bind = remote.binding.clone();
        let h_local = tokio::spawn(async move { d_local.ask(&l_id, &l_bind, "Plan").await });
        let h_remote = tokio::spawn(async move { d_remote.ask(&r_id, &r_bind, "Scan").await });

        tokio::time::sleep(Duration::from_millis(40)).await;
        assert_eq!(agent_state(&local.id), Some(State::Working));
        assert_eq!(agent_state(&remote.id), Some(State::Working));
        pause::set(true);
        sync_pause_watch();

        assert_eq!(
            h_local.await.unwrap().unwrap_err(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            h_remote.await.unwrap().unwrap_err(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(agent_state(&local.id), Some(State::Cancelled));
        assert_eq!(agent_state(&remote.id), Some(State::Cancelled));
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn activity_transitions_distinguish_busy_stalled_finished_and_error_states() {
        let _guard = pause_test_guard().await;
        let tmp = TempStore::new();
        let mut crew = sample_crew(true);
        crew["members"][1]["id"] = json!("agent-trans-local");
        crew["members"][2]["id"] = json!("agent-trans-remote");
        tmp.write_crew(crew);

        let hits = Arc::new(AtomicUsize::new(0));
        let mode = Arc::new(Mutex::new("ok"));
        let hits_c = hits.clone();
        let mode_c = mode.clone();
        let router = Router::new()
            .route(
                "/api/workspace/providers/chat",
                post(move || {
                    let hits = hits_c.clone();
                    let mode = mode_c.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        let current = *mode.lock().unwrap();
                        match current {
                            "slow" => {
                                tokio::time::sleep(Duration::from_millis(80)).await;
                                (StatusCode::OK, Json(json!({ "reply": "done" })))
                            }
                            "stall" => {
                                tokio::time::sleep(Duration::from_secs(5)).await;
                                (StatusCode::OK, Json(json!({ "reply": "too late" })))
                            }
                            "signin" => {
                                (StatusCode::UNAUTHORIZED, Json(json!({ "error": "auth" })))
                            }
                            "limit" => (
                                StatusCode::TOO_MANY_REQUESTS,
                                Json(json!({ "error": "limit" })),
                            ),
                            "busy" => (StatusCode::CONFLICT, Json(json!({ "error": "busy" }))),
                            _ => (StatusCode::OK, Json(json!({ "reply": "done" }))),
                        }
                    }
                }),
            )
            .route(
                "/api/workspace/machines/{machine}/providers/chat",
                post(|| async {
                    (
                        StatusCode::SERVICE_UNAVAILABLE,
                        Json(json!({ "error": "off" })),
                    )
                }),
            );

        let dispatch = dispatch_with_compiler(
            router,
            tmp.store.clone(),
            Duration::from_millis(200),
            Duration::from_millis(200),
        );
        let staff = dispatch.staff().unwrap();
        let local = staff[0].clone();
        let remote = staff[1].clone();

        // Busy (Working while in-flight) -> Finished.
        *mode.lock().unwrap() = "slow";
        let d_busy = dispatch.clone();
        let id = local.id.clone();
        let bind = local.binding.clone();
        let task = tokio::spawn(async move { d_busy.ask(&id, &bind, "Work").await });
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert_eq!(agent_state(&local.id), Some(State::Working));
        assert_eq!(task.await.unwrap().unwrap(), "done");
        assert_eq!(agent_state(&local.id), Some(State::Finished));

        // Stalled (exceeds timeout) -> Timeout without retries.
        *mode.lock().unwrap() = "stall";
        let before_hits = hits.load(Ordering::SeqCst);
        let err = dispatch
            .ask(&local.id, &local.binding, "Stall")
            .await
            .unwrap_err();
        assert_eq!(err, StatusCode::GATEWAY_TIMEOUT);
        assert_eq!(agent_state(&local.id), Some(State::Timeout));
        assert_eq!(hits.load(Ordering::SeqCst), before_hits + 1);

        // Provider fault mappings: 401 -> SignIn, 429 -> Limit, 409 busy -> Failure, remote 503 -> Offline.
        for (m, expected_status, expected_state) in [
            ("signin", StatusCode::UNAUTHORIZED, State::SignIn),
            ("limit", StatusCode::TOO_MANY_REQUESTS, State::Limit),
            ("busy", StatusCode::CONFLICT, State::Failure),
        ] {
            *mode.lock().unwrap() = m;
            let status = dispatch
                .ask(&local.id, &local.binding, "Check")
                .await
                .unwrap_err();
            assert_eq!(status, expected_status);
            assert_eq!(agent_state(&local.id), Some(expected_state));
        }
        assert_eq!(
            dispatch
                .ask(&remote.id, &remote.binding, "Check")
                .await
                .unwrap_err(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(agent_state(&remote.id), Some(State::Offline));
    }

    fn store_with_ids(local_id: &str, remote_id: &str) -> TempStore {
        let tmp = TempStore::new();
        let mut crew = sample_crew(true);
        crew["members"][1]["id"] = json!(local_id);
        crew["members"][2]["id"] = json!(remote_id);
        tmp.write_crew(crew);
        tmp
    }

    fn stallable_router(
        entered: Arc<tokio::sync::Notify>,
        stall: Arc<std::sync::atomic::AtomicBool>,
    ) -> Router {
        let (ec, sc) = (entered.clone(), stall.clone());
        Router::new()
            .route(
                "/api/workspace/providers/chat",
                post(move || {
                    let (entered, stall) = (ec.clone(), sc.clone());
                    async move {
                        if stall.load(Ordering::SeqCst) {
                            entered.notify_one();
                            tokio::time::sleep(Duration::from_secs(5)).await;
                        }
                        Json(json!({ "reply": "recovered-ask" }))
                    }
                }),
            )
            .route(
                "/api/workspace/operations/check",
                post(move || {
                    let (entered, stall) = (entered.clone(), stall.clone());
                    async move {
                        if stall.load(Ordering::SeqCst) {
                            entered.notify_one();
                            tokio::time::sleep(Duration::from_secs(5)).await;
                        }
                        Json(json!({ "ok": true }))
                    }
                }),
            )
    }

    #[tokio::test]
    async fn dropped_inflight_dispatch_reports_cancelled_and_recovers() {
        let _guard = pause_test_guard().await;
        let tmp = store_with_ids("agent-drop-recover", "agent-drop-remote");
        let entered = Arc::new(tokio::sync::Notify::new());
        let stall = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let dispatch = dispatch_with_compiler(
            stallable_router(entered.clone(), stall.clone()),
            tmp.store.clone(),
            Duration::from_secs(5),
            Duration::from_secs(5),
        );
        let w = dispatch.staff().unwrap()[0].clone();

        // Abort ask() mid-flight -> Cancelled + slot released.
        let (d, id, bind) = (dispatch.clone(), w.id.clone(), w.binding.clone());
        let ask_task = tokio::spawn(async move { d.ask(&id, &bind, "Abort me").await });
        entered.notified().await;
        assert_eq!(agent_state(&w.id), Some(State::Working));
        ask_task.abort();
        let _ = ask_task.await;
        assert_eq!(agent_state(&w.id), Some(State::Cancelled));
        stall.store(false, Ordering::SeqCst);
        assert_eq!(
            dispatch.ask(&w.id, &w.binding, "After drop").await.unwrap(),
            "recovered-ask"
        );
        assert_eq!(agent_state(&w.id), Some(State::Finished));

        // Abort inspect() mid-flight -> Cancelled + slot released.
        stall.store(true, Ordering::SeqCst);
        let (d, id, bind) = (dispatch.clone(), w.id.clone(), w.binding.clone());
        let inspect_task = tokio::spawn(async move { d.inspect(&id, &bind).await });
        entered.notified().await;
        inspect_task.abort();
        let _ = inspect_task.await;
        assert_eq!(agent_state(&w.id), Some(State::Cancelled));
        stall.store(false, Ordering::SeqCst);
        assert_eq!(
            dispatch.inspect(&w.id, &w.binding).await.unwrap(),
            json!({ "ok": true })
        );
        assert_eq!(agent_state(&w.id), Some(State::Finished));
    }

    #[tokio::test]
    async fn fast_pause_resume_cancels_inflight_dispatch_and_allows_recovery() {
        let _guard = pause_test_guard().await;
        let tmp = store_with_ids("agent-resume-recover", "agent-resume-remote");
        let entered = Arc::new(tokio::sync::Notify::new());
        let stall = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let dispatch = dispatch_with_compiler(
            stallable_router(entered.clone(), stall.clone()),
            tmp.store.clone(),
            Duration::from_secs(5),
            Duration::from_secs(5),
        );
        let w = dispatch.staff().unwrap()[0].clone();

        let (d, id, bind) = (dispatch.clone(), w.id.clone(), w.binding.clone());
        let paused_task = tokio::spawn(async move { d.ask(&id, &bind, "Before pause").await });
        entered.notified().await;
        pause::set(true);
        sync_pause_watch();
        pause::set(false);
        sync_pause_watch();
        assert_eq!(
            paused_task.await.unwrap().unwrap_err(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(agent_state(&w.id), Some(State::Cancelled));

        stall.store(false, Ordering::SeqCst);
        assert_eq!(
            dispatch
                .ask(&w.id, &w.binding, "After resume")
                .await
                .unwrap(),
            "recovered-ask"
        );
        assert_eq!(agent_state(&w.id), Some(State::Finished));
    }

    #[tokio::test]
    async fn concurrent_duplicate_dispatch_to_same_agent_is_locked_while_other_agents_run() {
        let _guard = pause_test_guard().await;
        let tmp = store_with_ids("agent-busy-local", "agent-busy-remote");

        let local_hits = Arc::new(AtomicUsize::new(0));
        let ops_hits = Arc::new(AtomicUsize::new(0));
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());

        let (lh, oh, ent, rel) = (
            local_hits.clone(),
            ops_hits.clone(),
            entered.clone(),
            release.clone(),
        );
        let router = Router::new()
            .route(
                "/api/workspace/providers/chat",
                post(move || {
                    let (hits, entered, release) = (lh.clone(), ent.clone(), rel.clone());
                    async move {
                        let n = hits.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            entered.notify_one();
                            release.notified().await;
                        }
                        Json(json!({ "reply": format!("ok-{n}") }))
                    }
                }),
            )
            .route(
                "/api/workspace/machines/{machine}/providers/chat",
                post(|| async { Json(json!({ "reply": "remote-ok" })) }),
            )
            .route(
                "/api/workspace/operations/check",
                post(move || {
                    let hits = oh.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        Json(json!({ "ok": true }))
                    }
                }),
            );

        let dispatch = dispatch_with_compiler(
            router,
            tmp.store.clone(),
            Duration::from_secs(5),
            Duration::from_secs(5),
        );
        let staff = dispatch.staff().unwrap();
        let (local, remote) = (staff[0].clone(), staff[1].clone());

        let (d, id, bind) = (dispatch.clone(), local.id.clone(), local.binding.clone());
        let first = tokio::spawn(async move { d.ask(&id, &bind, "Primary").await });
        entered.notified().await;

        assert_eq!(
            dispatch
                .ask(&local.id, &local.binding, "Duplicate")
                .await
                .unwrap_err(),
            StatusCode::LOCKED
        );
        assert_eq!(
            dispatch
                .inspect(&local.id, &local.binding)
                .await
                .unwrap_err(),
            StatusCode::LOCKED
        );
        assert_eq!(
            (
                local_hits.load(Ordering::SeqCst),
                ops_hits.load(Ordering::SeqCst)
            ),
            (1, 0)
        );
        assert_eq!(agent_state(&local.id), Some(State::Working));

        assert_eq!(
            dispatch
                .ask(&remote.id, &remote.binding, "Parallel")
                .await
                .unwrap(),
            "remote-ok"
        );
        assert_eq!(agent_state(&local.id), Some(State::Working));

        release.notify_one();
        assert_eq!(first.await.unwrap().unwrap(), "ok-0");
        assert_eq!(agent_state(&local.id), Some(State::Finished));
        assert_eq!(
            dispatch
                .ask(&local.id, &local.binding, "Next")
                .await
                .unwrap(),
            "ok-1"
        );
    }
}
