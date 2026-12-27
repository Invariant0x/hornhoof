//! F45 for the subscriptions of the machines of the fleet. This server sends their
//! turns, so it holds them at the threshold and answers the crew how used they are. The figures are those the
//! computer tells now (`rates`, as the card asks); the rule and the words are the work slice's (`threshold`).
//! A computer that cannot be asked is unknown, and unknown holds nothing.
use super::{OperationError, Shared, ask_node};
use app_core::access::Principal;
use app_platform::documents::CrewSnapshot;
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// What figures come to (`threshold` of `shared/providers`): the tests give their own.
#[derive(Clone)]
pub(super) struct Judge(pub Arc<Judging>);
type Judging = dyn Fn(&Principal, &Value, &str) -> Option<Value> + Send + Sync;
impl Judge {
    pub(super) fn platform() -> Self {
        Self(Arc::new(|who, figures, provider| {
            app_platform::operations::call(
                "shared/providers",
                who,
                "threshold",
                json!({ "figures": figures, "provider": provider }),
                super::super::resources(),
            )
            .ok()
        }))
    }
}

/// The figures of one profile, asked of its computer.
async fn told(dir: &Shared, machine: &str, profile: &str) -> Option<Value> {
    let body = json!({ "expectedProfile": profile });
    let (status, data) = ask_node(dir, machine, "rates", body).await.ok()?;
    status.is_success().then_some(data.0)
}

/// The refusal of a turn whose subscription, one of `machine`, has reached its threshold.
pub(super) async fn held(
    dir: &Shared,
    crew: &CrewSnapshot,
    machine: &str,
    request: &Value,
    (judge, who): (&Judge, &Principal),
) -> Option<Value> {
    let profile = request["expectedProfile"].as_str()?;
    let subscription = crew
        .subscriptions
        .iter()
        .find(|s| s["machineId"] == machine && s["profileId"] == profile)?;
    // With no threshold set the provider's own refusal is the limit, told by that computer.
    let cap = subscription["cap"].as_u64()?;
    let figures = told(dir, machine, profile).await?;
    let judged = (judge.0)(who, &figures, subscription["provider"].as_str()?)?;
    (judged["percent"].as_f64()? >= cap as f64)
        .then(|| json!({ "error": judged["error"], "code": judged["code"] }))
}

/// `{usage: {<profile>: {confirmed, figures, percent}}}` of the asked subscriptions of one computer.
pub(super) async fn usage(
    dir: &Shared,
    input: &Value,
    (judge, who): (&Judge, &Principal),
) -> Result<Value, OperationError> {
    let machine = input["machine"]
        .as_str()
        .ok_or(OperationError::Invalid("machine"))?;
    let asked = input["subscriptions"]
        .as_array()
        .filter(|list| list.len() <= 150)
        .ok_or(OperationError::Invalid("subscriptions"))?;
    let mut usage = Map::new();
    for subscription in asked {
        let (Some(profile), Some(provider)) = (
            subscription["profileId"].as_str(),
            subscription["provider"].as_str(),
        ) else {
            return Err(OperationError::Invalid("subscriptions"));
        };
        let Some(figures) = told(dir, machine, profile).await else {
            continue;
        };
        if let Some(judged) = (judge.0)(who, &figures, provider) {
            let known = json!({ "confirmed": true, "figures": judged["figures"],
                "percent": judged["percent"] });
            usage.insert(profile.to_owned(), known);
        }
    }
    Ok(json!({ "usage": usage }))
}

/// `{models}` of one profile of a computer, as it tells them now; none when it cannot be asked.
pub(super) async fn models(dir: &Shared, input: &Value) -> Result<Value, OperationError> {
    let (Some(machine), Some(profile)) = (input["machine"].as_str(), input["profileId"].as_str())
    else {
        return Err(OperationError::Invalid("machine"));
    };
    let body = json!({ "expectedProfile": profile });
    Ok(match ask_node(dir, machine, "models", body).await {
        Ok((status, data)) if status.is_success() => data.0,
        _ => json!({ "models": [] }),
    })
}
