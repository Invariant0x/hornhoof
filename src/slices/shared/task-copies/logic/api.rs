//! Slice shared/task-copies (F55→F07): a task given a repository of its department works in its
//! own copy on branch `task-<id>` from the base; the owner reviews what it adds, runs the built-in
//! check, integrates it into the base and sends the base to the repository. A conversation with an
//! agent never reaches here: every step is an explicit call of the local owner about one task.

#[path = "check_run.rs"]
mod check_run;
#[path = "checks.rs"]
mod checks;
#[path = "copies.rs"]
mod copies;
#[path = "delivery.rs"]
mod delivery;
#[path = "gates.rs"]
mod gates;
#[path = "git.rs"]
mod git;
#[path = "machine.rs"]
mod machine;
#[path = "room.rs"]
mod room;
#[path = "target.rs"]
mod target;
#[path = "tick.rs"]
mod tick;

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use super::Lent;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
// The tests of this module time their waits with these.
#[cfg(test)]
use std::time::{Duration, Instant};

use app_core::access::{Access, Principal};
use app_platform::documents::CrewSnapshot;
use app_platform::operations::OperationError;
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use checks::CheckRule;
use copies::{Check, Place, Refusal, Removed, Remover, Sent, Target};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// F07: the command `app-server check-project <start|finish>` (see `contract/check-project.json`).
pub(super) const CHECK_COMMAND: app_platform::facts::OwnerCommand =
    app_platform::facts::OwnerCommand {
        name: "check-project",
        subcommands: &["start", "finish"],
        run: check_run::run,
    };

const SLICE_ID: &str = "shared/task-copies";
const STORE_PATH: &str = "state/task-copies.json";
/// The folder `src/app/server/resources.json` grants the slice (`<data>/task-copies/git`).
const GIT_DIR: &str = "git";
/// One Git step at a time: the mirror, the copies and the record change together.
static STEP_LOCK: Mutex<()> = Mutex::new(());

type StoreSource = Arc<dyn Fn() -> Result<SliceStore, StoreError> + Send + Sync>;
type PlaceSource = Arc<dyn Fn() -> Result<Place, Refusal> + Send + Sync>;
type Resolver = Arc<dyn Fn(&Principal, &str) -> Result<Target, Refusal> + Send + Sync>;
type ClockSource = Arc<dyn Fn() -> u64 + Send + Sync>;
/// F91: the answer of `shared/assignments` `review_state` to its input, as the caller.
type ReviewSource = Arc<dyn Fn(&Principal, &Value) -> Value + Send + Sync>;
/// F07: tells `shared/assignments` `integration` (the server mark of a task's integration and send), as the
/// caller; anything but an answer is `unavailable`.
type ToldSource = Arc<dyn Fn(&Principal, &Value) -> Value + Send + Sync>;
/// F07 (97): whether the project's checks of a task's work are confirmed: in the delivery only the record's
/// own delivered receipt (`delivered`); a test supplies its own.
type ConfirmSource = Arc<dyn Fn(&Entry) -> bool + Send + Sync>;
/// F07: the rules of the project's checks the department gives the task's repository now (`repository_of`).
type RulesSource = Arc<dyn Fn(&Principal, &Target) -> Option<CheckRule> + Send + Sync>;
/// F07 (the machines): the crew document as it is now (`documents::crew_snapshot`); `None` when it cannot be had.
type CrewSource = Arc<dyn Fn() -> Option<CrewSnapshot> + Send + Sync>;
/// The board of tasks as it is now (`target::board`); `None` when its records cannot be read.
type BoardSource = Arc<dyn Fn() -> Option<Value> + Send + Sync>;

#[derive(Clone)]
struct Deps {
    store: StoreSource,
    place: PlaceSource,
    resolve: Resolver,
    clock: ClockSource,
    review: ReviewSource,
    told: ToldSource,
    confirmed: ConfirmSource,
    rules: RulesSource,
    crew: CrewSource,
    board: BoardSource,
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| Store::configured().for_slice(SLICE_ID)),
            place: Arc::new(production_place),
            resolve: Arc::new(target::resolve),
            clock: Arc::new(now_ms),
            review: Arc::new(review_state),
            told: Arc::new(tell_assignments),
            confirmed: Arc::new(delivered),
            rules: Arc::new(target::rules),
            crew: Arc::new(machine::production_crew),
            board: Arc::new(target::board),
        }
    }
}

fn production_place() -> Result<Place, Refusal> {
    let root = super::resources()
        .dir(GIT_DIR)
        .map_err(|_| copies::refuse("storage", "the copies folder is unavailable"))?;
    Ok(Place::open(root, git::Transports::Https).keyed(target::key))
}

/// A step and when it happened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mark {
    commit: String,
    at: u64,
}

/// The two parents of a merge commit: the checked base before it and the head of the task's branch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Merged {
    base_head: String,
    head: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Checked {
    #[serde(flatten)]
    check: Check,
    at: u64,
}

/// F07: a receipt of the checks as it was delivered: the run, its number, the merge commit and round it was for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Delivered {
    run: String,
    seq: u64,
    commit: String,
    round: u64,
    result: String,
    at: u64,
}

/// Whether the entry's own delivered receipt confirms the project's checks of its merge: passed, for the merge
/// commit and the round it holds now. The only source of the confirmation that send waits for.
fn delivered(entry: &Entry) -> bool {
    delivery::confirms(entry)
}

/// Why a copy was removed when it was not by the owner's hand (`removedWhy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Why {
    /// To free space.
    Space,
}

/// The record of one task's copy. It stays after removal (`removedAt`), so the history is kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(flatten)]
    target: Target,
    branch: String,
    prepared_at: u64,
    #[serde(default)]
    check: Option<Checked>,
    #[serde(default)]
    integrated: Option<Mark>,
    /// F07: the parents of the merge commit of `integrated` (the base before the merge, the task's head),
    /// as the step had them under the lock: what is told to assignments and told again, never recomputed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    merged: Option<Merged>,
    /// F07: the rules of the project's checks as the department gave them when integrate made the merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rule: Option<CheckRule>,
    /// F07: the number of this task's merge (1 and up; 0 before the first): a new merge on the new base after
    /// the remote moved is the next round.
    #[serde(default, skip_serializing_if = "is_zero")]
    round: u64,
    /// F07: the receipt of the project's checks, delivered to assignments (it answered written or unchanged).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checks: Option<Delivered>,
    /// F07 (the machines): the members whose work the merge carries, as the review said when integrate made it
    /// (the assignees and the author of the reviewed result); the machine of each is read fresh, never kept.
    /// `None`: a record without a snapshot, which is no answer to act on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    executors: Option<Vec<String>>,
    #[serde(default)]
    sent: Option<Mark>,
    #[serde(default)]
    removed_at: Option<u64>,
    /// `None` when the owner removed it, and in every record written before the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    removed_why: Option<Why>,
    /// The turns of the executor's lane running in the copy (Liza B), one per turn's token (H2): set when
    /// a turn opens the copy, gone when that turn ends (end_turn with its token) or the owner ends all.
    /// A hand-in leaves them (B1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    turns: Vec<TurnMark>,
}

/// Who opened the copy for a turn, when, under which start of this server (`boot`) and as which turn
/// (`token`, the caller's): a mark of an earlier start is stale by itself, with no call back at start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TurnMark {
    started_at: u64,
    by: String,
    boot: String,
    token: String,
}

/// The most marks of this start a copy holds: one turn more is `busy`, never a mark dropped.
const MAX_TURNS: usize = 16;

