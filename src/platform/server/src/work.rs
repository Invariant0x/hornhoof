//! Internal in-process worker dispatch for scheduled and operations tasks.
//! Never exposes external HTTP routes or credential payloads.

pub mod confine;
pub mod module_runner;
pub mod stopping;

use crate::{documents, facts::Seat, storage::Store};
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
    collections::HashSet,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::sync::watch;
use tower::ServiceExt;

const INSTALLATION_PATH: &str = "state/installation.json";
const BINDING_DOMAIN: &[u8] = b"hornhoof/work/binding/v1";
const MAX_ID_LEN: usize = 128;
const MAX_PROFILE_LEN: usize = 64;
const MAX_ORDER_CHARS: usize = 2_000;
const MAX_CHAT_MESSAGE_CHARS: usize = 16_000;
const MAX_CHAT_HISTORY: usize = 200;
const MAX_REQUEST_ID_LEN: usize = 80;
const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
const MAX_RESPONSE_BYTES: usize = 512 * 1024;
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

/// What permissions of an agent are bound to, not necessarily what it runs on now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentBinding {
    pub binding: String,
    pub subscription_id: String,
    pub profile_id: String,
    pub machine_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatTurn {
    pub role: ChatRole,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeliveryError {
    Status(StatusCode),
    OwnerAction(Option<String>),
    /// A turn that did not start and says why (409 with `reason`): no model was asked. A busy line gives none.
    Refused(String),
    /// Dispatch had begun. Retrying automatically could repeat a paid request.
    Interrupted,
    /// Whoever ran the turn says it was broken off and what came of it is not known (409 `outcome_unknown`).
    Lost,
}

impl DeliveryError {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Status(status) => *status,
            Self::OwnerAction(_) | Self::Refused(_) | Self::Lost => StatusCode::CONFLICT,
            Self::Interrupted => StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

/// Whose turn on a task a letter asks for: the executor's work in the task's copy, or the reviewer's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskTurn {
    Work,
    Review,
}

/// What a turn on a task answered: its text and, of a work turn, what became of the hand-in.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskReply {
    pub text: String,
    pub hand_in: Option<Value>,
}

#[derive(Clone)]
pub struct Dispatch {
    router: Router,
    store: Store,
    publication: Publication,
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
        if !self.finished {
            activity::report(Source::Agent, &self.subject, State::Cancelled);
        }
        let mut active = self
            .in_flight
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        active.remove(&self.subject);
    }
}

#[derive(Deserialize, Serialize)]
struct InstallationRecord {
    id: String,
}

struct BoundAgent {
    worker: Worker,
    member: Value,
    locale: Option<String>,
    machine_id: Option<String>,
    profile_id: String,
    /// What `binding` was computed from: the subscription the crew bound it to, otherwise the current one.
    bound_subscription: String,
    bound_profile: String,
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

impl Dispatch {
    fn extra_instruction_compilers() -> Vec<InstructionCompiler> {
        crate::catalog::get().secondary_compilers()
    }

