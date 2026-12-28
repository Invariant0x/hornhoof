//! The computers of a project's fleet: a computer joins with a code, polls the server, and runs the work of the agents the crew
//! puts on it, over a signed transport with its own wire version.
#[path = "access.rs"]
mod access;
#[path = "acts.rs"]
mod acts;
#[path = "caps.rs"]
mod caps;
#[path = "client.rs"]
mod client;
#[path = "copies.rs"]
mod copies;
#[path = "delegation.rs"]
mod delegation;
#[path = "directory.rs"]
mod directory;
#[path = "door.rs"]
mod door;
// The rules of the fleet: the routes and the door of a machine (join, hello, poll, leave, reply, output, model) use them.
#[path = "fleet.rs"]
mod fleet;
#[path = "fleet_api.rs"]
mod fleet_api;
#[path = "letters.rs"]
mod letters;
#[path = "machine.rs"]
mod machine;
#[path = "model.rs"]
mod model;
#[path = "neighbour.rs"]
mod neighbour;
#[path = "orders.rs"]
mod orders;
#[path = "owner_cli.rs"]
mod owner_cli;
#[path = "package.rs"]
mod package;
#[path = "policy.rs"]
mod policy;
#[path = "protocol.rs"]
mod protocol;
#[path = "received.rs"]
mod received;
#[path = "sign_in.rs"]
mod sign_in;
pub(super) use sign_in::keep_releasing;
#[path = "transport.rs"]
mod transport;

use app_core::{
    access::{Access, Delegated, Principal, Publication},
    activity, pause,
};
use app_platform::activity::Turn;
use app_platform::operations::OperationError;
use app_platform::ports::Port;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use directory::{Directory, Shared};
use protocol::{Command, Envelope, Packet, REPLY, Receipt};
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Error(StatusCode, &'static str);
impl Error {
    const STORAGE: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "private-storage");
    const PAUSED: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        app_core::pause::REFUSED_CODE,
    );
    const DENIED: Self = Self(StatusCode::FORBIDDEN, "denied");
    const REVOKED: Self = Self(StatusCode::FORBIDDEN, "revoked");
    const INVALID: Self = Self(StatusCode::BAD_REQUEST, "invalid");
    const UNAUTHORIZED: Self = Self(StatusCode::UNAUTHORIZED, "signed-out");
    const CONFLICT: Self = Self(StatusCode::CONFLICT, "conflict");
    /// The refusals of the providers for a repeat of a numbered letter, passed on to whoever repeats it.
    const LETTER_RUNNING: Self = Self(StatusCode::CONFLICT, "busy");
    const OUTCOME_UNKNOWN: Self = Self(StatusCode::CONFLICT, "outcome_unknown");
    /// The port the owner asked for, or the one the door had, is taken by something else; it is not changed for another.
    const PORT_BUSY: Self = Self(StatusCode::CONFLICT, "port-busy");
    /// The host granted this slice no port of the door: there is no door here, for a server or for a machine.
    const DOOR_NOT_CONNECTED: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "door-not-connected");
    /// The door is chosen and does not listen yet, so there is no command to add a machine by it.
    const DOOR_WAITS: Self = Self(StatusCode::CONFLICT, "door-waits");
    /// What answers at the door's address does not have the key the join line names.
    const DOOR_KEY: Self = Self(StatusCode::BAD_GATEWAY, "door-key");
    const LIMIT: Self = Self(StatusCode::TOO_MANY_REQUESTS, "limit");
    const UNREACHABLE: Self = Self(StatusCode::BAD_GATEWAY, "unreachable");
    /// A machine of the fleet that the crew binds an agent to is offline now.
    const MACHINE_OFFLINE: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "machine-offline");
    /// The machine does not know the order: it runs an earlier version.
    const MACHINE_OUTDATED: Self = Self(StatusCode::CONFLICT, "machine-update");
    /// F96: this server is leaving for another version and takes no turn: the letter waits.
    const LEAVING: Self = Self(StatusCode::CONFLICT, "restarting");
    const LOCAL_ADDRESS: Self = Self(StatusCode::CONFLICT, "local-address");
    const NO_CONNECTION: Self = Self(StatusCode::CONFLICT, "no-connection");
    const KEY_REFUSED: Self = Self(StatusCode::CONFLICT, "key-refused");
    /// The turn waits for the owner on that computer: told as that (F69), never as a busy line.
    fn owner_action(kind: Option<&str>) -> Self {
        let code = match kind {
            Some("login") => "owner_action_login",
            Some("terms") => "owner_action_terms",
            Some("trust") => "owner_action_trust",
            _ => "owner_action_other",
        };
        Self(StatusCode::CONFLICT, code)
    }
    /// The provider's program could not be fetched on that computer: the screen says so in its own words.
    const NOT_FETCHED: Self = Self(StatusCode::BAD_GATEWAY, "client_update_download");
    /// A call for an agent on an online machine of the fleet: nothing is sent to machines yet.
    const CALL_NOT_CONNECTED: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "call-not-connected");
    /// The work slice cannot say what an agent runs on yet, or does not answer: nothing is sent to a machine.
    const RUNTIME_NOT_READY: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "runtime-not-ready");
    /// The profile of the agent needs a sign-in, which is not given to a machine: it cannot work on one.
    const SIGN_IN_PROFILE: Self = Self(StatusCode::CONFLICT, "sign-in-profile");
    /// The work slice's refusals of a model request: it is more than the point takes, or the point or the runtime did not answer in time.
    const TOO_LARGE: Self = Self(StatusCode::PAYLOAD_TOO_LARGE, "too-large");
    const UNAVAILABLE: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    /// What a machine said to a call is not an answer of the kind a server passes on (see `answer_of`).
    const BAD_REPLY: Self = Self(StatusCode::BAD_GATEWAY, "bad-reply");
    /// The task has a live call already: a task's copy is worked on by one session of a machine at a time.
    const TASK_BUSY: Self = Self(StatusCode::CONFLICT, "task-busy");
    /// The copies of the tasks are not at hand (task-copies is not connected to this slice): nothing is made up.
    const COPIES_NOT_CONNECTED: Self =
        Self(StatusCode::SERVICE_UNAVAILABLE, "copies-not-connected");
    /// Task-copies refused the bundle of the task for the agent.
    const COPY_REFUSED: Self = Self(StatusCode::CONFLICT, "copy-refused");
    /// A turn on a task for an agent on the ship's subscription: no computer has the task's copy for it.
    const WORKSPACE_NOT_READY: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "workspace-not-ready");
    /// What a failed step with task-copies is for the machine: not connected, or refused (by its own word when it gave one).
    fn of_copies(error: copies::CopiesError) -> Self {
        match error {
            copies::CopiesError::NotConnected => Self::COPIES_NOT_CONNECTED,
            copies::CopiesError::Refused => Self::COPY_REFUSED,
            copies::CopiesError::Rejected(word) => Self(StatusCode::CONFLICT, word),
        }
    }
    /// A chunk of a package that does not come after the last one written.
    const OUT_OF_ORDER: Self = Self(StatusCode::CONFLICT, "out-of-order");
    /// The package of this session is complete (or has failed at its end): no more chunks.
    const PACKAGE_DONE: Self = Self(StatusCode::CONFLICT, "package-done");
    /// A reply of a machine is more than a reply may carry: said to the machine, and to the caller as 502.
    const REPLY_TOO_LARGE: Self = Self(StatusCode::PAYLOAD_TOO_LARGE, "reply-too-large");
    /// What the host publishes of the door is wrong (an address, a port or a filter that is not one): the door is not chosen.
    const HOST_DOOR: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "host-door");
    const TIMEOUT: Self = Self(StatusCode::GATEWAY_TIMEOUT, "timeout");
    fn provider(status: u16) -> Self {
        Self(
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
            "provider",
        )
    }
    /// providers' word on refused keystrokes, when it is one of them.
    fn keystrokes(status: u16, code: &str) -> Option<Self> {
        let code = [
            "input_denied",
            "paused",
            "subscription_cap",
            "connection_stale",
            "duplicate_input",
            "invalid_input",
            "input_failed",
        ]
        .into_iter()
        .find(|known| *known == code)?;
        Some(Self(Self::provider(status).0, code))
    }
    fn message(self) -> Value {
        // A machine that is offline is told with a `code` too: providers reads it. So are the refusals of a repeated letter.
        if [
            Self::MACHINE_OFFLINE,
            Self::LETTER_RUNNING,
            Self::OUTCOME_UNKNOWN,
            Self::LOCAL_ADDRESS,
            Self::NO_CONNECTION,
            Self::KEY_REFUSED,
            Self::MACHINE_OUTDATED,
            Self::NOT_FETCHED,
        ]
        .contains(&self)
        {
            return json!({"error": self.1, "code": self.1});
        }
        if let Some(kind) = self.1.strip_prefix("owner_action_") {
            return json!({"error":"owner_action_required","kind":kind});
        }
        json!({"error":self.1})
    }
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::STORAGE
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(self.message())).into_response()
    }
}

