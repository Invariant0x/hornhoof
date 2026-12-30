//! The room at the limit of space (F08, the owner's rule): copies of finished tasks, and of tasks whose work
//! waits for its merge but is in the repository under the task's branch, are removed, the oldest
//! first, until as many bytes are free as are asked for, and only where nothing is lost. A copy is removed by
//! `remove_entry` alone, the one way there is, each in a step of its own with every check inside it, so the lock
//! is never held over the whole pass.

use super::target::task_of;
use super::*;
use app_platform::documents::crew_principal;
use app_platform::storage::OverLimit;
use std::path::Path;
use tokio::sync::watch::Receiver;

/// Whether the company is paused now (`app_core::pause::is_paused`).
pub(super) type Paused = Arc<dyn Fn() -> bool + Send + Sync>;

/// What the step with one copy came to.
enum Tried {
    /// The company is paused: nothing more in this pass.
    Paused,
    /// The copy stays: something keeps it; asked again at the next pass.
    Kept,
    /// Nothing keeps it but commits the mirror does not know: the repository may have them.
    Unknown(Target),
    /// Removed, with the bytes let go.
    Removed(u64),
}

/// What removing a copy asks of the outside: the repository the department allows now, the board and the time.
pub(super) struct Asked<'a> {
    pub(super) resolve: &'a dyn Fn(&Principal, &str) -> Result<Target, Refusal>,
    pub(super) board: &'a dyn Fn() -> Option<Value>,
    pub(super) now: &'a dyn Fn() -> u64,
}

/// Makes room for what the storage monitor still finds over the threshold: a pass for the value it holds already,
/// then one for each it sends, with no timer of its own. Ends when the monitor does.
pub(super) async fn follow(deps: Deps, paused: Paused, mut over: Receiver<OverLimit>) {
    loop {
        // Copied out: nothing of the signal is held across a pass.
        let now = *over.borrow_and_update();
        let (deps, paused) = (deps.clone(), paused.clone());
        // A pass that broke off is made again with the next value.
        let _ =
            tokio::task::spawn_blocking(move || make_room(&deps, now.bytes, now.complete, &paused))
                .await;
        if over.changed().await.is_err() {
            return;
        }
    }
}

/// [`free`] over the dependencies of the slice.
pub(super) fn make_room(deps: &Deps, need: u64, complete: bool, paused: &Paused) -> u64 {
    let (Ok(place), Ok(store)) = ((deps.place)(), (deps.store)()) else {
        return 0;
    };
    let asked = Asked {
        resolve: &*deps.resolve,
        board: &*deps.board,
        now: &*deps.clock,
    };
    free(&store, &place, &asked, need, complete, paused)
}

/// Removes copies, the oldest first, until `need` bytes are let go; when the measure of what is used was not
/// `complete`, one copy at most. The bytes let go.
pub(super) fn free(
    store: &SliceStore,
    place: &Place,
    asked: &Asked,
    need: u64,
    complete: bool,
    paused: &Paused,
) -> u64 {
    if need == 0 {
        return 0;
    }
    let Ok(oldest_first) = record_step(store, place, |data| Ok((by_age(data), false))) else {
        return 0;
    };
    let mut freed = 0u64;
    for task in oldest_first {
        if freed >= need {
            break;
        }
        let step = || {
            record_step(store, place, |data| {
                Ok(try_one(asked, place, data, &task, paused))
            })
        };
        let mut tried = step();
        if let Ok(Tried::Unknown(target)) = &tried {
            place.fetch_all(target);
            tried = step();
        }
        match tried {
            Ok(Tried::Removed(bytes)) => {
                eprintln!(
                    "task-copies: removed the copy of task {task} to free space, {bytes} bytes"
                );
                freed = freed.saturating_add(bytes);
                if !complete {
                    break;
                }
            }
            Ok(Tried::Kept | Tried::Unknown(_)) => {}
            // Paused, or the record cannot be had or written.
            Ok(Tried::Paused) | Err(_) => break,
        }
    }
    freed
}

/// One copy, inside its step: the checks and the removal under one holding of the lock. The flag says whether
/// the record changed.
fn try_one(
    asked: &Asked,
    place: &Place,
    data: &mut Copies,
    task: &str,
    paused: &Paused,
) -> (Tried, bool) {
    if paused() {
        return (Tried::Paused, false);
    }
    if !may_go(asked, place, data, task) {
        return (Tried::Kept, false);
    }
    match remove_entry(place, data, task, (asked.now)()) {
        Ok(removed) => {
            if let Some(entry) = data.copies.get_mut(task) {
                entry.removed_why = Some(Why::Space);
            }
            (Tried::Removed(removed.bytes), true)
        }
        Err(kept)
            if !kept.files.is_empty()
                && kept.files.iter().all(|f| Path::new(f).starts_with(".git")) =>
        {
            (Tried::Unknown(data.copies[task].target.clone()), false)
        }
        Err(_) => (Tried::Kept, false),
    }
}

/// What `remove_entry` does not ask: the task is finished, or nobody has begun it and its work waits in the
/// repository (an agent at work stands in the folder), and its
/// repository is still the one the copy was made from. The record is read first, then the board, the files and
/// the repository, asked as this slice and never as the owner.
fn may_go(asked: &Asked, place: &Place, data: &Copies, task: &str) -> bool {
    let Some(entry) = data.copies.get(task).filter(|e| e.removed_at.is_none()) else {
        return false;
    };
    (finished(asked, task)
        || !begun(asked, task) && matches!(place.waits_in_repository(&entry.target), Ok(true)))
        // A task off the board has no repository to ask about: what is removed is still only what the base or
        // the repository the copy was made from holds.
        && (left_the_board(asked, task)
            || (asked.resolve)(&crew_principal("task-copies", "Task copies"), task)
                .is_ok_and(|now| now == entry.target))
}

/// Whether the board says the task is over ([`finished_in`]); a board that cannot be read says nothing.
fn finished(asked: &Asked, task: &str) -> bool {
    (asked.board)().is_some_and(|board| finished_in(&board, task))
}

/// The agent said it began the task; a board that cannot be read says so too.
fn begun(asked: &Asked, task: &str) -> bool {
    (asked.board)().is_none_or(|board| {
        let items = board["items"].as_array().into_iter().flatten();
        let mut of = items.filter(|t| t["id"].as_str() == Some(task));
        of.any(|t| t["status"] == "active")
    })
}

/// Done, cancelled, or no longer on the board: deleted, or closed long ago.
pub(super) fn finished_in(board: &Value, task: &str) -> bool {
    board["items"].as_array().is_some_and(|items| {
        items
            .iter()
            .find(|t| t["id"].as_str() == Some(task))
            .is_none_or(|t| matches!(t["status"].as_str(), Some("done" | "cancelled")))
    })
}

/// The board is read and has no such task.
fn left_the_board(asked: &Asked, task: &str) -> bool {
    (asked.board)().is_some_and(|board| board["items"].is_array() && task_of(&board, task).is_err())
}

/// The tasks of the copies that stand, the one prepared longest ago first; the same age, by id.
fn by_age(data: &Copies) -> Vec<String> {
    let mut rows: Vec<(u64, &String)> = data
        .copies
        .iter()
        .filter(|(_, entry)| entry.removed_at.is_none())
        .map(|(task, entry)| (entry.prepared_at, task))
        .collect();
    rows.sort();
    rows.into_iter().map(|(_, task)| task.clone()).collect()
}