/// A turn's token as its caller names it (H2): 32 lowercase hex digits.
pub(super) fn turn_token(value: &Value) -> Option<&str> {
    value.as_str().filter(|t| {
        t.len() == 32
            && t.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// This start of the server: random, chosen once.
fn boot() -> &'static str {
    static BOOT: OnceLock<String> = OnceLock::new();
    BOOT.get_or_init(|| {
        let mut bytes = [0u8; 16];
        OsRng.fill_bytes(&mut bytes);
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    })
}

/// A turn marked under this start of the server is running.
fn turn_running(entry: &Entry) -> bool {
    entry.turns.iter().any(|mark| mark.boot == boot())
}

/// The member a turn is marked by: the crew member, or the owner's id.
fn member_of(who: &Principal) -> String {
    app_platform::documents::crew_actor(who).map_or_else(|| who.id.clone(), str::to_owned)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Copies {
    #[serde(default)]
    revision: u64,
    #[serde(default)]
    copies: BTreeMap<String, Entry>,
}

struct ApiErr {
    status: StatusCode,
    code: &'static str,
    message: String,
    files: Vec<String>,
    reason: Option<String>,
}

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        let mut body = json!({ "error": self.message, "code": self.code });
        if !self.files.is_empty() {
            body["files"] = json!(self.files);
        }
        if let Some(reason) = self.reason {
            body["reason"] = json!(reason);
        }
        (self.status, Json(body)).into_response()
    }
}

impl From<Refusal> for ApiErr {
    fn from(r: Refusal) -> Self {
        let status = match r.code {
            "no_copy" | "no_task" => StatusCode::NOT_FOUND,
            "no_repository" | "not_allowed" | "invalid_url" | "invalid_branch" | "unsafe_path" => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            "fetch_failed"
            | "send_failed"
            | "mark_unsent"
            | "sent_unrecorded"
            | "integrated_unrecorded"
            | "git" => StatusCode::BAD_GATEWAY,
            "storage" => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::CONFLICT,
        };
        Self {
            status,
            code: r.code,
            message: r.message,
            files: r.files,
            reason: r.reason,
        }
    }
}

fn storage_err(err: StoreError) -> ApiErr {
    ApiErr {
        status: if err.is_quota() {
            StatusCode::INSUFFICIENT_STORAGE
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        },
        code: "storage_error",
        message: err.to_string(),
        files: Vec::new(),
        reason: None,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn require_owner(access: Option<Extension<Access>>) -> Result<Principal, ApiErr> {
    access
        .and_then(|Extension(a)| (!a.external).then_some(a.user).flatten())
        .filter(|u| u.owner)
        .ok_or(ApiErr {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            message: "Рабочими копиями задач управляет только локальный владелец".into(),
            files: Vec::new(),
            reason: None,
        })
}

fn load(store: &SliceStore) -> Result<Copies, ApiErr> {
    match store.read_json::<Copies>(STORE_PATH) {
        Ok(data) => Ok(data.unwrap_or_default()),
        Err(_) => Err(ApiErr {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "storage_error",
            message: "Журнал рабочих копий не читается".into(),
            files: Vec::new(),
            reason: None,
        }),
    }
}

fn save(store: &SliceStore, data: &mut Copies) -> Result<(), ApiErr> {
    data.revision += 1;
    store.write_json(STORE_PATH, data).map_err(storage_err)
}

fn not_found() -> ApiErr {
    ApiErr {
        status: StatusCode::NOT_FOUND,
        code: "no_copy",
        message: "У задачи нет рабочей копии".into(),
        files: Vec::new(),
        reason: None,
    }
}

/// The review state of a task from the assignments slice (`{taskId, head, packet}`); anything but an
/// answer is `unavailable`.
fn review_state(who: &Principal, input: &Value) -> Value {
    app_platform::operations::call(
        "shared/assignments",
        who,
        "review_state",
        input.clone(),
        super::resources(),
    )
    .unwrap_or_else(|_| json!({ "outcome": "unavailable" }))
}

/// The mark of an integration or a send, told to the assignments slice (`integration`); anything but an
/// answer is `unavailable`.
fn tell_assignments(who: &Principal, input: &Value) -> Value {
    app_platform::operations::call(
        "shared/assignments",
        who,
        "integration",
        input.clone(),
        super::resources(),
    )
    .unwrap_or_else(|_| json!({ "outcome": "unavailable" }))
}

/// The packet of a checked head, built before the step.
struct HeadPacket {
    head: String,
    packet: Value,
}

/// Before a step, with no STEP_LOCK held (Git on the mirror, up to 30 s a run): the head of a checked task and
/// its packet. `None` when the head is not the one checked and passed: the step refuses that on its own.
fn packet_of_head(deps: &Deps, who: &Principal, task: &str) -> Result<Option<HeadPacket>, ApiErr> {
    let store = (deps.store)().map_err(storage_err)?;
    let place = (deps.place)()?;
    let mut data = load(&store)?;
    let entry = live(&mut data, task)?;
    same_target(deps, who, entry)?;
    let head = place.status(&entry.target)?.head;
    if !entry
        .check
        .as_ref()
        .is_some_and(|c| c.check.passed && c.check.head == head)
    {
        return Ok(None);
    }
    let packet = packet_of(&place, &entry.target, &head);
    Ok(Some(HeadPacket { head, packet }))
}

/// What review_state says of `head` at this moment: asked inside the step, directly before what it allows, so
/// that a review withdrawn while the step waited for the lock counts. review_state reads its own records and
/// asks nobody back. Liza with F65: it is told what the packet is (`{outcome, commit, mergeBase,
/// packetSha256}`, only `{outcome}` when not built, never its text).
fn review_now(
    deps: &Deps,
    who: &Principal,
    task: &str,
    head: &str,
    built: Option<HeadPacket>,
) -> Option<(Value, Value)> {
    built.filter(|b| b.head == head).map(|b| {
        let input = json!({ "taskId": task, "head": head, "packet": b.packet });
        ((deps.review)(who, &input), b.packet)
    })
}

/// What review_state is told of the head's packet: never its text.
fn packet_of(place: &Place, target: &Target, head: &str) -> Value {
    match place.review_packet(target, Some(head)) {
        Ok(packet) => json!({
            "outcome": "built",
            "commit": packet.commit,
            "mergeBase": packet.merge_base,
            "packetSha256": packet.sha256,
        }),
        Err(reason) => json!({ "outcome": reason }),
    }
}

/// The rules of the project's checks the department gives the task's repository now, asked with no
/// STEP_LOCK held.
fn rules_for(deps: &Deps, who: &Principal, task: &str) -> Result<Option<CheckRule>, ApiErr> {
    let store = (deps.store)().map_err(storage_err)?;
    let mut data = load(&store)?;
    let entry = live(&mut data, task)?;
    Ok((deps.rules)(who, &entry.target))
}

/// The crew document as it is now, asked before a step and outside every lock (the rule of the calls to other
/// slices); `None` when it cannot be had, which is a refusal of the step that needs it.
async fn crew_of(deps: &Deps) -> Option<CrewSnapshot> {
    let source = deps.crew.clone();
    tokio::task::spawn_blocking(move || source())
        .await
        .ok()
        .flatten()
}

fn interrupted() -> ApiErr {
    ApiErr {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        code: "internal",
        message: "Шаг прерван".into(),
        files: Vec::new(),
        reason: None,
    }
}

/// Runs one step off the async runtime, under the step lock, with the record loaded and saved around it.
async fn step<T: Send + 'static>(
    deps: Deps,
    f: impl FnOnce(&Deps, &Place, &mut Copies) -> Result<(T, bool), ApiErr> + Send + 'static,
) -> Result<(u64, T), ApiErr> {
    tokio::task::spawn_blocking(move || {
        // T4 (F65): the lock between processes first, then this process's own; let go the other way.
        let place = (deps.place)()?;
        let _between = place.step_lock()?;
        let _guard = STEP_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let store = (deps.store)().map_err(storage_err)?;
        let mut data = load(&store)?;
        let (out, changed) = f(&deps, &place, &mut data)?;
        if changed {
            save(&store, &mut data)?;
        }
        Ok((data.revision, out))
    })
    .await
    .map_err(|_| interrupted())?
}

/// The live copy of a task: recorded and not removed.
fn live<'a>(data: &'a mut Copies, task: &str) -> Result<&'a mut Entry, ApiErr> {
    data.copies
        .get_mut(task)
        .filter(|e| e.removed_at.is_none())
        .ok_or_else(not_found)
}

/// The repository the task is given now must still be the one its copy was made from.
fn same_target(deps: &Deps, who: &Principal, entry: &Entry) -> Result<(), ApiErr> {
    let now = (deps.resolve)(who, &entry.target.task_id)?;
    if now != entry.target {
        return Err(ApiErr {
            status: StatusCode::CONFLICT,
            code: "repository_changed",
            message: "Задаче теперь задан другой репозиторий или он больше не разрешён отделу"
                .into(),
            files: Vec::new(),
            reason: None,
        });
    }
    Ok(())
}

pub(super) fn router() -> Router {
    routes(Deps::production())
}

/// The tick of the merges ([`tick::follow`]) over the configured data, for `boot.rs`.
pub(super) async fn follow_the_decisions() {
    tick::follow(Deps::production(), Arc::new(app_core::pause::is_paused)).await;
}