type Service = Option<Shared>;
/// Where the slice reads the crew from: the platform in the application, a fixed document in the tests. None: it cannot be read.
#[derive(Clone)]
struct CrewSource(
    std::sync::Arc<dyn Fn() -> Option<app_platform::documents::CrewSnapshot> + Send + Sync>,
);
impl CrewSource {
    /// The crew as the platform holds it now; while none is saved yet it is an empty one.
    fn platform() -> Self {
        Self(std::sync::Arc::new(|| {
            app_platform::documents::crew_snapshot(&app_platform::storage::Store::current())
                .ok()
                .map(|crew| {
                    crew.unwrap_or_else(|| app_platform::documents::CrewSnapshot {
                        members: Vec::new(),
                        subscriptions: Vec::new(),
                        locale: None,
                    })
                })
        }))
    }
    fn read(&self) -> Option<app_platform::documents::CrewSnapshot> {
        (self.0)()
    }
}
/// The directory the operations of this slice answer from: the one `router()` opened, weak so that it can end.
static OPERATING: std::sync::Mutex<std::sync::Weak<Directory>> =
    std::sync::Mutex::new(std::sync::Weak::new());
fn register(dir: &Shared) {
    *OPERATING.lock().unwrap_or_else(|e| e.into_inner()) = std::sync::Arc::downgrade(dir);
}
/// The directory `router()` opened, while it lives.
fn operating() -> Option<Shared> {
    OPERATING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .upgrade()
}
/// `holds_turn` of the operations: `{holds}`, `null` while the machine has not been heard from since the start.
pub(super) fn holds_turn(input: &Value) -> std::result::Result<Value, OperationError> {
    let field = |name| input[name].as_str().ok_or(OperationError::Invalid(name));
    let (machine, agent) = (field("machine")?, field("agent")?);
    let dir = operating().ok_or(OperationError::Internal)?;
    let holds = dir
        .holds_turn(machine, agent)
        .map_err(|_| OperationError::Internal)?;
    Ok(holds.map_or(Value::Null, |holds| json!({ "holds": holds })))
}
/// `turn_outcome` of the operations: the computer that ran the turn is asked what it knows of it. `null` when it
/// did not answer; a computer that refuses the question (an earlier version) knows nothing of it.
pub(super) fn turn_outcome(input: &Value) -> std::result::Result<Value, OperationError> {
    let mut body = input.clone();
    let Some(Value::String(machine)) = body.as_object_mut().and_then(|o| o.remove("machine"))
    else {
        return Err(OperationError::Invalid("machine"));
    };
    // The time is of this server's clock: the computer is not told it, so it never says "not sent".
    body.as_object_mut().map(|o| o.remove("since"));
    let dir = operating().ok_or(OperationError::Internal)?;
    // An ended computer is not waited for.
    if dir
        .read(|book| book.fleet.is_out(&machine))
        .map_err(|_| OperationError::Internal)?
    {
        return Ok(json!({ "outcome": "unknown" }));
    }
    waited(async move {
        let asked = ask_node(&dir, &machine, "outcome", body);
        Ok(
            match tokio::time::timeout(std::time::Duration::from_secs(5), asked).await {
                Ok(Ok((status, Json(told)))) if status.is_success() => told,
                Ok(Ok(_)) => json!({ "outcome": "unknown" }),
                _ => Value::Null,
            },
        )
    })
}
/// `program` of the operations: `request` to the core's program on a computer, or its providers' `declare` or
/// `turn_ended` there. `null`: the computer did not answer, or is of a version without the program.
pub(super) fn program(input: &Value) -> std::result::Result<Value, OperationError> {
    let store = app_platform::storage::Store::current();
    let crew = || {
        app_platform::documents::crew_snapshot(&store)
            .ok()
            .flatten()
    };
    program_in(operating(), crew, input)
}
fn program_in(
    dir: Option<Shared>,
    crew: impl FnOnce() -> Option<app_platform::documents::CrewSnapshot>,
    input: &Value,
) -> std::result::Result<Value, OperationError> {
    let mut body = input.clone();
    let Some(Value::String(machine)) = body.as_object_mut().and_then(|o| o.remove("machine"))
    else {
        return Err(OperationError::Invalid("machine"));
    };
    let dir = dir.ok_or(OperationError::Internal)?;
    // Asked of this server's book alone: a computer that is only away is still its own.
    if body.get("known").is_some() {
        let out = dir.read(|book| book.fleet.is_out(&machine));
        return Ok(json!({"known": !out.map_err(|_| OperationError::Internal)?}));
    }
    if let Some(declare) = body.get_mut("declare") {
        // The computer keeps no record of this crew: the member goes along, as the ship decides it.
        let crew = crew().ok_or(OperationError::Internal)?;
        // Only a sign-in of that computer runs there.
        if !go_along(&crew, &machine, declare)? {
            return Ok(Value::Null);
        }
    }
    // The turn of a task is open on the computer from its declare until its end is answered.
    let of = ["declare", "turn_ended"].into_iter().find_map(|name| {
        let input = body.get(name)?;
        let task = input["task"].as_str()?.to_owned();
        Some((name, task, input["agent"].as_str()?.to_owned()))
    });
    waited(async move {
        if let Some((name, task, agent)) = &of {
            // The ship's copy of a task is made before its turn goes to the computer.
            if *name == "declare"
                && let Err(told) = task_ready(&dir, agent, task)
                    .await
                    .map_err(|_| OperationError::Internal)?
            {
                return Ok(json!({"refused": {"status": 409, "body": told}}));
            }
            open_turn(&dir, &machine, task, agent, *name == "declare")?;
        }
        let told = match ask_node(&dir, &machine, "program", body).await {
            Ok((status, Json(told))) if status.is_success() => told,
            _ => Value::Null,
        };
        if let Some((name, task, _)) = of
            && name == "turn_ended"
            && !told.is_null()
            && let Ok(mut turns) = dir.turns.lock()
        {
            turns.remove(&(machine, task));
        }
        Ok(told)
    })
}
/// The first officer leads.
fn leads(officer: &Option<String>, agent: &str) -> bool {
    officer.as_deref() == Some(agent)
}
/// Puts into `declare` what the ship says of its agent. `false`: the agent does not work on a sign-in of `machine`.
fn go_along(
    crew: &app_platform::documents::CrewSnapshot,
    machine: &str,
    declare: &mut Value,
) -> std::result::Result<bool, OperationError> {
    let agent = declare["agent"].as_str().unwrap_or_default().to_owned();
    let member = crew.members.iter().find(|m| m["id"] == agent.as_str());
    let member = member.ok_or(OperationError::Invalid("agent"))?;
    let Some(profile) = delegation::subscription_of(crew, &agent)
        .filter(|s| s["machineId"] == machine)
        .and_then(|s| s["profileId"].as_str())
    else {
        return Ok(false);
    };
    let officer = app_platform::documents::first_officer("shared/crew");
    declare["member"] = member.clone();
    declare["leads"] = json!(leads(&officer, &agent));
    declare["profile"] = json!(profile);
    Ok(true)
}
/// A terminal is opened for an agent of the core's program on that computer: it is declared there first, as a turn
/// declares it, so the computer knows it when the console is asked for. A computer that cannot take it says so
/// itself when the console is asked for.
async fn declare_at_open(
    dir: &Shared,
    machine: &str,
    agent: &str,
    crew: &app_platform::documents::CrewSnapshot,
) {
    let mut declare = json!({ "agent": agent });
    if !matches!(go_along(crew, machine, &mut declare), Ok(true)) {
        return;
    }
    let body = json!({ "declare": declare });
    let Ok((status, Json(said))) = ask_node(dir, machine, "program", body).await else {
        return;
    };
    if status.is_success() && said["declared"].is_object() {
        let path = format!("agents/{agent}");
        let put = json!({ "method": "PUT", "path": path, "body": said["declared"] });
        let _ = ask_node(dir, machine, "program", json!({ "request": put })).await;
    }
}
/// The ship's record that the turn of `task` is open on `machine`: what its package and its work are let by.
fn open_turn(
    dir: &Shared,
    machine: &str,
    task: &str,
    agent: &str,
    declared: bool,
) -> std::result::Result<(), OperationError> {
    let key = (machine.to_owned(), task.to_owned());
    let fresh = || package::OpenTurn {
        agent: agent.to_owned(),
        taken: None,
    };
    let mut turns = dir.turns.lock().map_err(|_| OperationError::Internal)?;
    if !declared {
        turns.entry(key).or_insert_with(fresh);
        return Ok(());
    }
    turns.insert(key, fresh());
    drop(turns);
    dir.update(|book| {
        book.fleet.given_task(machine, task, agent.to_owned());
        Ok(())
    })
    .map_err(|_| OperationError::Internal)
}
/// `fleet_machines` of the operations: the machines of the fleet. An error when they cannot be read, and an empty list only
/// for a fleet with none.
pub(super) fn listed() -> std::result::Result<Value, OperationError> {
    listed_in(operating())
}
fn listed_in(dir: Option<Shared>) -> std::result::Result<Value, OperationError> {
    let dir = dir.ok_or(OperationError::Internal)?;
    let machines = dir.fleet_machines().map_err(|_| OperationError::Internal)?;
    serde_json::to_value(machines).map_err(|_| OperationError::Internal)
}
/// The one place where an operation's blocking thread waits for a computer of the fleet. The wait is a task of
/// the runtime: a server that stops drops it, and the thread gets an error instead of a panic.
fn waited<T: Send + 'static>(
    ask: impl Future<Output = std::result::Result<T, OperationError>> + Send + 'static,
) -> std::result::Result<T, OperationError> {
    let runtime = tokio::runtime::Handle::try_current().map_err(|_| OperationError::Internal)?;
    runtime
        .block_on(runtime.spawn(ask))
        .unwrap_or(Err(OperationError::Internal))
}
/// `usage` of the operations (caps.rs), asked by the crew's beat.
pub(super) fn usage(who: &Principal, input: &Value) -> std::result::Result<Value, OperationError> {
    let dir = operating().ok_or(OperationError::Internal)?;
    let (judge, who, input) = (caps::Judge::platform(), who.clone(), input.clone());
    waited(async move { caps::usage(&dir, &input, (&judge, &who)).await })
}
/// `models` of the operations (caps.rs), asked by the crew's hiring.
pub(super) fn models(input: &Value) -> std::result::Result<Value, OperationError> {
    let dir = operating().ok_or(OperationError::Internal)?;
    let input = input.clone();
    waited(async move { caps::models(&dir, &input).await })
}
/// The life of this installation as a computer of a fleet, for the slice's `boot.rs`: it joins when the host gives a line, and goes round.
pub(super) async fn keep_client(port: Port) {
    let source = match super::resources().dir("identity") {
        Ok(own) => client::JoinSource::host(
            own,
            std::sync::Arc::new(|name| super::resources().env(name).ok().flatten()),
        ),
        Err(_) => client::JoinSource::none(),
    };
    client::keep(operating, source, port).await;
}
/// One question to the work slice, for the person or the agent who asks.
fn work_slice(
    who: &Principal,
    operation: &str,
    input: Value,
) -> std::result::Result<Value, fleet::NoRuntime> {
    let resources = super::resources();
    app_platform::operations::call("shared/providers", who, operation, input, resources)
        .map_err(|_| fleet::NoRuntime)
}
/// What an agent runs on, asked of the work slice (`fleet_lane` of `shared/providers`) for the person who asks: see `lane_of_answer`.
fn lane_from_the_work_slice() -> fleet::LaneOf {
    fleet::LaneOf(std::sync::Arc::new(|user, agent, message, letter| {
        let answer = work_slice(user, "fleet_lane", lane_input(agent, message, letter))
            .map_err(|_| fleet::NoLane::Runtime)?;
        lane_of_answer(&answer)
    }))
}
/// The files of a letter put into its text, asked of the work slice (`letter_files` of `shared/providers`).
fn files_from_the_work_slice() -> fleet::LetterFiles {
    fleet::LetterFiles(std::sync::Arc::new(|who, input| {
        work_slice(who, "letter_files", input)
    }))
}
/// The input of `fleet_lane`: the agent, the text of the letter and its number only when there is one.
fn lane_input(agent: &str, message: Option<&str>, letter: Option<&str>) -> Value {
    let mut input = json!({ "agent": agent });
    // No key at all without a letter: the work slice takes a `null` as a wrong input.
    if let Some(message) = message {
        input["message"] = json!(message);
    }
    if let Some(id) = letter {
        input["request"] = json!({ "id": id });
    }
    input
}
/// The lane in the answer of `fleet_lane`, by its contract: `{lane: {kind, protocol, model}}`, `{lane: null}` for a profile that cannot work on a
/// machine, `{refused: {code: "limit"}}` when the profile cannot take the turn now (the project's threshold), or `{refused: {code: "attachments_unsupported", error}}` for a letter
/// with a file, `error` being the words for the person. Kind, protocol and model are taken as they are told; anything else is `Runtime`.
/// For a numbered letter also `{reply}`, the reply it already has, alone, and the refusals of `refusal_of`.
/// Beside the lane there may be the letter to send in the place of one with files (see `letter_of_answer`).
fn lane_of_answer(answer: &Value) -> std::result::Result<Option<fleet::Told>, fleet::NoLane> {
    if let Some(reply) = answer.get("reply") {
        let alone = ["lane", "refused", "message"]
            .iter()
            .all(|key| answer.get(key).is_none());
        return match reply.as_str() {
            Some(reply) if alone => Ok(Some(fleet::Told::Reply(reply.to_owned()))),
            _ => Err(fleet::NoLane::Runtime),
        };
    }
    if let Some(refusal) = refusal_of(answer) {
        return Err(refusal);
    }
    let lane = answer.get("lane").ok_or(fleet::NoLane::Runtime)?;
    if lane.is_null() {
        return Ok(None);
    }
    let text = |name: &str| {
        lane[name]
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .ok_or(fleet::NoLane::Runtime)
    };
    let model = match &lane["model"] {
        Value::Null => None,
        Value::String(model) => Some(model.clone()),
        _ => return Err(fleet::NoLane::Runtime),
    };
    let lane = fleet::Lane {
        kind: text("kind")?,
        protocol: text("protocol")?,
        model,
    };
    let letter = letter_of_answer(answer)?;
    Ok(Some(fleet::Told::Lane(fleet::Laned { lane, letter })))
}
/// `message`, the whole letter to send when the work slice wrote one; an empty one is no answer.
fn letter_of_answer(answer: &Value) -> std::result::Result<Option<String>, fleet::NoLane> {
    let Some(message) = answer.get("message") else {
        return Ok(None);
    };
    let message = message.as_str().filter(|text| !text.is_empty());
    Ok(Some(message.ok_or(fleet::NoLane::Runtime)?.to_owned()))
}
/// The refusal in the answer of `fleet_lane`, when it is one of the contract's. One with words for the person is none without them.
fn refusal_of(answer: &Value) -> Option<fleet::NoLane> {
    let words = |told: fn(String) -> fleet::NoLane| {
        let text = answer["refused"]["error"].as_str();
        text.filter(|text| !text.is_empty())
            .map_or(fleet::NoLane::Runtime, |text| told(text.to_owned()))
    };
    Some(match answer["refused"]["code"].as_str()? {
        "limit" => fleet::NoLane::Limit,
        "unavailable" => fleet::NoLane::Unavailable,
        "attachments_unsupported" => words(fleet::NoLane::Attachments),
        "request_mismatch" => words(fleet::NoLane::Mismatch),
        "outcome_unknown" => words(fleet::NoLane::Unknown),
        _ => return None,
    })
}
/// What a call for an agent is answered when there is no lane for it.
fn without_lane(why: fleet::NoLane) -> DataResult {
    let told = match why {
        fleet::NoLane::Limit => return Err(Error::LIMIT),
        fleet::NoLane::Runtime => return Err(Error::RUNTIME_NOT_READY),
        fleet::NoLane::Unavailable => return Err(Error::UNAVAILABLE),
        // The work slice's own words for a letter it does not send to a machine: nothing is queued.
        fleet::NoLane::Attachments(text) => {
            json!({"error": text, "reason": "attachments_unsupported"})
        }
        // No `reason` with these two: the screen of providers would take another way with one.
        fleet::NoLane::Mismatch(text) => json!({"error": text, "code": "request_mismatch"}),
        fleet::NoLane::Unknown(text) => json!({"error": text, "code": "outcome_unknown"}),
    };
    Ok((StatusCode::CONFLICT, Json(told)))
}
/// The lane the letter of a chat goes in, or else what the call is answered: the reply the letter has already, or why there is no lane. From a
/// lane on the work slice is told how a numbered letter ended.
fn lane_for(
    lanes: &fleet::LaneOf,
    user: Principal,
    agent: &str,
    request: &Value,
    underway: Option<&mut letters::Underway>,
) -> std::result::Result<fleet::Laned, DataResult> {
    // The text of the letter being sent, and nothing of the history: the work slice refuses a letter it cannot run on a machine.
    let message = request.get("message").and_then(Value::as_str);
    let number = underway.as_ref().map(|underway| underway.id.as_str());
    match (lanes.0)(&user, agent, message, number) {
        Ok(Some(fleet::Told::Lane(laned))) => {
            if let Some(underway) = underway {
                underway.began(user);
            }
            Ok(laned)
        }
        // Nothing is queued for a letter that has its reply.
        Ok(Some(fleet::Told::Reply(reply))) => {
            Err(Ok((StatusCode::OK, Json(json!({ "reply": reply })))))
        }
        Ok(None) => Err(Err(Error::SIGN_IN_PROFILE)),
        Err(why) => Err(without_lane(why)),
    }
}
/// What the work slice wrote goes in the place of the person's letter and is checked as that one was. The turn is
/// taken by now, so a letter that cannot be sent is the work slice's failure.
fn put_letter(request: &mut Value, letter: Option<String>) -> Result<()> {
    let Some(message) = letter else {
        return Ok(());
    };
    *request.get_mut("message").ok_or(Error::RUNTIME_NOT_READY)? = Value::String(message);
    delegation::validate("chat", request).map_err(|_| Error::RUNTIME_NOT_READY)
}
/// The files a letter names stay on this server, so a joined computer running its own profile is told how to take them, as a
/// line without a sign-in is (see `put_letter`). Nothing is queued for a file the agent may not have.
fn put_files(
    files: &fleet::LetterFiles,
    agent: &str,
    request: &mut Value,
) -> std::result::Result<(), DataResult> {
    let who = app_platform::documents::crew_principal(agent, agent);
    let mut input = json!({"agent": agent, "message": request["message"]});
    if let Some(shown) = request.get("displayMessage") {
        input["displayMessage"] = shown.clone();
    }
    let told = (files.0)(&who, input).map_err(|_| Err(Error::RUNTIME_NOT_READY))?;
    if let Some(words) = told["refused"]["error"].as_str() {
        return Err(without_lane(fleet::NoLane::Attachments(words.to_owned())));
    }
    let Some(message) = told["message"].as_str() else {
        return Ok(());
    };
    request["message"] = json!(message);
    // No shown text is left of a letter that was files only: the whole message is shown then.
    if let Some(object) = request.as_object_mut() {
        match told.get("displayMessage") {
            Some(shown) => object.insert("displayMessage".into(), shown.clone()),
            None => object.remove("displayMessage"),
        };
    }
    delegation::validate("chat", request).map_err(Err)
}
/// Where the end of a numbered letter is told (`fleet_done` of `shared/providers`): nowhere when it is not connected.
fn work_slice_done() -> fleet::LetterDone {
    fleet::LetterDone(std::sync::Arc::new(|who, input| {
        work_slice(who, "fleet_done", input)
    }))
}
/// The command of the owner of this installation that the host runs (`app-server machines door|join`), for the slice's facts.
pub(super) const OWNER_COMMAND: app_platform::facts::OwnerCommand = owner_cli::COMMAND;
/// Where the bundle of a task comes from in the application: `export_bundle` of task-copies, asked as the slice's service account (the agent is in the input). Not there
/// (the operation, or this slice as its caller) is `NotConnected`; a refusal of the task or the agent is `Refused`.
fn task_copies_source() -> copies::BundleSource {
    copies::BundleSource(std::sync::Arc::new(copies::from_task_copies))
}
/// Who the lines of this ship sign commits as, asked of the repository.
fn signs_as() -> Option<Value> {
    let who = app_platform::documents::crew_principal("machines", "Service");
    let answer = app_platform::operations::call(
        "shared/repository",
        &who,
        "line",
        json!({}),
        super::resources(),
    )
    .ok()?;
    let env = &answer["env"];
    Some(
        json!({ "name": env["GIT_AUTHOR_NAME"].as_str()?, "email": env["GIT_AUTHOR_EMAIL"].as_str()? }),
    )
}
/// What task-copies does with a package in the application: its operations, asked as the slice's service account.
fn task_copies_keeper() -> std::sync::Arc<dyn package::Keeper> {
    std::sync::Arc::new(package::TaskCopies)
}
/// The model gateway of the work slice (`relay_model` of `shared/providers`): none when it is not connected.
fn work_slice_relay() -> fleet::ModelRelay {
    fleet::ModelRelay(std::sync::Arc::new(|who, input| {
        work_slice(who, "relay_model", input)
    }))
}
/// The vault of this installation as a ship (`agent` of `shared/vault`).
fn vault_slice() -> fleet::ShipVault {
    fleet::ShipVault(std::sync::Arc::new(|input| {
        let who = app_platform::documents::crew_principal("machines", "Service");
        // The files of the ship, its phones and its other computers are asked by the same road.
        if let Some(computer) = input.get("computer") {
            return app_platform::operations::call(
                "shared/computer-access",
                &who,
                "agent",
                json!({"agent": input["agent"], "line": computer["line"], "ask": computer["ask"]}),
                super::resources(),
            )
            .unwrap_or_else(
                |_| json!({"status": 503, "body": {"error": "The ship's computers do not answer"}}),
            );
        }
        if let Some(file) = input.get("file") {
            return app_platform::operations::call(
                "shared/message-media",
                &who,
                "agent",
                json!({"agent": input["agent"], "task": input["task"], "file": file}),
                super::resources(),
            )
            .unwrap_or_else(
                |_| json!({"status": 503, "body": {"error": "The ship's files do not answer"}}),
            );
        }
        match input.get("phone") {
            Some(phone) => app_platform::operations::call(
                "shared/phones",
                &who,
                "agent",
                json!({"agent": input["agent"], "line": phone["line"], "ask": phone["ask"]}),
                super::resources(),
            ),
            None => app_platform::operations::call(
                "shared/vault",
                &who,
                "agent",
                input,
                super::resources(),
            ),
        }
        .unwrap_or_else(
            |_| json!({"status": 503, "body": {"error": "The ship's vault does not answer"}}),
        )
    }))
}
pub(super) fn router() -> Router {
    // Without a configured private folder the grant is not found and the service stays off, as before.
    let dir = (!cfg!(test))
        .then(|| super::resources().dir("identity").ok())
        .flatten()
        .and_then(|own| Directory::open(&own, transport::https()).ok());
    if let Some(dir) = &dir {
        register(dir);
        give_ship_vault(dir.clone());
        let dir = dir.clone();
        // F96: a version on trial calls nobody and opens no door before it is ready.
        app_platform::ports::update::after_ready(move || {
            neighbour::keep_telling(&dir);
            door::resume(&dir);
        });
    }
    routes(dir)
        .layer(Extension(CrewSource::platform()))
        .layer(Extension(lane_from_the_work_slice()))
        .layer(Extension(files_from_the_work_slice()))
        .layer(Extension(caps::Judge::platform()))
}
/// F64: once this installation has joined a ship, the lines of its agents take from the ship's vault.
fn give_ship_vault(dir: Shared) {
    app_platform::ports::ship_vault::give(move |input| {
        let client = match dir.client() {
            Ok(None) => return None,
            client => client.ok().flatten(),
        };
        let dir = dir.clone();
        Some(Box::pin(async move { dir.ship_vault(client, input).await }))
    });
}
fn routes(dir: Service) -> Router {
    Router::new()
        .route("/", get(fleet_api::list))
        .route(
            "/fleet/code",
            get(fleet_api::pending_code).post(fleet_api::issue_code),
        )
        .route("/fleet/revoke", post(fleet_api::revoke))
        .route(
            "/fleet/door",
            get(fleet_api::door_state).post(fleet_api::door),
        )
        .route("/inbound", post(inbound))
        .route("/sign-in", post(sign_in::copy))
        .route("/sign-in/release", post(sign_in::release))
        .route("/{id}/providers/{*path}", get(proxy_get).post(proxy_post))
        .layer(DefaultBodyLimit::max(app_platform::ports::door::MAX_BODY))
        .with_state(dir)
}
fn owner(access: &Access) -> Result<()> {
    app_platform::access::captain(Some(Extension(access.clone())))
        .map(drop)
        .map_err(|_| Error::DENIED)
}
/// The providers of the computer `id`: the captain asks everything; a person asks their own computer, never a
/// chat, and reads the figures of any computer's subscriptions.
fn reach(
    access: &Access,
    delegated: &Option<Extension<Delegated>>,
    state: Service,
    id: &str,
    path: &str,
    figures: bool,
) -> Result<Shared> {
    if owner(access).is_ok() {
        return state.ok_or(Error::STORAGE);
    }
    let person = fleet_api::person(access, delegated)?;
    if path == "chat" {
        return Err(Error::DENIED);
    }
    let dir = state.ok_or(Error::STORAGE)?;
    let theirs = dir.read(|book| {
        let machine = book.fleet.machines.get(id);
        machine.is_some_and(|m| m.owner_id == person.id)
    })?;
    if !(figures || theirs) {
        return Err(Error::DENIED);
    }
    Ok(dir)
}

