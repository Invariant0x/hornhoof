//! F45: where this project stops using a subscription. The owner gives a subscription a
//! `cap` in the crew record, a percentage of the subscription's own usage (whoever used it; absent: 100).
//! A turn on its profile is not started once the last known figures reach the cap. Unknown usage never
//! holds a turn: a provider that stops telling must not stop the crew. The turn never waits for a CLI:
//! stale figures are read again behind it. The turn of another computer's subscription is held by the slice
//! that sends it there (`shared/machines`), by the same rule (`judged`).
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::{limits_cache::LimitsCache, profiles, profiles::Target, runtime::Runtime};

/// The words of a turn refused at the threshold.
pub(super) const REACHED: &str = "Порог подписки для проекта достигнут";
/// The code beside them: the web replaces the text of every 429, so only this tells the threshold apart.
pub(super) const REACHED_CODE: &str = "subscription_cap";

/// The kinds of profile whose CLI tells its usage (`limits_cache::from_cli`).
fn tells_usage(kind: &str) -> bool {
    matches!(kind, "claude" | "antigravity" | "plan")
}

/// The fullest of the windows that count at `now`. Of a grouped answer only the primary group counts, the
/// one the crew screen shows (`cap.ts`): Gemini's for Antigravity, else the first that has a figure.
/// A refusal by limit is the whole of it, whatever the figures say. `None`: nothing is known.
pub(super) fn used(figures: &Value, antigravity: bool, now: i64) -> Option<f64> {
    if figures["spent"] == true {
        return Some(100.0);
    }
    match figures["groups"].as_array().filter(|g| !g.is_empty()) {
        Some(groups) if antigravity => fullest(
            &groups.iter().find(|g| is_gemini(&g["name"]))?["windows"],
            now,
        ),
        Some(groups) => groups.iter().find_map(|g| fullest(&g["windows"], now)),
        None => fullest(&figures["windows"], now),
    }
}

/// A window whose reset has passed tells of the period before. One with no reset counts: a CLI tells none
/// for a window nobody has used since its last reset, and a reset it could not read is not a past one.
fn fullest(windows: &Value, now: i64) -> Option<f64> {
    windows
        .as_array()?
        .iter()
        .filter(|w| w["reset"].as_i64().is_none_or(|reset| reset > now))
        .filter_map(|w| w["percent"].as_f64())
        .reduce(f64::max)
}

fn is_gemini(name: &Value) -> bool {
    name.as_str().is_some_and(|name| {
        name.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|word| word.eq_ignore_ascii_case("gemini"))
    })
}

/// The subscription of this computer that the profile is connected as.
fn subscription<'a>(crew: &'a Value, profile: &str) -> Option<&'a Value> {
    crew["subscriptions"]
        .as_array()?
        .iter()
        .find(|s| s["machineId"] == "local" && s["profileId"] == profile)
}

pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Whether a turn on `target` is held at the threshold, by the last known figures.
pub(super) fn holds(crew: Option<&Value>, limits: &Arc<LimitsCache>, target: &Target) -> bool {
    // A refusal by limit holds the profile whatever the figures say, and with no subscription at all.
    if limits.is_used_up(&target.id, now()) {
        return true;
    }
    let Some(sub) = crew.and_then(|crew| subscription(crew, &target.id)) else {
        return false;
    };
    let cap = sub["cap"].as_u64().unwrap_or(100);
    let reached = limits
        .latest(&target.id)
        .and_then(|figures| used(&figures, target.kind == "antigravity", now()))
        .is_some_and(|percent| percent >= cap as f64);
    // Figures are read only where the project set a threshold or a reserve, or the turn is held by them.
    if reached || cap < 100 || sub["reserveId"].is_string() {
        refresh(limits, target);
    }
    reached
}

/// Has stale figures read again, without waiting for them.
fn refresh(limits: &Arc<LimitsCache>, target: &Target) {
    if !tells_usage(&target.kind) || !limits.stale(&target.id) {
        return;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    // Only a confirmed profile: a draft starts no client to read limits.
    let Ok(target) = profiles::confirmed(&target.id) else {
        return;
    };
    let limits = limits.clone();
    handle.spawn(async move {
        limits
            .behind(&target.id, &target, &Runtime::default())
            .await
    });
}

/// What the crew slice is told of each profile it asks about (`usage`): whether its sign-in is confirmed,
/// whether its kind tells usage at all, and the percent used (`null`: not known). Asking has stale figures
/// read behind the answer, so the next question finds them.
pub(super) fn report(limits: &Arc<LimitsCache>, ids: &[&str]) -> Value {
    let mut usage = serde_json::Map::new();
    for id in ids {
        let entry = match profiles::confirmed(id) {
            Ok(target) => {
                refresh(limits, &target);
                entry(limits, &target)
            }
            Err(_) => json!({ "confirmed": false, "figures": false, "percent": null }),
        };
        usage.insert((*id).to_owned(), entry);
    }
    json!({ "usage": usage })
}

/// What another computer's figures come to, for the slice that sends its turns there (`threshold`,
/// operations.rs): the percent by the rule of this computer, whether such a provider tells usage at all, and
/// the words and code of a refusal.
pub(super) fn judged(figures: &Value, provider: &str) -> Value {
    json!({
        "percent": used(figures, provider == "Antigravity", now()),
        "figures": matches!(provider, "Claude" | "Codex" | "ChatGPT" | "Antigravity"),
        "error": REACHED,
        "code": REACHED_CODE,
    })
}

/// The figures as the list and other computers are told them: with `spent` while a refusal by limit holds.
pub(super) fn told(limits: &LimitsCache, id: &str, mut figures: Value) -> Value {
    if limits.is_used_up(id, now()) {
        figures["spent"] = json!(true);
    }
    figures
}

/// The entry of one confirmed profile.
pub(super) fn entry(limits: &LimitsCache, target: &Target) -> Value {
    let percent = if limits.is_used_up(&target.id, now()) {
        Some(100.0)
    } else {
        limits
            .latest(&target.id)
            .and_then(|figures| used(&figures, target.kind == "antigravity", now()))
    };
    json!({ "confirmed": true, "figures": tells_usage(&target.kind), "percent": percent })
}

#[cfg(test)]
#[path = "../tests/threshold_tests.rs"]
mod tests;