/// `room::follow` over the configured data and the storage monitor's signal, for `boot.rs`.
pub(super) async fn follow_the_limit() {
    let paused = Arc::new(app_core::pause::is_paused);
    room::follow(
        Deps::production(),
        paused,
        app_platform::storage::over_limit(),
    )
    .await;
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route("/", get(list))
        .route("/{task}", get(show).delete(remove))
        .route("/{task}/prepare", post(prepare))
        .route("/{task}/review", get(review))
        .route("/{task}/check", post(check))
        .route("/{task}/integrate", post(integrate))
        .route("/{task}/deliver", post(deliver))
        .route("/{task}/send", post(send))
        .layer(middleware::map_response(no_store))
        .with_state(deps)
}

async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn list(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, ApiErr> {
    require_owner(access)?;
    let crew = crew_of(&deps).await;
    let (revision, copies) = step(deps, move |deps, _, data| {
        let store = (deps.store)().map_err(storage_err)?;
        let now = (deps.clock)();
        let rows: Vec<Value> = data
            .copies
            .values()
            .map(|entry| shown(&store, entry, now, crew.as_ref()))
            .collect();
        Ok((rows, false))
    })
    .await?;
    Ok(Json(json!({ "revision": revision, "copies": copies })))
}

async fn show(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(task): Path<String>,
) -> Result<Json<Value>, ApiErr> {
    require_owner(access)?;
    let crew = crew_of(&deps).await;
    let (revision, (entry, status)) = step(deps, move |deps, place, data| {
        let entry = data.copies.get(&task).cloned().ok_or_else(not_found)?;
        let status = place.status(&entry.target)?;
        let store = (deps.store)().map_err(storage_err)?;
        Ok((
            (shown(&store, &entry, (deps.clock)(), crew.as_ref()), status),
            false,
        ))
    })
    .await?;
    Ok(Json(
        json!({ "revision": revision, "copy": entry, "status": status }),
    ))
}

/// A copy as a GET shows it: its record and `checkRun`, the state of its checks read from the file of runs
/// (never written from here). A merge that is integrated and not sent, whose agents are not all on this machine
/// (or of whom nothing is known), waits for the machine: `waits_machine:<reason>`.
fn shown(store: &SliceStore, entry: &Entry, now: u64, crew: Option<&CrewSnapshot>) -> Value {
    let file = check_run::read_file(store, &entry.target.task_id)
        .ok()
        .flatten();
    let mut value = json!(entry);
    // The executors are the record's own (what the machine rule reads), not a field of the API.
    if let Some(shown) = value.as_object_mut() {
        shown.remove("executors");
    }
    value["checkRun"] = json!(delivery::view(entry, file.as_ref(), now));
    if entry.integrated.is_some()
        && entry.sent.is_none()
        && let Err(reason) = machine::verdict(crew, entry.executors.as_deref())
    {
        value["checkRun"] = json!(format!("waits_machine:{reason}"));
    }
    value
}

async fn prepare(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(task): Path<String>,
) -> Result<(StatusCode, Json<Value>), ApiErr> {
    let who = require_owner(access)?;
    let ahead = {
        let (deps, task) = (deps.clone(), task.clone());
        tokio::task::spawn_blocking(move || -> Result<Target, ApiErr> {
            let target = (deps.resolve)(&who, &task)?;
            (deps.place)()?.fetch(&target)?;
            Ok(target)
        })
    };
    let target = ahead.await.map_err(|_| interrupted())??;
    let (revision, (created, entry, status)) = step(deps, move |deps, place, data| {
        if let Some(old) = data.copies.get(&task).filter(|e| e.removed_at.is_none())
            && old.target != target
        {
            return Err(ApiErr {
                status: StatusCode::CONFLICT,
                code: "repository_changed",
                message: "У задачи уже есть копия другого репозитория: сначала уберите её".into(),
                files: Vec::new(),
                reason: None,
            });
        }
        let created = data
            .copies
            .get(&task)
            .is_none_or(|e| e.removed_at.is_some());
        place.place_copy(&target)?;
        let now = (deps.clock)();
        if created {
            data.copies.insert(task.clone(), Entry::new(target, now));
        }
        let entry = data.copies[&task].clone();
        let status = place.status(&entry.target)?;
        Ok(((created, entry, status), created))
    })
    .await?;
    let code = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        code,
        Json(json!({ "revision": revision, "copy": entry, "status": status })),
    ))
}

async fn review(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(task): Path<String>,
) -> Result<Json<Value>, ApiErr> {
    require_owner(access)?;
    let (_, review) = step(deps, move |_, place, data| {
        let entry = live(data, &task)?;
        Ok((place.review(&entry.target)?, false))
    })
    .await?;
    Ok(Json(json!({ "review": review })))
}

async fn check(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(task): Path<String>,
) -> Result<Json<Value>, ApiErr> {
    require_owner(access)?;
    let (revision, checked) = check_task(deps, task).await?;
    Ok(Json(json!({ "revision": revision, "check": checked })))
}

/// The built-in check of the task's head, written into the record: by the route and by the tick.
async fn check_task(deps: Deps, task: String) -> Result<(u64, Checked), ApiErr> {
    step(deps, move |deps, place, data| {
        let entry = live(data, &task)?;
        let checked = Checked {
            check: place.check(&entry.target)?,
            at: (deps.clock)(),
        };
        entry.check = Some(checked.clone());
        Ok((checked, true))
    })
    .await
}