impl Directory {
    /// What a computer of the fleet asks of the server: `origin` is the address of the project as the server knows it, never
    /// as the machine says it.
    async fn fleet_receive(
        &self,
        from: &str,
        packet: &Packet,
        origin: &str,
    ) -> Result<(u16, Value)> {
        // A computer that joins is not a machine of the fleet yet: its code is its proof, and the address is the server's own.
        if let Command::Join {
            code,
            name,
            share,
            host,
        } = &packet.command
        {
            let join = fleet::Join {
                machine: from.to_owned(),
                name: name.clone(),
                cores: host.cpus,
                memory_mb: host.mem_bytes / (1 << 20),
                cpu_percent: share.cpu_percent,
                ram_percent: share.ram_percent,
                origin: origin.to_owned(),
            };
            // F101: the code of a person who is no longer of the project connects nothing.
            let issuer = self.read(|book| book.fleet.issuer(code, origin))??;
            if !self.belongs(&issuer) {
                return Err(Error::DENIED);
            }
            let joined = self.update(|book| book.fleet.join(code, join))?;
            self.push_state_behind();
            return Ok((
                200,
                json!({
                    "machineId": joined.machine.id,
                    "owner": joined.machine.owner_id,
                    "projectKey": joined.project_key,
                }),
            ));
        }
        // A disconnected computer says one more thing: what it still has of the tasks it was given.
        if let Command::Farewell {
            task,
            offset,
            data,
            done,
        } = &packet.command
        {
            self.forget(|book| book.fleet.admit_left(from, &packet.nonce, packet.issued))
                .ok_or(Error::STORAGE)??;
            let told = self
                .take_left(from, task, *offset, data, done.as_deref())
                .await?;
            return Ok((200, told));
        }
        // Everything else is of a machine of the fleet that is not revoked, once per packet.
        // The nonces are kept in memory only: a packet writes nothing just by coming.
        self.forget(|book| book.fleet.admit(from, &packet.nonce, packet.issued))
            .ok_or(Error::STORAGE)??;
        // What a machine asks is read against the crew as it is now; a crew that cannot be read lets nothing through.
        let crew = || self.crew()?.read().ok_or(Error::DENIED);
        match &packet.command {
            Command::Hello {
                share,
                host,
                hardware,
                version,
            } => {
                let before = self.at_hand(from);
                self.update(|book| {
                    book.fleet.hello(from, *share, *host)?;
                    if let Some(machine) = book.fleet.machines.get_mut(from) {
                        machine.version.clone_from(version);
                    }
                    if let Some(details) = hardware.as_ref().filter(|h| h.valid())
                        && let Some(machine) = book.fleet.machines.get_mut(from)
                    {
                        machine.hardware = Some(details.clone());
                    }
                    Ok(())
                })?;
                // A machine says hello every round: phones is told when that changed what it is.
                if before.is_err() {
                    self.push_state_behind();
                }
                // F96: the machine follows this version.
                let version = env!("CARGO_PKG_VERSION");
                Ok((200, json!({"online": true, "version": version})))
            }
            Command::Poll { phones, holds } => {
                self.update(|book| {
                    // A machine that says nothing of its turns (not updated yet) has not said it holds none.
                    if let Some(holds) = holds {
                        book.fleet.lose_unheld(from, holds);
                        let agents = holds.iter().map(|held| held.agent.clone());
                        book.fleet.held.insert(from.to_owned(), agents.collect());
                    }
                    Ok(())
                })?;
                let holds = holds.as_deref().unwrap_or_default();
                let (orders, stop) = self.give_orders(from, phones.as_deref(), holds).await?;
                let mut told = json!({"orders": orders});
                // Turns on that computer are signed as the ship's own are.
                if told["orders"].as_array().is_some_and(|o| !o.is_empty())
                    && let Some(author) = signs_as()
                {
                    told["author"] = author;
                }
                if !stop.is_empty() {
                    told["stop"] = json!(stop);
                }
                if self.access_waits(from).await {
                    told["access"] = json!(true);
                }
                Ok((200, told))
            }
            Command::Leave => {
                self.update(|book| book.fleet.leave(from))?;
                self.report_finished();
                self.access_ended(from).await;
                // phones is told before the machine is answered.
                self.push_state().await;
                Ok((200, json!({"ok": true})))
            }
            Command::Reply {
                order,
                status,
                data,
            } => {
                let crew = crew()?;
                if data.to_string().len() > fleet::MAX_BYTES {
                    // More than a reply may carry: a call ends at once, 502 for its caller, and the machine is refused. (Any other
                    // order is refused as it was, with no change.)
                    self.update(|book| {
                        book.fleet.refuse_call(from, order, 502, "reply-too-large")
                    })?;
                    return Err(Error::REPLY_TOO_LARGE);
                }
                self.update(|book| book.fleet.reply(&crew, from, order, status, data))?;
                self.report_finished();
                Ok((200, json!({"ok": true})))
            }
            Command::Model {
                r#box,
                token,
                ask,
                offset,
                data,
                done,
            } => {
                let crew = crew()?;
                let asked = model::Asked {
                    session: r#box,
                    token,
                    ask,
                    offset: *offset,
                };
                let told = self.model_request(from, &crew, asked, data, *done).await?;
                Ok((200, told))
            }
            Command::Vault {
                agent,
                name,
                reason,
                notes,
                phone,
                file,
                computer,
            } => {
                let crew = crew()?;
                let server = &self.identity.id;
                let (agent, task) =
                    self.read(|book| book.fleet.vault_ask(&crew, server, from, agent))??;
                // A turn of the core's program has no order: the ship's own record names its task.
                let task = task.or_else(|| {
                    let turns = self.turns.lock().ok()?;
                    let mut open = turns.iter();
                    let of = open.find(|((m, _), turn)| m == from && turn.agent == agent);
                    of.map(|((_, task), _)| task.clone())
                });
                let mut asked =
                    json!({"agent": agent, "task": task, "name": name, "reason": reason});
                if let Some(notes) = notes {
                    asked["notes"] = notes.clone();
                }
                if let Some(phone) = phone {
                    asked["phone"] = phone.clone();
                }
                if let Some(file) = file {
                    asked["file"] = file.clone();
                }
                if let Some(computer) = computer {
                    asked["computer"] = computer.clone();
                }
                // The phones take their time: not on a thread of the server.
                let ship = self.vault();
                let answer = tokio::task::spawn_blocking(move || (ship.0)(asked)).await;
                Ok((200, answer.map_err(|_| Error::STORAGE)?))
            }
            Command::Access { channel } => {
                let mut asked = channel.clone();
                // The computer is the one that signed, whatever it wrote.
                let channel = asked.as_object_mut().ok_or(Error::INVALID)?;
                channel.insert("machine".into(), json!(from));
                // Only this server says that a computer was disconnected.
                channel.remove("ended");
                let answer = self.carry_here(asked).await;
                Ok((200, answer.ok_or(Error::STORAGE)?))
            }
            Command::Answer {
                r#box,
                token,
                ask,
                offset,
            } => {
                let asked = model::Asked {
                    session: r#box,
                    token,
                    ask,
                    offset: *offset,
                };
                Ok((200, self.model_piece(from, &crew()?, asked).await?))
            }
            Command::Fetch {
                session,
                token,
                offset,
                have,
            } => {
                let crew = crew()?;
                let told = self
                    .fetch(from, &crew, session, token, *offset, have)
                    .await?;
                Ok((200, told))
            }
            Command::TaskFetch { task, offset, have } => {
                let piece = package::TurnPiece::Package { have };
                Ok((200, self.turn_piece(from, task, *offset, piece).await?))
            }
            Command::TaskPackage {
                task,
                offset,
                data,
                done,
            } => {
                let done = done.as_deref();
                let piece = package::TurnPiece::Work { data, done };
                Ok((200, self.turn_piece(from, task, *offset, piece).await?))
            }
            Command::Package {
                session,
                token,
                offset,
                data,
                done,
            } => {
                let crew = crew()?;
                let chunk = package::Incoming {
                    session,
                    token,
                    offset: *offset,
                    data,
                    done: done.as_deref(),
                };
                let told = self.package(from, &crew, chunk).await?;
                Ok((200, told))
            }
            // Taken above, from a disconnected computer alone.
            Command::Farewell { .. } => Err(Error::INVALID),
            Command::Frame {
                order,
                offset,
                data,
            } => {
                use base64::{Engine, engine::general_purpose::STANDARD};
                let bytes = STANDARD.decode(data).map_err(|_| Error::INVALID)?;
                // The picture is not kept in the book (nothing here is written): only what is in memory for the order changes.
                self.forget(|book| book.fleet.frame_chunk(from, order, *offset, &bytes))
                    .ok_or(Error::STORAGE)??;
                Ok((200, json!({"ok": true})))
            }
            Command::Join { .. } => Err(Error::DENIED),
        }
    }
    /// The poll of a machine: what waits for it is given at once; with nothing waiting it is held for a while and let go as soon as
    /// something comes (or the machine is ended). Its phones are checked each time it is taken.
    async fn give_orders(
        &self,
        from: &str,
        phones: Option<&[protocol::PhoneReport]>,
        holds: &[protocol::Held],
    ) -> Result<(Vec<fleet::WireOrder>, Vec<String>)> {
        let mut first = self.update(|book| book.fleet.poll(from, phones))?;
        // A report that was taken is told to phones now that the book holds it, once for this poll (not for each look of the held one).
        if phones.is_some() {
            self.push_state_behind();
        }
        self.with_phone_order(&mut first, self.take_phone_order(from).await);
        let hold = self.poll_hold();
        let stop = self.unwanted(holds)?;
        if !first.is_empty() || !stop.is_empty() || hold.is_zero() {
            return Ok((first, stop));
        }
        let end = tokio::time::Instant::now() + hold;
        loop {
            tokio::time::sleep(
                std::time::Duration::from_millis(100).min(end - tokio::time::Instant::now()),
            )
            .await;
            let taken = self.take_phone_order(from).await;
            let stop = self.unwanted(holds)?;
            if taken.is_some()
                || !stop.is_empty()
                || tokio::time::Instant::now() >= end
                || self.read(|book| book.fleet.has_news(from))?
            {
                let mut orders = self.update(|book| book.fleet.poll(from, phones))?;
                self.with_phone_order(&mut orders, taken);
                return Ok((orders, stop));
            }
        }
    }
    /// The turns a machine holds that are not wanted, by facts of the crew alone: the crew is paused, or the agent is not in it. That
    /// the server does not know the order, or that nobody waits for it, is no reason: after a restart the work would be broken off and
    /// paid for twice.
    fn unwanted(&self, holds: &[protocol::Held]) -> Result<Vec<String>> {
        if holds.is_empty() {
            return Ok(Vec::new());
        }
        let paused = pause::is_paused();
        let crew = self.crew()?.read();
        let removed = |agent: &str| {
            app_core::exclusion::excluded().contains(agent)
                || crew
                    .as_ref()
                    .is_some_and(|crew| !crew.members.iter().any(|member| member["id"] == agent))
        };
        Ok(holds
            .iter()
            .filter(|held| paused || removed(&held.agent))
            .map(|held| held.order.clone())
            .collect())
    }
    /// The signed receipt for a command of the fleet, and the status in it: an error of the fleet is the receipt's own status.
    async fn fleet_answer(
        &self,
        from: String,
        packet: Packet,
        origin: &str,
    ) -> Result<(u16, Envelope)> {
        let (status, data) = self
            .fleet_receive(&from, &packet, origin)
            .await
            .unwrap_or_else(|error| (error.0.as_u16(), error.message()));
        let receipt = self.identity.sign(
            REPLY,
            &Receipt {
                to: from,
                nonce: packet.nonce,
                status,
                data,
            },
        )?;
        Ok((status, receipt))
    }
    async fn receive(&self, origin: &str, wire: Envelope) -> Result<Envelope> {
        let (from, packet) = self.verify(wire, origin)?;
        self.fleet_answer(from, packet, origin)
            .await
            .map(|(_, receipt)| receipt)
    }
}
async fn inbound(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Extension(publication): Extension<Publication>,
    headers: HeaderMap,
    Json(wire): Json<Envelope>,
) -> Result<Json<Envelope>> {
    if !access.external
        || access.user.is_some()
        || headers.contains_key(header::COOKIE)
        || headers.contains_key(header::ORIGIN)
        || headers.get("x-hornhoof").is_none_or(|v| v != "machine/1")
        || headers
            .get(header::CONTENT_TYPE)
            .is_none_or(|v| v != "application/json")
    {
        return Err(Error::DENIED);
    }
    let origin = publication.origin().ok_or(Error::DENIED)?;
    if headers.get(header::HOST).and_then(|h| h.to_str().ok()) != origin.strip_prefix("https://") {
        return Err(Error::DENIED);
    }
    dir.ok_or(Error::DENIED)?
        .receive(&origin, wire)
        .await
        .map(Json)
}

