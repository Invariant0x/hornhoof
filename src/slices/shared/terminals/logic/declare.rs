//! What an agent is to the core. It is worked out from the crew record and from what its computer has, compared with
//! what the core has and sent when it differs. The ship keeps no record of it.
use app_core::clock::now_ms;
use app_platform::{
    aicore::{Refused, held_by},
    work::{MachineOfMember, machine_of_member, standing_instructions},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::PoisonError;

use super::ways::Ways;

const PRODUCT: &str = "Hornhoof";

/// What of a declaration starts the client, and so waits until the agent is not at work.
const LAUNCH: [&str; 6] = ["program", "subscription_ref", "model", "effort", "system", "env"];
/// The rest of what the ship tells of an agent.
const LIVE: [&str; 3] = ["product", "timezone", "language"];

/// Why something is not done, as the callers get it: `{code, why, until?}`.
pub(super) fn refusal(code: &str, why: &str) -> Value {
    json!({ "code": code, "why": why })
}

pub(super) fn core_refusal(refused: Refused) -> Value {
    refusal(&refused.code, &refused.why)
}

/// An agent of the crew, the computer it sits at (`None`: this one) and what that computer is told of it.
#[derive(Serialize, Deserialize)]
pub(super) struct Seat {
    #[serde(rename = "agent_id")]
    pub agent: String,
    #[serde(default, skip_serializing)]
    pub computer: Option<String>,
    pub about: Value,
    name: String,
    role: String,
    language: Option<String>,
    /// The time zone of the crew record of the ship.
    zone: Option<String>,
}

pub(super) fn seat(ways: &Ways, agent: &str) -> Result<Seat, Value> {
    let (crew, officer) =
        (ways.crew)().ok_or_else(|| refusal("crew", "the crew record cannot be read"))?;
    let mut members = crew.members.iter();
    let member = members
        .find(|m| m["kind"] == "agent" && m["id"] == agent)
        .ok_or_else(|| refusal("excluded", "not an agent of the crew"))?;
    let none = || {
        refusal(
            "no_subscription",
            "the agent has no subscription to work on",
        )
    };
    let computer = match machine_of_member(&crew, agent) {
        MachineOfMember::Local => None,
        MachineOfMember::Machine(id) => Some(id),
        MachineOfMember::Unbound => return Err(none()),
    };
    let mut subscriptions = crew.subscriptions.iter();
    let subscription = subscriptions
        .find(|s| s["id"] == member["subscriptionId"])
        .ok_or_else(none)?;
    let text = standing_instructions(member).map_err(|_| {
        refusal(
            "instructions",
            "the agent's instructions cannot be put together",
        )
    })?;
    let word = |key: &str| member[key].as_str().unwrap_or_default().trim().to_owned();
    Ok(Seat {
        agent: agent.to_owned(),
        computer,
        about: json!({
            "profile": subscription["profileId"],
            "cap": subscription["cap"],
            "model": member["model"],
            "effort": member["effort"],
            "leads": officer.as_deref() == Some(agent),
            "text": text,
        }),
        name: word("name"),
        role: word("role"),
        language: crew.locale.clone(),
        zone: (ways.time_zone)(),
    })
}

/// Operation `declare`: the core knows the agent as the crew record says, its tools included, and watches it.
pub(crate) fn declare(ways: &Ways, agent: &str) -> Result<(), Value> {
    let mut all = ways.declaring.lock().unwrap_or_else(PoisonError::into_inner);
    let own = all.entry(agent.to_owned()).or_default().clone();
    drop(all);
    let _alone = own.lock().unwrap_or_else(PoisonError::into_inner);
    let mut seat = seat(ways, agent)?;
    // A limit that the client has just met may be newer than the last figures.
    if let Some(now) = (ways.standing)(agent)
        && now.reason.as_deref() == Some("rate_limit")
    {
        seat.about["refusedAt"] = json!(now.since / 1000);
    }
    match &seat.computer {
        None => drop(set_up(ways, &seat)?),
        // The subscription and the program are there: that computer does the same with its own.
        Some(_) => {
            let asked = serde_json::to_value(&seat).unwrap_or_default();
            let said = (ways.core)("agent.declare", asked).map_err(core_refusal)?;
            if said["refused"].is_object() {
                return Err(said["refused"].clone());
            }
        }
    }
    publish(ways, &seat)?;
    (ways.follow)(&seat.agent);
    Ok(())
}

/// The game mode changes what every agent is told, and another subscription, model or effort lets one that was cut
/// off go on. Such an agent is declared anew at once and not at its next letter, which may never come. One at work
/// gets the change with its next letter, or as soon as something holds it.
pub(crate) fn redeclare(ways: &Ways, was: &Value, is: &Value) {
    let all = (was["gameMode"] != false) != (is["gameMode"] != false);
    let Some((crew, _)) = (ways.crew)() else {
        return;
    };
    for member in crew.members.iter().filter(|m| m["kind"] == "agent") {
        let mut before = was["members"].as_array().into_iter().flatten();
        let before = before.find(|old| old["id"] == member["id"]);
        let differs = |old: &Value| {
            let keys = ["subscriptionId", "model", "effort"];
            keys.iter().any(|key| old[key] != member[key])
        };
        if all || before.is_some_and(differs) {
            let _ = declare(ways, member["id"].as_str().unwrap_or_default());
        }
    }
}

/// An agent that something holds takes at once what was changed while it was at work.
pub(crate) fn stopped(ways: &Ways, agent: &str) {
    if (ways.standing)(agent).is_some_and(|now| now.state == "blocked") {
        let _ = declare(ways, agent);
    }
}

/// What a ship asks of the terminals of the computer an agent sits at: `{program}` it works on there, or
/// `{refused}`.
pub(crate) fn here(ways: &Ways, asked: &Value) -> Value {
    let seat = serde_json::from_value(asked.clone())
        .map_err(|_| refusal("outdated", "the ship and this computer run different versions"));
    match seat.and_then(|seat| set_up(ways, &seat)) {
        Ok(program) => json!({ "program": program }),
        Err(refused) => json!({ "refused": refused }),
    }
}

/// The agent at the core of the computer it sits at: what it works on there, sent when it differs.
fn set_up(ways: &Ways, seat: &Seat) -> Result<Value, Value> {
    let agent = seat.agent.as_str();
    let place = place(ways, seat)?;
    let have = match (ways.core)("agent.get", json!({ "agent_id": agent })) {
        Ok(have) => Some(have),
        Err(refused) if refused.code == "not_found" => None,
        Err(refused) => return Err(core_refusal(refused)),
    };
    let mut want = wanted(seat, &place, have.as_ref());
    // Of the computer the agent sits at: its files and its doors.
    let env = (ways.env)(agent);
    if env.as_object().is_some_and(|env| !env.is_empty()) {
        want["env"] = env;
    }
    ensure(ways, agent, have.as_ref(), want)?;
    Ok(place["program"].clone())
}

/// `place` of shared/providers: the client, the sign-in, the model and the effort.
fn place(ways: &Ways, seat: &Seat) -> Result<Value, Value> {
    let mut asked = seat.about.clone();
    asked["agent"] = json!(seat.agent);
    if let Some(asked) = asked.as_object_mut() {
        asked.remove("text");
    }
    let failed = |_| refusal("subscription", "the subscription could not be asked");
    let place = (ways.place)(&seat.agent, asked).map_err(failed)?;
    if place["refused"].is_object() {
        return Err(place["refused"].clone());
    }
    Ok(place)
}

/// The full declaration, without its revision. The time zone is the one the core has already: a captain who travels
/// must not cost the agents their talks.
fn wanted(seat: &Seat, place: &Value, have: Option<&Value>) -> Value {
    let zone = have.and_then(|have| have["timezone"].as_str().map(str::to_owned));
    let zone = zone.or_else(|| seat.zone.clone());
    let role = if seat.role.is_empty() { "crew member" } else { &seat.role };
    let name = if seat.name.is_empty() { "An agent" } else { &seat.name };
    let language = seat.language.as_deref().filter(|code| !code.is_empty());
    let mut want = json!({
        "agent_id": seat.agent,
        "product": PRODUCT,
        "timezone": zone.unwrap_or_else(|| "UTC".to_owned()),
        "language": language.unwrap_or("auto"),
        "program": place["program"],
        "subscription_ref": place["subscription"],
        "model": place["model"].as_str().filter(|m| *m != "auto").unwrap_or("default"),
        "profile": {
            "character": role,
            "biography": format!("{name} is the {role} on the crew of a Hornhoof ship."),
        },
        "system": { "extend": seat.about["text"] },
    });
    if let Some(effort) = place["effort"].as_str().filter(|e| *e != "auto") {
        want["effort"] = json!(effort);
    }
    want
}

/// Sends the declaration when it differs. What starts the client waits while the agent is at work.
fn ensure(ways: &Ways, agent: &str, have: Option<&Value>, mut want: Value) -> Result<(), Value> {
    let mut revision = 1;
    if let Some(have) = have {
        let differs = |key: &&str| have[*key] != want[*key];
        let relaunch = LAUNCH.iter().any(differs);
        let profile = ["character", "biography"];
        let same_profile = profile
            .iter()
            .all(|key| have["profile"][key] == want["profile"][key]);
        if !relaunch && !LIVE.iter().any(differs) && same_profile {
            return Ok(());
        }
        if relaunch && !rest(ways, agent)? {
            return Ok(());
        }
        revision = have["revision"].as_u64().map_or(1, |last| last + 1);
    }
    want["revision"] = json!(revision);
    match (ways.core)("agent.ensure", want) {
        Ok(_) => Ok(()),
        // It went to work meanwhile: the change comes at the next call.
        Err(refused) if refused.code == "busy" => Ok(()),
        Err(refused) => Err(core_refusal(refused)),
    }
}

/// Whether a client may be started anew: one that is ready is put to sleep for it, one that the core holds the core
/// ends itself. `false`: the agent is at work.
fn rest(ways: &Ways, agent: &str) -> Result<bool, Value> {
    let frame = inspect(ways, agent)?;
    if frame["session_id"].is_null() {
        return Ok(true);
    }
    match frame["state"].as_str() {
        Some("ready") => {
            let named = json!({ "agent_id": agent });
            (ways.core)("terminal.sleep", named).map_err(core_refusal)?;
            Ok(true)
        }
        // One that asks the person something is in the middle of a turn.
        Some("blocked") => Ok(held_by(frame["reason"].as_str()) != "question"),
        _ => Ok(false),
    }
}

pub(super) fn inspect(ways: &Ways, agent: &str) -> Result<Value, Value> {
    (ways.core)("terminal.inspect", json!({ "agent_id": agent })).map_err(core_refusal)
}

/// The agent's tools at the core it sits at, sent when they differ from what that core was sent last.
fn publish(ways: &Ways, seat: &Seat) -> Result<(), Value> {
    let agent = seat.agent.as_str();
    let functions: Vec<Value> = (ways.tools)(agent)
        .into_iter()
        .map(|tool| {
            json!({ "name": tool["name"], "description": tool["description"],
                "input": tool["inputSchema"], "output": {}, "secret": tool["secret"] == true })
        })
        .collect();
    // Not held while the core is asked: one slow answer would stop the letters of every agent.
    let published = || ways.published.lock().unwrap_or_else(PoisonError::into_inner);
    let last = published().get(agent).cloned();
    if last.as_ref().is_some_and(|(at, _)| *at != seat.computer) {
        // An open page looks at the terminal of the computer it left.
        ways.lookers.forget(agent);
    }
    let now = (seat.computer.clone(), functions);
    if last.as_ref() == Some(&now) {
        return Ok(());
    }
    let functions = &now.1;
    let body = json!({ "agent_id": agent, "revision": now_ms(), "functions": functions });
    let said = (ways.core)("catalog.replace", body).map_err(core_refusal)?;
    for tool in said["rejected"].as_array().into_iter().flatten() {
        let name = tool["name"].as_str().unwrap_or_default();
        eprintln!("terminals: the core does not take the tool {name}");
    }
    published().insert(agent.to_owned(), now);
    Ok(())
}

#[cfg(test)]
#[path = "../tests/declare_tests.rs"]
mod tests;
