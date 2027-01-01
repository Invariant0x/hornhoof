//! What this slice asks of the core. The answers come through one function, which the tests give themselves.
use app_platform::aicore::{Refused, held_by};
use serde_json::{Value, json};
use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc};

type Answer = Pin<Box<dyn Future<Output = Result<Value, Refused>> + Send>>;
pub(super) type Core = Arc<dyn Fn(&'static str, Value) -> Answer + Send + Sync>;

pub(super) fn live() -> Core {
    Arc::new(|op, body| Box::pin(app_platform::aicore::ask(op, body)))
}

/// The core's row of each profile it has, by its id.
pub(super) type Known = HashMap<String, Value>;

pub(super) fn signed_in(known: &Known, id: &str) -> bool {
    known.get(id).is_some_and(|p| p["status"] == "connected")
}

pub(super) async fn profiles(core: &Core) -> Result<Known, Refused> {
    let answer = core("profiles.list", json!({})).await?;
    let all = answer["profiles"].as_array().into_iter().flatten();
    let one = |p: &Value| {
        let id = p["subscription_ref"].as_str()?.to_owned();
        Some((id, p.clone()))
    };
    Ok(all.filter_map(one).collect())
}

/// The agents of the core that work on `profile`, each as an operation names it.
async fn working_on(core: &Core, profile: &str) -> Result<Vec<Value>, Refused> {
    let answer = core("agent.list", json!({})).await?;
    let agents = answer["agents"].as_array().into_iter().flatten();
    let mut on = Vec::new();
    for agent in agents.filter_map(Value::as_str) {
        let named = json!({ "agent_id": agent });
        if core("agent.get", named.clone()).await?["subscription_ref"] == profile {
            on.push(named);
        }
    }
    Ok(on)
}

/// Whether one of them is in the middle of a turn.
pub(super) async fn at_work(core: &Core, profile: &str) -> Result<bool, Refused> {
    for named in working_on(core, profile).await? {
        // One without a terminal is not at work.
        let frame = core("terminal.inspect", named).await.unwrap_or_default();
        // One that asks the person something is in the middle of a turn.
        let asks = frame["state"] == "blocked" && held_by(frame["reason"].as_str()) == "question";
        if frame["state"] == "busy" || asks {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The terminals of the agents that work on `profile` are stopped: the core keeps a profile in use.
pub(super) async fn stop_agents(core: &Core, profile: &str) -> Result<(), Refused> {
    for named in working_on(core, profile).await? {
        core("terminal.stop", named).await?;
    }
    Ok(())
}

/// `profiles.remove` or `subscription.logout`, once no terminal holds the profile. One the core does not know is done.
pub(super) async fn release(core: &Core, op: &'static str, id: &str) -> Result<(), Refused> {
    stop_agents(core, id).await?;
    match core(op, json!({ "subscription_ref": id })).await {
        Err(refused) if refused.code != "not_found" => Err(refused),
        _ => Ok(()),
    }
}

/// Every sign-in the core keeps goes with its profile.
pub(super) async fn forget_all(core: Core) -> Result<(), String> {
    let known = match profiles(&core).await {
        Ok(known) => known,
        // Where there is no core there is no sign-in.
        Err(refused) if refused.code == "absent" => return Ok(()),
        Err(refused) => return Err(refused.code),
    };
    for id in known.keys() {
        let gone = release(&core, "profiles.remove", id).await;
        gone.map_err(|refused| refused.code)?;
    }
    Ok(())
}

/// What `profiles.add` is sent. The ship's agents run with nobody at their side to allow a command or a folder.
pub(super) fn registration(id: &str, program: &str) -> Value {
    json!({ "subscription_ref": id, "program": program, "bypass_permissions": true, "trust_workspace": true })
}

#[cfg(test)]
#[path = "../tests/core_tests.rs"]
mod tests;