type DataResult = Result<(StatusCode, Json<Value>)>;
async fn proxy_get(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Path((id, path)): Path<(String, String)>,
    delegated: Option<Extension<Delegated>>,
    headers: HeaderMap,
) -> DataResult {
    let figures = matches!(path.as_str(), "rates" | "tokens" | "models");
    let dir = reach(&access, &delegated, dir, &id, &path, figures)?;
    let body = if figures {
        if headers.get_all("x-hornhoof-profile").iter().count() != 1 {
            return Err(Error::INVALID);
        }
        let profile = headers
            .get("x-hornhoof-profile")
            .and_then(|v| v.to_str().ok())
            .filter(|id| !id.is_empty() && id.len() <= 64)
            .ok_or(Error::INVALID)?;
        let mut body = json!({"expectedProfile":profile});
        if path == "tokens" {
            let since = headers
                .get("x-hornhoof-since")
                .and_then(|v| v.to_str().ok());
            body["since"] = since
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or(Error::INVALID)?
                .into();
        }
        Some(body)
    } else {
        None
    };
    proxy(dir, id, path, body, None, FleetCall::default()).await
}
/// What the server's own callers put beside a request to a computer.
type Within = (
    Option<Extension<CrewSource>>,
    Option<Extension<fleet::LaneOf>>,
    Option<Extension<fleet::LetterFiles>>,
);
async fn proxy_post(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Path((id, path)): Path<(String, String)>,
    delegated: Option<Extension<Delegated>>,
    (crew, lane, files): Within,
    judge: Option<Extension<caps::Judge>>,
    Json(body): Json<Value>,
) -> DataResult {
    if matches!(path.as_str(), "rates" | "tokens" | "models")
        || !body.is_object()
        || body.to_string().len() > fleet::MAX_BYTES
    {
        return Err(Error::INVALID);
    }
    let crew = crew.map(|Extension(source)| source);
    let call = FleetCall {
        lane: lane.map(|Extension(lane)| lane),
        files: files.map(|Extension(files)| files),
        user: access.user.clone(),
        judge: judge.map(|Extension(judge)| judge),
        officer: app_platform::documents::first_officer("shared/crew"),
    };
    let dir = reach(&access, &delegated, dir, &id, &path, false)?;
    // A sign-in or a key is put on a computer by its own person alone, the captain too.
    if path.starts_with("login") || (path == "profiles" && body["action"] == "add") {
        let who = access.user.as_ref().map(|user| user.id.as_str());
        if dir.read(|book| {
            let machine = book.fleet.machines.get(&id);
            machine.is_some_and(|m| Some(m.owner_id.as_str()) != who)
        })? {
            return Err(Error::DENIED);
        }
    }
    proxy(dir, id, path, Some(body), crew, call).await
}
/// Whether a person or the crew named a model or a level: an empty one and "auto" are none.
fn named(choice: &Value) -> bool {
    choice
        .as_str()
        .is_some_and(|v| !v.is_empty() && v != "auto")
}
struct AgentActivity(Option<String>);
impl AgentActivity {
    fn start(agent: Option<String>) -> Self {
        if let Some(id) = agent.as_deref() {
            activity::report(id, activity::State::Working);
        }
        Self(agent)
    }
    fn finish(mut self, state: activity::State) {
        if let Some(id) = self.0.take() {
            activity::report(&id, state);
        }
    }
}
impl Drop for AgentActivity {
    fn drop(&mut self) {
        if let Some(id) = self.0.take() {
            activity::report(&id, activity::State::Cancelled);
        }
    }
}
fn status_state(status: StatusCode) -> activity::State {
    match status {
        StatusCode::UNAUTHORIZED => activity::State::SignIn,
        StatusCode::TOO_MANY_REQUESTS => activity::State::Limit,
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT => activity::State::Timeout,
        StatusCode::SERVICE_UNAVAILABLE | StatusCode::BAD_GATEWAY => activity::State::Offline,
        _ => activity::State::Failure,
    }
}
fn error_state(error: Error) -> activity::State {
    if error.1 == Error::STORAGE.1 {
        return activity::State::Failure;
    }
    status_state(error.0)
}
fn has_reply(data: &Value) -> bool {
    data.get("reply")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
}

