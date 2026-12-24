//! Personnel decisions are committed in the crew record. A vote never takes its author from model text.
use super::*;
use app_platform::documents::crew_actor;
use std::cell::Cell;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Decision {
    Reset,
    Exclude,
    Keep,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ballot {
    target: String,
    decision: Decision,
    round: u64,
    event: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Reset {
    member_id: String,
    expected_reset_at: u64,
}

fn active(row: &Value) -> bool {
    row["kind"] == "agent" && row["excluded"].is_null()
}

fn round(row: &Value) -> u64 {
    row["memoryResetAt"].as_u64().unwrap_or(0)
}

pub(super) fn publish(crew: &Value) {
    let marks = crew["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"].as_str()?;
            (round(m) > 0).then(|| (id.to_owned(), round(m)))
        })
        .collect();
    app_core::exclusion::publish_resets(marks);
}

fn apply(member: &mut Value, decision: Decision, now: u64, by: &str) {
    if let Some(row) = member.as_object_mut() {
        row.remove("memoryVotes");
    }
    match decision {
        Decision::Reset => {
            member["memoryResetAt"] = json!(now.max(round(member).saturating_add(1)))
        }
        Decision::Exclude => member["excluded"] = json!({"at":now,"by":by}),
        Decision::Keep => {}
    }
}

fn write(
    ports: &Ports,
    who: &Principal,
    edit: &dyn Fn(&Value) -> Option<Value>,
) -> Result<bool, Failure> {
    let changed = super::super::document::allow_exclusion(|| (ports.commit)(who, edit))
        .map_err(|(status, text)| fail(status, &text))?
        .is_some();
    let _lock = PUBLISHING.lock().unwrap_or_else(|e| e.into_inner());
    let crew =
        (ports.read)().ok_or_else(|| fail(StatusCode::SERVICE_UNAVAILABLE, "Crew unavailable"))?;
    publish(&crew);
    (ports.publish)(excluded_ids(&crew));
    Ok(changed)
}

pub(super) async fn reset(
    State(ports): State<Ports>,
    Extension(access): Extension<Access>,
    Json(body): Json<Reset>,
) -> Result<Json<Value>, Failure> {
    let user = access
        .user
        .as_ref()
        .filter(|u| u.owner && !access.external)
        .ok_or_else(|| fail(StatusCode::FORBIDDEN, "Forbidden"))?;
    if !sound(&body.member_id) {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid member"));
    }
    let before =
        (ports.read)().ok_or_else(|| fail(StatusCode::SERVICE_UNAVAILABLE, "Crew unavailable"))?;
    if !matches!(plan(&before, &body.member_id, user)?, Plan::Set) {
        return Err(fail(StatusCode::CONFLICT, "Inactive agent"));
    }
    let changed = write(&ports, user, &|old| {
        let mut next = old.clone();
        let target = next["members"]
            .as_array_mut()?
            .iter_mut()
            .find(|m| active(m) && m["id"] == body.member_id)?;
        if round(target) != body.expected_reset_at {
            return None;
        }
        apply(target, Decision::Reset, (ports.now)(), &user.id);
        Some(next)
    })?;
    let after =
        (ports.read)().ok_or_else(|| fail(StatusCode::SERVICE_UNAVAILABLE, "Crew unavailable"))?;
    let at = after["members"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| active(m) && m["id"] == body.member_id)
        .map(round)
        .filter(|at| *at > body.expected_reset_at)
        .ok_or_else(|| fail(StatusCode::CONFLICT, "Agent changed"))?;
    Ok(Json(json!({"memoryResetAt":at,"already":!changed})))
}

fn cast(old: &Value, voter: &str, ballot: &Ballot, now: u64) -> Option<(Value, &'static str)> {
    let members = old["members"].as_array()?;
    let eligible: BTreeSet<&str> = members
        .iter()
        .filter(|m| active(m))
        .filter_map(|m| m["id"].as_str())
        .filter(|id| *id != ballot.target)
        .collect();
    if !eligible.contains(voter) || ballot.event == 0 || ballot.event > now {
        return None;
    }
    let actor = members.iter().find(|m| m["id"] == voter)?;
    if ballot.event <= round(actor) {
        return None;
    }
    let mut next = old.clone();
    let target = next["members"]
        .as_array_mut()?
        .iter_mut()
        .find(|m| active(m) && m["id"] == ballot.target)?;
    if round(target) != ballot.round || ballot.event <= ballot.round {
        return None;
    }
    let mut votes = target["memoryVotes"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    if votes
        .get(voter)
        .and_then(|v| v["at"].as_u64())
        .is_some_and(|at| at >= ballot.event)
    {
        return None;
    }
    votes.retain(|id, v| {
        eligible.contains(id.as_str())
            && members
                .iter()
                .any(|m| m["id"] == *id && round(m) < v["at"].as_u64().unwrap_or(0))
    });
    let choice = match ballot.decision {
        Decision::Reset => "reset",
        Decision::Exclude => "exclude",
        Decision::Keep => "keep",
    };
    votes.insert(
        voter.to_owned(),
        json!({"decision":choice,"at":ballot.event}),
    );
    if votes.values().filter(|v| v["decision"] == choice).count() * 2 > eligible.len()
        && ballot.decision != Decision::Keep
    {
        apply(target, ballot.decision, now, "crew");
        return Some((next, choice));
    }
    target["memoryVotes"] = Value::Object(votes);
    Some((next, "recorded"))
}

pub(in super::super) fn vote(who: &Principal, input: Value) -> Value {
    let Some(voter) = crew_actor(who).filter(|_| !who.owner) else {
        return json!({"outcome":"refused"});
    };
    let Ok(ballot) = serde_json::from_value::<Ballot>(input) else {
        return json!({"outcome":"refused"});
    };
    let ports = live();
    let outcome = Cell::new("unchanged");
    let written = write(&ports, who, &|old| {
        let (next, result) = cast(old, voter, &ballot, (ports.now)())?;
        outcome.set(result);
        Some(next)
    });
    json!({"outcome": match written {Ok(true)=>outcome.get(),Ok(false)=>"unchanged",Err(_)=>"refused"}})
}

#[cfg(test)]
#[path = "../tests/decisions.rs"]
mod tests;
