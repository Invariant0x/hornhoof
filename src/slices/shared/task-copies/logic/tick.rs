//! F54: the merge the one responsible has decided on, made with no tab open. The ship never merges because a
//! review is valid: only when `review_state` says for that very head both valid and `decision: merge`. It
//! merges into the base the department gives the repository, as the owner's step does, and sends nothing.
//! A merge that cannot be made is told to assignments, which returns the task to its author.

use super::*;
use std::collections::BTreeSet;
use std::time::Duration;

/// How often the decisions are looked for.
const EVERY: Duration = Duration::from_secs(30);
/// The longest `notes` of a returned task.
const MAX_NOTES: usize = 2000;

/// The heads this process is done with, by task: merged and told. Lost at a restart, when the merge's mark is
/// told once more.
type Done = BTreeSet<(String, String)>;

pub(super) async fn follow(deps: Deps, paused: Arc<dyn Fn() -> bool + Send + Sync>) {
    let mut done = Done::new();
    loop {
        tokio::time::sleep(EVERY).await;
        if !paused() {
            once(&deps, &mut done).await;
        }
    }
}

/// One look over the live copies. What fails is tried again at the next one.
pub(super) async fn once(deps: &Deps, done: &mut Done) {
    let Ok((_, waiting)) = step(deps.clone(), |_, place, data| {
        Ok((waiting(place, data), false))
    })
    .await
    else {
        return;
    };
    for (task, head, merged) in waiting {
        if !done.contains(&(task.clone(), head.clone()))
            && decided(deps, &task, &head).await
            && merge(deps, &task, &head, merged).await
        {
            done.insert((task, head));
        }
    }
}

/// The copies whose head has work of its own: not merged yet, or merged by the record,
/// whose mark may not have arrived.
fn waiting(place: &Place, data: &Copies) -> Vec<(String, String, bool)> {
    data.copies
        .iter()
        // A turn's mark stays while its lane lives, long after the work was handed in: the merge of a
        // reviewed head reads the mirror alone and does not wait for it.
        .filter(|(_, e)| e.removed_at.is_none())
        .filter_map(|(task, entry)| {
            let status = place.status(&entry.target).ok()?;
            let merged = entry.merged.as_ref().is_some_and(|m| m.head == status.head);
            // The merge reached the mirror and the record did not follow: nothing is ahead of the base, and
            // the passed check of this head is what is left of it. Integrate finds the merge and records it.
            let unrecorded = status.ahead == 0
                && entry
                    .check
                    .as_ref()
                    .is_some_and(|c| c.check.passed && c.check.head == status.head);
            let merged = merged || unrecorded;
            (!status.head.is_empty() && (status.ahead > 0 || merged))
                .then(|| (task.clone(), status.head, merged))
        })
        .collect()
}

/// Whether the one responsible has said to merge this very head, of a valid review.
async fn decided(deps: &Deps, task: &str, head: &str) -> bool {
    let (deps, task, head) = (deps.clone(), task.to_owned(), head.to_owned());
    tokio::task::spawn_blocking(move || {
        let store = (deps.store)().ok()?;
        let place = (deps.place)().ok()?;
        let data = load(&store).ok()?;
        let entry = data.copies.get(&task)?;
        let ask = |packet: Value| {
            let input = json!({ "taskId": task, "head": head, "packet": packet });
            (deps.review)(&local_owner(), &input)
        };
        // The decision is asked first: no packet is built for a head nobody said to merge.
        if ask(Value::Null)["decision"] != "merge" {
            return Some(false);
        }
        let answer = ask(json!(packet_of(&place, &entry.target, &head)));
        Some(
            answer["outcome"] == "valid"
                && answer["decision"] == "merge"
                && answer["commit"] == head.as_str(),
        )
    })
    .await
    .ok()
    .flatten()
    .unwrap_or(false)
}

/// Checks and integrates; a check that does not pass returns the task. `true`: done with this head.
async fn merge(deps: &Deps, task: &str, head: &str, merged: bool) -> bool {
    if !merged {
        match check_task(deps.clone(), task.to_owned()).await {
            Ok((_, checked)) if checked.check.passed => {}
            Ok((_, checked)) => {
                give_back(deps, task, &checked.check).await;
                return false;
            }
            Err(e) => return refused(deps, task, head, e).await,
        }
    }
    match integrate_task(deps.clone(), local_owner(), task.to_owned()).await {
        Ok(_) => true,
        Err(e) => refused(deps, task, head, e).await,
    }
}

/// What may pass by itself: not a «no», asked again at the next look.
const AGAIN: [&str; 11] = [
    "fetch_failed",
    "mark_unsent",
    "sent_unrecorded",
    "integrated_unrecorded",
    "storage",
    "storage_error",
    "internal",
    "review_stale",
    "turn_running",
    "busy",
    "branch_moved",
];

/// A merge that was refused returns the task with the reason, once. `true`: done with this head.
async fn refused(deps: &Deps, task: &str, head: &str, e: ApiErr) -> bool {
    if AGAIN.contains(&e.code) {
        return false;
    }
    // The merge stands in the mirror and assignments would not take its mark: nothing to return.
    if e.code == "mark_refused" {
        return true;
    }
    let notes = format!("{}: {}", e.code, e.message);
    tell_returned(deps, task, head, "merge_refused", &notes).await;
    false
}

async fn tell_returned(deps: &Deps, task: &str, head: &str, reason: &str, notes: &str) {
    let input = json!({
        "taskId": task,
        "returned": {
            "head": head,
            "reason": reason,
            "notes": notes.chars().take(MAX_NOTES).collect::<String>(),
        },
    });
    let told = deps.told.clone();
    let _ = tokio::task::spawn_blocking(move || told(&local_owner(), &input)).await;
}

/// Tells assignments why the head could not be merged. After a conflict the copy is first made anew, so that
/// the author finds the base as it is now beside the task's branch; a copy that holds anything else stays.
async fn give_back(deps: &Deps, task: &str, check: &Check) {
    let failed: Vec<_> = check.items.iter().filter(|i| !i.ok).collect();
    let conflict = failed.iter().any(|i| i.name == "merges");
    let mut notes = failed
        .iter()
        .map(|i| format!("{}: {}", i.name, i.detail))
        .collect::<Vec<_>>()
        .join("\n");
    if conflict {
        let (id, now) = (task.to_owned(), (deps.clock)());
        let renewed = step(deps.clone(), move |_, place, data| {
            let entry = live(data, &id)?;
            let base = entry.target.base.clone();
            if turn_running(entry)
                || place
                    .remove_as(&entry.target, Remover::Renew, |_| {})
                    .is_err()
            {
                return Ok(((base, false), false));
            }
            if place.place_copy(&entry.target).is_err() {
                // Gone and not made yet: it is taken again when the author's turn needs it.
                entry.removed_at = Some(now);
                entry.removed_why = Some(Why::Space);
                return Ok(((base, false), true));
            }
            Ok(((base, true), false))
        })
        .await;
        if let Ok((_, (base, renewed))) = renewed {
            let next = if renewed {
                format!("В копии есть ветка {base}: выполните git merge {base} и закоммитьте.")
            } else {
                "Копия пока не обновлена: в ней есть несданное, или она не подготовилась.".into()
            };
            notes = format!("{next}\n{notes}");
        }
    }
    let reason = if conflict { "conflict" } else { "check_failed" };
    tell_returned(deps, task, &check.head, reason, &notes).await;
}
