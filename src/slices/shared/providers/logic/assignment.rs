//! What a member is assigned to run with (F46 v2), by the rules of V1 (`packages/protocol/src/efforts.ts`):
//! the model the member chose, and the effort `effort_for` gives. Nothing here is guessed: a member
//! left on "auto" has no model, and an effort is only named when the rules name one.
use serde_json::Value;

/// What the crew says of an agent now.
pub(crate) struct Assigned {
    pub profile_id: String,
    pub excluded: bool,
    /// The subscription is switched on and on this machine, as is the member.
    pub here: bool,
}

pub(crate) fn assignment(crew: &Value, agent: &str) -> Option<Assigned> {
    let member = crew["members"]
        .as_array()?
        .iter()
        .find(|m| m["kind"] == "agent" && m["id"].as_str() == Some(agent))?;
    let id = member["subscriptionId"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let sub = crew["subscriptions"]
        .as_array()?
        .iter()
        .find(|s| s["id"].as_str() == Some(id))?;
    Some(Assigned {
        profile_id: sub["profileId"].as_str()?.to_owned(),
        excluded: !member["excluded"].is_null(),
        here: (member["machineId"].is_null() || member["machineId"] == "local")
            && sub["enabled"] == true
            && sub["machineId"] == "local",
    })
}

/// The effort of the orchestrator's role (V1 `ORCHESTRATOR_EFFORT`).
pub(crate) const ORCHESTRATOR_EFFORT: &str = app_core::OFFICER_EFFORT;
/// Every level from the lowest, as V1 orders them: the table the card of the crew reads too.
static EFFORT_ORDER: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
    let table = include_str!("../../crew/contract/efforts.json");
    let table: Value = serde_json::from_str(table).unwrap_or_default();
    serde_json::from_value(table["order"].clone()).unwrap_or_default()
});
/// The levels Claude Code's `--effort` takes for every model (V1 `EFFORTS`, `CLAUDE_ALIASES`). The
/// CLI itself says "effort must be one of low, medium, high, xhigh, max" and lowers a level a model
/// does not take on its own ("after any silent downgrade for the selected model").
pub(crate) const CLAUDE_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// The models a Claude profile runs: the one list both the assignment and `claude::options` read.
pub(crate) const CLAUDE_MODELS: [&str; 3] = ["sonnet", "opus", "haiku"];

/// V1 `effortFor`: a person's pick stays while the model takes it. Otherwise the role is fitted
/// down to a supported level, or the lowest one. With no role level or no known levels, nothing:
/// the program chooses.
pub(crate) fn effort_for(
    chosen: Option<&str>,
    efforts: &[String],
    role: Option<&str>,
) -> Option<String> {
    if let Some(c) = chosen
        && (efforts.is_empty() || efforts.iter().any(|e| e == c))
    {
        return Some(c.to_owned());
    }
    let role = role?;
    if efforts.is_empty() {
        return None;
    }
    let rank = |l: &str| EFFORT_ORDER.iter().position(|x| *x == l);
    let ordered: Vec<&str> = EFFORT_ORDER
        .iter()
        .map(String::as_str)
        .filter(|l| efforts.iter().any(|e| e == l))
        .collect();
    let limit = rank(role);
    let fitted = ordered
        .iter()
        .copied()
        .rfind(|l| limit.is_some_and(|r| rank(l).is_some_and(|x| x <= r)));
    fitted.or(ordered.first().copied()).map(str::to_owned)
}

