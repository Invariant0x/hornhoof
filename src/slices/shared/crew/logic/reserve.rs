//! F45: the reserve of a subscription. The owner gives a subscription a `cap` (a percentage
//! of its usage where this project stops) and a `reserveId`. About once a minute the server moves an agent
//! whose subscription is at its cap to the reserve, marks where it came from (`homeSubscriptionId`, which
//! only the server writes) and moves it back once the figures show its own subscription below the cap again.
//! One hop only: an agent whose reserve is at its own cap too stays and waits. The reserve is on the same
//! computer, so each computer's subscriptions are decided by what it alone tells.
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use app_core::{access::Principal, pause};
use serde_json::{Map, Value, json};

const KEY: &str = "shared/crew";
const LOCAL: &str = "local";
const HOME: &str = "homeSubscriptionId";
/// The owner's model and effort, set aside while the reserve's provider has its own, with the member field
/// each goes back to.
const SET_ASIDE: [(&str, &str); 2] = [("model", "homeModel"), ("effort", "homeEffort")];
const BEAT: Duration = Duration::from_secs(60);

/// What the providers slice tells of one profile (`usage`).
#[derive(Clone, Copy, Debug, Default)]
pub(in super::super) struct Usage {
    pub confirmed: bool,
    pub figures: bool,
    pub percent: Option<f64>,
}
pub(in super::super) type Usages = HashMap<String, Usage>;

thread_local! {
    static MOVING: Cell<bool> = const { Cell::new(false) };
}
/// Only the server's own move may set `homeSubscriptionId`, `homeModel` and `homeEffort`: it runs its write
/// inside this guard (the rule runs synchronously on the same thread).
pub(in super::super) fn allow_moves<T>(write: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            MOVING.with(|f| f.set(self.0));
        }
    }
    let _reset = Reset(MOVING.with(|f| f.replace(true)));
    write()
}

/// Whether the write under way is the server's move.
pub(super) fn moving() -> bool {
    MOVING.with(Cell::get)
}

fn rows<'a>(doc: &'a Value, list: &str) -> impl Iterator<Item = &'a Value> {
    doc[list].as_array().into_iter().flatten()
}

fn row<'a>(doc: &'a Value, list: &str, id: &Value) -> Option<&'a Value> {
    rows(doc, list).find(|r| id.is_string() && r["id"] == *id)
}

fn cap(subscription: &Value) -> f64 {
    subscription["cap"].as_u64().unwrap_or(100) as f64
}

/// The rule of the owner's save for `cap`, `reserveId` and the marks of a stay on a reserve.
pub(super) fn check(old: &Value, value: &mut Value) -> Result<(), &'static str> {
    drop_removed_reserves(old, value);
    for sub in rows(value, "subscriptions") {
        if sub
            .get("cap")
            .is_some_and(|v| !v.as_u64().is_some_and(|n| (1..=100).contains(&n)))
        {
            return Err("The subscription threshold is a whole number from 1 to 100");
        }
        let Some(reserve) = sub.get("reserveId") else {
            continue;
        };
        if *reserve == sub["id"]
            || !row(value, "subscriptions", reserve)
                .is_some_and(|r| r["machineId"] == sub["machineId"])
        {
            return Err("The reserve must be another subscription of the same computer");
        }
    }
    if moving() {
        return Ok(());
    }
    keep_homes(old, value)
}

/// A removed subscription takes the references to it with it: the owner's removal is not refused.
fn drop_removed_reserves(old: &Value, value: &mut Value) {
    let left: HashSet<String> = rows(value, "subscriptions")
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect();
    let removed: HashSet<&str> = rows(old, "subscriptions")
        .filter_map(|s| s["id"].as_str())
        .filter(|id| !left.contains(*id))
        .collect();
    for sub in value["subscriptions"].as_array_mut().into_iter().flatten() {
        if sub["reserveId"]
            .as_str()
            .is_some_and(|id| removed.contains(id))
            && let Some(sub) = sub.as_object_mut()
        {
            sub.remove("reserveId");
        }
    }
}

