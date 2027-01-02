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
#[path = "far.rs"]
mod far;
mod lent;
#[path = "limits.rs"]
mod limits;
// The rules of the fleet: the routes and the door of a machine (join, hello, poll, leave, reply, output) use them.
#[path = "fleet.rs"]
mod fleet;
#[path = "fleet_api.rs"]
mod fleet_api;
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
#[path = "sign_in.rs"]
mod sign_in;
#[path = "received.rs"]
mod received;
#[path = "transport.rs"]
mod transport;

use app_core::{
    access::{Access, Delegated, Principal, Publication},
    pause,
};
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
    /// F98: this sign-in is not carried; the person signs in on the other computer.
    const SIGN_IN_STAYS: Self = Self(StatusCode::CONFLICT, "sign-in-stays");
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
    /// There was no connection: the packet was not carried, so it can be sent again.
    const AWAY: Self = Self(StatusCode::BAD_GATEWAY, "away");
    /// A machine of the fleet that the crew binds an agent to is offline now.
    const MACHINE_OFFLINE: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "machine-offline");
    /// The machine does not know the order: it runs an earlier version.
    const MACHINE_OUTDATED: Self = Self(StatusCode::CONFLICT, "machine-update");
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
    /// The work slice cannot say what an agent runs on yet, or does not answer: nothing is sent to a machine.
    const RUNTIME_NOT_READY: Self = Self(StatusCode::SERVICE_UNAVAILABLE, "runtime-not-ready");
    /// More than one answer to a computer can carry.
    const TOO_LARGE: Self = Self(StatusCode::PAYLOAD_TOO_LARGE, "too-large");
    /// What a machine said to a call is not an answer of the kind a server passes on (see `answer_of`).
    const BAD_REPLY: Self = Self(StatusCode::BAD_GATEWAY, "bad-reply");
    /// The copies of the tasks are not at hand (task-copies is not connected to this slice): nothing is made up.
    const COPIES_NOT_CONNECTED: Self =
        Self(StatusCode::SERVICE_UNAVAILABLE, "copies-not-connected");
    /// Task-copies refused the bundle of the task for the agent.
    const COPY_REFUSED: Self = Self(StatusCode::CONFLICT, "copy-refused");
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
    fn message(self) -> Value {
        // A machine that is offline is told with a `code` too: providers reads it. So are the refusals of a repeated letter.
        if [
            Self::MACHINE_OFFLINE,
            Self::LETTER_RUNNING,
            Self::SIGN_IN_STAYS,
            Self::OUTCOME_UNKNOWN,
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
/// `task_bring` (before the letter of the board) and `task_take` (at "done") of the operations: the task's copy
/// on the agent's connected computer. Bring: `{folder}` of the copy there. Take: `{handIn}` as providers says one.
/// `{refused}` or a refused hand-in: why; an error: the computer did not answer.
pub(super) fn task_files(input: &Value, take: bool) -> std::result::Result<Value, OperationError> {
    let store = app_platform::storage::Store::current();
    let crew = app_platform::documents::crew_snapshot(&store)
        .ok()
        .flatten()
        .ok_or(OperationError::Internal)?;
    task_files_in(operating(), &crew, input, take)
}
fn task_files_in(
    dir: Option<Shared>,
    crew: &app_platform::documents::CrewSnapshot,
    input: &Value,
    take: bool,
) -> std::result::Result<Value, OperationError> {
    let field = |name: &'static str| {
        let said = input[name].as_str().filter(|s| !s.is_empty());
        said.map(str::to_owned).ok_or(OperationError::Invalid(name))
    };
    let (agent, task) = (field("agent")?, field("taskId")?);
    // The work may be taken from a computer the agent has left: the caller names it then.
    let machine = input["computer"]
        .as_str()
        .or_else(|| delegation::subscription_of(crew, &agent)?["machineId"].as_str())
        .filter(|id| !matches!(*id, "local" | ""))
        .ok_or(OperationError::Invalid("agent"))?
        .to_owned();
    let dir = dir.ok_or(OperationError::Internal)?;
    waited(async move {
        // The ship's copy of the task is made before anything of it goes to the computer.
        if let Err(told) = task_ready(&dir, &agent, &task)
            .await
            .map_err(|_| OperationError::Internal)?
        {
            return Ok(json!({ "refused": told["reason"] }));
        }
        open_turn(&dir, &machine, &task, &agent, !take)?;
        let order = if take { "take" } else { "bring" };
        let body = json!({ order: { "task": task } });
        match ask_node(&dir, &machine, "task", body).await {
            Ok((status, Json(told))) if status.is_success() => Ok(told),
            Ok((_, Json(told))) => Ok(json!({ "refused": told["error"] })),
            Err(_) => Err(OperationError::Internal),
        }
    })
}
/// The ship's record that the files of `task` are asked of `machine`: what its package and its work are let by.
/// Kept in memory: a take opens it again after a restart, and remembers the work already taken.
fn open_turn(
    dir: &Shared,
    machine: &str,
    task: &str,
    agent: &str,
    anew: bool,
) -> std::result::Result<(), OperationError> {
    let key = (machine.to_owned(), task.to_owned());
    let mut turns = dir.turns.lock().map_err(|_| OperationError::Internal)?;
    if !anew && turns.contains_key(&key) {
        return Ok(());
    }
    for ((of, _), turn) in turns.iter_mut() {
        turn.current &= of.as_str() != machine || turn.agent != agent;
    }
    let fresh = package::OpenTurn {
        agent: agent.to_owned(),
        taken: None,
        current: true,
    };
    turns.insert(key, fresh);
    if !anew {
        return Ok(());
    }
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
/// The tool `limits` (limits.rs). Blocks.
pub(super) fn limits(who: &Principal) -> std::result::Result<Value, OperationError> {
    let crew = app_platform::documents::read_records(&["shared/crew"]);
    let crew = crew.ok_or(OperationError::Internal)?;
    let runtime = tokio::runtime::Handle::try_current().map_err(|_| OperationError::Internal)?;
    let rates = |machine: &str, profile: &str| {
        if machine != "local" {
            return runtime.block_on(caps::told(&operating()?, machine, profile));
        }
        let (from, input) = (super::resources(), json!({ "profileId": profile }));
        app_platform::operations::call("shared/providers", who, "limits", input, from).ok()
    };
    Ok(limits::told(&crew.values["shared/crew"], rates))
}
/// `usage` of the operations (caps.rs), asked by the crew's beat.
pub(super) fn usage(who: &Principal, input: &Value) -> std::result::Result<Value, OperationError> {
    let dir = operating().ok_or(OperationError::Internal)?;
    let (who, input) = (who.clone(), input.clone());
    waited(async move { caps::usage(&dir, &input, &who).await })
}
/// `models` of the operations (caps.rs), asked by the crew's hiring.
pub(super) fn models(input: &Value) -> std::result::Result<Value, OperationError> {
    let dir = operating().ok_or(OperationError::Internal)?;
    let input = input.clone();
    waited(async move { caps::models(&dir, &input).await })
}
/// Starts the fleet background work (phones sync, door resume, lent agents, and the client loop), for the slice's `boot.rs`.
pub(super) async fn keep_client(port: Port) {
    if let Some(dir) = operating() {
        neighbour::keep_telling(&dir);
        door::resume(&dir);
        dir.access_known().await;
    }
    let source = match super::resources().dir("identity") {
        Ok(own) => client::JoinSource::host(
            own,
            std::sync::Arc::new(|name| super::resources().env(name).ok().flatten()),
        ),
        Err(_) => client::JoinSource::none(),
    };
    lent::keep_telling(operating);
    client::keep(operating, source, port).await;
}
/// The command of the owner of this installation that the host runs (`app-server machines door|join`), for the slice's facts.
pub(super) const OWNER_COMMAND: app_platform::facts::OwnerCommand = owner_cli::COMMAND;
/// Where the bundle of a task comes from in the application: `export_bundle` of task-copies, asked as the slice's service account (the agent is in the input). Not there
/// (the operation, or this slice as its caller) is `NotConnected`; its refusal comes by the word of its contract.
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
/// Whether by the ship's own record this computer has a letter the agent is not done with. What the computer says
/// of itself does not count: it is the one asking.
fn at_turn(computer: &str, agent: &str) -> bool {
    let who = app_platform::documents::crew_principal("machines", "Service");
    let input = json!({ "agent": agent, "computer": computer });
    app_platform::operations::call("shared/inbox", &who, "at_turn", input, super::resources())
        .is_ok_and(|said| said["yes"] == true)
}
/// The vault of this installation as a ship (`agent` of `shared/vault`).
fn vault_slice() -> fleet::ShipVault {
    fleet::ShipVault(std::sync::Arc::new(|input| {
        let who = app_platform::documents::crew_principal("machines", "Service");
        // The ship's tools are asked by the same road.
        if let Some(tool) = input.get("tool") {
            let agent = input["agent"].as_str().unwrap_or_default();
            let name = tool["name"].as_str().unwrap_or_default();
            let body = match app_platform::tools::answer(agent, name, &tool["arguments"]) {
                Ok(done) => json!({"done": done}),
                Err(why) => json!({"refused": why}),
            };
            return json!({"status": 200, "body": body});
        }
        app_platform::operations::call("shared/vault", &who, "agent", input, super::resources())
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
        far::open_road();
        // F96: a joined computer waits for its ship's version before checking releases on its own.
        if matches!(dir.client(), Ok(Some(_))) {
            app_platform::ports::update::follow(Some(""));
        }
    }
    routes(dir)
}
/// F64: once this installation has joined a ship, the lines of its agents take from the ship's vault.
fn give_ship_vault(dir: Shared) {
    app_platform::ports::ship_vault::give(move |input| {
        let client = match dir.client() {
            Ok(None) => return None,
            client => client.ok().flatten(),
        };
        let input = match &client {
            // Of its agents a computer asks the ship only about those it lent.
            Some(client) => lent::asked_of_ship(client, input)?,
            None => input,
        };
        let dir = dir.clone();
        Some(Box::pin(async move { dir.ship_vault(client, input).await }))
    });
}
impl Directory {
    /// F64: what a line of this computer asks of the vault, asked of the ship it joined; nothing of the answer is kept or written down.
    pub(super) async fn ship_vault(
        &self,
        client: Option<client::Client>,
        input: Value,
    ) -> (u16, Value) {
        let unreachable = || {
            let word = "The ship does not answer";
            (503, json!({"error": word}))
        };
        let Some(client) = client else {
            return unreachable();
        };
        let text = |key: &str| input[key].as_str().map(str::to_owned);
        let command = || Command::Vault {
            agent: text("agent").unwrap_or_default(),
            name: text("name"),
            reason: text("reason"),
            tool: input.get("tool").cloned(),
        };
        let remote = client.server_remote();
        let mut told = self.exchange(&client.server, &remote, command()).await;
        // A tool waits for a ship that is away: a letter the agent writes meanwhile is not lost.
        while input.get("tool").is_some() && matches!(told, Err(Error::AWAY)) {
            tokio::time::sleep(client::PAUSE).await;
            told = self.exchange(&client.server, &remote, command()).await;
        }
        match told {
            Ok(receipt) if receipt.status == 200 => (
                receipt.data["status"].as_u64().unwrap_or(502) as u16,
                receipt.data["body"].clone(),
            ),
            Ok(_) => (403, json!({"error": "The ship refuses this"})),
            Err(_) => unreachable(),
        }
    }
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
        .route("/sign-in", post(sign_in::carry))
        .route("/{id}/providers/{*path}", get(proxy_get).post(proxy_post))
        .layer(DefaultBodyLimit::max(app_platform::ports::door::MAX_BODY))
        .with_state(dir)
}
fn owner(access: &Access) -> Result<()> {
    app_platform::access::captain(Some(Extension(access.clone())))
        .map(drop)
        .map_err(|_| Error::DENIED)
}
/// The providers of the computer `id`: the captain asks everything; a person asks their own computer, and reads
/// the figures of any computer's subscriptions.
fn reach(
    access: &Access,
    delegated: &Option<Extension<Delegated>>,
    state: Service,
    id: &str,
    figures: bool,
) -> Result<Shared> {
    if owner(access).is_ok() {
        return state.ok_or(Error::STORAGE);
    }
    let person = fleet_api::person(access, delegated)?;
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
                    far::met(from);
                }
                // F96: the machine follows this version.
                let version = env!("CARGO_PKG_VERSION");
                Ok((200, json!({"online": true, "version": version})))
            }
            Command::Poll { phones } => {
                let orders = self.give_orders(from, phones.as_deref()).await?;
                let mut told = json!({"orders": orders});
                if pause::is_paused() {
                    told["paused"] = json!(true);
                }
                // Turns on that computer are signed as the ship's own are.
                if told["orders"].as_array().is_some_and(|o| !o.is_empty())
                    && let Some(author) = signs_as()
                {
                    told["author"] = author;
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
                if data.to_string().len() > fleet::MAX_BYTES {
                    return Err(Error::REPLY_TOO_LARGE);
                }
                self.update(|book| book.fleet.reply(from, order, status, data))?;
                self.report_finished();
                Ok((200, json!({"ok": true})))
            }
            Command::Vault {
                agent,
                name,
                reason,
                tool,
            } => {
                let crew = crew()?;
                // One moved away ends its turn where it was, with the tools of the ship.
                let moved = fleet::runs_on(&crew, agent, from).is_err() && at_turn(from, agent);
                let agent = self.read(|book| book.fleet.vault_ask(&crew, from, agent, moved))??;
                // The task of its turn, for the log: the ship's own record names it.
                let task = self.turns.lock().ok().and_then(|turns| {
                    let mut open = turns.iter();
                    let of = open.find(|((m, _), turn)| {
                        m == from && turn.agent == agent && turn.current && turn.taken.is_none()
                    });
                    of.map(|((_, task), _)| task.clone())
                });
                let mut asked =
                    json!({"agent": agent, "task": task, "name": name, "reason": reason});
                if let Some(tool) = tool {
                    asked["tool"] = tool.clone();
                }
                // A tool takes its time: not on a thread of the server.
                let ship = self.vault();
                let answer = tokio::task::spawn_blocking(move || (ship.0)(asked)).await;
                Ok((200, answer.map_err(|_| Error::STORAGE)?))
            }
            Command::Access { channel } => {
                let mut asked = channel.clone();
                // The computer is the one that signed, whatever it wrote.
                let channel = asked.as_object_mut().ok_or(Error::INVALID)?;
                channel.insert("machine".into(), json!(from));
                // Only this server says that a computer was disconnected, what it is called and whose it is.
                for own in ["ended", "name", "owner"] {
                    channel.remove(own);
                }
                let answer = self.carry_here(asked).await;
                Ok((200, answer.ok_or(Error::STORAGE)?))
            }
            Command::News { news } => {
                let crew = crew()?;
                if news.iter().any(|(name, _)| name == "core.up") {
                    far::met(from);
                }
                let typed_there = |agent: &str| at_turn(from, agent);
                for (name, body) in far::news_of(from, &crew, news, typed_there) {
                    app_platform::aicore::heard(name, body.clone());
                }
                Ok((200, json!({"ok": true})))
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
    ) -> Result<Vec<fleet::WireOrder>> {
        let mut news = self.news();
        let mut phone_orders = app_platform::bells::PHONE_ORDER.subscribe();
        let mut first = self.update(|book| book.fleet.poll(from, phones))?;
        // A report that was taken is told to phones now that the book holds it, once for this poll (not for each look of the held one).
        if phones.is_some() {
            self.push_state_behind();
        }
        self.with_phone_order(&mut first, self.take_phone_order(from).await);
        let hold = self.poll_hold();
        if !first.is_empty() || hold.is_zero() {
            return Ok(first);
        }
        let end = tokio::time::Instant::now() + hold;
        loop {
            tokio::select! {
                _ = news.changed() => {}
                _ = phone_orders.changed() => {}
                () = tokio::time::sleep_until(end) => {}
            }
            let taken = self.take_phone_order(from).await;
            if taken.is_some()
                || tokio::time::Instant::now() >= end
                || self.read(|book| book.fleet.has_news(from))?
            {
                let mut orders = self.update(|book| book.fleet.poll(from, phones))?;
                self.with_phone_order(&mut orders, taken);
                return Ok(orders);
            }
        }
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
    let dir = reach(&access, &delegated, dir, &id, figures)?;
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
    proxy(dir, id, path, body).await
}
async fn proxy_post(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Path((id, path)): Path<(String, String)>,
    delegated: Option<Extension<Delegated>>,
    Json(body): Json<Value>,
) -> DataResult {
    if matches!(path.as_str(), "rates" | "tokens" | "models")
        || !body.is_object()
        || body.to_string().len() > fleet::MAX_BYTES
    {
        return Err(Error::INVALID);
    }
    let dir = reach(&access, &delegated, dir, &id, false)?;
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
    proxy(dir, id, path, Some(body)).await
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
    // What brings and takes a task's files has no clock of a call.
    let long = path == "task";
    let order = dir.update(|book| book.fleet.queue_provider(id, path, body))?;
    let _over = CallGuard {
        dir: dir.clone(),
        order: order.clone(),
    };
    await_reply(dir, &order, long).await
}

/// An order an earlier version of a machine does not serve: it refuses it like any unknown word, and the person is told
/// that the computer needs the update.
async fn ask_newer(dir: &Shared, id: &str, path: &str, body: Value) -> DataResult {
    newer(dir, id, ask_node(dir, id, path, body).await)
}

/// An earlier version refuses what it does not know as `denied` or `invalid` for its subscriptions and as `bad-order`
/// for a call. From a machine of another version all are a 409, so a letter waits for the update; a machine of this version
/// refuses in earnest, and its words go on.
fn newer(dir: &Shared, id: &str, told: DataResult) -> DataResult {
    let told = told?;
    let refused = matches!(
        (told.0.as_u16(), told.1.0["error"].as_str()),
        (403, Some("denied")) | (400, Some("bad-order" | "invalid"))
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

/// The reply of the machine to this call, waited for as long as the directory says and on no lock.
/// A task's files the machine has taken to move are not ended by a clock: by the reply, by the machine being ended,
/// gone silent or started again, or by a pause. An order still waiting to be taken and a question about the machine have
/// the call's term.
async fn await_reply(dir: &Shared, order: &str, long: bool) -> DataResult {
    let wait = if long {
        dir.turn_wait()
    } else {
        Some(dir.call_wait())
    };
    let end = wait.map(|wait| tokio::time::Instant::now() + wait);
    let start = tokio::time::Instant::now() + dir.call_wait();
    let began = pause::epoch();
    let mut news = dir.news();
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
        if long {
            dir.read(|book| book.fleet.may_answer(order))??;
        }
        if long && pause::paused_since(began) {
            break Err(Error::PAUSED);
        }
        if end.is_some_and(|end| end <= tokio::time::Instant::now()) {
            break Err(Error::TIMEOUT);
        }
        if long
            && start <= tokio::time::Instant::now()
            && dir.read(|book| book.fleet.is_queued(order))?
        {
            break Err(Error::MACHINE_OFFLINE);
        }
        // Neither a computer that falls silent nor a pause rings: a wait with no clock of its own looks each second.
        let now = tokio::time::Instant::now();
        let until = match long {
            true => [Some(start).filter(|start| *start > now), end]
                .into_iter()
                .flatten()
                .fold(now + std::time::Duration::from_secs(1), std::cmp::Ord::min),
            // A question's term, which is where its start stands.
            false => start,
        };
        tokio::select! {
            _ = news.changed() => {}
            () = tokio::time::sleep_until(until) => {}
        }
    }
}
/// Ends a call when it is dropped: nothing of it is left in the book (its slot, its order waiting or given).
struct CallGuard {
    dir: Shared,
    order: String,
}
impl Drop for CallGuard {
    fn drop(&mut self) {
        self.dir.forget(|book| book.fleet.finish_call(&self.order));
    }
}

async fn proxy(dir: Shared, id: String, path: String, body: Option<Value>) -> DataResult {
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
    match path.as_str() {
        "rates" | "tokens" | "models" => {}
        "profiles" if body.is_none() => {}
        // The subscriptions of that machine are the owner's as this one's are: the same window, run over there. What
        // is typed goes through memory only, and a machine that is offline is told at once.
        _ => {
            let body = body.ok_or(Error::INVALID)?;
            if path == "profiles" && body["action"] == "add" {
                delegation::validate_add(&body)?;
            }
            return ask_newer(&dir, &id, &path, body).await;
        }
    }
    ask_node(&dir, &id, &path, body.unwrap_or(Value::Null)).await
}
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