/// V1 `effortsOf`: the levels of the chosen model; for no model (the program's default), only the
/// levels every model that names some takes.
pub(crate) fn efforts_of(models: &[Value], model: Option<&str>) -> Vec<String> {
    let levels = |m: &Value| -> Vec<String> {
        m["efforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(str::to_owned))
            .collect()
    };
    if let Some(found) = model.and_then(|id| models.iter().find(|m| m["id"] == id)) {
        return levels(found);
    }
    let named: Vec<Vec<String>> = models
        .iter()
        .map(levels)
        .filter(|l| !l.is_empty())
        .collect();
    match named.split_first() {
        Some((first, rest)) => first
            .iter()
            .filter(|l| rest.iter().all(|other| other.contains(l)))
            .cloned()
            .collect(),
        None => vec![],
    }
}

/// The models a Claude profile runs and the levels each takes (V1 `CLAUDE_ALIASES`).
pub(crate) fn claude_models() -> Vec<Value> {
    CLAUDE_MODELS
        .iter()
        .map(|id| serde_json::json!({"id": id, "efforts": CLAUDE_EFFORTS}))
        .collect()
}

/// The list a Claude profile answers to `/models`: the ids the crew record holds (`claude-opus`), Opus by
/// default, with the levels a person may choose: a chat request and the crew record go up to `xhigh`.
pub(crate) fn claude_listed() -> Vec<Value> {
    CLAUDE_MODELS
        .iter()
        .map(|id| {
            let (first, rest) = id.split_at(1);
            serde_json::json!({"id": format!("claude-{id}"),
                "name": format!("Claude {}{rest}", first.to_uppercase()),
                "efforts": &CLAUDE_EFFORTS[..4], "default": *id == "opus"})
        })
        .collect()
}

/// The id a Claude model is run under (`claude-opus` and `opus` are the same model).
pub(crate) fn claude_id(model: &str) -> &str {
    model.strip_prefix("claude-").unwrap_or(model)
}

/// A member's own choice, "auto" and empty meaning none.
fn chosen(member: &Value, key: &str) -> Option<String> {
    member[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "auto")
        .map(str::to_owned)
}

/// The member's raw choice of model and effort, as the crew record holds it ("auto" is none).
pub(crate) fn choice(member: &Value) -> (Option<String>, Option<String>) {
    (chosen(member, "model"), chosen(member, "effort"))
}

/// The model and effort assigned on a profile of `kind` to a choice of model and effort: the chosen
/// model, and the effort of `effort_for` over the levels that model takes (`catalog`: the models the
/// profile's CLI reported; Claude's are known). `role`: the level of the member's role
/// (`ORCHESTRATOR_EFFORT` for the orchestrator), none when it has none. No model when none was
/// chosen; no effort when the rules give none.
pub(crate) fn assigned(
    kind: &str,
    model: Option<&str>,
    effort: Option<&str>,
    catalog: &[Value],
    role: Option<&str>,
) -> (Option<String>, Option<String>) {
    // Kimi's CLI takes no effort: none is given and none is shown.
    if kind == "kimi" {
        return (model.map(str::to_owned), None);
    }
    let claude = kind == "claude";
    let models = if claude {
        claude_models()
    } else {
        catalog.to_vec()
    };
    let id = model.map(|m| if claude { claude_id(m) } else { m });
    let effort = effort_for(effort, &efforts_of(&models, id), role);
    (model.map(str::to_owned), effort)
}

/// The level of the role of the agent with this id: `ORCHESTRATOR_EFFORT` for the first officer.
pub(crate) fn role_of(agent: &str, officer: Option<&str>) -> Option<&'static str> {
    (officer == Some(agent)).then_some(ORCHESTRATOR_EFFORT)
}

/// The level of a crew member's role: only an agent has one.
pub(crate) fn role_effort(member: &Value, officer: Option<&str>) -> Option<&'static str> {
    if member["kind"] != "agent" {
        return None;
    }
    role_of(member["id"].as_str()?, officer)
}

/// The models each profile's CLI last listed (`/models`), by profile: the levels `effort_for` fits
/// to. Unknown until the list is asked for once; then a person's choice stays and no role level is
/// applied (V1: no known levels, the program chooses).
static CATALOGS: std::sync::Mutex<Vec<(String, Vec<Value>)>> = std::sync::Mutex::new(Vec::new());

/// Keeps the models a profile's CLI listed.
pub(crate) fn remember_catalog(profile: &str, listed: &Value) {
    let Some(models) = listed["models"].as_array() else {
        return;
    };
    let mut all = CATALOGS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(p, _)| p != profile);
    all.push((profile.to_owned(), models.clone()));
    if all.len() > 64 {
        all.remove(0);
    }
}

/// The models a profile's CLI last listed; none when not asked yet.
pub(crate) fn catalog(profile: &str) -> Vec<Value> {
    CATALOGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(p, _)| p == profile)
        .map(|(_, m)| m.clone())
        .unwrap_or_default()
}

/// A chat request's own choice ("auto" and empty are none).
pub(crate) fn request_choice(body: &Value) -> (Option<String>, Option<String>) {
    choice(body)
}

/// F46 v2: the effort a chat request takes to the CLI is the assigned one (`effort_for`), so the
/// CLI runs exactly what a card shows as `setting`. A level the model does not take is fitted (or,
/// with nothing to fit to, left to the program as "auto") instead of being refused; "auto" and an
/// absent effort stay as they are unless a role level applies.
pub(crate) fn fit_request(kind: &str, profile: &str, mut body: Value, role: Option<&str>) -> Value {
    let (model, chosen) = choice(&body);
    let (_, effort) = assigned(
        kind,
        model.as_deref(),
        chosen.as_deref(),
        &catalog(profile),
        role,
    );
    match effort {
        Some(level) => body["effort"] = Value::from(level),
        None if chosen.is_some() => body["effort"] = Value::from("auto"),
        None => {}
    }
    body
}

#[cfg(test)]
#[path = "../tests/assignment_tests.rs"]
mod tests;
