//! The room at the limit of space (F08, the owner's rule): copies of finished tasks, and of tasks whose work
//! waits for its merge but is in the repository under the task's branch, are removed, the oldest
//! first, until as many bytes are free as are asked for, and only where nothing is lost. A copy is removed by
//! `remove_entry` alone, the one way there is, each in a step of its own with every check inside it, so the lock
//! is never held over the whole pass.

use super::*;
use app_platform::documents::crew_principal;
use app_platform::storage::OverLimit;
use tokio::sync::watch::Receiver;

/// How long a copy that `remove_entry` refused is not tried again.
const PUT_OFF_MS: u64 = 60 * 60 * 1000;

/// Whether the company is paused now (`app_core::pause::is_paused`).
pub(super) type Paused = Arc<dyn Fn() -> bool + Send + Sync>;

/// What the step with one copy came to.
enum Tried {
    /// The company is paused: nothing more in this pass.
    Paused,
    /// Something outside `remove_entry` keeps the copy; asked again at the next pass.
    Held,
    /// `remove_entry` refused: the copy is left alone for a while.
    Refused,
    /// Removed, with the bytes let go.
    Removed(u64),
}

/// Makes room for what the storage monitor still finds over the threshold: a pass for the value it holds already,
/// then one for each it sends, with no timer of its own. What a pass refused stays put off for the next ones.
/// Ends when the monitor does.
pub(super) async fn follow(deps: Deps, paused: Paused, mut over: Receiver<OverLimit>) {
    let mut put_off = BTreeMap::new();
    loop {
        // Copied out: nothing of the signal is held across a pass.
        let now = *over.borrow_and_update();
        make_room(&deps, now.bytes, now.complete, paused.clone(), &mut put_off).await;
        if over.changed().await.is_err() {
            return;
        }
    }
}

/// Removes copies, the oldest first, until `need` bytes are let go; when the measure of what is used was not
/// `complete`, one copy at most. `put_off` holds, by task, until when a refused copy is left alone. The bytes
/// let go.
pub(super) async fn make_room(
    deps: &Deps,
    need: u64,
    complete: bool,
    paused: Paused,
    put_off: &mut BTreeMap<String, u64>,
) -> u64 {
    if need == 0 {
        return 0;
    }
    let now = (deps.clock)();
    put_off.retain(|_, until| now < *until);
    let Ok((_, oldest_first)) = step(deps.clone(), |_, _, data| Ok((by_age(data), false))).await
    else {
        return 0;
    };
    let mut freed = 0u64;
    for task in oldest_first {
        if freed >= need {
            break;
        }
        if put_off.contains_key(&task) {
            continue;
        }
        let (id, paused) = (task.clone(), paused.clone());
        let tried = step(deps.clone(), move |deps, place, data| {
            Ok(try_one(deps, place, data, &id, &paused))
        })
        .await;
        match tried {
            Ok((_, Tried::Removed(bytes))) => {
                eprintln!(
                    "task-copies: removed the copy of task {task} to free space, {bytes} bytes"
                );
                freed = freed.saturating_add(bytes);
                if !complete {
                    break;
                }
            }
            Ok((_, Tried::Refused)) => {
                put_off.insert(task, now.saturating_add(PUT_OFF_MS));
            }
            Ok((_, Tried::Held)) => {}
            // Paused, or the record cannot be had or written.
            Ok((_, Tried::Paused)) | Err(_) => break,
        }
    }
    freed
}

/// One copy, inside its step: the checks and the removal under one holding of the lock. The flag says whether
/// the record changed.
fn try_one(
    deps: &Deps,
    place: &Place,
    data: &mut Copies,
    task: &str,
    paused: &Paused,
) -> (Tried, bool) {
    if paused() {
        return (Tried::Paused, false);
    }
    if !may_go(deps, place, data, task) {
        return (Tried::Held, false);
    }
    match remove_entry_as(place, data, task, (deps.clock)(), Remover::Room) {
        Ok(removed) => {
            if let Some(entry) = data.copies.get_mut(task) {
                entry.removed_why = Some(Why::Space);
            }
            (Tried::Removed(removed.bytes), true)
        }
        Err(_) => (Tried::Refused, false),
    }
}

/// What `remove_entry` does not ask: the task is finished, nothing of it waits here to leave, and its
/// repository is still the one the copy was made from. The record is read first, then the files, the board and
/// the department, asked as this slice and never as the owner.
fn may_go(deps: &Deps, place: &Place, data: &Copies, task: &str) -> bool {
    let Some(entry) = data.copies.get(task).filter(|e| e.removed_at.is_none()) else {
        return false;
    };
    let not_sent = entry.integrated.is_some() && entry.sent.is_none();
    !not_sent
        && matches!(place.kept_of(task), Ok((0, _)))
        && checks_are_over(deps, task)
        && (finished(deps, task) || matches!(place.waits_in_repository(&entry.target), Ok(true)))
        && (deps.resolve)(&crew_principal("task-copies", "Task copies"), task)
            .is_ok_and(|now| now == entry.target)
}

/// No run of the project's checks is in force; a file of runs that cannot be read counts as one that is.
fn checks_are_over(deps: &Deps, task: &str) -> bool {
    let Ok(store) = (deps.store)() else {
        return false;
    };
    match check_run::read_file(&store, task) {
        Ok(Some(run)) => run.result.is_some() || (deps.clock)() >= run.expires_at,
        Ok(None) => true,
        Err(()) => false,
    }
}

/// Whether the board says the task is done or cancelled; a board that cannot be read says neither.
fn finished(deps: &Deps, task: &str) -> bool {
    (deps.board)().is_some_and(|board| {
        board["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| t["id"].as_str() == Some(task))
            .is_some_and(|t| matches!(t["status"].as_str(), Some("done" | "cancelled")))
    })
}

/// The tasks of the copies that stand, the one longest left alone first; the same age, by id.
fn by_age(data: &Copies) -> Vec<String> {
    let mut rows: Vec<(u64, &String)> = data
        .copies
        .iter()
        .filter(|(_, entry)| entry.removed_at.is_none())
        .map(|(task, entry)| (touched(entry), task))
        .collect();
    rows.sort();
    rows.into_iter().map(|(_, task)| task.clone()).collect()
}

/// When a step was last made with the copy: the latest of its preparing, check, integration and send. The
/// times of files are not looked at.
fn touched(entry: &Entry) -> u64 {
    [
        entry.check.as_ref().map(|c| c.at),
        entry.integrated.as_ref().map(|m| m.at),
        entry.sent.as_ref().map(|m| m.at),
    ]
    .into_iter()
    .flatten()
    .fold(entry.prepared_at, u64::max)
}
