//! Personnel decisions are committed in the crew record. A vote never takes its author from model text.
use super::super::document::officer;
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
    let user = &app_platform::access::captain(Some(Extension(access.clone())))
        .map_err(|_| fail(StatusCode::FORBIDDEN, "Forbidden"))?;
    if !sound(&body.member_id) {
        return Err(fail(StatusCode::BAD_REQUEST, "Invalid member"));
    }
    let before =
        (ports.read)().ok_or_else(|| fail(StatusCode::SERVICE_UNAVAILABLE, "Crew unavailable"))?;
    if !matches!(plan(&before, &body.member_id, user)?, Plan::Set) {
        return Err(fail(StatusCode::CONFLICT, "Inactive agent"));
    }
    let changed = forget(&ports, user, &body.member_id, body.expected_reset_at)?;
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

/// A new memory for the agent whose last one began at `since`, for the card and for the officer's tool.
fn forget(ports: &Ports, who: &Principal, id: &str, since: u64) -> Result<bool, Failure> {
    write(ports, who, &|old| {
        let mut next = old.clone();
        let target = next["members"]
            .as_array_mut()?
            .iter_mut()
            .find(|m| active(m) && m["id"] == id)?;
        if round(target) != since {
            return None;
        }
        apply(target, Decision::Reset, (ports.now)(), &who.id);
        Some(next)
    })
}

/// The tool `clear_memory`.
pub(in super::super) fn clear_memory(who: &Principal, input: &Value) -> Value {
    match cleared(&live(), who, input["member"].as_str().unwrap_or_default()) {
        Ok(name) => json!({"done": format!("The memory of {name} is cleared.")}),
        Err(reason) => json!({"refused": reason}),
    }
}

fn cleared(ports: &Ports, who: &Principal, word: &str) -> Result<String, &'static str> {
    let crew = (ports.read)().ok_or("Crew unavailable")?;
    let row = app_platform::documents::member_named(&crew, word)
        .filter(|m| active(m))
        .ok_or("no agent aboard has that name")?;
    let id = row["id"].as_str().unwrap_or_default();
    match forget(ports, who, id, round(row)) {
        Ok(true) => Ok(row["name"].as_str().unwrap_or_default().to_owned()),
        _ => Err("The memory was not cleared"),
    }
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

/// The tool `vote`: one vote on a colleague, and its public reason into the crew lounge.
pub(in super::super) fn vote(who: &Principal, input: Value) -> Value {
    let Some(voter) = crew_actor(who).filter(|_| !who.owner) else {
        return json!({"refused":"only an agent of the crew votes"});
    };
    let now = app_core::clock::now_ms();
    let ballot = json!({"target":input["target"],"round":input["round"],"decision":input["decision"],"event":now});
    let text = input["text"].as_str().unwrap_or_default().trim();
    let Ok(ballot) = serde_json::from_value::<Ballot>(ballot) else {
        return json!({"refused":"a vote takes target, round and decision: reset, exclude or keep"});
    };
    if text.is_empty() {
        return json!({"refused":"say the public reason in `text`"});
    }
    let counted = count(&live(), who, voter, &ballot);
    match counted["outcome"].as_str() {
        Some("refused") => {
            json!({"refused": counted["reason"].as_str().unwrap_or("the vote could not be saved")})
        }
        Some("unchanged") | None => {
            json!({"refused":"nothing changed: check the target and its round"})
        }
        Some(outcome) => {
            let letter = json!({"to":"group:crew","id":format!("vote-{voter}-{now}"),"text":text});
            let from = super::super::resources();
            let told = app_platform::operations::call("shared/inbox", who, "send", letter, from);
            let said = match told {
                Ok(_) => "the reason is in the crew lounge",
                Err(_) => "tell the reason to the crew yourself, it could not be posted",
            };
            json!({"done": format!("Vote {outcome}; {said}.")})
        }
    }
}

/// The tool `dismiss_member`: the card's exclusion, at once.
pub(in super::super) fn dismiss(who: &Principal, input: &Value) -> Value {
    match dismissed(&live(), who, input["member"].as_str().unwrap_or_default()) {
        Ok(name) => json!({"done": format!("{name} is off the crew.")}),
        Err(reason) => json!({"refused": reason}),
    }
}

/// The agent of the crew called `word` (a name or an id), taken off as the card does. Whoever is aboard comes
/// before one who left: a newcomer may be called as the id of another is.
fn dismissed(ports: &Ports, who: &Principal, word: &str) -> Result<String, &'static str> {
    let word = word.trim().trim_start_matches('@').to_lowercase();
    let crew = (ports.read)().ok_or("Crew unavailable")?;
    let is = |m: &&Value, key: &str| m[key].as_str().is_some_and(|s| s.to_lowercase() == word);
    let agents = |aboard: bool, key: &'static str| {
        let mut members = crew["members"].as_array().into_iter().flatten();
        members.find(|m| m["kind"] == "agent" && active(m) == aboard && is(m, key))
    };
    let row = agents(true, "name")
        .or_else(|| agents(true, "id"))
        .or_else(|| agents(false, "name"))
        .or_else(|| agents(false, "id"))
        .ok_or("no agent of the crew has that name")?;
    let id = row["id"].as_str().unwrap_or_default();
    let name = row["name"].as_str().unwrap_or_default().to_owned();
    if !active(row) {
        return Ok(name);
    }
    if officer::is_first(&crew, id) {
        return Err(officer::NO_SUCCESSOR);
    }
    let mark = json!({"at": (ports.now)(), "by": "captain"});
    let written = write(ports, who, &|old| {
        let still = old["members"]
            .as_array()?
            .iter()
            .any(|m| m["id"] == id && active(m));
        still.then(|| without(old, id, &mark, None).ok()).flatten()
    });
    match written {
        Ok(true) => Ok(name),
        _ => Err("The exclusion was not saved"),
    }
}

fn count(ports: &Ports, who: &Principal, voter: &str, ballot: &Ballot) -> Value {
    let outcome = Cell::new("unchanged");
    // F76: a vote appoints nobody, so it never takes the first officer out.
    let no_successor = Cell::new(false);
    let written = write(ports, who, &|old| {
        if ballot.decision == Decision::Exclude && officer::is_first(old, &ballot.target) {
            no_successor.set(true);
            return None;
        }
        let (next, result) = cast(old, voter, ballot, (ports.now)())?;
        outcome.set(result);
        Some(next)
    });
    if no_successor.get() {
        return json!({"outcome":"refused","reason":officer::NO_SUCCESSOR});
    }
    json!({"outcome": match written {Ok(true)=>outcome.get(),Ok(false)=>"unchanged",Err(_)=>"refused"}})
}

#[cfg(test)]
#[path = "../tests/decisions.rs"]
mod tests;