/// A client keeps a mark or takes it off, never sets it. An agent the owner moved by hand, or whose home
/// is gone, has no way back to go: all the marks end together.
fn keep_homes(old: &Value, value: &mut Value) -> Result<(), &'static str> {
    let subscriptions: HashSet<String> = rows(value, "subscriptions")
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect();
    let marks = [HOME, SET_ASIDE[0].1, SET_ASIDE[1].1];
    for member in value["members"].as_array_mut().into_iter().flatten() {
        let before = row(old, "members", &member["id"]);
        if marks.iter().any(|mark| {
            member
                .get(mark)
                .is_some_and(|now| before.and_then(|m| m.get(mark)) != Some(now))
        }) {
            return Err("Only the server sets the return from the reserve subscription");
        }
        let kept = member["kind"] == "agent"
            && before.is_some_and(|m| m["subscriptionId"] == member["subscriptionId"])
            && member[HOME] != member["subscriptionId"]
            && member[HOME]
                .as_str()
                .is_some_and(|id| subscriptions.contains(id));
        if !kept && let Some(member) = member.as_object_mut() {
            for mark in marks {
                member.remove(mark);
            }
        }
    }
    Ok(())
}

/// The computers that have subscriptions, this one first: a silent machine must not hold back the moves here.
fn computers(crew: &Value) -> Vec<&str> {
    let found: BTreeSet<&str> = rows(crew, "subscriptions")
        .filter_map(|s| s["machineId"].as_str())
        .collect();
    let mut computers: Vec<&str> = found.into_iter().collect();
    computers.sort_by_key(|machine| *machine != LOCAL);
    computers
}

/// The agents the server may move among `machine`'s subscriptions: on it and not excluded.
fn movable(member: &Value, machine: &str) -> bool {
    member["kind"] == "agent"
        && member["excluded"].is_null()
        && (member["machineId"].is_null() || member["machineId"] == machine)
}

/// The profiles whose usage decides a move now: of each subscription with a threshold or a reserve that
/// agents use, of each one agents wait to return to, and of their reserves.
pub(in super::super) fn wanted(crew: &Value, machine: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for sub in
        rows(crew, "subscriptions").filter(|s| s["machineId"] == machine && s["enabled"] == true)
    {
        let mut agents = rows(crew, "members").filter(|m| movable(m, machine));
        let set = cap(sub) < 100.0 || sub["reserveId"].is_string();
        if !agents.any(|m| m[HOME] == sub["id"] || (set && m["subscriptionId"] == sub["id"])) {
            continue;
        }
        let reserve = row(crew, "subscriptions", &sub["reserveId"]);
        for sub in std::iter::once(sub).chain(reserve) {
            if let Some(profile) = sub["profileId"].as_str() {
                ids.insert(profile.to_owned());
            }
        }
    }
    ids
}

/// A subscription of `machine` that is switched on, with what is known of its profile.
fn usable<'a>(
    crew: &'a Value,
    machine: &str,
    id: &Value,
    usage: &Usages,
) -> Option<(&'a Value, Usage)> {
    let sub = row(crew, "subscriptions", id)
        .filter(|s| s["machineId"] == machine && s["enabled"] == true)?;
    let known = *usage.get(sub["profileId"].as_str()?)?;
    known.confirmed.then_some((sub, known))
}

/// Where an agent goes now: `(subscription, home to remember)`. Unknown usage moves nobody back or away.
fn destination(
    crew: &Value,
    machine: &str,
    member: &Value,
    usage: &Usages,
) -> Option<(Value, Option<Value>)> {
    if let Some(home) = member.get(HOME) {
        let (sub, known) = usable(crew, machine, home, usage)?;
        let free = known.percent.is_some_and(|p| p < cap(sub));
        return free.then(|| (home.clone(), None));
    }
    let id = &member["subscriptionId"];
    let (sub, known) = usable(crew, machine, id, usage)?;
    if !known.percent.is_some_and(|p| p >= cap(sub)) {
        return None;
    }
    let (reserve, spare) = usable(crew, machine, &sub["reserveId"], usage)?;
    // An API or a local model tells no usage, so nothing says it is spent.
    let free = !spare.figures || spare.percent.is_some_and(|p| p < cap(reserve));
    free.then(|| (reserve["id"].clone(), Some(id.clone())))
}

/// Model and effort are the provider's own: cleared as the screen's own move clears them (`bindMember`).
fn keeps_settings(crew: &Value, from: &Value, to: &Value) -> bool {
    let provider = |id: &Value| row(crew, "subscriptions", id).map(|s| &s["provider"]);
    let chosen_from_its_catalog = provider(to)
        .and_then(Value::as_str)
        .is_some_and(|p| matches!(p, "Codex" | "ChatGPT" | "Antigravity"));
    provider(from) == provider(to) && !chosen_from_its_catalog
}