/// What a call through a machine of the fleet needs besides the crew: how the lane of an agent is asked, and for whom.
#[derive(Default)]
struct FleetCall {
    lane: Option<fleet::LaneOf>,
    files: Option<fleet::LetterFiles>,
    user: Option<Principal>,
    judge: Option<caps::Judge>,
    /// The first officer of this server's crew: the computer keeps no crew record to ask.
    officer: Option<String>,
}
struct FleetThrough<'a> {
    id: &'a str,
    path: &'a str,
    agent: Option<&'a str>,
    body: Option<Value>,
    crew: Option<CrewSource>,
    call: FleetCall,
}
/// What a machine said to a call, as this server passes it on: 200 and the errors of an answer (400..=599) with the body the machine gave,
/// except 401 and 407, which must never look like this server's own sign-in or a proxy's; anything else (informational, success that is not
/// 200, redirection, no number, out of range) is 502 `bad-reply` and the body is not passed. A 401 is the machine's subscription without
/// its sign-in: it goes as a failed turn whose reason is that, in this server's words.
fn answer_of(data: &Value) -> DataResult {
    if data["status"] == 401 {
        let told = json!({"error": "Sign-in required", "reason": "sign_in"});
        return Ok((StatusCode::BAD_GATEWAY, Json(told)));
    }
    let code = data["status"]
        .as_u64()
        .filter(|code| *code == 200 || ((400..=599).contains(code) && ![401, 407].contains(code)))
        .and_then(|code| u16::try_from(code).ok())
        .and_then(|code| StatusCode::from_u16(code).ok())
        .ok_or(Error::BAD_REPLY)?;
    Ok((code, Json(data["body"].clone())))
}
/// A refused call leaves one line with the machine's status and its own word for it: whoever asked is told a status alone.
fn log_refusal(data: &Value) {
    if data["status"] == 200 {
        return;
    }
    let body = &data["body"];
    let said = ["code", "reason", "error"]
        .iter()
        .find_map(|key| body[*key].as_str())
        .unwrap_or_default();
    let said: String = said.chars().take(160).collect();
    eprintln!("machines: a call was answered {}: {said:?}", data["status"]);
}
/// A subscription explicitly on the node uses its local profile. A central subscription
/// with only the agent on the node stays on the existing model relay.
fn uses_node_profile(
    crew: &app_platform::documents::CrewSnapshot,
    machine: &str,
    agent: &str,
    body: &Value,
) -> Result<bool> {
    let subscription = delegation::subscription_of(crew, agent).ok_or(Error::DENIED)?;
    match subscription["machineId"].as_str().map(str::trim) {
        None | Some("local" | "") => return Ok(false),
        Some(id) if id == machine => (),
        _ => return Err(Error::DENIED),
    }
    if delegation::field(subscription, "profileId")?.trim()
        != delegation::field(body, "expectedProfile")?
    {
        return Err(Error::DENIED);
    }
    Ok(true)
}