impl Entry {
    /// The record of a copy just prepared.
    fn new(target: Target, now: u64) -> Self {
        Self {
            branch: target.branch(),
            target,
            prepared_at: now,
            check: None,
            integrated: None,
            merged: None,
            rule: None,
            checks: None,
            executors: None,
            round: 0,
            sent: None,
            removed_at: None,
            removed_why: None,
            turns: Vec::new(),
        }
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A send is of the merge it pushed: the mark of another one than `merge` (the task was opened again) says nothing
/// of it, which is still to be checked and sent, and is dropped. Whether it was.
fn forget_other_send(sent: &mut Option<Mark>, merge: &str) -> bool {
    let other = sent.as_ref().is_some_and(|s| s.commit != merge);
    if other {
        *sent = None;
    }
    other
}

/// What assignments is told after an integrate, from the record of the step: the mark of the merge.
fn mark_of(entry: &Entry) -> Option<Value> {
    let (integrated, merged) = (entry.integrated.as_ref()?, entry.merged.as_ref()?);
    Some(json!({
        "taskId": entry.target.task_id,
        "repositoryId": entry.target.repository_id,
        "base": entry.target.base,
        "baseHead": merged.base_head,
        "head": merged.head,
        "commit": integrated.commit,
        "at": integrated.at,
        "round": entry.round.max(1),
    }))
}

/// What assignments is told after a send: that the task's merge commit went out (it is an ancestor of what
/// was pushed, which may carry another task's merge too), when.
fn sent_of(entry: &Entry) -> Option<Value> {
    let (integrated, sent) = (entry.integrated.as_ref()?, entry.sent.as_ref()?);
    Some(json!({
        "taskId": entry.target.task_id,
        "sent": integrated.commit,
        "at": sent.at,
    }))
}

/// The reasons of the contract of `integration`; any other text is not echoed.
fn known_reason(reason: &Value) -> &'static str {
    [
        "no_task",
        "not_development",
        "other_repository",
        "repository_revoked",
        "no_review",
        "other_head",
        "mark_differs",
        "no_mark",
        "sent_other_commit",
        "checks_other_commit",
        "checks_differ",
        "stale_run",
        "stale_round",
    ]
    .into_iter()
    .find(|known| reason.as_str() == Some(*known))
    .unwrap_or("unavailable")
}

/// Tells assignments the mark, outside STEP_LOCK and after the step that recorded it (a call to another
/// slice is never made under the lock). A failure leaves the record as it is: the same step again tells the
/// same mark. An answer other than written or unchanged is a failure: `mark_refused` with its reason from
/// the contract, `mark_unsent` for anything else; the body of an error never goes on.
async fn tell(deps: &Deps, who: &Principal, input: Value) -> Result<(), ApiErr> {
    let (told, who) = (deps.told.clone(), who.clone());
    let answer = tokio::task::spawn_blocking(move || told(&who, &input))
        .await
        .map_err(|_| interrupted())?;
    match answer["outcome"].as_str() {
        Some("written" | "unchanged") => Ok(()),
        Some("refused") => Err(Refusal {
            code: "mark_refused",
            message: "Отметка не принята".into(),
            files: Vec::new(),
            reason: Some(known_reason(&answer["reason"]).to_owned()),
        }
        .into()),
        _ => Err(copies::refuse("mark_unsent", "Отметка не доставлена, повторите").into()),
    }
}

async fn integrate(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(task): Path<String>,
) -> Result<Json<Value>, ApiErr> {
    let who = require_owner(access)?;
    let (revision, mark, fresh) = integrate_task(deps, who, task).await?;
    Ok(Json(json!({
        "revision": revision,
        "integrated": mark,
        "outcome": if fresh { "integrated" } else { "unchanged" },
    })))
}

/// One integration of the task's checked head, by the route and by the tick.
async fn integrate_task(
    deps: Deps,
    who: Principal,
    task: String,
) -> Result<(u64, Mark, bool), ApiErr> {
    // Liza (captain, locks): the packet of the head is built before the step, never under STEP_LOCK (Git on
    // the mirror up to 30 s per run); under the lock the head is only compared with the one it was built for.
    let review = {
        let (deps, who, task) = (deps.clone(), who.clone(), task.clone());
        tokio::task::spawn_blocking(move || packet_of_head(&deps, &who, &task))
            .await
            .map_err(|_| interrupted())??
    };
    // F07: what the department says of the project's checks is asked here too, before the step (a call to
    // another slice); under the lock it is only written. A rule changed in between is caught by the delivery,
    // which compares the snapshot with the rules of its own moment.
    let rule = {
        let (deps, who, task) = (deps.clone(), who.clone(), task.clone());
        tokio::task::spawn_blocking(move || rules_for(&deps, &who, &task))
            .await
            .map_err(|_| interrupted())??
    };
    let after = deps.clone();
    let told_by = who.clone();
    // Set the moment the merge is in the mirror: what fails after that (the save of the record) is not a
    // refusal of the integrate but a record that did not follow; the repeat finds the merge and records it.
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let went = gone.clone();
    let stepped = step(deps, move |deps, place, data| {
        let entry = live(data, &task)?;
        same_target(deps, &who, entry)?;
        let status = place.status(&entry.target)?;
        let head = status.head.clone();
        // F07: the work of this very head is already in the base: git is not touched (no second merge), the
        // mark recorded is told again.
        // Unless the remote moved since and the merge can no longer go (not sent, and the mirror holds
        // the remote's new work): then the head is merged again on the base as it is, the next round.
        let mut again = None;
        if let (Some(mark), Some(merged)) = (&entry.integrated, &entry.merged)
            && merged.head == head
        {
            // A record of an earlier version may still hold the send of another merge.
            let dropped = forget_other_send(&mut entry.sent, &mark.commit);
            if entry.sent.is_some() || !place.needs_again(&entry.target, &mark.commit)? {
                return Ok(((mark.clone(), mark_of(entry), false), dropped));
            }
            again = Some(mark.commit.clone());
        }
        // F91: a checked head is integrated only on a valid independent review of that very commit.
        let mut executors = None;
        if entry
            .check
            .as_ref()
            .is_some_and(|c| c.check.passed && c.check.head == head)
        {
            let Some((answer, packet)) = review_now(deps, &who, &task, &head, review) else {
                return Err(Refusal {
                    code: "review_stale",
                    message: "the task's head moved while its review was asked; try again".into(),
                    files: Vec::new(),
                    reason: None,
                }
                .into());
            };
            gates::integrate(&answer, &head, &packet)?;
            // F07 (the machines): who worked, as the review of this very head says; kept as it is, the
            // machine of each is read when the checks run. Integrate refuses nothing for a machine: it is git
            // on the host.
            executors = machine::executors_of(&answer);
        }
        let checked = entry.check.as_ref().map(|c| &c.check);
        // The merge of this head is already in the base but not in the record (the save after it failed):
        // it is found and recorded, never made twice. A head that came in another way has no merge of its own.
        let found = match &again {
            None => {
                // A merge of this head already in the base may not be ours: the same gate as the merge itself.
                copies::require_check(checked, &head)?;
                place.recover_merge(&entry.target, &head)?
            }
            Some(_) => None,
        };
        let (commit, base_head) = match (&again, found) {
            (_, Some((commit, first))) => (commit, first),
            (Some(previous), None) => {
                let commit = place.integrate_again(&entry.target, checked, previous)?;
                went.store(true, std::sync::atomic::Ordering::SeqCst);
                (commit, status.base_head)
            }
            (None, None) => {
                let commit = place.integrate(&entry.target, checked)?;
                went.store(true, std::sync::atomic::Ordering::SeqCst);
                (commit, status.base_head)
            }
        };
        entry.round = if again.is_some() {
            entry.round.max(1) + 1
        } else {
            1
        };
        let mark = Mark {
            commit,
            at: (deps.clock)(),
        };
        forget_other_send(&mut entry.sent, &mark.commit);
        entry.integrated = Some(mark.clone());
        // F07: what the department says of the project's checks now, kept as this merge saw it.
        entry.rule = rule;
        entry.executors = executors;
        entry.merged = Some(Merged { base_head, head });
        Ok(((mark, mark_of(entry), true), true))
    })
    .await;
    let (revision, (mark, mark_input, fresh)) = match stepped {
        Ok(done) => done,
        // The merge is in the mirror and the record could not be saved: the repeat finds it and records it.
        Err(_) if gone.load(std::sync::atomic::Ordering::SeqCst) => {
            return Err(copies::refuse(
                "integrated_unrecorded",
                "Слияние сделано, но запись не сохранилась: повторите, повтор её запишет",
            )
            .into());
        }
        Err(refusal) => return Err(refusal),
    };
    if let Some(input) = mark_input {
        tell(&after, &told_by, input).await?;
    }
    Ok((revision, mark, fresh))
}

/// F07 7: the receipt of the task's last finished run goes to assignments, and the record keeps that it did.
async fn deliver(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(task): Path<String>,
) -> Result<Json<Value>, ApiErr> {
    let who = require_owner(access)?;
    let crew = crew_of(&deps).await;
    match delivery::run(&deps, &who, &task, &crew).await? {
        delivery::Outcome::Nothing => Err(copies::refuse(
            "no_receipt",
            "No finished run of the checks waits for delivery",
        )
        .into()),
        delivery::Outcome::Done {
            revision,
            outcome,
            checks,
        } => Ok(Json(
            json!({ "revision": revision, "outcome": outcome, "checks": checks }),
        )),
    }
}

async fn send(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(task): Path<String>,
) -> Result<Json<Value>, ApiErr> {
    let who = require_owner(access)?;
    // F07 7: a receipt that waits goes to assignments first, outside every lock; when it cannot, send answers
    // with the delivery's own code and pushes nothing. With none waiting the gate below decides.
    let crew = crew_of(&deps).await;
    delivery::run(&deps, &who, &task, &crew).await?;
    let after = deps.clone();
    let told_by = who.clone();
    // Set the moment the push has gone out: what fails after that (the save of the record) is not a refusal of
    // the send but a record that did not follow.
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let went = gone.clone();
    let stepped = step(deps, move |deps, place, data| {
        let entry = live(data, &task)?;
        same_target(deps, &who, entry)?;
        if entry.integrated.is_none() {
            return Err(Refusal {
                code: "not_integrated",
                message: "Сначала влейте задачу в базовую ветку".into(),
                files: Vec::new(),
                reason: None,
            }
            .into());
        }
        // F07 (the machines): the agents of the task run on this installation, as the crew says now.
        machine::verdict(crew.as_ref(), entry.executors.as_deref()).map_err(machine::refusal)?;
        // F07 (97): while nothing confirms the project's checks (the executor does not run the tests),
        // nothing leaves for the repository; the work, the mirror and the copy stay as they are.
        if !(deps.confirmed)(entry) {
            return Err(Refusal {
                code: "tests_unconfirmed",
                message:
                    "Тесты проекта не запускались: отправка закрыта, пока проверки не подтверждены"
                        .into(),
                files: Vec::new(),
                reason: None,
            }
            .into());
        }
        let own = entry
            .integrated
            .as_ref()
            .map(|m| m.commit.clone())
            .unwrap_or_default();
        // The task's own merge goes out, and nothing else. When the remote already holds it (another task's
        // send carried it) the mark is still the task's own, written once and only with its own confirmation
        // (the gate above); a repeat that finds it recorded changes nothing.
        let outcome = place.send(&entry.target, &own)?;
        went.store(true, std::sync::atomic::Ordering::SeqCst);
        // The mark is written once; a repeat that finds it changes nothing and is told again.
        let sent = entry.sent.is_none().then(|| Mark {
            commit: own,
            at: (deps.clock)(),
        });
        if let Some(mark) = &sent {
            entry.sent = Some(mark.clone());
        }
        let changed = sent.is_some();
        Ok((
            (sent, sent_of(entry), outcome == Sent::PushedMirrorStale),
            changed,
        ))
    })
    .await;
    let (revision, (sent, sent_input, stale)) = match stepped {
        Ok(done) => done,
        // The push went out and the record could not be saved: the work is on the remote, the repeat finds it
        // there and records it once. Never a refusal of the send.
        Err(_) if gone.load(std::sync::atomic::Ordering::SeqCst) => {
            return Err(copies::refuse(
                "sent_unrecorded",
                "Работа отправлена, но запись не сохранилась: повторите, повтор её запишет",
            )
            .into());
        }
        Err(refusal) => return Err(refusal),
    };
    if let Some(input) = sent_input {
        tell(&after, &told_by, input).await?;
    }
    let mut answer = json!({
        "revision": revision,
        "sent": sent,
        "outcome": if sent.is_some() { "sent" } else { "unchanged" },
    });
    if stale {
        // The work is on the remote; the mirror's own record of it could not follow (it learns at its next fetch).
        answer["warning"] = json!("mirror_stale");
    }
    Ok(Json(answer))
}

async fn remove(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(task): Path<String>,
) -> Result<Json<Value>, ApiErr> {
    require_owner(access)?;
    let (revision, (entry, removed)) = step(deps, move |deps, place, data| {
        let removed = remove_entry(place, data, &task, (deps.clock)())?;
        let entry = live_or_removed(data, &task)?;
        Ok(((entry, removed), true))
    })
    .await?;
    // R4: the build output let go with the clone is named.
    Ok(Json(
        json!({ "revision": revision, "copy": entry, "skipped": removed.skipped }),
    ))
}

/// The removal of a task's copy and its record: never while a turn of this start runs in it.
fn remove_entry(place: &Place, data: &mut Copies, task: &str, now: u64) -> Result<Removed, ApiErr> {
    remove_entry_as(place, data, task, now, Remover::Owner)
}

/// `remove_entry` for `remover`: the pass for room must prove more than the owner.
fn remove_entry_as(
    place: &Place,
    data: &mut Copies,
    task: &str,
    now: u64,
    remover: Remover,
) -> Result<Removed, ApiErr> {
    let entry = live(data, task)?;
    if turn_running(entry) {
        return Err(ApiErr {
            status: StatusCode::CONFLICT,
            code: "turn_running",
            message: "В копии идёт ход агента: сначала остановите линию задачи".into(),
            files: Vec::new(),
            reason: None,
        });
    }
    let removed = place.remove_as(&entry.target, remover, |_| {})?;
    entry.removed_at = Some(now);
    Ok(removed)
}

/// The record of a task, removed or not.
fn live_or_removed(data: &Copies, task: &str) -> Result<Entry, ApiErr> {
    data.copies.get(task).cloned().ok_or_else(not_found)
}

/// What a turn on a task is checked against (F91): the board of tasks, the crew and who is excluded.
struct Turn {
    board: Value,
    crew: Value,
    excluded: std::collections::BTreeSet<String>,
}

impl Turn {
    /// The configured board, crew and exclusions; `None` when the board's records cannot be read.
    fn configured() -> Option<Self> {
        Some(Self {
            board: target::board()?,
            crew: app_platform::documents::working_set().unwrap_or(Value::Null),
            excluded: app_core::exclusion::excluded(),
        })
    }
}

fn configured_data() -> Option<(Copies, Place)> {
    let data = Store::configured()
        .for_slice(SLICE_ID)
        .ok()
        .and_then(|store| load(&store).ok())?;
    Some((data, production_place().ok()?))
}

/// Operation `path_of` (`contract/operations.json`) against the configured data.
pub(super) fn path_of(who: &Principal, task: &str) -> Value {
    let turn = Turn::configured();
    let owners = turn
        .as_ref()
        .map(|t| target::owners_in(&t.board, task))
        .unwrap_or_default();
    let repository = turn
        .as_ref()
        .ok_or("storage")
        .and_then(|t| target::works(&t.board, task).map_err(|refusal| refusal.code));
    turn_answer(repository, who, &owners, || {
        let (Some(turn), Ok((store, place, _))) = (turn.as_ref(), configured_step()) else {
            return json!({ "outcome": "refused", "reason": "storage" });
        };
        path_in(&store, &place, &target::resolve, turn, who, task, now_ms())
    })
}

/// The copy is made or taken again for the one who needs it, and answered for. When it cannot be made now,
/// that is `storage`: asked again, never taken for "there is no copy".
fn path_in(
    store: &SliceStore,
    place: &Place,
    resolve: &dyn Fn(&Principal, &str) -> Result<Target, Refusal>,
    turn: &Turn,
    who: &Principal,
    task: &str,
    now: u64,
) -> Value {
    let unseen = json!({ "outcome": "refused", "reason": "storage" });
    match prepare_for(store, place, resolve, turn, who, task, now) {
        Ok(()) => {}
        // `busy` passes by itself and is waited for; why the repository gave nothing is told. The rest is
        // `storage`, which does not pass.
        Err(OperationError::Invalid(why)) if why == "busy" || copies::COPY_WHY.contains(&why) => {
            return json!({ "outcome": "refused", "reason": why });
        }
        Err(_) => return unseen,
    }
    match load(store) {
        Ok(data) => path_answer(place, &data, task, who, turn),
        Err(_) => unseen,
    }
}

/// Operation `head` (`contract/operations.json`) against the configured data.
pub(super) fn head_of(who: &Principal, task: &str) -> Value {
    let Some((data, place)) = configured_data() else {
        return json!({ "outcome": "refused", "reason": "storage" });
    };
    let board = Turn::configured().map_or(Value::Null, |turn| turn.board);
    head_answer(&place, &data, task, who, &board)
}

/// The owner, or a crew member the task is assigned to.
fn may_work(who: &Principal, owners: &[String]) -> bool {
    who.owner
        || app_platform::documents::crew_actor(who)
            .is_some_and(|member| owners.iter().any(|o| o == member))
}

/// F91: a task that names no repository has no copy to work in, and its turn runs as before (`none`).
/// The question is answered only to whom may ask it; any other refusal of the board stops the turn.
fn turn_answer(
    repository: Result<(), &'static str>,
    who: &Principal,
    owners: &[String],
    copy: impl FnOnce() -> Value,
) -> Value {
    if !may_work(who, owners) {
        return json!({ "outcome": "refused", "reason": "forbidden" });
    }
    match repository {
        Ok(()) => copy(),
        Err("no_repository") => json!({ "outcome": "none" }),
        Err(reason) => json!({ "outcome": "refused", "reason": reason }),
    }
}

/// What a turn on a task works with, for the local owner or a crew member the task is assigned to, once
/// the task passes the gates of a turn ([`gates::turn`]): the copy's branch and base, never a path.
fn path_answer(place: &Place, data: &Copies, task: &str, who: &Principal, turn: &Turn) -> Value {
    match copy_answer(place, data, task, who, turn) {
        Ok((_, entry)) => json!({
            "outcome": "ready",
            "branch": entry.branch,
            "base": entry.target.base,
            "repositoryId": entry.target.repository_id,
            "departmentId": entry.target.department_id,
        }),
        Err(reason) => json!({ "outcome": "refused", "reason": reason }),
    }
}

/// The head commit of a task's branch, the version a review names, and whether a passed check saw it.
fn head_answer(place: &Place, data: &Copies, task: &str, who: &Principal, board: &Value) -> Value {
    if !may_work(who, &target::owners_in(board, task)) {
        return json!({ "outcome": "refused", "reason": "forbidden" });
    }
    let (_, entry) = match ready_copy(place, data, task) {
        Ok(ready) => ready,
        Err(reason) => return json!({ "outcome": "refused", "reason": reason }),
    };
    match place.status(&entry.target) {
        Ok(status) if !status.head.is_empty() => json!({
            "outcome": "ready",
            "commit": status.head,
            "checked": entry.check.is_some_and(|c| c.check.passed && c.check.head == status.head),
        }),
        Ok(_) => json!({ "outcome": "refused", "reason": "no_copy" }),
        Err(refusal) => json!({ "outcome": "refused", "reason": not_seen(&refusal) }),
    }
}

/// Why a copy could not be looked at: `unsafe_path` is what was seen there; anything else is a failure to
/// look (`storage`), which says nothing of the copy and is asked again.
fn not_seen(refusal: &Refusal) -> &'static str {
    match refusal.code {
        "unsafe_path" => "unsafe_path",
        _ => "storage",
    }
}

