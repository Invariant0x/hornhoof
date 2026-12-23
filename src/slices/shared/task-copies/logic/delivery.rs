//! F07 step 7: the receipt of the project's checks (`task-copies/check-runs/<task>.json`, written by the command
//! `check-project finish` in its own process) is delivered to assignments by the server only, on
//! `POST /{task}/deliver` and first inside send. What other slices say (the department's rules, the review)
//! is read before the step, with no lock; under the lock the snapshot of the record is only compared with it
//! and with the file; assignments is told after the step, outside the lock; the record of what was delivered
//! is written in a step of its own. A GET shows the state of the file (`view`) and writes nothing.
use super::*;

/// What a delivery did.
pub(super) enum Outcome {
    /// There is no receipt to deliver (no run was finished): for send this is no reason to stop yet.
    Nothing,
    Done {
        revision: u64,
        /// `delivered` this time, `unchanged` when the record already held it.
        outcome: &'static str,
        checks: Delivered,
    },
}

/// What the file holds, seen from the record.
enum Peek {
    Nothing,
    Done(Delivered),
    Waiting(check_run::RunFile),
}

fn refusal(code: &'static str, message: &str) -> ApiErr {
    copies::refuse(code, message).into()
}

fn stale() -> ApiErr {
    refusal(
        "receipt_stale",
        "The receipt is not for the merge the record holds now: start the checks again",
    )
}

fn unreadable() -> ApiErr {
    refusal("storage", "The file of the checks cannot be read")
}

fn matches(delivered: &Delivered, file: &check_run::RunFile) -> bool {
    delivered.run == file.run
        && delivered.seq == file.seq
        && Some(delivered.result.as_str()) == file.result.as_deref()
}

fn peek(entry: &Entry, file: Option<check_run::RunFile>) -> Result<Peek, ApiErr> {
    if entry.integrated.is_none() || entry.merged.is_none() {
        return Ok(Peek::Nothing);
    }
    let Some(file) = file.filter(|f| f.result.is_some()) else {
        return Ok(Peek::Nothing);
    };
    if !check_run::snapshot_holds(entry, &file) {
        return Err(stale());
    }
    match &entry.checks {
        Some(done) if matches(done, &file) => Ok(Peek::Done(done.clone())),
        _ => Ok(Peek::Waiting(file)),
    }
}

/// What the receipt is as the record keeps it.
fn receipt_of(file: &check_run::RunFile) -> Delivered {
    Delivered {
        run: file.run.clone(),
        seq: file.seq,
        commit: file.commit.clone(),
        round: file.round,
        result: file.result.clone().unwrap_or_default(),
        at: file.finished_at.unwrap_or(file.issued_at),
    }
}

/// What assignments is told of a receipt (`integration`, its `checks`): the task and the receipt, nothing of
/// the mark or of the send.
fn checks_of(task: &str, receipt: &Delivered) -> Value {
    json!({
        "taskId": task,
        "checks": {
            "run": receipt.run,
            "seq": receipt.seq,
            "commit": receipt.commit,
            "result": receipt.result,
            "at": receipt.at,
        },
    })
}

/// The state of a task's checks as a GET shows it, from the record and the file alone.
pub(super) fn view(entry: &Entry, file: Option<&check_run::RunFile>, now: u64) -> String {
    let Some(file) = file.filter(|_| entry.integrated.is_some() && entry.merged.is_some()) else {
        return "none".into();
    };
    if !check_run::snapshot_holds(entry, file) {
        return "refused:receipt_stale".into();
    }
    match &file.result {
        None if now < file.expires_at => "running".into(),
        None => "expired".into(),
        Some(result) => match &entry.checks {
            Some(done) if matches(done, file) => format!("delivered:{result}"),
            _ => "waits".into(),
        },
    }
}

/// Whether the delivered receipt of the record confirms the checks of its merge (see `delivered`).
pub(super) fn confirms(entry: &Entry) -> bool {
    match (&entry.checks, &entry.integrated) {
        (Some(done), Some(merge)) => {
            done.result == "passed" && done.commit == merge.commit && done.round == entry.round
        }
        _ => false,
    }
}

