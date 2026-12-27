//! Slice shared/task-copies (F55→F07): a task works in its own copy of the ship's repository on
//! branch `task-<id>` from the base; the turn's work comes back as a bundle and goes to the repository under
//! that branch. How it is merged is the team's to decide. A conversation with an agent never reaches here.

#[path = "copies.rs"]
mod copies;
#[path = "git.rs"]
mod git;
#[path = "room.rs"]
mod room;
#[path = "target.rs"]
mod target;

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use super::Lent;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
// The tests of this module time their waits with these.
#[cfg(test)]
use std::time::{Duration, Instant};

use app_core::access::Principal;
use app_core::clock::now_ms;
use app_platform::operations::OperationError;
use app_platform::storage::{SliceStore, Store, StoreError};
use base64::{Engine, engine::general_purpose::STANDARD};
use copies::{Place, Refusal, Removed, Target};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const SLICE_ID: &str = "shared/task-copies";
const MEDIA: &str = "shared/message-media";
const STORE_PATH: &str = "state/task-copies.json";
/// The folder `src/app/server/resources.json` grants the slice (`<data>/task-copies/git`).
const GIT_DIR: &str = "git";
/// One Git step at a time: the mirror, the copies and the record change together.
static STEP_LOCK: Mutex<()> = Mutex::new(());

type StoreSource = Arc<dyn Fn() -> Result<SliceStore, StoreError> + Send + Sync>;
type PlaceSource = Arc<dyn Fn() -> Result<Place, Refusal> + Send + Sync>;
type Resolver = Arc<dyn Fn(&Principal, &str) -> Result<Target, Refusal> + Send + Sync>;
type ClockSource = Arc<dyn Fn() -> u64 + Send + Sync>;
/// The board of tasks as it is now (`target::board`); `None` when its records cannot be read.
type BoardSource = Arc<dyn Fn() -> Option<Value> + Send + Sync>;

#[derive(Clone)]
struct Deps {
    store: StoreSource,
    place: PlaceSource,
    resolve: Resolver,
    clock: ClockSource,
    board: BoardSource,
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| Store::configured().for_slice(SLICE_ID)),
            place: Arc::new(production_place),
            resolve: Arc::new(target::resolve),
            clock: Arc::new(now_ms),
            board: Arc::new(target::board),
        }
    }
}

fn production_place() -> Result<Place, Refusal> {
    let root = super::resources()
        .dir(GIT_DIR)
        .map_err(|_| copies::refuse("storage", "the copies folder is unavailable"))?;
    Ok(Place::open(root, git::Transports::Https)
        .keyed(target::key)
        .authored(target::author))
}

/// A step an earlier version made with a copy, and when: its merge into the base and its send.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mark {
    commit: String,
    at: u64,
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
    /// Written by earlier versions only: a merge made here and not sent keeps the copy.
    #[serde(default)]
    integrated: Option<Mark>,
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
    copies: BTreeMap<String, Entry>,
}

fn load(store: &SliceStore) -> Result<Copies, Refusal> {
    store
        .read_json::<Copies>(STORE_PATH)
        .map(Option::unwrap_or_default)
        .map_err(|_| copies::refuse("storage", "the record of the copies cannot be read"))
}

fn save(store: &SliceStore, data: &Copies) -> Result<(), Refusal> {
    store
        .write_json(STORE_PATH, data)
        .map_err(|err| copies::refuse("storage", err.to_string()))
}

pub(super) fn router() -> axum::Router {
    axum::Router::new()
}

/// `room::follow` over the configured data and the storage monitor's signal, for `boot.rs`.
pub(super) async fn follow_the_limit() {
    let paused = Arc::new(app_core::pause::is_paused);
    let deps = Deps::production();
    let at_start = deps.clone();
    let _ = tokio::task::spawn_blocking(move || settle(&at_start)).await;
    room::follow(deps, paused, app_platform::storage::over_limit()).await;
}

/// A removal the last stop of the server cut short is put right: [`Place::settle_removals`]. A copy that is gone
/// with no word of it in the record was let go: its task takes one again.
fn settle(deps: &Deps) -> Result<(), OperationError> {
    let store = (deps.store)().map_err(|_| OperationError::Internal)?;
    let place = (deps.place)().map_err(|_| OperationError::Internal)?;
    record_step(&store, &place, |data| {
        place
            .settle_removals()
            .map_err(|r| OperationError::Invalid(r.code))?;
        let mut changed = false;
        for (task, entry) in &mut data.copies {
            if entry.removed_at.is_none() && place.no_copy(task) {
                entry.removed_at = Some((deps.clock)());
                entry.removed_why = Some(Why::Space);
                changed = true;
            }
        }
        Ok(((), changed))
    })
}