/// F91 (decision A): the folder of a task's prepared copy, held, for the local owner or the crew member
/// the task is assigned to, once the task passes the gates of a turn: a sub-folder of this slice's own
/// grant `git`, never a path. A copy that is not there gives no other folder in its place.
fn copy_answer(
    place: &Place,
    data: &Copies,
    task: &str,
    who: &Principal,
    turn: &Turn,
) -> Result<(Lent, Entry), &'static str> {
    let owners = target::owners_in(&turn.board, task);
    if !may_work(who, &owners) {
        return Err("forbidden");
    }
    let ready = ready_copy(place, data, task)?;
    let executors = match app_platform::documents::crew_actor(who) {
        Some(member) => vec![member.to_owned()],
        None => owners,
    };
    gates::turn(&turn.board, &turn.crew, &turn.excluded, task, &executors)?;
    // The copy stands on the task's own branch, with a head there: else it is not this task's work.
    let (lent, entry) = ready;
    if entry.branch != format!("task-{task}") {
        return Err("unsafe_path");
    }
    match place.status(&entry.target) {
        Ok(status) if !status.head.is_empty() => Ok((lent, entry)),
        Ok(_) => Err("no_copy"),
        Err(refusal) => Err(not_seen(&refusal)),
    }
}

/// A prepared, not removed copy whose folder stands under the slice's own grant.
fn ready_copy(place: &Place, data: &Copies, task: &str) -> Result<(Lent, Entry), &'static str> {
    let entry = data.copies.get(task).ok_or("no_copy")?;
    if entry.removed_at.is_some() {
        return Err("removed");
    }
    // The record is of this very task: its copy and the git dir checked against it are named by it.
    if entry.target.task_id != task {
        return Err("unsafe_path");
    }
    let dir = place.lend_copy(&entry.target)?;
    Ok((dir, entry.clone()))
}

