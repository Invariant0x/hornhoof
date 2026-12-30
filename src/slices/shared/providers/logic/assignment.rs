//! What a member is assigned to run with (F46 v2), by the rules of V1 (`packages/protocol/src/efforts.ts`):
//! the model the member chose, and the effort `effort_for` gives. Nothing here is guessed: a member
//! left on "auto" has no model, and an effort is only named when the rules name one.
use serde_json::Value;

/// The effort of the orchestrator's role (V1 `ORCHESTRATOR_EFFORT`).
pub(crate) const ORCHESTRATOR_EFFORT: &str = app_core::OFFICER_EFFORT;
/// Every level from the lowest, as V1 orders them: the table the card of the crew reads too.
static EFFORT_ORDER: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
    let table = include_str!("../../crew/contract/efforts.json");
    let table: Value = serde_json::from_str(table).unwrap_or_default();
    serde_json::from_value(table["order"].clone()).unwrap_or_default()
});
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

/// A member's own choice, "auto" and empty meaning none.
fn chosen(member: &Value, key: &str) -> Option<String> {
    member[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "auto")
        .map(str::to_owned)
}

/// The raw choice of model and effort of a member, as the crew record holds it ("auto" is none).
pub(crate) fn choice(member: &Value) -> (Option<String>, Option<String>) {
    (chosen(member, "model"), chosen(member, "effort"))
}

/// The model and effort assigned on a profile of `kind` to a choice of model and effort: the chosen
/// model, and the effort of `effort_for` over the levels that model takes (`catalog`: the models the
/// profile lists). `role`: the level of the member's role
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
    let effort = effort_for(effort, &efforts_of(catalog, model), role);
    (model.map(str::to_owned), effort)
}

#[cfg(test)]
#[path = "../tests/assignment_tests.rs"]
mod tests;