/// An address named after the ship worked in its own repository is taken up by itself: the mirror, the
/// record's targets and the copies' `origin` once, and the push until the repository has everything.
pub(super) async fn follow_ship() {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(10));
    // Ticks to let pass after a failure: a bad key is not asked for, and written down, every ten seconds.
    let mut rest = 0;
    loop {
        ticker.tick().await;
        if rest > 0 {
            rest -= 1;
        } else if !app_core::pause::is_paused() {
            let failed = tokio::task::spawn_blocking(|| {
                let (store, place, _) = configured_step().ok()?;
                let pairs = target::named_later().into_iter();
                // One that fails holds none of the others.
                let failed =
                    pairs.filter_map(|(from, to)| adopted(&store, &place, &from, &to).err());
                failed.collect::<Vec<_>>().pop()
            })
            .await;
            if !matches!(failed, Ok(None)) {
                rest = 60;
            }
        }
    }
}

fn adopted(
    store: &SliceStore,
    place: &Place,
    from: &Target,
    to: &Target,
) -> Result<(), OperationError> {
    let refused = |r: Refusal| OperationError::Invalid(r.code);
    record_step(store, place, |data| {
        place.adopt(from, to).map_err(refused)?;
        let mut moved = false;
        for (task, entry) in &mut data.copies {
            if !entry.target.is_own() || entry.target.department_id != from.department_id {
                continue;
            }
            entry.target = Target {
                task_id: task.clone(),
                ..to.clone()
            };
            // A copy whose config cannot be read keeps what it has.
            let _ = place.point_origin(from, &entry.target);
            moved = true;
        }
        Ok(((), moved))
    })?;
    if place.pending(to) {
        let sent = place.publish(to);
        target::told(to, sent.as_ref().copied().map_err(|r| r.message.as_str()));
        sent.map_err(refused)?;
    }
    Ok(())
}

impl Entry {
    /// The record of a copy just prepared.
    fn new(target: Target, now: u64) -> Self {
        Self {
            branch: target.branch(),
            target,
            prepared_at: now,
            integrated: None,
            sent: None,
            removed_at: None,
            removed_why: None,
            turns: Vec::new(),
        }
    }
}

/// The removal of a task's copy and its record: never while a turn of this start runs in it.
fn remove_entry(
    place: &Place,
    data: &mut Copies,
    task: &str,
    now: u64,
) -> Result<Removed, Refusal> {
    let entry = data
        .copies
        .get_mut(task)
        .filter(|e| e.removed_at.is_none())
        .ok_or_else(|| copies::refuse("no_copy", "the task has no copy"))?;
    if turn_running(entry) {
        return Err(copies::refuse(
            "turn_running",
            "an agent's turn runs in the copy: stop the task's line first",
        ));
    }
    let removed = place.remove_as(&entry.target, |_| {})?;
    entry.removed_at = Some(now);
    Ok(removed)
}

/// What a turn on a task is checked against (F91): the board of tasks.
struct Turn {
    board: Value,
}