/// The configured store, place and turn, for the operations that change the record.
fn configured_step() -> Result<(SliceStore, Place, Turn), OperationError> {
    let turn = Turn::configured().ok_or(OperationError::Internal)?;
    let store = Store::configured()
        .for_slice(SLICE_ID)
        .map_err(|_| OperationError::Internal)?;
    let place = production_place().map_err(|_| OperationError::Internal)?;
    Ok((store, place, turn))
}

/// Operation `open_copy` (`contract/operations.json`, F91 decision A) against the configured data.
pub(super) fn open_copy(who: &Principal, task: &str, token: &str) -> Result<Lent, OperationError> {
    let (store, place, turn) = configured_step()?;
    open_turn_in(&store, &place, &turn, who, task, token, now_ms())
}

/// Operation `open_outbox` (decision B) against the configured data.
pub(super) fn open_outbox(who: &Principal, task: &str) -> Result<Lent, OperationError> {
    let (store, place, turn) = configured_step()?;
    open_outbox_in(&store, &place, &turn, who, task)
}

/// Operation `accept_work` (decision B) against the configured data.
pub(super) fn accept_work(who: &Principal, input: &Value) -> Result<Value, OperationError> {
    let (store, place, turn) = configured_step()?;
    accept_work_in(&store, &place, &target::resolve, &turn, who, input)
}