/// The ship's copy of `task` is made ready for a turn of `agent` on a computer. `Err`: why the turn must not
/// run, as it is told.
async fn task_ready(
    dir: &Shared,
    agent: &str,
    task: &str,
) -> Result<std::result::Result<(), Value>> {
    let (ready, agent, task) = (dir.tasks().ready, agent.to_owned(), task.to_owned());
    let answer = tokio::task::spawn_blocking(move || ready(&agent, &task))
        .await
        .map_err(|_| Error::STORAGE)?;
    Ok(answer.map_err(|reason| json!({"error": "task-copy-unavailable", "reason": reason})))
}

async fn ask_node(dir: &Shared, id: &str, path: &str, body: Value) -> DataResult {
    // F91: a work turn on a task goes with a session for its package.
    let mut task = None;
    let named = body["taskId"].as_str();
    if let (true, Some(named), Some(agent)) = (path == "chat", named, body["agentId"].as_str()) {
        match task_ready(dir, agent, named).await? {
            Ok(()) => task = Some(named.to_owned()),
            Err(told) => return Ok((StatusCode::CONFLICT, Json(told))),
        }
    }
    // Kept, as for a call: the task given to the computer is what its farewell is judged by after a restart.
    // A turn, or what brings and takes its task's files: no clock of a call ends it.
    let turn = path == "chat" || body.get("declare").is_some() || body.get("turn_ended").is_some();
    let (order, session) = dir.update(|book| {
        let order = book.fleet.queue_provider(id, path, body, task)?;
        let session = book.fleet.session_of(&order);
        Ok((order, session))
    })?;
    let _over = CallGuard {
        dir: dir.clone(),
        order: order.clone(),
        session,
        underway: None,
    };
    await_reply(dir, &order, turn).await
}

