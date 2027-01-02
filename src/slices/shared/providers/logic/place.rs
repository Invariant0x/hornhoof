//! Operation `place`: which program, subscription, model and effort an agent works on. The core starts the client.
use super::{assignment, core, figures, looks::Looks, profiles, threshold};
use serde_json::{Value, json};
use std::sync::Arc;

fn refusal(code: &str, why: &str) -> Value {
    json!({ "refused": { "code": code, "why": why } })
}

fn signed_out() -> Value {
    refusal("sign_in", "the subscription is not signed in")
}

/// The levels of effort each program of the core takes (`agent.ensure` in the core's contract).
fn takes(program: &str) -> &'static [&'static str] {
    match program {
        "claude" => &["low", "medium", "high", "xhigh", "max"],
        "codex" => &["low", "medium", "high", "xhigh", "max", "ultra"],
        "grok" => &["low", "medium", "high", "xhigh", "max"],
        "antigravity" => &["none", "low", "medium", "high", "xhigh", "max"],
        _ => &[],
    }
}

/// Why nothing new may begin on a subscription: it is used up to what the project set, `cap` percent of it, or
/// its provider refused it. By the last figures; old ones are read again behind.
fn limit(looks: &Arc<Looks>, kind: &str, profile: &str, cap: u64) -> Option<Value> {
    looks.renew_limits(profile);
    let figures = looks.last_limits(profile);
    let full = match figures["spent"] == true {
        true => Some(figures::refused_until(&figures).map(|reset| reset as i64)),
        false => threshold::reached(&figures, kind == "antigravity", cap),
    };
    full.map(|until| {
        let mut refused = refusal("limit", threshold::REACHED);
        if let Some(until) = until {
            refused["refused"]["until"] = json!(until * 1000);
        }
        refused
    })
}

pub(super) async fn place(looks: &Arc<Looks>, asked: &Value) -> Value {
    let Some(profile) = asked["profile"].as_str() else {
        return signed_out();
    };
    let kind = profiles::load().ok().and_then(|m| {
        let row = m.profiles.into_iter().find(|p| p.id == profile);
        row.map(|p| p.kind)
    });
    let Some((kind, program)) = kind.and_then(|k| profiles::program(&k).map(|p| (k, p))) else {
        return signed_out();
    };
    match core::profiles(&looks.core).await {
        Ok(known) if core::signed_in(&known, profile) => {}
        Ok(_) => return signed_out(),
        Err(_) => return refusal("no_client", "the client cannot be started"),
    }
    let cap = asked["cap"].as_u64().unwrap_or(100);
    if let Some(refused_at) = asked["refusedAt"].as_u64() {
        looks.limits_since(profile, refused_at).await;
    }
    if let Some(refused) = limit(looks, &kind, profile, cap) {
        return refused;
    }
    let (model, effort) = assignment::choice(asked);
    let leads = asked["leads"] == true;
    let role = leads.then_some(assignment::ORCHESTRATOR_EFFORT);
    let wanted = effort.as_deref().or(role);
    // The client's own list says the one model OpenCode was connected with.
    let listed = match program == "opencode" || wanted.is_some() {
        true => looks.models(profile).await["models"].take(),
        false => Value::Null,
    };
    let listed = listed.as_array().cloned().unwrap_or_default();
    let model = match program {
        "opencode" => listed.first().and_then(|m| m["id"].as_str().map(str::to_owned)),
        _ => model,
    };
    let (model, effort) =
        assignment::assigned(&kind, model.as_deref(), effort.as_deref(), &listed, wanted);
    let effort = effort.filter(|e| takes(program).contains(&e.as_str()));
    // The crew record calls Claude's models `claude-<alias>`; the client takes the alias.
    let model = model.map(|m| match program {
        "claude" => m.strip_prefix("claude-").map_or(m.clone(), str::to_owned),
        _ => m,
    });
    json!({
        "program": program,
        "subscription": profile,
        "model": model.as_deref().unwrap_or("default"),
        "effort": effort.as_deref().unwrap_or("auto"),
    })
}

#[cfg(test)]
#[path = "../tests/place_tests.rs"]
mod tests;