/// Delivers the receipt of the task's last finished run, when one waits. Nothing of other slices is read or
/// told under a lock; a refusal is the delivery's own code and nothing is recorded.
pub(super) async fn run(
    deps: &Deps,
    who: &Principal,
    task: &str,
    crew: &Option<CrewSnapshot>,
) -> Result<Outcome, ApiErr> {
    let own = task.to_owned();
    let crew = crew.clone();
    let (revision, looked) = step(deps.clone(), move |deps, _, data| {
        let entry = live(data, &own)?.clone();
        // F07 (the machines): a merge of agents that are not on this machine is not delivered either; what is
        // not integrated yet is for the gates below, as before.
        if entry.integrated.is_some() {
            machine::verdict(crew.as_ref(), entry.executors.as_deref())
                .map_err(machine::refusal)?;
        }
        let store = (deps.store)().map_err(storage_err)?;
        let file = check_run::read_file(&store, &own).map_err(|()| unreadable())?;
        Ok((peek(&entry, file)?, false))
    })
    .await?;
    match looked {
        Peek::Nothing => return Ok(Outcome::Nothing),
        Peek::Done(checks) => {
            return Ok(Outcome::Done {
                revision,
                outcome: "unchanged",
                checks,
            });
        }
        Peek::Waiting(_) => {}
    }
    // Before the step, with no lock: what the department and the review say now.
    let rule = {
        let (deps, who, task) = (deps.clone(), who.clone(), task.to_owned());
        tokio::task::spawn_blocking(move || rules_for(&deps, &who, &task))
            .await
            .map_err(|_| interrupted())??
    };
    let review = {
        let (deps, who, task) = (deps.clone(), who.clone(), task.to_owned());
        tokio::task::spawn_blocking(move || packet_of_head(&deps, &who, &task))
            .await
            .map_err(|_| interrupted())??
    };
    let (own, by) = (task.to_owned(), who.clone());
    let (_, (receipt, input)) = step(deps.clone(), move |deps, _, data| {
        let entry = live(data, &own)?;
        same_target(deps, &by, entry)?;
        let store = (deps.store)().map_err(storage_err)?;
        let file = check_run::read_file(&store, &own).map_err(|()| unreadable())?;
        let file = match peek(entry, file)? {
            Peek::Waiting(file) => file,
            Peek::Nothing => {
                return Err(refusal("no_receipt", "No finished run waits for delivery"));
            }
            Peek::Done(checks) => return Ok(((checks.clone(), checks_of(&own, &checks)), false)),
        };
        // The department gives the same rules the snapshot holds (a repository or department taken away gives none).
        if rule.is_none() || rule != entry.rule {
            return Err(refusal(
                "rules_changed",
                "The department's rules of the checks are not those the merge was made under",
            ));
        }
        // The review is still the valid one of the head that was merged.
        let merged = entry
            .merged
            .as_ref()
            .map(|m| m.head.clone())
            .unwrap_or_default();
        let Some((answer, packet)) = review_now(deps, &by, &own, &merged, review) else {
            return Err(refusal(
                "review_stale",
                "The task's head is not the one that was reviewed; try again",
            ));
        };
        gates::integrate(&answer, &merged, &packet)?;
        let receipt = receipt_of(&file);
        let input = checks_of(&own, &receipt);
        Ok(((receipt, input), false))
    })
    .await?;
    tell(deps, who, input).await?;
    let (own, receipt_now) = (task.to_owned(), receipt.clone());
    let (revision, ()) = step(deps.clone(), move |deps, _, data| {
        let entry = live(data, &own)?;
        let store = (deps.store)().map_err(storage_err)?;
        let file = check_run::read_file(&store, &own).map_err(|()| unreadable())?;
        // What was told is still what the record and the file say; a new run or a new merge since is not it.
        let same = file.is_some_and(|f| {
            f.run == receipt_now.run
                && f.seq == receipt_now.seq
                && check_run::snapshot_holds(entry, &f)
        });
        if !same {
            return Err(stale());
        }
        let changed = entry.checks.as_ref() != Some(&receipt_now);
        entry.checks = Some(receipt_now);
        Ok(((), changed))
    })
    .await?;
    Ok(Outcome::Done {
        revision,
        outcome: "delivered",
        checks: receipt,
    })
}