/// F96: a turn of an agent is counted while it runs.
fn counted(agent: Option<&str>) -> Result<Option<Turn>> {
    agent
        .map(|_| app_platform::activity::turn().ok_or(Error::LEAVING))
        .transpose()
}

/// An order an earlier version of a machine does not serve: it refuses it like any unknown word, and the person is told
/// that the computer needs the update.
async fn ask_newer(dir: &Shared, id: &str, path: &str, body: Value) -> DataResult {
    newer(dir, id, ask_node(dir, id, path, body).await)
}

/// An earlier version refuses what it does not know as `denied` for its subscriptions and as `bad-order` for a call.
/// From a machine of another version both are a 409, so a letter waits for the update; a machine of this version
/// refuses in earnest, and its words go on.
fn newer(dir: &Shared, id: &str, told: DataResult) -> DataResult {
    let told = told?;
    let refused = matches!(
        (told.0.as_u16(), told.1.0["error"].as_str()),
        (403, Some("denied")) | (400, Some("bad-order"))
    );
    if refused && !same_version(dir, id)? {
        return Err(Error::MACHINE_OUTDATED);
    }
    Ok(told)
}

fn same_version(dir: &Shared, id: &str) -> Result<bool> {
    dir.read(|book: &directory::Book| {
        let machine = book.fleet.machines.get(id);
        machine.is_some_and(|m| m.version.as_deref() == Some(env!("CARGO_PKG_VERSION")))
    })
}