    pub fn new(router: Router, publication: Publication) -> Self {
        Self {
            router,
            store: Store::configured(),
            publication,
            compile_instructions: crate::catalog::get().primary_compiler(),
            extra_compilers: Self::extra_instruction_compilers(),
            in_flight: Arc::default(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(router: Router, store: Store) -> Self {
        Self {
            router,
            store,
            publication: Publication::default(),
            compile_instructions: crate::catalog::get().primary_compiler(),
            extra_compilers: Self::extra_instruction_compilers(),
            in_flight: Arc::default(),
        }
    }

    pub fn publication(&self) -> Publication {
        self.publication.clone()
    }

    /// The checked port of this application for background work, which has no incoming request to take a `Port`
    /// from: the same `Port` an HTTP handler gets, over the router this dispatch was built with. A call the owner
    /// slice did not declare in its `Facts::ports`, or made as someone the declaration does not allow, is refused.
    pub fn port(&self) -> crate::ports::Port {
        crate::ports::Port::new(self.router.clone())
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

    /// Returns the active binding tuple and hex64 binding token for a bound agent,
    /// using the single `crew_snapshot` binding rule. Missing, unbound, or human ids yield `Ok(None)`.
    #[allow(dead_code)]
    pub fn bound_agent(&self, agent: &str) -> Result<Option<AgentBinding>, StatusCode> {
        let Some(agent_id) = valid_id(agent) else {
            return Ok(None);
        };
        Ok(self
            .load_agents()?
            .into_iter()
            .find(|a| a.worker.id == agent_id)
            .map(|a| AgentBinding {
                binding: a.worker.binding,
                subscription_id: a.bound_subscription,
                profile_id: a.bound_profile,
                machine_id: a.machine_id,
            }))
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

        let body = build_chat_body(&bound, &message, &display_message, &[], None, None)?;
        if pause::paused_since(generation) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }

        self.send_chat(&bound, body, generation, false)
            .await
            .map(|reply| reply.text)
            .map_err(|err| err.status())
    }

    /// Delivers a conversation turn with explicit `request_id` and public `history`,
    /// without the scheduled-task prefix. Distinguishes `409 owner_action_required` from plain `409`.
    #[allow(dead_code)]
    pub async fn deliver(
        &self,
        agent: &str,
        binding: &str,
        text: &str,
        history: &[ChatTurn],
        request_id: &str,
    ) -> Result<String, DeliveryError> {
        self.deliver_with_context(agent, binding, text, history, request_id, "")
            .await
    }

    /// Private instructions belong only to the model input. The displayed message and
    /// public history keep the original text for both local and remote profiles.
    pub async fn deliver_with_context(
        &self,
        agent: &str,
        binding: &str,
        text: &str,
        history: &[ChatTurn],
        request_id: &str,
        context: &str,
    ) -> Result<String, DeliveryError> {
        self.deliver_turn(agent, binding, text, history, request_id, context, None)
            .await
            .map(|reply| reply.text)
    }

    /// A letter that is a turn on a task: it names the task and whose turn it is, and answers with the hand-in
    /// beside the text.
    #[allow(clippy::too_many_arguments)]
    pub async fn deliver_task(
        &self,
        agent: &str,
        binding: &str,
        text: &str,
        history: &[ChatTurn],
        request_id: &str,
        context: &str,
        task: (&str, TaskTurn),
    ) -> Result<TaskReply, DeliveryError> {
        self.deliver_turn(
            agent,
            binding,
            text,
            history,
            request_id,
            context,
            Some(task),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn deliver_turn(
        &self,
        agent: &str,
        binding: &str,
        text: &str,
        history: &[ChatTurn],
        request_id: &str,
        context: &str,
        task: Option<(&str, TaskTurn)>,
    ) -> Result<TaskReply, DeliveryError> {
        let generation = pause::epoch();
        if pause::paused_since(generation) {
            return Err(DeliveryError::Status(StatusCode::SERVICE_UNAVAILABLE));
        }

        let agent_id = valid_id(agent).ok_or(DeliveryError::Status(StatusCode::BAD_REQUEST))?;
        if !is_hex64(binding) {
            return Err(DeliveryError::Status(StatusCode::BAD_REQUEST));
        }
        let req_id =
            valid_request_id(request_id).ok_or(DeliveryError::Status(StatusCode::BAD_REQUEST))?;
        let cleaned_text =
            clean_chat_text(text).ok_or(DeliveryError::Status(StatusCode::BAD_REQUEST))?;
        let history_json =
            clean_chat_history(history).ok_or(DeliveryError::Status(StatusCode::BAD_REQUEST))?;

        let bound = self
            .resolve_bound(agent_id, binding)
            .map_err(DeliveryError::Status)?;
        let input = if context.is_empty() {
            cleaned_text.clone()
        } else {
            let context =
                clean_chat_text(context).ok_or(DeliveryError::Status(StatusCode::BAD_REQUEST))?;
            format!("{context}\n\n{cleaned_text}")
        };
        let message = self
            .store
            .scoped(|| {
                synthesize_delivery(
                    &bound,
                    &input,
                    self.compile_instructions,
                    &self.extra_compilers,
                )
            })
            .map_err(DeliveryError::Status)?;

        let body = build_chat_body(
            &bound,
            &message,
            &cleaned_text,
            &history_json,
            Some(req_id),
            task,
        )
        .map_err(DeliveryError::Status)?;
        if pause::paused_since(generation) {
            return Err(DeliveryError::Status(StatusCode::SERVICE_UNAVAILABLE));
        }

        self.send_chat(&bound, body, generation, true).await
    }

    async fn send_chat(
        &self,
        bound: &BoundAgent,
        body: String,
        generation: u64,
        detect_owner_action: bool,
    ) -> Result<TaskReply, DeliveryError> {
        let uri = match &bound.machine_id {
            None => agent_chat_route(),
            Some(machine_id) => agent_chat_route_remote().replace("{machine}", machine_id),
        };
        if uri.is_empty() {
            return Err(DeliveryError::Status(StatusCode::SERVICE_UNAVAILABLE));
        }
        let remote_machine = bound.machine_id.is_some();

        let guard = InFlightGuard::try_start(&self.in_flight, &bound.worker.id)
            .ok_or(DeliveryError::Status(StatusCode::LOCKED))?;
        let outcome = self.send_internal(&uri, body, generation, None).await;

        match outcome {
            Ok((status, bytes)) => {
                if pause::paused_since(generation) {
                    guard.finish(State::Cancelled);
                    return Err(DeliveryError::Interrupted);
                }
                if !status.is_success() {
                    if detect_owner_action
                        && status == StatusCode::CONFLICT
                        && let Some(kind) = parse_owner_action(&bytes)
                    {
                        guard.finish(State::Waiting);
                        return Err(DeliveryError::OwnerAction(kind));
                    }
                    guard.finish(state_for_error(status, remote_machine));
                    if status == StatusCode::CONFLICT && lost_turn(&bytes) {
                        return Err(DeliveryError::Lost);
                    }
                    if status == StatusCode::CONFLICT
                        && let Some(why) = parse_refusal(&bytes)
                    {
                        return Err(DeliveryError::Refused(why));
                    }
                    // Only an explicit refusal before model execution is safe to repeat.
                    if status == StatusCode::SERVICE_UNAVAILABLE
                        && !serde_json::from_slice::<Value>(&bytes)
                            .is_ok_and(|v| v["error"] == pause::REFUSED_MESSAGE)
                    {
                        return Err(DeliveryError::Interrupted);
                    }
                    return Err(DeliveryError::Status(status));
                }
                let Some(reply) = parse_chat_reply(&bytes) else {
                    guard.finish(State::Failure);
                    return Err(DeliveryError::Status(StatusCode::BAD_GATEWAY));
                };
                if pause::paused_since(generation) {
                    guard.finish(State::Cancelled);
                    return Err(DeliveryError::Interrupted);
                }
                guard.finish(State::Finished);
                Ok(reply)
            }
            Err(DispatchError::Paused) => {
                guard.finish(State::Cancelled);
                Err(DeliveryError::Interrupted)
            }
            Err(err) => Err(DeliveryError::Status(finish_dispatch_error(
                guard,
                err,
                remote_machine,
            ))),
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

        let mut install_id: Option<String> = None;
        let mut seen = HashSet::new();
        let mut bound = Vec::new();
        for member in &crew.members {
            let Some(id) = agent_id(member) else {
                continue;
            };
            if !seen.insert(id.to_owned()) {
                continue;
            }
            let Some(Seat {
                name,
                role,
                machine_id,
                subscription,
                bound: other,
            }) = crate::catalog::get().seat(&crew, member)
            else {
                continue;
            };
            let model = model_of(member.get("model"));
            let effort = effort_of(member.get("effort"));
            let locale = explicit_locale(member).or_else(|| crew.locale.clone());
            let skills = parse_skills(member.get("skills"));

            let install = match install_id.as_deref() {
                Some(id) => id,
                None => install_id.insert(installation_id(&self.store)?).as_str(),
            };
            // The owner of the crew may bind an agent's permissions to another subscription of it than the
            // one it runs on, with a model and effort of their own (`boundModel`, `boundEffort`).
            let (as_model, as_effort) = match &other {
                Some(_) => (
                    model_of(member.get("boundModel")),
                    effort_of(member.get("boundEffort")),
                ),
                None => (model.clone(), effort.clone()),
            };
            let bound_to = other.as_ref().unwrap_or(&subscription);
            let binding = compute_binding(
                install,
                machine_id.as_deref().unwrap_or("local"),
                &bound_to.id,
                &bound_to.profile_id,
                as_model.as_deref().unwrap_or(""),
                as_effort.as_deref().unwrap_or(""),
                id,
                &name,
                &role,
                &bound_to.provider,
                &bound_to.owner_id,
            );

            let bound_subscription = bound_to.id.clone();
            let bound_profile = bound_to.profile_id.clone();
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
                profile_id: subscription.profile_id,
                bound_subscription,
                bound_profile,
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
        limit: Option<Duration>,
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

        // A turn has no term (`None`); only a look at a binding does.
        let deadline = async {
            match limit {
                Some(limit) => tokio::time::sleep(limit).await,
                None => std::future::pending().await,
            }
        };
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

/// What a turn taken from the tab gets from the server: the blocks of the slices that ask for it.
pub fn tab_instructions(member: &Value) -> Vec<String> {
    crate::catalog::get().tab_instructions(member, "en")
}

fn compile_instructions_text(
    agent: &BoundAgent,
    compiler: Option<InstructionCompiler>,
    extra_compilers: &[InstructionCompiler],
) -> Result<String, StatusCode> {
    // The reply locale is independent of the language of built-in instructions.
    let lang = "en";
    let mut parts = Vec::new();
    if let Some(compile) = compiler {
        let base = compile(&agent.member, lang).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
        let base = base.trim();
        if !base.is_empty() {
            parts.push(base.to_owned());
        }
    }
    for extra in extra_compilers {
        let piece = extra(&agent.member, lang).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
        let piece = piece.trim();
        if !piece.is_empty() {
            parts.push(piece.to_owned());
        }
    }
    Ok(parts.join("\n\n"))
}

fn synthesize_delivery(
    agent: &BoundAgent,
    text: &str,
    compiler: Option<InstructionCompiler>,
    extra_compilers: &[InstructionCompiler],
) -> Result<String, StatusCode> {
    let compiled = compile_instructions_text(agent, compiler, extra_compilers)?;
    let message = if compiled.is_empty() {
        text.to_owned()
    } else {
        format!("{compiled}\n\n{text}")
    };
    if message.chars().count() > MAX_CHAT_MESSAGE_CHARS {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    Ok(message)
}

fn build_chat_body(
    bound: &BoundAgent,
    message: &str,
    display_message: &str,
    history: &[Value],
    request_id: Option<&str>,
    task: Option<(&str, TaskTurn)>,
) -> Result<String, StatusCode> {
    let mut payload = Map::new();
    payload.insert("expectedProfile".into(), json!(bound.profile_id));
    payload.insert("agentId".into(), json!(bound.worker.id));
    payload.insert("message".into(), json!(message));
    payload.insert("displayMessage".into(), json!(display_message));
    payload.insert("history".into(), Value::Array(history.to_vec()));
    if let Some(id) = request_id {
        payload.insert("requestId".into(), json!(id));
    }
    if let Some((id, turn)) = task {
        let turn = match turn {
            TaskTurn::Work => "work",
            TaskTurn::Review => "review",
        };
        payload.insert("taskId".into(), json!(id));
        payload.insert("taskTurn".into(), json!(turn));
    }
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
    Ok(body)
}

fn parse_chat_reply(bytes: &[u8]) -> Option<TaskReply> {
    let mut parsed = serde_json::from_slice::<Value>(bytes).ok()?;
    let text = parsed
        .get("reply")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let hand_in = parsed.get_mut("handIn").map(Value::take);
    Some(TaskReply { text, hand_in })
}

fn parse_owner_action(bytes: &[u8]) -> Option<Option<String>> {
    let parsed = serde_json::from_slice::<Value>(bytes).ok()?;
    if parsed.get("error").and_then(Value::as_str) != Some("owner_action_required") {
        return None;
    }
    let kind = parsed
        .get("kind")
        .and_then(Value::as_str)
        .filter(|k| matches!(*k, "trust" | "login" | "terms" | "other"))
        .map(str::to_owned);
    Some(kind)
}

fn parse_refusal(bytes: &[u8]) -> Option<String> {
    let parsed = serde_json::from_slice::<Value>(bytes).ok()?;
    let why = parsed.get("reason").and_then(Value::as_str)?;
    app_core::protocol::valid_refusal_code(why).then(|| why.to_owned())
}

fn lost_turn(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes).is_ok_and(|v| v["code"] == "outcome_unknown")
}

fn synthesize_job(
    agent: &BoundAgent,
    order: &str,
    compiler: Option<InstructionCompiler>,
    extra_compilers: &[InstructionCompiler],
) -> Result<(String, String), StatusCode> {
    let _ = compiler.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let compiled = compile_instructions_text(agent, compiler, extra_compilers)?;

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

pub fn is_hex64(s: &str) -> bool {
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

pub fn valid_id(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_ID_LEN
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(trimmed)
}

pub fn valid_profile_id(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_PROFILE_LEN
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    Some(trimmed)
}

/// Where an agent of the crew runs, by the one rule that binds agents ([`crate::facts::Facts::seat`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineOfMember {
    /// The agent is bound and no machine is named (or `local`): it runs on this installation.
    Local,
    /// The agent is bound to a machine: the 64-hex id of the paired installation.
    Machine(String),
    /// No such member, or an agent that is not bound: no enabled subscription of a valid profile, a name or a role missing,
    /// a `machineId` that is not empty, `local` or 64-hex, or the agent and its subscription naming different machines.
    Unbound,
    /// The crew has a member with this id and it is not an agent (a person): it has no machine and no run. When a person and
    /// an agent share an id, the agent is the one that is found.
    NotAnAgent,
}

/// How the slice that knows the machines sees one of them now; the platform reads no slice's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liveness {
    Online,
    Offline,
    Revoked,
}

/// Why a run does not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The agent is not bound, so it has no machine at all.
    Unbound,
    /// The member is not an agent: nothing runs for it.
    NotAnAgent,
    /// The agent is bound to another machine than the one the run would start on.
    Foreign,
    Offline,
    Revoked,
}

/// The machine of the agent `member_id` in this crew document.
pub fn machine_of_member(crew: &documents::CrewSnapshot, member_id: &str) -> MachineOfMember {
    let Some(member) = crew
        .members
        .iter()
        .find(|member| agent_id(member) == Some(member_id))
    else {
        // No agent of this id: a person of the crew has it, or nobody.
        let a_person = crew
            .members
            .iter()
            .any(|member| member_id_of(member) == Some(member_id));
        return if a_person {
            MachineOfMember::NotAnAgent
        } else {
            MachineOfMember::Unbound
        };
    };
    match crate::catalog::get().seat(crew, member) {
        None => MachineOfMember::Unbound,
        Some(Seat {
            machine_id: None, ..
        }) => MachineOfMember::Local,
        Some(Seat {
            machine_id: Some(id),
            ..
        }) => MachineOfMember::Machine(id),
    }
}

/// May a run of this agent start on `here`? Only on its own machine, and only while that machine is online. `live` is not
/// asked for an agent that is not bound, nor for a machine that is not the agent's, nor for this installation (always online).
pub fn run_allowed(
    crew: &documents::CrewSnapshot,
    member_id: &str,
    here: &MachineOfMember,
    live: impl Fn(&str) -> Liveness,
) -> Result<(), Refusal> {
    let own = machine_of_member(crew, member_id);
    match own {
        MachineOfMember::Unbound => return Err(Refusal::Unbound),
        MachineOfMember::NotAnAgent => return Err(Refusal::NotAnAgent),
        _ => {}
    }
    if own != *here {
        return Err(Refusal::Foreign);
    }
    match &own {
        MachineOfMember::Machine(id) => match live(id) {
            Liveness::Online => Ok(()),
            Liveness::Offline => Err(Refusal::Offline),
            Liveness::Revoked => Err(Refusal::Revoked),
        },
        _ => Ok(()),
    }
}

fn model_of(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(clean_line)
        .filter(|s| !s.is_empty() && s.chars().count() <= MAX_ID_LEN)
}

fn effort_of(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| matches!(*s, "auto" | "low" | "medium" | "high" | "xhigh"))
        .map(str::to_owned)
}

/// The id of a member that is an agent.
fn agent_id(member: &Value) -> Option<&str> {
    if member.get("kind").and_then(Value::as_str) != Some("agent") {
        return None;
    }
    member_id_of(member)
}

/// The id of a member of the crew, of whatever kind.
fn member_id_of(member: &Value) -> Option<&str> {
    member.get("id").and_then(Value::as_str).and_then(valid_id)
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

pub fn clean_line(s: &str) -> String {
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

fn valid_request_id(raw: &str) -> Option<&str> {
    if raw.is_empty()
        || raw.trim().is_empty()
        || raw.chars().count() > MAX_REQUEST_ID_LEN
        || raw.chars().any(char::is_control)
    {
        return None;
    }
    Some(raw)
}

fn clean_chat_text(s: &str) -> Option<String> {
    let cleaned = clean_multiline(s);
    if cleaned.is_empty() || cleaned.chars().count() > MAX_CHAT_MESSAGE_CHARS {
        return None;
    }
    Some(cleaned)
}

fn clean_chat_history(history: &[ChatTurn]) -> Option<Vec<Value>> {
    if history.len() > MAX_CHAT_HISTORY {
        return None;
    }
    let mut out = Vec::with_capacity(history.len());
    for turn in history {
        let text = clean_chat_text(&turn.text)?;
        let role = match turn.role {
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
        };
        out.push(json!({ "role": role, "text": text }));
    }
    Some(out)
}

fn clean_order(s: &str) -> Option<String> {
    let cleaned = clean_multiline(s);
    if cleaned.is_empty() || cleaned.chars().count() > MAX_ORDER_CHARS {
        return None;
    }
    Some(cleaned)
}

/// The company Stop is one switch for the whole process, and tests of one binary run in parallel.
/// A test that turns Stop on holds the gate alone ([`pause_test_guard`]); a test whose work must not
/// see a Stop it did not set holds it shared ([`pause_test_reader`]). Shared holders run together
/// and never wait for each other, so one test may hold it several times (several fixtures);
/// a test must not hold it shared and then ask for it alone.
#[cfg(any(test, feature = "test-support"))]
mod pause_test_gate {
    use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

    #[derive(Default)]
    struct Holders {
        readers: usize,
        writer: bool,
    }

    struct Gate {
        holders: Mutex<Holders>,
        turn: Condvar,
    }

    fn gate() -> &'static Gate {
        static GATE: OnceLock<Gate> = OnceLock::new();
        GATE.get_or_init(|| Gate {
            holders: Mutex::new(Holders::default()),
            turn: Condvar::new(),
        })
    }

    // A test that panicked while holding the gate must not fail the tests after it: the counts stay right.
    fn holders() -> MutexGuard<'static, Holders> {
        gate().holders.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait_while(
        held: MutexGuard<'static, Holders>,
        busy: impl FnMut(&mut Holders) -> bool,
    ) -> MutexGuard<'static, Holders> {
        gate()
            .turn
            .wait_while(held, busy)
            .unwrap_or_else(|e| e.into_inner())
    }

    pub struct Alone(());
    pub struct Shared(());

    pub fn alone() -> Alone {
        let mut held = wait_while(holders(), |h| h.writer || h.readers > 0);
        held.writer = true;
        Alone(())
    }

    pub fn shared() -> Shared {
        let mut held = wait_while(holders(), |h| h.writer);
        held.readers += 1;
        Shared(())
    }

    impl Drop for Alone {
        fn drop(&mut self) {
            holders().writer = false;
            gate().turn.notify_all();
        }
    }

    impl Drop for Shared {
        fn drop(&mut self) {
            holders().readers -= 1;
            gate().turn.notify_all();
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::{sync::mpsc, thread, time::Duration};

        #[test]
        fn a_stop_test_waits_for_every_shared_holder_and_shared_holders_do_not_wait_for_each_other()
        {
            let first = shared();
            let second = shared(); // A second fixture of the same test never waits.
            let (started, stop_began) = mpsc::channel();
            let stop = thread::spawn(move || {
                let _alone = alone();
                started.send(()).unwrap();
            });
            let quiet = Duration::from_millis(200);
            assert!(
                stop_began.recv_timeout(quiet).is_err(),
                "a Stop test ran beside two shared holders"
            );
            drop(second);
            assert!(
                stop_began.recv_timeout(quiet).is_err(),
                "a Stop test ran beside a shared holder"
            );
            drop(first);
            stop_began.recv_timeout(Duration::from_secs(10)).unwrap();
            stop.join().unwrap();
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub struct PauseTestGuard {
    _alone: pause_test_gate::Alone,
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for PauseTestGuard {
    // Runs before the gate is let go: the next holder starts with Stop off.
    fn drop(&mut self) {
        pause::set(false);
        sync_pause_watch();
    }
}

/// For a test that turns the company Stop on: no other such test and no [`pause_test_reader`] runs meanwhile.
#[cfg(any(test, feature = "test-support"))]
pub async fn pause_test_guard() -> PauseTestGuard {
    let alone = pause_test_gate::alone();
    pause::set(false);
    sync_pause_watch();
    PauseTestGuard { _alone: alone }
}

/// For a test whose work must not see a Stop set by another test (an answer cut short as «paused»).
/// Hold it for the whole test, e.g. in a fixture; it never turns Stop on or off itself.
#[cfg(any(test, feature = "test-support"))]
pub struct PauseTestReader {
    _shared: pause_test_gate::Shared,
}

#[cfg(any(test, feature = "test-support"))]
pub fn pause_test_reader() -> PauseTestReader {
    PauseTestReader {
        _shared: pause_test_gate::shared(),
    }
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
                            "shared/crew": {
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

    /// P1: background work reaches another slice only through the calls that slice declared, as the caller declared.
    #[tokio::test]
    async fn the_port_of_the_dispatch_passes_declared_calls_and_refuses_the_rest() {
        use crate::ports::Caller;
        let ok = || async { Json(serde_json::json!({ "ok": true })) };
        let router = Router::new()
            .route("/api/shared/port-probe/ping", post(ok))
            .route("/api/shared/port-probe/machine", post(ok))
            .route("/api/shared/port-probe/hidden", post(ok));
        let tmp = TempStore::new();
        let port = Dispatch::for_test(router, tmp.store.clone()).port();
        let person = || {
            Caller::Access(Access {
                user: Some(Principal {
                    id: "captain".into(),
                    name: "Captain".into(),
                    email: String::new(),
                    owner: true,
                }),
                external: false,
                begin: Arc::new(|_| None),
                end: Arc::new(String::new),
            })
        };
        let body = || Some(serde_json::json!({}));
        let probe = "shared/port-probe";

        let declared = port
            .call(probe, Method::POST, "ping", person(), body())
            .await;
        assert_eq!(
            declared,
            Ok((StatusCode::OK, serde_json::json!({ "ok": true })))
        );
        // Served, but not declared: the port refuses it before the router sees it.
        let undeclared = port
            .call(probe, Method::POST, "hidden", person(), body())
            .await;
        assert_eq!(undeclared, Err(StatusCode::FORBIDDEN));
        // Declared for the installation acting for a machine, called with a person's access.
        let wrong_caller = port
            .call(probe, Method::POST, "machine", person(), body())
            .await;
        assert_eq!(wrong_caller, Err(StatusCode::FORBIDDEN));
        // The same declaration answers its own caller.
        let delegated = port
            .call(probe, Method::POST, "machine", Caller::Delegated, body())
            .await;
        assert_eq!(delegated.map(|(status, _)| status), Ok(StatusCode::OK));
    }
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
            bound_subscription: "sub".into(),
            bound_profile: "prof".into(),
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

    fn dispatch_with_compiler(router: Router, store: Store) -> Dispatch {
        let compiler: Option<InstructionCompiler> = Some(test_compiler);
        Dispatch::for_test(router, store).with_instruction_compiler(compiler)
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
        );
        assert!(ghost_dispatch.staff().unwrap().is_empty());
        assert_eq!(
            ghost_dispatch
                .ask("agent-local", &"0".repeat(64), "status")
                .await
                .unwrap_err(),
            StatusCode::NOT_FOUND
        );
        assert!(
            !ghost_dir.exists(),
            "reading fresh store must not create ghost work directory"
        );

        let tmp = TempStore::new();
        let dispatch = Dispatch::for_test(Router::new(), tmp.store.clone());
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
                "/api/shared/providers/chat",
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
                "/api/shared/machines/{machine}/providers/chat",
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

        let dispatch = dispatch_with_compiler(router, tmp.store.clone());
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
            "/api/shared/providers/chat",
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
        let no_compiler =
            Dispatch::for_test(router.clone(), tmp.store.clone()).with_instruction_compiler(None);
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
        let failing = Dispatch::for_test(router.clone(), tmp.store.clone())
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
        let oversized = Dispatch::for_test(router.clone(), tmp.store.clone())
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
        let dispatch = dispatch_with_compiler(router, tmp.store.clone());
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
                "/api/shared/providers/chat",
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
                "/api/shared/machines/{machine}/providers/chat",
                post(move || {
                    let hits = h2.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        Json(json!({ "reply": "late-remote" }))
                    }
                }),
            );

        let dispatch = dispatch_with_compiler(router, tmp.store.clone());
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
                "/api/shared/providers/chat",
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
                "/api/shared/machines/{machine}/providers/chat",
                post(|| async {
                    (
                        StatusCode::SERVICE_UNAVAILABLE,
                        Json(json!({ "error": "off" })),
                    )
                }),
            );

        let dispatch = dispatch_with_compiler(router, tmp.store.clone());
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
        Router::new().route(
            "/api/shared/providers/chat",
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
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());

        let (lh, ent, rel) = (local_hits.clone(), entered.clone(), release.clone());
        let router = Router::new()
            .route(
                "/api/shared/providers/chat",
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
                "/api/shared/machines/{machine}/providers/chat",
                post(|| async { Json(json!({ "reply": "remote-ok" })) }),
            );

        let dispatch = dispatch_with_compiler(router, tmp.store.clone());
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
        assert_eq!(local_hits.load(Ordering::SeqCst), 1);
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

    type CapturedCalls = Arc<Mutex<Vec<(String, Value)>>>;

    fn capture_chat_router(
        store: Store,
        with_compiler: bool,
        status_override: Option<Arc<Mutex<(StatusCode, Value)>>>,
    ) -> (Dispatch, CapturedCalls) {
        let captured = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
        let (cl, cr) = (captured.clone(), captured.clone());
        let router = Router::new()
            .route(
                "/api/shared/providers/chat",
                post(move |Json(b): Json<Value>| {
                    let (c, ov) = (cl.clone(), status_override.clone());
                    async move {
                        c.lock().unwrap().push(("local".into(), b));
                        match ov {
                            Some(m) => {
                                let (st, v) = m.lock().unwrap().clone();
                                (st, Json(v))
                            }
                            None => (StatusCode::OK, Json(json!({ "reply": "local-reply" }))),
                        }
                    }
                }),
            )
            .route(
                "/api/shared/machines/{machine}/providers/chat",
                post(move |Path(m): Path<String>, Json(b): Json<Value>| {
                    let c = cr.clone();
                    async move {
                        c.lock().unwrap().push((m, b));
                        Json(json!({ "reply": "remote-reply" }))
                    }
                }),
            );
        let d = if with_compiler {
            dispatch_with_compiler(router, store)
        } else {
            Dispatch::for_test(router, store)
        };
        (d, captured)
    }

    #[test]
    fn bound_agent_returns_exact_binding_and_none_for_unbound_or_human() {
        let tmp = TempStore::new();
        tmp.write_crew(sample_crew(false));
        let (d, _) = capture_chat_router(tmp.store.clone(), false, None);
        let staff = d.staff().unwrap();
        let exp = |i: usize, sub: &str, prof: &str, machine: Option<String>| {
            Some(AgentBinding {
                binding: staff[i].binding.clone(),
                subscription_id: sub.into(),
                profile_id: prof.into(),
                machine_id: machine,
            })
        };
        assert_eq!(
            d.bound_agent("agent-local").unwrap(),
            exp(0, "sub-local", "prof-local-1", None)
        );
        assert_eq!(
            d.bound_agent("agent-remote").unwrap(),
            exp(1, "sub-remote", "prof-remote-1", Some(remote_hex()))
        );
        for id in [
            "human-1",
            "agent-disabled",
            "agent-no-profile",
            "missing",
            "",
        ] {
            assert_eq!(d.bound_agent(id).unwrap(), None, "{id}");
        }
    }

    /// An agent on `spare`; with `bound` the crew binds its permissions to `main` and its own model there.
    fn two_seats(bound: bool) -> Value {
        let mut member = json!({"id":"agent-1","kind":"agent","name":"Ada","role":"Engineer",
            "subscriptionId":"spare","model":"gpt"});
        if bound {
            member["boundSubscriptionId"] = json!("main");
            member["boundModel"] = json!("opus");
            member["boundEffort"] = json!("high");
        }
        json!({"members": [member], "subscriptions": [
            {"id":"main","profileId":"p-main","provider":"Claude","ownerId":"captain","enabled":true},
            {"id":"spare","profileId":"p-spare","provider":"Codex","ownerId":"captain","enabled":true}
        ]})
    }

    #[tokio::test]
    async fn permissions_follow_the_bound_seat_and_the_turn_runs_on_the_current_one() {
        let _guard = pause_test_guard().await;
        let tmp = TempStore::new();
        // The same agent sitting on `main` itself, as before the crew moved it.
        let mut at_main = two_seats(false);
        at_main["members"][0] = json!({"id":"agent-1","kind":"agent","name":"Ada","role":"Engineer",
            "subscriptionId":"main","model":"opus","effort":"high"});
        tmp.write_crew(at_main);
        let (d, captured) = capture_chat_router(tmp.store.clone(), true, None);
        let at_main = d.bound_agent("agent-1").unwrap().unwrap();

        tmp.write_crew(two_seats(true));
        assert_eq!(d.bound_agent("agent-1").unwrap().unwrap(), at_main);
        d.ask("agent-1", &at_main.binding, "report").await.unwrap();
        let sent = captured.lock().unwrap()[0].1.clone();
        assert_eq!(
            (&sent["expectedProfile"], &sent["model"]),
            (&json!("p-spare"), &json!("gpt"))
        );

        tmp.write_crew(two_seats(false));
        assert_ne!(
            d.bound_agent("agent-1").unwrap().unwrap().binding,
            at_main.binding
        );
    }

    #[tokio::test]
    async fn deliver_sends_request_id_and_history_without_scheduled_prefix_local_and_remote() {
        let _guard = pause_test_guard().await;
        let tmp = TempStore::new();
        tmp.write_crew(sample_crew(false));
        let (d, captured) = capture_chat_router(tmp.store.clone(), true, None);
        let l = d.bound_agent("agent-local").unwrap().unwrap();
        let r = d.bound_agent("agent-remote").unwrap().unwrap();
        let hist = [
            ChatTurn {
                role: ChatRole::User,
                text: "Привет".into(),
            },
            ChatTurn {
                role: ChatRole::Assistant,
                text: "Слушаю.".into(),
            },
        ];
        assert_eq!(
            d.deliver("agent-local", &l.binding, "План", &hist, "req-1")
                .await
                .unwrap(),
            "local-reply"
        );
        assert_eq!(
            d.deliver("agent-remote", &r.binding, "Статус", &[], "req-2")
                .await
                .unwrap(),
            "remote-reply"
        );
        let calls = captured.lock().unwrap();
        assert_eq!(calls.len(), 2);
        for (c, dst, req, prof, id) in [
            (&calls[0], "local", "req-1", "prof-local-1", "agent-local"),
            (
                &calls[1],
                remote_hex().as_str(),
                "req-2",
                "prof-remote-1",
                "agent-remote",
            ),
        ] {
            assert_eq!(
                (
                    c.0.as_str(),
                    c.1["requestId"].as_str(),
                    c.1["expectedProfile"].as_str(),
                    c.1["agentId"].as_str()
                ),
                (dst, Some(req), Some(prof), Some(id))
            );
        }
        assert_eq!(calls[0].1["displayMessage"], "План");
        assert_eq!(
            calls[0].1["history"],
            json!([{"role":"user","text":"Привет"},{"role":"assistant","text":"Слушаю."}])
        );
        let msg = calls[0].1["message"].as_str().unwrap();
        assert!(
            !msg.contains("Scheduled task.")
                && msg.contains("Отвечай кратко и по делу.")
                && msg.ends_with("План")
        );
        assert_eq!(
            (&calls[1].1["history"], &calls[1].1["message"]),
            (&json!([]), &json!("Статус"))
        );
    }

    #[tokio::test]
    async fn a_turn_on_a_task_names_it_and_gives_the_hand_in_with_the_text() {
        let _guard = pause_test_guard().await;
        let tmp = TempStore::new();
        tmp.write_crew(sample_crew(true));
        let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
        let captured = seen.clone();
        let answer = post(move |Json(body): Json<Value>| async move {
            captured.lock().unwrap().push(body);
            Json(json!({"reply": "done", "handIn": {"outcome": "taken", "commit": "abc"}}))
        });
        let d = dispatch_with_compiler(
            Router::new().route("/api/shared/providers/chat", answer),
            tmp.store.clone(),
        );
        let binding = d.bound_agent("agent-local").unwrap().unwrap().binding;

        let answer = d
            .deliver_task(
                "agent-local",
                &binding,
                "Build it",
                &[],
                "req-task",
                "",
                ("t-1", TaskTurn::Work),
            )
            .await
            .unwrap();
        assert_eq!(answer.text, "done");
        assert_eq!(
            answer.hand_in,
            Some(json!({"outcome": "taken", "commit": "abc"}))
        );
        // A letter without a task keeps its body.
        let plain = d
            .deliver("agent-local", &binding, "Hello", &[], "req-plain")
            .await;
        assert_eq!(plain.unwrap(), "done");

        let bodies = seen.lock().unwrap();
        assert_eq!(
            (&bodies[0]["taskId"], &bodies[0]["taskTurn"]),
            (&json!("t-1"), &json!("work"))
        );
        assert!(bodies[1].get("taskId").is_none() && bodies[1].get("taskTurn").is_none());
    }

    #[tokio::test]
    async fn delivery_keeps_context_private_and_distinguishes_a_cut_from_a_refusal() {
        let _guard = pause_test_guard().await;
        let tmp = TempStore::new();
        tmp.write_crew(sample_crew(true));
        let status = Arc::new(Mutex::new((
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error":pause::REFUSED_STARTED_MESSAGE}),
        )));
        let (d, captured) = capture_chat_router(tmp.store.clone(), true, Some(status.clone()));
        let agent = "agent-local";
        let binding = d.bound_agent(agent).unwrap().unwrap().binding;
        let call = |id| d.deliver_with_context(agent, &binding, "Visible", &[], id, "Private");
        assert_eq!(call("cut").await.unwrap_err(), DeliveryError::Interrupted);
        status.lock().unwrap().1 = json!({"error":pause::REFUSED_MESSAGE});
        assert_eq!(
            call("refused").await.unwrap_err(),
            DeliveryError::Status(StatusCode::SERVICE_UNAVAILABLE)
        );
        let calls = captured.lock().unwrap();
        assert_eq!(calls.len(), 2);
        for (_, payload) in calls.iter() {
            assert_eq!(payload["displayMessage"], "Visible");
            assert_eq!(payload["history"], json!([]));
            assert!(
                payload["message"]
                    .as_str()
                    .unwrap()
                    .ends_with("Private\n\nVisible")
            );
        }
    }

    #[tokio::test]
    async fn deliver_rejects_invalid_request_id_binding_and_pause() {
        let _guard = pause_test_guard().await;
        let tmp = TempStore::new();
        tmp.write_crew(sample_crew(true));
        let (d, captured) = capture_chat_router(tmp.store.clone(), false, None);
        let l = d.bound_agent("agent-local").unwrap().unwrap();
        let long = "r".repeat(MAX_REQUEST_ID_LEN + 1);
        let b = l.binding.as_str();
        for (bind, req) in [
            (b, ""),
            (b, "   "),
            (b, &long),
            (b, "req\n1"),
            (b, "req\0id"),
            ("not-hex", "req-ok"),
        ] {
            assert_eq!(
                d.deliver("agent-local", bind, "Hi", &[], req)
                    .await
                    .unwrap_err(),
                DeliveryError::Status(StatusCode::BAD_REQUEST)
            );
        }
        pause::set(true);
        sync_pause_watch();
        assert_eq!(
            d.deliver("agent-local", b, "Hi", &[], "req-ok")
                .await
                .unwrap_err(),
            DeliveryError::Status(StatusCode::SERVICE_UNAVAILABLE)
        );
        assert!(captured.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn deliver_distinguishes_owner_action_kinds_from_plain_conflict() {
        let _guard = pause_test_guard().await;
        let tmp = store_with_ids("agent-owner-local", "agent-owner-remote");
        let ov = Arc::new(Mutex::new((
            StatusCode::CONFLICT,
            json!({ "error": "busy" }),
        )));
        let (d, _) = capture_chat_router(tmp.store.clone(), false, Some(ov.clone()));
        let local = d.bound_agent("agent-owner-local").unwrap().unwrap();
        let oa = "owner_action_required";
        for (err_name, kind, expected) in [
            (oa, Some("trust"), Some(Some("trust"))),
            (oa, Some("login"), Some(Some("login"))),
            (oa, Some("terms"), Some(Some("terms"))),
            (oa, Some("other"), Some(Some("other"))),
            (oa, None, Some(None)),
            (oa, Some("unknown"), Some(None)),
            ("busy", None, None),
        ] {
            let body = match kind {
                Some(k) => json!({ "error": err_name, "kind": k }),
                None => json!({ "error": err_name }),
            };
            *ov.lock().unwrap() = (StatusCode::CONFLICT, body.clone());
            let err = d
                .deliver("agent-owner-local", &local.binding, "Ping", &[], "req-oa")
                .await
                .unwrap_err();
            let want_err = match expected {
                Some(k) => DeliveryError::OwnerAction(k.map(str::to_owned)),
                None => DeliveryError::Status(StatusCode::CONFLICT),
            };
            let want_state = if expected.is_some() {
                State::Waiting
            } else {
                State::Failure
            };
            assert_eq!(
                (err.clone(), err.status()),
                (want_err, StatusCode::CONFLICT),
                "{body}"
            );
            assert_eq!(agent_state("agent-owner-local"), Some(want_state), "{body}");
        }
        let body = json!({ "error": "gone", "code": "outcome_unknown" });
        *ov.lock().unwrap() = (StatusCode::CONFLICT, body);
        let err = d
            .deliver("agent-owner-local", &local.binding, "Ping", &[], "req-l")
            .await;
        assert_eq!(err.unwrap_err(), DeliveryError::Lost);
        let body = json!({ "error": "no copy", "reason": "no_criteria" });
        *ov.lock().unwrap() = (StatusCode::CONFLICT, body);
        let err = d
            .deliver("agent-owner-local", &local.binding, "Ping", &[], "req-r")
            .await;
        assert_eq!(
            err.unwrap_err(),
            DeliveryError::Refused("no_criteria".into())
        );
    }
}
