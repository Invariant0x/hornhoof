//! F07 (the machines): the owner's decision is that an agent runs code and tests only on the machine assigned to
//! it. The project's checks run the code of the task's executors, so they may start (and be delivered and sent)
//! only when every agent among the executors is bound to the machine of this installation. The rule of "where an
//! agent runs" is the platform's (`app_platform::work::machine_of_member`, `run_allowed`), not copied here; this file
//! only reads the executors of the record against a crew document taken just now by the caller (never under a lock).
use super::*;
use app_platform::work::{
    Liveness, MachineOfMember, Refusal as Unfit, machine_of_member, run_allowed,
};

/// May the checks of a task whose executors are `executors` run on this installation, by `crew` as taken just now?
/// `Err` is the word that says why: `no_crew` (the crew document cannot be had), `executors_unknown` (the record
/// holds no snapshot of them), `no_agent` (none of them is an agent: a person does not run code), and for an
/// agent `foreign`, `unbound`, `offline` or `revoked`, as the platform says. Closed by default: whatever cannot be
/// known is a refusal.
pub(super) fn verdict(
    crew: Option<&CrewSnapshot>,
    executors: Option<&[String]>,
) -> Result<(), &'static str> {
    verdict_with(crew, executors, |_| Liveness::Revoked)
}

/// [`verdict`] with the answer for a paired machine's liveness given (a test's); for this installation it is not asked.
pub(super) fn verdict_with(
    crew: Option<&CrewSnapshot>,
    executors: Option<&[String]>,
    live: impl Fn(&str) -> Liveness,
) -> Result<(), &'static str> {
    let Some(crew) = crew else {
        return Err("no_crew");
    };
    let Some(executors) = executors else {
        return Err("executors_unknown");
    };
    // The checks and the server run on this installation, and so does every agent whose code they run.
    let here = MachineOfMember::Local;
    let mut agents = 0;
    for id in executors {
        // A person of the crew runs no code: no machine, and no reason to refuse.
        if machine_of_member(crew, id) == MachineOfMember::NotAnAgent {
            continue;
        }
        agents += 1;
        run_allowed(crew, id, &here, &live).map_err(|unfit| match unfit {
            Unfit::Unbound => "unbound",
            Unfit::NotAnAgent => "no_agent",
            Unfit::Foreign => "foreign",
            Unfit::Offline => "offline",
            Unfit::Revoked => "revoked",
        })?;
    }
    if agents == 0 {
        return Err("no_agent");
    }
    Ok(())
}

/// The members whose work a valid review names (`executorIds` of its answer); `None` when it names none in a
/// way that can be read (no list, or a name that is no text), which the record keeps as no snapshot.
pub(super) fn executors_of(answer: &Value) -> Option<Vec<String>> {
    if answer.get("outcome").and_then(Value::as_str) != Some("valid") {
        return None;
    }
    answer
        .get("executorIds")?
        .as_array()?
        .iter()
        .map(|id| id.as_str().map(str::to_owned))
        .collect()
}

/// The crew document of this installation as it is now: `None` when it cannot be had, which refuses.
pub(super) fn production_crew() -> Option<CrewSnapshot> {
    app_platform::documents::crew_snapshot(&Store::configured())
        .ok()
        .flatten()
}

/// The refusal of a step for a verdict that is an `Err`.
pub(super) fn refusal(reason: &'static str) -> Refusal {
    Refusal {
        code: "other_machine",
        message: "The project's checks of this task do not run on this machine".into(),
        files: Vec::new(),
        reason: Some(reason.to_owned()),
    }
}