/// Puts `member` on `to`. On the way out (`home`) a model and effort that `to` cannot take are set aside;
/// on the way back they are restored and the marks end.
fn transfer(crew: &Value, member: &mut Map<String, Value>, to: Value, home: Option<Value>) {
    let from = member.get("subscriptionId").cloned().unwrap_or_default();
    let keeps = keeps_settings(crew, &from, &to);
    let leaving = home.is_some();
    for (field, mark) in SET_ASIDE {
        let own = if keeps { None } else { member.remove(field) };
        let aside = if leaving { own } else { member.remove(mark) };
        if let Some(value) = aside {
            member.insert(if leaving { mark } else { field }.into(), value);
        }
    }
    member.insert("subscriptionId".into(), to);
    match home {
        Some(home) => member.insert(HOME.into(), home),
        None => member.remove(HOME),
    };
}

/// Puts `member` on `to` as the owner's choice does: nothing set aside comes back, and there is no home to
/// return to.
pub(in super::super) fn chosen(crew: &Value, member: &mut Map<String, Value>, to: Value) {
    for (_, mark) in SET_ASIDE {
        member.remove(mark);
    }
    transfer(crew, member, to, None);
}

/// The record with every due move on `machine` made, or `None` when nobody moves.
pub(in super::super) fn moved(crew: &Value, machine: &str, usage: &Usages) -> Option<Value> {
    let mut next = crew.clone();
    let mut any = false;
    for member in next["members"].as_array_mut().into_iter().flatten() {
        if !movable(member, machine) {
            continue;
        }
        let Some((to, home)) = destination(crew, machine, member, usage) else {
            continue;
        };
        if let Some(member) = member.as_object_mut() {
            transfer(crew, member, to, home);
            any = true;
        }
    }
    any.then_some(next)
}

/// Asks about `profiles` of `machine`: the providers slice for this computer, the machines slice for
/// another. A profile neither answers for is unknown.
fn ask_usage(who: &Principal, crew: &Value, machine: &str, profiles: &BTreeSet<String>) -> Usages {
    let resources = super::super::resources();
    let answer = if machine == LOCAL {
        let input = json!({ "profiles": profiles });
        app_platform::operations::call("shared/providers", who, "usage", input, resources)
    } else {
        let asked: Vec<Value> = rows(crew, "subscriptions")
            .filter(|s| s["machineId"] == machine)
            .filter(|s| {
                s["profileId"]
                    .as_str()
                    .is_some_and(|id| profiles.contains(id))
            })
            .map(|s| json!({ "profileId": s["profileId"], "provider": s["provider"] }))
            .collect();
        let input = json!({ "machine": machine, "subscriptions": asked });
        app_platform::operations::call("shared/machines", who, "usage", input, resources)
    };
    answer.map_or_else(|_| Usages::new(), |answer| parse(&answer))
}

pub(in super::super) fn parse(answer: &Value) -> Usages {
    answer["usage"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(id, known)| {
            let known = Usage {
                confirmed: known["confirmed"] == true,
                figures: known["figures"] == true,
                percent: known["percent"].as_f64(),
            };
            (id.clone(), known)
        })
        .collect()
}

/// One beat: `commit` writes what `moved` makes of the record as it is at the write, so a change the owner
/// made meanwhile is what the move is decided on.
pub(in super::super) fn step(
    crew: &Value,
    mut ask: impl FnMut(&str, &BTreeSet<String>) -> Usages,
    mut commit: impl FnMut(&dyn Fn(&Value) -> Option<Value>),
) {
    for machine in computers(crew) {
        let profiles = wanted(crew, machine);
        if profiles.is_empty() {
            continue;
        }
        let usage = ask(machine, &profiles);
        if moved(crew, machine, &usage).is_some() {
            allow_moves(|| commit(&|current| moved(current, machine, &usage)));
        }
    }
}

/// The server acts for the installation itself; no person of the crew has an empty id.
fn server() -> Principal {
    Principal {
        id: String::new(),
        name: String::new(),
        email: String::new(),
        owner: true,
    }
}

fn beat() {
    if pause::is_paused() {
        return;
    }
    let Some(crew) = app_platform::documents::read_records(&[KEY])
        .and_then(|records| records.values.get(KEY).cloned())
    else {
        return;
    };
    let who = server();
    step(
        &crew,
        |machine, profiles| ask_usage(&who, &crew, machine, profiles),
        |edit| {
            // A write that fails is tried again on the next beat.
            if let Err((status, message)) = app_platform::documents::commit_as(KEY, &who, edit) {
                eprintln!("reserve move not written ({}): {message}", status.as_u16());
            }
        },
    );
}

/// Starts the beat with the server.
pub(in super::super) fn start() {
    tokio::spawn(async {
        let mut ticker = tokio::time::interval(BEAT);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let _ = tokio::task::spawn_blocking(beat).await;
        }
    });
}

#[cfg(test)]
#[path = "../tests/reserve_tests.rs"]
mod tests;
