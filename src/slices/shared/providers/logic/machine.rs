//! F45 step 10 (K4, F69 section 4): the owner's decision is that an agent works on the machine its subscription is
//! bound to, with no place to fall back to. For an agent with another machine named for them a local turn is
//! refused here, an opened terminal starts no CLI and takes no keys; the move to that machine is the machines'
//! (F69). The rule of "where an agent runs" is the platform's
//! (`run_allowed`), not copied: this file puts the crew document of this installation to it, and for an agent it
//! binds to none looks whether a machine is named all the same.
use app_platform::{
    documents::CrewSnapshot,
    work::{Liveness, MachineOfMember, Refusal, run_allowed},
};
use serde_json::Value;

/// The answer of a refused turn (409 `other_machine`, the reason F07 gives for its checks).
pub(super) const WORKS_ELSEWHERE: &str =
    "Этот сотрудник работает на другой машине: здесь его ход не выполняется";

/// Is a turn or a terminal of `agent` to be refused here, by `crew` (the record `shared/crew`)? Yes for an agent
/// bound to another machine, and for one the crew binds to none (no name or role, a subscription that is off, two
/// machines, a `machineId` that cannot be read) when a machine is named for it. With none named, and for an agent
/// the crew does not know, it goes on here.
pub(super) fn bound_elsewhere(crew: &Value, agent: &str) -> bool {
    let list = |key: &str| crew[key].as_array().cloned().unwrap_or_default();
    let snapshot = CrewSnapshot {
        members: list("members"),
        subscriptions: list("subscriptions"),
        locale: None,
    };
    // This installation is always online and a paired machine's liveness is not the question here.
    match run_allowed(&snapshot, agent, &MachineOfMember::Local, |_| {
        Liveness::Offline
    }) {
        Err(Refusal::Foreign) => true,
        Err(Refusal::Unbound) => names_a_machine(&snapshot, agent),
        _ => false,
    }
}

/// Is a machine other than this one named by the agent's row or by its subscription, on or off? Anything in
/// `machineId` but null, an empty string and `local` names one: what cannot be read is not taken for this machine.
/// Ids are compared as the platform compares them, trimmed.
fn names_a_machine(crew: &CrewSnapshot, agent: &str) -> bool {
    let id = |value: &Value| value.as_str().map(str::trim).map(str::to_owned);
    let named = |row: &Value| match &row["machineId"] {
        Value::Null => false,
        Value::String(machine) => !matches!(machine.trim(), "" | "local"),
        _ => true,
    };
    let Some(member) = crew
        .members
        .iter()
        .find(|m| m["kind"] == "agent" && id(&m["id"]).as_deref() == Some(agent))
    else {
        return false;
    };
    let subscription = id(&member["subscriptionId"]);
    named(member)
        || crew
            .subscriptions
            .iter()
            .any(|s| subscription.is_some() && id(&s["id"]) == subscription && named(s))
}