/// A call for an agent through a machine of the fleet: only when the crew binds that agent to that very machine (one place for a chat
/// and for a session). Catalogue, rates and models always come from the requested node.
/// A chat goes in the work slice's lane for the agent (409 `sign-in-profile` when its profile needs a sign-in, 429 `limit` when the
/// profile is held at the threshold, 503 `runtime-not-ready` when the slice does not answer, 409 `attachments_unsupported` in the slice's words for a
/// letter with a file; 409 `review-not-on-machine` for a review turn, before the lane is asked), as an order in the queue of the machine; the
/// reply of the machine is the answer. It waits for it as long as the directory says, and not on any lock; the machine ended meanwhile is 403
/// `revoked`; nothing is left of a call that ended.
/// A numbered letter (`requestId`) is not run twice: a second one while it is under way is 409 `busy`, one that has its reply gets it with no
/// order, 409 `request_mismatch` or `outcome_unknown` and 503 `unavailable` are the work slice's refusals, and the slice is told how the letter
/// ended (see `letters`).
async fn through_the_fleet(dir: &Shared, call: FleetThrough<'_>) -> DataResult {
    let FleetThrough {
        id,
        path,
        agent,
        body,
        crew,
        call:
            FleetCall {
                lane,
                files,
                user,
                officer,
                ..
            },
    } = call;
    if matches!(path, "rates" | "tokens" | "models") || (path == "profiles" && body.is_none()) {
        return ask_node(dir, id, path, body.unwrap_or(Value::Null)).await;
    }
    // The subscriptions of that machine are the owner's as this one's are: the same window, run over there. What is
    // typed goes through memory only, and a machine that is offline is told at once.
    if matches!(
        path,
        "profiles" | "login" | "login/check" | "login/code" | "cancel"
    ) {
        return ask_newer(dir, id, path, body.ok_or(Error::INVALID)?).await;
    }
    let agent = agent.ok_or(Error::DENIED)?;
    let crew = crew.and_then(|source| source.read()).ok_or(Error::DENIED)?;
    let mut request = body.ok_or(Error::INVALID)?;
    fleet::runs_on(&crew, agent, id)?;
    dir.at_hand(id)?;
    let node_profile = uses_node_profile(&crew, id, agent, &request)?;
    // The first officer's level is the ship's decision and goes along in the order.
    let leads = leads(&officer, agent)
        && !crew
            .members
            .iter()
            .any(|m| m["id"] == agent && named(&m["effort"]));
    if leads && path == "chat" && !named(&request["effort"]) {
        request["effort"] = json!(app_core::OFFICER_EFFORT);
    }
    if node_profile {
        delegation::validate(path, &request)?;
        if let (true, Some(files)) = (path == "chat", files)
            && let Err(answer) = put_files(&files, agent, &mut request)
        {
            return answer;
        }
        name_assigned(&crew, agent, leads, &mut request);
        if request["start"] == true {
            declare_at_open(dir, id, agent, &crew).await;
        }
        return ask_newer(dir, id, path, request).await;
    }
    if path != "chat" {
        return Err(Error::CALL_NOT_CONNECTED);
    }
    let (Some(lane), Some(user)) = (lane, user) else {
        return Err(Error::RUNTIME_NOT_READY);
    };
    if request.get("taskId").is_some() {
        return Err(Error::WORKSPACE_NOT_READY);
    }
    // Before anything is asked: a repeat of a numbered letter while this one is under way would be charged.
    let letters::Taken::Free(mut underway) = dir.take_letter(agent, &request)? else {
        return letters::busy();
    };
    // Asked before the lane, which takes a turn of the profile: a call that cannot be queued costs nothing.
    dir.read(|book| book.fleet.room_for(id, None))??;
    let fleet::Laned { lane, letter } =
        match lane_for(&lane, user, agent, &request, underway.as_mut()) {
            Ok(lane) => lane,
            Err(answer) => return answer,
        };
    put_letter(&mut request, letter)?;
    let (order, session) = dir.update(|book| {
        let order = book.fleet.queue_call(&crew, id, agent, lane, request)?;
        let session = book.fleet.session_of(&order);
        Ok((order, session))
    })?;
    // From here the call is over whatever way this future ends: answered, timed out, an error, or dropped by a caller that went away.
    let _over = CallGuard {
        dir: dir.clone(),
        order: order.clone(),
        session,
        underway,
    };
    newer(dir, id, await_reply(dir, &order, true).await)
}
/// The reply of the machine to this call, waited for as long as the directory says and on no lock.
/// A turn the machine has taken is not ended by a clock: by the reply, by the machine being ended, by a pause, or by the machine no
/// longer holding it. A turn still waiting to be taken and a question about the machine have the call's term.
async fn await_reply(dir: &Shared, order: &str, turn: bool) -> DataResult {
    let wait = if turn {
        dir.turn_wait()
    } else {
        Some(dir.call_wait())
    };
    let end = wait.map(|wait| tokio::time::Instant::now() + wait);
    let start = tokio::time::Instant::now() + dir.call_wait();
    let began = pause::epoch();
    loop {
        match dir.read(|book| book.fleet.call_state(order))? {
            fleet::CallState::Answered(data) => {
                log_refusal(&data);
                break answer_of(&data);
            }
            fleet::CallState::Gone => {
                // The slot goes only when the machine is ended.
                break Err(Error::REVOKED);
            }
            fleet::CallState::Waiting => {}
        }
        if turn && pause::paused_since(began) {
            break Err(Error::PAUSED);
        }
        if end.is_some_and(|end| end <= tokio::time::Instant::now()) {
            break Err(Error::TIMEOUT);
        }
        if turn
            && start <= tokio::time::Instant::now()
            && dir.read(|book| book.fleet.is_queued(order))?
        {
            break Err(Error::MACHINE_OFFLINE);
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}
/// Ends a call when it is dropped: nothing of it is left in the book (slot, order waiting or given, the tag of its token), so the token
/// of its session stops working with it. Nothing is written for it (a call is not kept), so it cannot fail.
struct CallGuard {
    dir: Shared,
    order: String,
    /// What the call's session holds besides its token (an export of its task), let go with it however the call ended.
    session: Option<String>,
    /// The numbered letter of the call: told how the call ended, and let go after that, when this is dropped.
    underway: Option<letters::Underway>,
}
impl Drop for CallGuard {
    fn drop(&mut self) {
        let ended = self.dir.forget(|book| book.fleet.finish_call(&self.order));
        // How it ended is remembered before anything that can panic: the letter is told when this is dropped, whatever happens.
        if let Some(underway) = &mut self.underway {
            underway.ended(ended);
        }
        // After the call is finished: a fetch that is still making an export finds the call gone when it takes the lock this takes next.
        if let Some(session) = &self.session {
            self.dir.release_session(session);
        }
    }
}

/// An attach that opens the terminal (`start`) also names the model and effort its agent is assigned: that
/// machine's crew does not know the agent.
fn name_assigned(
    crew: &app_platform::documents::CrewSnapshot,
    agent: &str,
    leads: bool,
    body: &mut Value,
) {
    if body.get("start").is_none() {
        return;
    }
    if leads {
        body["effort"] = json!(app_core::OFFICER_EFFORT);
    }
    if let Some(member) = crew.members.iter().find(|m| m["id"] == agent) {
        for key in ["model", "effort"] {
            if named(&member[key]) {
                body[key] = member[key].clone();
            }
        }
    }
}

async fn proxy(
    dir: Shared,
    id: String,
    path: String,
    body: Option<Value>,
    crew: Option<CrewSource>,
    call: FleetCall,
) -> DataResult {
    if !policy::safe_path(&path, body.is_some()) {
        return Err(Error::DENIED);
    }
    if path == "profiles"
        && body
            .as_ref()
            .is_some_and(|v| !matches!(v["action"].as_str(), Some("add" | "delete" | "sign-out")))
    {
        return Err(Error::DENIED);
    }
    // An id that is no machine of the fleet is called by nobody.
    if !dir.read(|book| book.fleet.machines.contains_key(&id))? {
        return Err(Error::DENIED);
    }
    if let Some(request) = body.as_ref() {
        match path.as_str() {
            "chat" | "session" => delegation::validate(&path, request)?,
            "profiles" if request["action"] == "add" => delegation::validate_add(request)?,
            _ => {}
        }
    }
    let is_chat = path == "chat";
    // The agent a call acts for: a chat that names one, and a session.
    let bound_agent = body
        .as_ref()
        .filter(|_| matches!(path.as_str(), "chat" | "session"))
        .and_then(|request| delegation::field(request, "agentId").ok())
        .map(str::to_owned);
    let chat_agent = bound_agent.clone().filter(|_| is_chat);
    let pause_epoch = pause::epoch();
    let session = path == "session";
    let mut body = body;
    // Keystrokes: the machine knows neither the ship's pause nor the project's thresholds.
    if session
        && let Some(request) = body.as_mut()
        && matches!(request["action"].as_str(), Some("input" | "press"))
    {
        if pause::is_paused() {
            return Err(Error::keystrokes(423, "paused").unwrap_or(Error::PAUSED));
        }
        // F45: what may start a turn is marked at the threshold; the machine then judges as at home
        // (a running turn and the CLI's own question are still answered).
        let submits =
            request["paste"] != true && request["data"].as_str().is_some_and(|d| d.contains('\r'));
        let over = submits
            && if let (Some(judge), Some(user), Some(crew)) = (
                &call.judge,
                &call.user,
                crew.as_ref().and_then(CrewSource::read),
            ) {
                caps::held(&dir, &crew, &id, request, (judge, user))
                    .await
                    .is_some()
            } else {
                false
            };
        if let Some(fields) = request.as_object_mut() {
            fields.remove("atThreshold");
            if over {
                fields.insert("atThreshold".into(), json!(true));
            }
        }
    }
    // F45: a turn on that computer's own subscription is held here, before anything of it is sent.
    if is_chat
        && let (Some(judge), Some(user), Some(request)) = (&call.judge, &call.user, body.as_ref())
        && let Some(crew) = crew.as_ref().and_then(CrewSource::read)
        && let Some(refusal) = caps::held(&dir, &crew, &id, request, (judge, user)).await
    {
        if let Some(agent) = chat_agent.as_deref() {
            activity::report(agent, activity::State::Limit);
        }
        return Ok((StatusCode::TOO_MANY_REQUESTS, Json(refusal)));
    }
    // After the wait for the figures: a pause that came meanwhile lets no order out.
    if is_chat && pause::paused_since(pause_epoch) {
        return Err(Error::PAUSED);
    }
    let guard = AgentActivity::start(chat_agent.clone());
    let through = FleetThrough {
        id: &id,
        path: &path,
        agent: bound_agent.as_deref(),
        body,
        crew,
        call,
    };
    let _turn = counted(chat_agent.as_deref())?;
    let mut result = through_the_fleet(&dir, through).await;
    // Nothing is typed while the ship is paused, so its view says so.
    if session
        && pause::is_paused()
        && let Ok((_, Json(data))) = &mut result
        && data.get("write").is_some()
    {
        data["write"] = json!(false);
    }
    if is_chat && pause::paused_since(pause_epoch) {
        guard.finish(activity::State::Cancelled);
        return Err(Error::PAUSED);
    }
    match &result {
        Ok((status, Json(data))) => guard.finish(if status.is_success() {
            if has_reply(data) {
                activity::State::Finished
            } else {
                activity::State::Failure
            }
        } else {
            status_state(*status)
        }),
        Err(err) => guard.finish(error_state(*err)),
    }
    result
}
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