impl Turn {
    /// The configured board; `None` when its records cannot be read.
    fn configured() -> Option<Self> {
        Some(Self {
            board: target::board()?,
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
        Err(reason) => json!({ "outcome": "refused", "reason": reason }),
    }
}

/// What a turn on a task works with, for the local owner or a crew member the task is assigned to: the
/// copy's branch, never a path.
fn path_answer(place: &Place, data: &Copies, task: &str, who: &Principal, turn: &Turn) -> Value {
    match copy_answer(place, data, task, who, turn) {
        Ok((_, entry)) => json!({
            "outcome": "ready",
            "branch": entry.branch,
        }),
        Err(reason) => json!({ "outcome": "refused", "reason": reason }),
    }
}

/// Where a task's copy was made from, when it has one.
fn begun(task: &str) -> Option<Target> {
    let (data, _) = configured_data()?;
    data.copies.get(task).map(|entry| entry.target.clone())
}

/// Operation `own`: the address and branch of the repository kept on the ship that `input` names, as operation
/// `source` of the repository takes it, its mirror made when there is none; nothing when that has an outside
/// address. With `pathOnly` the mirror is only named: no git, no wait for a step.
pub(super) fn own(input: &Value) -> Result<Value, OperationError> {
    let place = production_place().map_err(|_| OperationError::Internal)?;
    let failed = |_| OperationError::Internal;
    let Some(target) = target::own_target(input).map_err(failed)? else {
        return Ok(json!({}));
    };
    if input["pathOnly"] != true {
        place.fetch(&target).map_err(failed)?;
    }
    let url = place.mirror(&target).map_err(failed)?;
    Ok(json!({ "url": url.to_string_lossy(), "branch": target.base }))
}

/// The head commit of a task's branch.
fn head_answer(place: &Place, data: &Copies, task: &str, who: &Principal, board: &Value) -> Value {
    if !may_work(who, &target::owners_in(board, task)) {
        return json!({ "outcome": "refused", "reason": "forbidden" });
    }
    let (_, entry) = match ready_copy(place, data, task) {
        Ok(ready) => ready,
        Err(reason) => return json!({ "outcome": "refused", "reason": reason }),
    };
    match place.status(&entry.target) {
        Ok(status) if !status.head.is_empty() => {
            json!({ "outcome": "ready", "commit": status.head })
        }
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
/// the task is assigned to: a sub-folder of this slice's own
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
    // A task taken off the board is nobody's work, whoever asks.
    target::task_of(&turn.board, task).map_err(|refusal| refusal.code)?;
    let ready = ready_copy(place, data, task)?;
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
        save(store, &data).map_err(|_| OperationError::Internal)?;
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
        // A copy of an earlier version still has the repository inside it as `origin`.
        if entry.target.is_own() {
            place
                .point_origin(&entry.target, &entry.target)
                .map_err(|_| OperationError::Invalid("storage"))?;
        }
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
/// work on it, from the repository the department allows now. One the owner removed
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
        if !may_work(who, &owners) {
            return None;
        }
        let target = resolve(&local_owner(), task).ok()?;
        old.is_none_or(|e| e.target == target).then_some(target)
    };
    let refused = |r: Refusal| OperationError::Invalid(r.code);
    let over = || store.over_now().map_err(|_| OperationError::Internal);
    let data = load(store).map_err(|_| OperationError::Internal)?;
    let Some(target) = wanted(&data) else {
        return Ok(());
    };
    let standing = |data: &Copies| -> Vec<String> {
        let here = data.copies.iter().filter(|(_, e)| e.removed_at.is_none());
        here.map(|(task, _)| task.clone()).collect()
    };
    // A new copy is made below the warning level: what may go goes first.
    let mut measured_with = standing(&data);
    let mut short = over()?;
    let asked = room::Asked {
        resolve,
        board: &|| Some(turn.board.clone()),
        now: &|| now,
    };
    let paused: room::Paused = Arc::new(app_core::pause::is_paused);
    room::free(store, place, &asked, short.bytes, short.complete, &paused);
    // Measured again only when a copy came or went since: of those who ask at once, each sees the copies
    // made before it, and one that keeps waiting does not walk the disk while the record is held. It waits
    // only for work that is going on: a copy nobody works in may never go.
    let mut room_to_copy = |data: &Copies| -> Result<(), OperationError> {
        let held: Vec<&str> = data
            .copies
            .iter()
            .filter(|(_, e)| e.removed_at.is_none() && turn_running(e))
            .map(|(task, _)| task.as_str())
            .collect();
        if held.is_empty() {
            return Ok(());
        }
        let here = standing(data);
        if here != measured_with {
            short = over()?;
            measured_with = here;
        }
        if short.bytes == 0 {
            return Ok(());
        }
        // The new copy waits: the first officer hears of it, as of a refused file, and which hold the room.
        let waits = format!(
            "Task {task} waits for disk space: the copies of the tasks in work ({}) hold it.",
            held.join(", ")
        );
        store.short_of_room(short.bytes, Some(waits));
        Err(OperationError::Invalid("busy"))
    };
    // Asked before the repository is: one that waits for room is asked again every few seconds.
    room_to_copy(&load(store).map_err(|_| OperationError::Internal)?)?;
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
        // Asked again: another copy may have come while the repository was answering.
        room_to_copy(data)?;
        place.place_copy(&target).map_err(refused)?;
        store.wait_is_over();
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
/// Only the work turn (`taskTurn: work`) of whom may work on the task;
/// anyone else is `Forbidden`. The task's repository and base must be the ones
/// its copy was made from (`repository_changed`). A commit the branch holds already is `unchanged`:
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
    if input.get("taskTurn").is_none_or(|turn| turn != "work") {
        return Err(invalid());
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
        // The copy may stand behind the branch: another computer handed in since. The branch never goes back.
        // In the ship's own repository the bundle is looked into whenever there is one: what another computer
        // merged into the base comes in it, with no new commit on the branch.
        let held = if entry.target.is_own() {
            status.head == commit && outbox.stat(&bundle).is_err()
        } else {
            status.head == commit || place.in_branch(&entry.target, commit, &status.head)
        };
        let outcome = if held {
            "unchanged"
        } else {
            if let Ok(stat) = outbox.stat(&bundle) {
                // B2 (F65): the room of the place's root, where it all goes, not of the slice's data.
                let free = place.free_bytes().ok_or(OperationError::Internal)?;
                if !room_for_bundle(stat.len, free) {
                    return Err(OperationError::Invalid("no_room"));
                }
            }
            // In the ship's own repository others push into the branch too: forward only there.
            let taken = if entry.target.is_own() {
                place.accept_kept_from(&outbox, &entry.target, commit)
            } else {
                place
                    .accept_from(&outbox, &entry.target, commit)
                    .map(|_| true)
            };
            if taken.map_err(refused)? {
                "taken"
            } else {
                "unchanged"
            }
        };
        let _ = outbox.remove_file(&bundle);
        let answer = json!({ "outcome": outcome, "commit": commit });
        Ok(((answer, entry.target), false))
    })?;
    sweep(store, place, &turn.board, &target, now_ms())?;
    place.push_task(&target);
    place.push_aside(&target);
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

/// The session's agent (`agentId`), let in as its own work turn on the task would be (`lend_answer`): KP1, for what reads the mirror or moves it (`export_bundle`, `accept_kept`),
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

/// `export_bundle` (D): the owner, for the session of an agent who may work on the task, gets the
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
        let lent = place.export(&entry.target, nonce, have).map_err(refused)?;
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

/// The kept bundle as a branch of its own (`accept_kept` with `left`): no gate of the agent or of the board.
fn accept_aside_in(
    store: &SliceStore,
    place: &Place,
    task: &str,
    session: &str,
    commit: &str,
) -> Result<Value, OperationError> {
    let target = record_step(store, place, |data| {
        let target = data
            .copies
            .get(task)
            .map(|entry| entry.target.clone())
            .ok_or(OperationError::Invalid("no_copy"))?;
        let kept = place.kept(task, session).map_err(refused)?;
        place
            .accept_aside(&kept, &target, commit)
            .map_err(refused)?;
        drop(kept);
        let _ = place.drop_kept(task, session);
        Ok((target, false))
    })?;
    place.push_aside(&target);
    Ok(json!({ "outcome": "aside", "commit": commit }))
}

/// `accept_kept` (D): the owner takes a kept bundle into the task's branch for the session's agent, who
/// may work on the task, as `accept_work` takes a hand-in: through the same quarantine, only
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
    let taken = record_step(store, place, |data| {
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
    });
    let (answer, target) = match taken {
        // What a disconnected computer left is never turned away for its task's sake, given to another or not.
        Err(OperationError::Invalid(_) | OperationError::Forbidden) if input["left"] == true => {
            return accept_aside_in(store, place, task, session, commit);
        }
        taken => taken?,
    };
    sweep(store, place, &turn.board, &target, now_ms())?;
    place.push_task(&target);
    Ok(answer)
}

/// In the ship's own repository a branch of a finished task that the base holds goes by itself, with its copy:
/// what a removal at the limit of space would take, and nothing it would refuse. Never the turn's own.
fn sweep(
    store: &SliceStore,
    place: &Place,
    board: &Value,
    current: &Target,
    now: u64,
) -> Result<(), OperationError> {
    if !current.is_own() {
        return Ok(());
    }
    record_step(store, place, |data| {
        let mut swept = false;
        for (task, entry) in &mut data.copies {
            if *task == current.task_id
                || !entry.target.is_own()
                || entry.removed_at.is_some()
                || turn_running(entry)
                || !room::finished_in(board, task)
                || !matches!(place.kept_of(task), Ok((0, _)))
                || !place.merged(&entry.target)
                || place.remove_as(&entry.target, |_| {}).is_err()
            {
                continue;
            }
            entry.removed_at.get_or_insert(now);
            entry.removed_why.get_or_insert(Why::Space);
            swept = true;
        }
        Ok(((), swept))
    })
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

/// Operation `received_tasks`: the tasks of another computer's ship that have folders here.
pub(super) fn received_tasks() -> Result<Value, OperationError> {
    let place = production_place().map_err(|_| OperationError::Internal)?;
    Ok(json!({ "tasks": place.received_tasks().map_err(refused)? }))
}

/// Operation `drop_received` (F91): the ship has the work and nothing is left uncommitted.
pub(super) fn drop_received(_: &Principal, input: &Value) -> Result<Value, OperationError> {
    let task = received_task(input)?;
    let place = production_place().map_err(|_| OperationError::Internal)?;
    place.drop_received(task).map_err(refused)?;
    Ok(json!({ "outcome": "dropped" }))
}

/// A file over this size is not committed: the branch names it, the task's card keeps it.
const MOST_IN_GIT: u64 = 10 << 20;

/// Operation `keep_result`: the performer's answer and the files made for the task are committed to its
/// branch as `runs/<task>/` (`Place::keep_results`). `none` for a task with no copy.
pub(super) fn keep_result(input: &Value) -> Result<Value, OperationError> {
    let task = received_task(input)?;
    let answer = input["answer"]
        .as_str()
        .ok_or(OperationError::Invalid("invalid_input"))?;
    let made = app_platform::operations::call(
        MEDIA,
        &target::service(),
        "made",
        json!({ "thread": format!("meeting:task/{task}"), "most": MOST_IN_GIT }),
        super::resources(),
    );
    let made = match made {
        Ok(made) => made,
        // A build without files has none.
        Err(OperationError::UnknownOwner) => json!({}),
        Err(_) => return Err(OperationError::Internal),
    };
    let files = result_files(answer, made["files"].as_array().map_or(&[], Vec::as_slice))?;
    let (store, place, _) = configured_step()?;
    let kept = record_step(&store, &place, |data| {
        let Some(entry) = data.copies.get(task) else {
            return Ok((None, false));
        };
        let kept = place
            .keep_results(&entry.target, &files)
            .map_err(|r| OperationError::Invalid(r.code))?;
        Ok((Some((kept, entry.target.clone())), false))
    })?;
    let Some((kept, target)) = kept else {
        return Ok(json!({ "outcome": "none" }));
    };
    // Beside the caller: it carries the letters of every task, and a repository that does not answer is waited
    // for up to `NETWORK_TIMEOUT`. An update waits for the push: the result is kept there too.
    let turn = app_platform::activity::turn();
    std::thread::spawn(move || {
        let _turn = turn;
        place.push_task(&target)
    });
    Ok(json!({ "outcome": if kept { "kept" } else { "unchanged" } }))
}

/// What goes into `runs/<task>/`: `answer.md`, the files by their own names (a name taken twice or one Git
/// refuses is given a number in front), and `large-files.md` naming those too large to commit.
fn result_files(answer: &str, made: &[Value]) -> Result<Vec<(String, Vec<u8>)>, OperationError> {
    let mut files = vec![("answer.md".to_owned(), answer.as_bytes().to_vec())];
    let mut large = String::new();
    for (at, file) in made.iter().enumerate() {
        let name = file["name"].as_str().ok_or(OperationError::Internal)?;
        let Some(data) = file["data"].as_str() else {
            large.push_str(&format!(
                "- {name}: {} bytes, sha256 {}\n",
                file["size"].as_u64().unwrap_or_default(),
                file["sha256"].as_str().unwrap_or_default()
            ));
            continue;
        };
        let bytes = STANDARD
            .decode(data)
            .map_err(|_| OperationError::Internal)?;
        let mut name = name.replace(['/', '\\', '\0'], "_");
        let taken = |name: &str| {
            name == "large-files.md"
                || files
                    .iter()
                    .any(|(held, _)| held.eq_ignore_ascii_case(name))
        };
        if name.starts_with('.') || name.is_empty() || taken(&name) {
            name = format!("{}-{name}", at + 1);
        }
        files.push((name, bytes));
    }
    if !large.is_empty() {
        files.push(("large-files.md".to_owned(), large.into_bytes()));
    }
    Ok(files)
}

/// Operation `forget_ship` (F101): the ship put this computer out; every copy it brought goes.
pub(super) fn forget_ship() -> Result<Value, OperationError> {
    let place = production_place().map_err(|_| OperationError::Internal)?;
    place.forget().map_err(refused)?;
    Ok(json!({ "outcome": "forgotten" }))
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

/// The copy's folder lent to whom may have it, held to what path_of holds it to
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