/// The task and the commit a `review_packet` names, or `invalid_input`.
fn packet_input(input: &Value) -> Result<(&str, Option<&str>), OperationError> {
    let invalid = || OperationError::Invalid("invalid_input");
    let task = input["taskId"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 100)
        .ok_or_else(invalid)?;
    // Liza (1, A): no commit named is the head of the task's branch on the mirror.
    let commit = match input.get("commit") {
        None | Some(Value::Null) => None,
        Some(commit) => Some(
            commit
                .as_str()
                .filter(|c| {
                    c.len() == 40
                        && c.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
                .ok_or_else(invalid)?,
        ),
    };
    Ok((task, commit))
}

/// Operation `review_packet` (R1) against the configured data.
pub(super) fn review_packet(who: &Principal, input: &Value) -> Result<Value, OperationError> {
    packet_input(input)?;
    let turn = Turn::configured().ok_or(OperationError::Internal)?;
    let place = production_place().map_err(|_| OperationError::Internal)?;
    review_packet_in(&place, &turn, &target::resolve, who, input)
}

/// R1/R5: the review packet of a task's commit (its head on the mirror when none is named) for whom may
/// read it ([`gates::may_read_packet`]), the repository confirmed by its department: `built` with the
/// commit, the merge base, the packet and its sha-256, else the reason (`no_access`, `no_packet`,
/// `sensitive_files`, `submodule_changes`, `binary_files`, `non_text`, `too_large`). No record step is
/// taken (no STEP_LOCK): the packet reads the mirror alone, so an integration or a hand-in under way
/// does not hold it.
fn review_packet_in(
    place: &Place,
    turn: &Turn,
    resolve: &dyn Fn(&Principal, &str) -> Result<Target, Refusal>,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    let (task, commit) = packet_input(input)?;
    let no_access = json!({ "outcome": "no_access" });
    if !gates::may_read_packet(&turn.board, &turn.crew, &turn.excluded, task, who) {
        return Ok(no_access);
    }
    let Ok(target) = resolve(who, task) else {
        return Ok(no_access);
    };
    Ok(match place.review_packet(&target, commit) {
        Ok(packet) => json!({
            "outcome": "built",
            "commit": packet.commit,
            "mergeBase": packet.merge_base,
            "packet": packet.text,
            "packetSha256": packet.sha256,
        }),
        Err(reason) => json!({ "outcome": reason }),
    })
}

/// Operation `end_turn` (Liza B) against the configured data.
pub(super) fn end_turn(
    who: &Principal,
    task: &str,
    token: Option<&str>,
) -> Result<Value, OperationError> {
    let store = Store::configured()
        .for_slice(SLICE_ID)
        .map_err(|_| OperationError::Internal)?;
    let place = production_place().map_err(|_| OperationError::Internal)?;
    end_turn_in(&store, &place, who, task, token)
}

/// One change of the record, as a step: the Git steps wait for it.
fn record_step<T>(
    store: &SliceStore,
    place: &Place,
    change: impl FnOnce(&mut Copies) -> Result<(T, bool), OperationError>,
) -> Result<T, OperationError> {
    // T4 (F65): the lock between processes (`app-server work` beside the server) first, then this
    // process's own; let go the other way.
    let _between = place.step_lock().map_err(|_| OperationError::Internal)?;
    let _guard = STEP_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut data = load(store).map_err(|_| OperationError::Internal)?;
    let (out, changed) = change(&mut data)?;
    if changed {
        save(store, &mut data).map_err(|_| OperationError::Internal)?;
    }
    Ok(out)
}

/// The copy lent to the executor's turn ([`lend_answer`]), the turn (`token`) marked as running in it.
/// The same turn opening again keeps its one mark; marks of an earlier start go; past [`MAX_TURNS`]
/// marks of this start the turn is `busy` (no mark is ever dropped for it).
fn open_turn_in(
    store: &SliceStore,
    place: &Place,
    turn: &Turn,
    who: &Principal,
    task: &str,
    token: &str,
    now: u64,
) -> Result<Lent, OperationError> {
    record_step(store, place, |data| {
        let lent = lend_answer(place, data, task, who, turn)?;
        let entry = data.copies.get_mut(task).ok_or(OperationError::Internal)?;
        entry
            .turns
            .retain(|mark| mark.boot == boot() && mark.token != token);
        if entry.turns.len() >= MAX_TURNS {
            return Err(OperationError::Invalid("busy"));
        }
        entry.turns.push(TurnMark {
            started_at: now,
            by: member_of(who),
            boot: boot().to_owned(),
            token: token.to_owned(),
        });
        Ok((lent, true))
    })
}

/// The task's copy made when it is first needed, or taken again when it was removed for room: for whom may
/// work on it, past the gates of a turn, from the repository the department allows now. One the owner removed
/// stays removed.
fn prepare_for(
    store: &SliceStore,
    place: &Place,
    resolve: &dyn Fn(&Principal, &str) -> Result<Target, Refusal>,
    turn: &Turn,
    who: &Principal,
    task: &str,
    now: u64,
) -> Result<(), OperationError> {
    // The repository to make the copy from, when this record calls for one.
    let wanted = |data: &Copies| -> Option<Target> {
        let old = data.copies.get(task);
        if old.is_some_and(|e| e.removed_why != Some(Why::Space)) {
            return None;
        }
        let owners = target::owners_in(&turn.board, task);
        let executors = match app_platform::documents::crew_actor(who) {
            Some(member) => vec![member.to_owned()],
            None => owners.clone(),
        };
        if !may_work(who, &owners)
            || gates::turn(&turn.board, &turn.crew, &turn.excluded, task, &executors).is_err()
        {
            return None;
        }
        let target = resolve(&local_owner(), task).ok()?;
        old.is_none_or(|e| e.target == target).then_some(target)
    };
    let refused = |r: Refusal| OperationError::Invalid(r.code);
    let data = load(store).map_err(|_| OperationError::Internal)?;
    let Some(target) = wanted(&data) else {
        return Ok(());
    };
    // Before the step: no other task waits for this repository to answer.
    place.fetch(&target).map_err(|r| {
        let why = copies::COPY_WHY
            .into_iter()
            .find(|why| r.reason.as_deref() == Some(*why));
        OperationError::Invalid(why.unwrap_or(r.code))
    })?;
    record_step(store, place, |data| {
        if wanted(data).as_ref() != Some(&target) {
            return Ok(((), false));
        }
        place.place_copy(&target).map_err(refused)?;
        match data.copies.get_mut(task) {
            Some(entry) => {
                entry.removed_at = None;
                entry.removed_why = None;
            }
            None => {
                data.copies
                    .insert(task.to_owned(), Entry::new(target.clone(), now));
            }
        }
        Ok(((), true))
    })
}

/// The local owner, for what the slice does by itself and what the department is asked.
fn local_owner() -> Principal {
    Principal {
        id: "local-owner".into(),
        name: "Owner".into(),
        email: String::new(),
        owner: true,
    }
}

/// The task's outbox lent to the executor's work turn, held to the same checks as its copy.
fn open_outbox_in(
    store: &SliceStore,
    place: &Place,
    turn: &Turn,
    who: &Principal,
    task: &str,
) -> Result<Lent, OperationError> {
    let data = load(store).map_err(|_| OperationError::Internal)?;
    drop(lend_answer(place, &data, task, who, turn)?);
    place.lend_outbox(task).map_err(OperationError::Invalid)
}

/// A3 (F65): a bundle is taken only with room for it and twice its size after (its pack, the repacked
/// one).
fn room_for_bundle(size: u64, available: u64) -> bool {
    size.checked_mul(3)
        .is_some_and(|needed| available >= needed)
}

/// The executor's lane hands its work in after a turn (decision B): the bundle `task-<id>.bundle` it
/// left in the outbox, taken at exactly `commit` ([`Place::accept_from`]) in one step with the record.
/// Only the work turn (`taskTurn: work`) of whom may work on the task, passing the gates of a turn now;
/// the reviewer's turn and anyone else are `Forbidden`. The task's repository and base must be the ones
/// its copy was made from (`repository_changed`). A commit already the branch's head is `unchanged`:
/// nothing is taken apart, nothing moves. Either way the bundle goes; the turn's mark stays (B1, F65): the
/// CLI may still stand in the clone, and only the lane's `end_turn` (stop, close) or the owner's lets the
/// copy go.
///
/// N3 (F65): the whole step holds the slice's record lock (`record_step`) while Git takes the bundle
/// apart and moves the packs (at most [`MAX_BUNDLE`](copies::MAX_BUNDLE)), so another task's step waits
/// that long. Accepted on purpose: the record and the mirror move as one, and the hand-in of the same
/// task meanwhile is `busy` (A5) rather than queued.
fn accept_work_in(
    store: &SliceStore,
    place: &Place,
    resolve: &dyn Fn(&Principal, &str) -> Result<Target, Refusal>,
    turn: &Turn,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    let invalid = || OperationError::Invalid("invalid_input");
    let task = input["taskId"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 100)
        .ok_or_else(invalid)?;
    match input.get("taskTurn") {
        Some(t) if t == "work" => {}
        Some(t) if t == "review" => return Err(OperationError::Forbidden),
        _ => return Err(invalid()),
    }
    let commit = input["commit"].as_str().ok_or_else(invalid)?;
    let (answer, target) = record_step(store, place, |data| {
        drop(lend_answer(place, data, task, who, turn)?);
        let entry = data
            .copies
            .get(task)
            .cloned()
            .ok_or(OperationError::Internal)?;
        let given = resolve(who, task).map_err(|r| OperationError::Invalid(r.code))?;
        if given != entry.target {
            return Err(OperationError::Invalid("repository_changed"));
        }
        let refused = |r: Refusal| OperationError::Invalid(r.code);
        let status = place.status(&entry.target).map_err(refused)?;
        let outbox = place.outbox(task).map_err(refused)?;
        let bundle = format!("{}.bundle", entry.target.branch());
        let outcome = if status.head == commit {
            "unchanged"
        } else {
            if let Ok(stat) = outbox.stat(&bundle) {
                // B2 (F65): the room of the place's root, where it all goes, not of the slice's data.
                let free = place.free_bytes().ok_or(OperationError::Internal)?;
                if !room_for_bundle(stat.len, free) {
                    return Err(OperationError::Invalid("no_room"));
                }
            }
            place
                .accept_from(&outbox, &entry.target, commit)
                .map_err(refused)?;
            "taken"
        };
        let _ = outbox.remove_file(&bundle);
        let answer = json!({ "outcome": outcome, "commit": commit });
        Ok(((answer, entry.target), false))
    })?;
    place.push_task(&target);
    Ok(answer)
}

// ── F66 D: a session's work kept and taken, the task's branch exported (D-PORTS.md, Liza, F65 KP1-KP4) ──

/// The gate of the four operations a machine of the fleet also makes (`open_kept_slot`, `export_bundle`,
/// `keep_session`, `accept_kept`): the owner, or the machines slice through its service account. Anyone else is `Forbidden`
/// before anything is read.
fn owner_or_machines(who: &Principal) -> Result<(), OperationError> {
    if who.owner || app_platform::documents::crew_actor(who) == Some("machines") {
        Ok(())
    } else {
        Err(OperationError::Forbidden)
    }
}

/// The task and the session a port of D names: a task id, a session of 32 hex.
fn session_of(input: &Value) -> Result<(&str, &str), OperationError> {
    let invalid = || OperationError::Invalid("invalid_input");
    let task = input["taskId"]
        .as_str()
        .filter(|id| copies::safe_name(id))
        .ok_or_else(invalid)?;
    let session = input["sessionId"]
        .as_str()
        .filter(|id| copies::hex_id(id))
        .ok_or_else(invalid)?;
    Ok((task, session))
}

/// The session's agent (`agentId`), held to the gates of a turn on the task now, as its own work turn
/// would be (`lend_answer`): KP1, for what reads the mirror or moves it (`export_bundle`, `accept_kept`),
/// never for what only keeps a session's work.
fn agent_gates(
    place: &Place,
    data: &Copies,
    task: &str,
    input: &Value,
    turn: &Turn,
) -> Result<Principal, OperationError> {
    let agent = input["agentId"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 100)
        .ok_or(OperationError::Invalid("invalid_input"))?;
    let member = app_platform::documents::crew_principal(agent, agent);
    drop(lend_answer(place, data, task, &member, turn)?);
    Ok(member)
}

fn refused(refusal: Refusal) -> OperationError {
    match refusal.code {
        "storage" => OperationError::Internal,
        code => OperationError::Invalid(code),
    }
}

/// `export_bundle` (D): the owner, for the session of an agent passing the gates of a turn now, gets the
/// task's branch from the mirror as a bundle of that branch alone, in a folder of task-copies' own lent
/// for one read (`exports/<task>/<nonce>/`, emptied before each export: KP4).
fn export_bundle_in(
    store: &SliceStore,
    place: &Place,
    turn: &Turn,
    who: &Principal,
    input: &Value,
    nonce: &str,
) -> Result<Lent, OperationError> {
    owner_or_machines(who)?;
    let task = input["taskId"]
        .as_str()
        .filter(|id| copies::safe_name(id))
        .ok_or(OperationError::Invalid("invalid_input"))?;
    record_step(store, place, |data| {
        agent_gates(place, data, task, input, turn)?;
        let entry = data.copies.get(task).ok_or(OperationError::Internal)?;
        // F91: a computer of the fleet says what it already has and takes a package, not a bundle.
        let have = match input.get("have") {
            None => None,
            Some(have) => Some(
                have.as_str()
                    .filter(|have| have.is_empty() || copies::accept::object_name(have))
                    .ok_or(OperationError::Invalid("invalid_input"))?,
            ),
        };
        let lent = place
            .export(&entry.target, nonce, have)
            .map_err(refused)?;
        Ok((lent, false))
    })
}

/// The task has (or had: removed counts, KP1) a copy record: a session of it may keep its work.
fn recorded(data: &Copies, task: &str) -> Result<(), OperationError> {
    if data.copies.contains_key(task) {
        Ok(())
    } else {
        Err(OperationError::Invalid("no_copy"))
    }
}

/// `open_kept_slot` (D, KP1-KP3): the owner's slot of one call of `keep`, lent to write the session's bundle
/// into; no gate of the agent (a revoked session's work is kept too). The slot is held by this process
/// until its keep ends or the process does (T1, T2).
fn open_kept_slot_in(
    store: &SliceStore,
    place: &Place,
    who: &Principal,
    input: &Value,
) -> Result<Lent, OperationError> {
    owner_or_machines(who)?;
    let (task, session) = session_of(input)?;
    record_step(store, place, |data| {
        recorded(data, task)?;
        let lent = place.open_slot(task, session).map_err(refused)?;
        Ok((lent, false))
    })
}

/// `keep_session` (D, KP1): the bundle of the owner's slot kept for the session, under the record's lock.
fn keep_session_in(
    store: &SliceStore,
    place: &Place,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    owner_or_machines(who)?;
    let (task, session) = session_of(input)?;
    record_step(store, place, |data| {
        recorded(data, task)?;
        // KB1: the bundle is checked against the task's mirror (the record's binding, removed or not).
        let target = data
            .copies
            .get(task)
            .map(|entry| entry.target.clone())
            .ok_or(OperationError::Invalid("no_copy"))?;
        let bytes = place.keep(&target, session).map_err(refused)?;
        Ok((json!({ "outcome": "kept", "bytes": bytes }), false))
    })
}

/// `accept_kept` (D): the owner takes a kept bundle into the task's branch for the session's agent, who
/// passes the gates of a turn now, as `accept_work` takes a hand-in: through the same quarantine, only
/// `task-<task>`, at exactly `commit`, and only forward ([`Place::accept_kept_from`]). Taken or
/// `unchanged`, the bundle goes; refused (`no_room` too), it stays.
fn accept_kept_in(
    store: &SliceStore,
    place: &Place,
    resolve: &dyn Fn(&Principal, &str) -> Result<Target, Refusal>,
    turn: &Turn,
    who: &Principal,
    input: &Value,
) -> Result<Value, OperationError> {
    owner_or_machines(who)?;
    let (task, session) = session_of(input)?;
    let commit = input["commit"]
        .as_str()
        .ok_or(OperationError::Invalid("invalid_input"))?;
    let (answer, target) = record_step(store, place, |data| {
        let member = agent_gates(place, data, task, input, turn)?;
        let entry = data
            .copies
            .get(task)
            .cloned()
            .ok_or(OperationError::Internal)?;
        let given = resolve(&member, task).map_err(|r| OperationError::Invalid(r.code))?;
        if given != entry.target {
            return Err(OperationError::Invalid("repository_changed"));
        }
        let kept = place.kept(task, session).map_err(refused)?;
        let bundle = format!("{}.bundle", entry.target.branch());
        let size = kept
            .stat(&bundle)
            .map_err(|_| OperationError::Internal)?
            .len;
        let free = place.free_bytes().ok_or(OperationError::Internal)?;
        if !room_for_bundle(size, free) {
            return Err(OperationError::Invalid("no_room"));
        }
        let moved = place
            .accept_kept_from(&kept, &entry.target, commit)
            .map_err(refused)?;
        let outcome = if moved { "taken" } else { "unchanged" };
        drop(kept);
        let _ = place.drop_kept(task, session);
        let answer = json!({ "outcome": outcome, "commit": commit });
        Ok(((answer, entry.target), false))
    })?;
    place.push_task(&target);
    Ok(answer)
}

/// Operation `open_received` (F91): a folder of a task received from the ship this computer works for.
/// Nothing is asked of who works: it is the computer's own folder, and there is no board here.
pub(super) fn open_received(_: &Principal, input: &Value) -> Result<Lent, OperationError> {
    let task = received_task(input)?;
    let part = input["part"]
        .as_str()
        .filter(|part| matches!(*part, "copy" | "mail"))
        .ok_or(OperationError::Invalid("invalid_input"))?;
    let place = production_place().map_err(|_| OperationError::Internal)?;
    place
        .lend_received(task, part)
        .map_err(OperationError::Invalid)
}

/// Operation `drop_received` (F91): the ship has the work and nothing is left uncommitted.
pub(super) fn drop_received(_: &Principal, input: &Value) -> Result<Value, OperationError> {
    let task = received_task(input)?;
    let place = production_place().map_err(|_| OperationError::Internal)?;
    place.drop_received(task).map_err(refused)?;
    Ok(json!({ "outcome": "dropped" }))
}

fn received_task(input: &Value) -> Result<&str, OperationError> {
    input["taskId"]
        .as_str()
        .filter(|id| copies::safe_name(id))
        .ok_or(OperationError::Invalid("invalid_input"))
}

/// A new export's nonce: 32 hex no one can guess.
fn export_nonce() -> String {
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Operation `export_bundle` (D) against the configured data.
pub(super) fn export_bundle(who: &Principal, input: &Value) -> Result<Lent, OperationError> {
    owner_or_machines(who)?;
    let (store, place, turn) = configured_step()?;
    export_bundle_in(&store, &place, &turn, who, input, &export_nonce())
}

/// Operation `open_kept_slot` (D) against the configured data.
pub(super) fn open_kept_slot(who: &Principal, input: &Value) -> Result<Lent, OperationError> {
    owner_or_machines(who)?;
    let (store, place, _) = configured_step()?;
    open_kept_slot_in(&store, &place, who, input)
}

/// Operation `keep_session` (D) against the configured data.
pub(super) fn keep_session(who: &Principal, input: &Value) -> Result<Value, OperationError> {
    owner_or_machines(who)?;
    let (store, place, _) = configured_step()?;
    keep_session_in(&store, &place, who, input)
}

/// Operation `accept_kept` (D) against the configured data.
pub(super) fn accept_kept(who: &Principal, input: &Value) -> Result<Value, OperationError> {
    owner_or_machines(who)?;
    let (store, place, turn) = configured_step()?;
    accept_kept_in(&store, &place, &target::resolve, &turn, who, input)
}

/// The lane ends its turn (stop, close, a turn that left no lane): the mark of that turn (`token`) goes,
/// never another's (H2). Only the member the turn is marked by, or the owner; the owner without a token
/// ends every mark (an explicit act of the owner's), a member always names the turn.
fn end_turn_in(
    store: &SliceStore,
    place: &Place,
    who: &Principal,
    task: &str,
    token: Option<&str>,
) -> Result<Value, OperationError> {
    if token.is_none() && !who.owner {
        return Err(OperationError::Invalid("invalid_input"));
    }
    record_step(store, place, |data| {
        let Some(entry) = data.copies.get_mut(task) else {
            return Ok((json!({ "outcome": "none" }), false));
        };
        let ends = |mark: &TurnMark| token.is_none_or(|t| mark.token == t);
        if !entry.turns.iter().any(ends) {
            return Ok((json!({ "outcome": "none" }), false));
        }
        let member = member_of(who);
        if !who.owner
            && entry
                .turns
                .iter()
                .filter(|m| ends(m))
                .any(|m| m.by != member)
        {
            return Err(OperationError::Forbidden);
        }
        entry.turns.retain(|mark| !ends(mark));
        Ok((json!({ "outcome": "ended" }), true))
    })
}

/// The copy's folder lent to whom may have it, once the turn passes the gates path_of holds it to
/// ([`copy_answer`]); its refusals as the platform's errors: `forbidden` is `Forbidden`, any other is
/// `Invalid` with its reason.
fn lend_answer(
    place: &Place,
    data: &Copies,
    task: &str,
    who: &Principal,
    turn: &Turn,
) -> Result<Lent, OperationError> {
    copy_answer(place, data, task, who, turn)
        .map(|(lent, _)| lent)
        .map_err(|reason| match reason {
            "forbidden" => OperationError::Forbidden,
            other => OperationError::Invalid(other),
        })
}
