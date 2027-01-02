//! F45: where this project stops using a subscription. The owner gives a subscription a
//! `cap` in the crew record, a percentage of the subscription's own usage (whoever used it; absent: 100).
//! Nothing begins on its profile once the figures reach the cap. Unknown usage never holds the work: a
//! provider that stops telling must not stop the crew.
use serde_json::{Value, json};
use std::sync::Arc;

use super::{
    core::{Known, signed_in},
    looks::Looks,
    profiles,
};

/// The words of work refused at the threshold.
pub(super) const REACHED: &str = "The project's subscription threshold is reached";
/// The code beside them: the web replaces the text of every 429, so only this tells the threshold apart.
pub(super) const REACHED_CODE: &str = "subscription_cap";

/// The kinds of profile whose usage can be told.
fn tells_usage(kind: &str) -> bool {
    matches!(kind, "claude" | "antigravity" | "plan" | "grok" | "glm")
}

/// The windows that count at `now`. Of a grouped answer only the primary group counts, the one the crew screen shows
/// (`cap.ts`): Gemini's for Antigravity, else the first that has a figure.
fn counted(figures: &Value, antigravity: bool, now: i64) -> Vec<&Value> {
    match figures["groups"].as_array().filter(|g| !g.is_empty()) {
        Some(groups) if antigravity => groups
            .iter()
            .find(|g| is_gemini(&g["name"]))
            .map_or_else(Vec::new, |g| running(&g["windows"], now)),
        Some(groups) => groups
            .iter()
            .map(|g| running(&g["windows"], now))
            .find(|windows| !windows.is_empty())
            .unwrap_or_default(),
        None => running(&figures["windows"], now),
    }
}

/// The windows with a figure. One whose reset has passed tells of the period before. One with no reset counts: a CLI
/// tells none for a window nobody has used since its last reset, and a reset it could not read is not a past one.
fn running(windows: &Value, now: i64) -> Vec<&Value> {
    let all = windows.as_array().into_iter().flatten();
    all.filter(|w| w["reset"].as_i64().is_none_or(|reset| reset > now))
        .filter(|w| w["percent"].is_number())
        .collect()
}

/// The fullest of the windows that count. A refusal by limit is the whole of it, whatever the figures say. `None`:
/// nothing is known.
pub(super) fn used(figures: &Value, antigravity: bool, now: i64) -> Option<f64> {
    if figures["spent"] == true {
        return Some(100.0);
    }
    let windows = counted(figures, antigravity, now).into_iter();
    windows
        .filter_map(|w| w["percent"].as_f64())
        .reduce(f64::max)
}

fn is_gemini(name: &Value) -> bool {
    name.as_str().is_some_and(|name| {
        name.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|word| word.eq_ignore_ascii_case("gemini"))
    })
}

pub(super) fn now() -> i64 {
    app_core::clock::now_secs() as i64
}

/// When a subscription that is used up to `cap` percent, by these figures, is below that again (unix seconds):
/// `Some(None)` where nobody can say. `None`: it is not used up to there.
pub(super) fn reached(figures: &Value, antigravity: bool, cap: u64) -> Option<Option<i64>> {
    let mut full = counted(figures, antigravity, now());
    full.retain(|w| w["percent"].as_f64() >= Some(cap as f64));
    let resets = full.iter().map(|w| w["reset"].as_i64());
    (!full.is_empty()).then(|| resets.collect::<Option<Vec<_>>>()?.into_iter().max())
}

/// What the crew slice is told of each profile it asks about (`usage`): whether the core has its sign-in,
/// whether its kind tells usage at all, and the percent used (`null`: not known).
pub(super) fn report(ids: &[&str], known: &Known, looks: &Arc<Looks>) -> Value {
    let m = profiles::load().ok();
    let mut usage = serde_json::Map::new();
    for id in ids {
        let confirmed = signed_in(known, id);
        let row = m.iter().flat_map(|m| &m.profiles).find(|p| p.id == *id);
        let kind = row.map_or("", |p| p.kind.as_str());
        let figures = confirmed && tells_usage(kind);
        let percent = figures.then(|| {
            looks.renew_limits(id);
            used(&looks.last_limits(id), kind == "antigravity", now())
        });
        let entry = json!({ "confirmed": confirmed, "figures": figures, "percent": percent.flatten() });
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
        "figures": matches!(provider, "Claude" | "Codex" | "ChatGPT" | "Antigravity" | "Grok" | "GLM"),
        "error": REACHED,
        "code": REACHED_CODE,
    })
}

#[cfg(test)]
#[path = "../tests/threshold_tests.rs"]
mod tests;
