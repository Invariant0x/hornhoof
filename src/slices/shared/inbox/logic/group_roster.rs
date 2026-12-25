//! The lounge follows the active crew. A custom group keeps the selection made at creation,
//! including the people and agents picked from a department. No department is created.
use super::{
    Department, Failure, InboxState, crew, crew_actor, departments, failure,
    has_disallowed_control, lock, person, storage, valid_agent_id,
};
use app_core::access::{Access, Principal};
use axum::{Extension, Json, extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) const CREW_ID: &str = "crew";
const ROOMS: &str = "inbox/groups/rooms.json";

fn active(crew: &Value) -> impl Iterator<Item = &str> {
    crew["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["kind"] == "agent" && m["excluded"].is_null())
        .filter_map(|m| m["id"].as_str())
        .filter(|id| valid_agent_id(id))
}

pub(super) fn lounge(crew: &Value) -> Department {
    Department {
        id: CREW_ID.into(),
        // Said in the ship's language: the page and the messengers show a group's name as it is.
        name: app_platform::words::said(
            "Crew lounge",
            crew["locale"].as_str().unwrap_or_default(),
            &[],
        ),
        agent_ids: active(crew).map(str::to_owned).collect(),
        ..Department::default()
    }
}

pub(super) fn agents(group: &Department, crew: &Value) -> Vec<String> {
    let mut ids = Vec::new();
    for id in group.lead_id.iter().chain(&group.agent_ids) {
        if !ids.contains(id) && active(crew).any(|a| a == id) {
            ids.push(id.clone());
        }
    }
    ids
}

/// A message of a person with no name is for every agent of the chat, a named one only for those named.
pub(super) fn addressed(text: &str, members: &[String], crew: &Value) -> Vec<String> {
    named(text, members, crew, true).unwrap_or_else(|| members.to_vec())
}

/// Who a text names with "@", `None` when it names nobody. With `all`, @all (in Russian) names every agent: in the words of
/// a person, or of an agent that speaks first, not in an answer to a colleague. Names are matched as complete words, including
/// multi-word display names. An unknown or ambiguous name wakes nobody.
pub(super) fn named(
    text: &str,
    members: &[String],
    crew: &Value,
    all: bool,
) -> Option<Vec<String>> {
    let text = text.to_lowercase();
    let mut mentioned = false;
    let mut to = Vec::new();
    let boundary = |c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-');
    for (at, _) in text.match_indices('@') {
        if text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace() && !"([{«".contains(c))
        {
            continue;
        }
        mentioned = true;
        let rest = &text[at + 1..];
        let whole = |key: &str| {
            rest.strip_prefix(key)
                .is_some_and(|tail| tail.chars().next().is_none_or(boundary))
        };
        if all && (whole("все") || whole("all")) {
            return Some(members.to_vec());
        }
        let mut best = None;
        let mut length = 0;
        for member in crew["members"].as_array().into_iter().flatten() {
            let Some(id) = member["id"].as_str() else {
                continue;
            };
            if !members.iter().any(|a| a == id) {
                continue;
            }
            for label in [id, member["name"].as_str().unwrap_or_default()] {
                let key = label.trim().to_lowercase();
                if key.is_empty() || key.len() < length {
                    continue;
                }
                if whole(&key) {
                    best = if key.len() == length && best != Some(id) {
                        None
                    } else {
                        Some(id)
                    };
                    length = key.len();
                }
            }
        }
        if let Some(id) = best
            && !to.iter().any(|a| a == id)
        {
            to.push(id.to_owned());
        }
    }
    mentioned.then_some(to)
}

/// The one rule of who sees a group, the same from the app and through a messenger of a linked person.
fn belongs(d: &Department, who: &Principal) -> bool {
    if let Some(agent) = crew_actor(who) {
        return d.agent_ids.iter().any(|id| id == agent) || d.lead_id.as_deref() == Some(agent);
    }
    if d.id == CREW_ID {
        return true;
    }
    d.person_ids.contains(&who.id) || (who.owner && !d.id.starts_with("room-"))
}

fn not_member() -> Failure {
    failure(
        StatusCode::FORBIDDEN,
        "not_member",
        "You are not in this group",
    )
}

async fn current(state: &InboxState, who: &Principal) -> Result<Value, Failure> {
    let mut crew = crew(state).await;
    if let Some(members) = crew["members"].as_array_mut() {
        members.retain(|m| !m["id"].as_str().is_some_and(|id| state.is_excluded(id)));
    }
    if let Some(actor) = crew_actor(who)
        && !active(&crew).any(|id| id == actor)
    {
        return Err(not_member());
    }
    Ok(crew)
}

async fn rooms(state: &InboxState) -> Result<Vec<Department>, Failure> {
    let store = state.store.clone();
    tokio::task::spawn_blocking(move || store.read_json::<Vec<Department>>(ROOMS))
        .await
        .map_err(|_| storage())?
        .map(Option::unwrap_or_default)
        .map_err(|_| storage())
}

pub(super) async fn for_agent(
    state: &InboxState,
    who: &Principal,
    crew: &Value,
    active: Option<&str>,
) -> Vec<Department> {
    let mut visible = vec![lounge(crew)];
    if active != Some(CREW_ID) {
        visible.extend(rooms(state).await.unwrap_or_default());
        visible.extend(departments(state, who).await.unwrap_or_default());
    }
    visible.retain(|room| belongs(room, who) && active.is_none_or(|id| room.id == id));
    visible
}

pub(super) async fn group(
    state: &InboxState,
    id: &str,
    who: &Principal,
) -> Result<(Department, Value), Failure> {
    let missing = || failure(StatusCode::NOT_FOUND, "not_found", "There is no such group");
    if !valid_agent_id(id) {
        return Err(missing());
    }
    let crew = current(state, who).await?;
    let d = if id == CREW_ID {
        lounge(&crew)
    } else {
        let records = if id.starts_with("room-") {
            rooms(state).await?
        } else {
            departments(state, who).await?
        };
        records
            .into_iter()
            .find(|d| d.id == id)
            .ok_or_else(missing)?
    };
    if !belongs(&d, who) {
        return Err(not_member());
    }
    Ok((d, crew))
}

fn summary(d: &Department, crew: &Value) -> Value {
    let mut group = json!({ "id": d.id, "name": d.name, "members": agents(d, crew) });
    if let Some(lead) = &d.lead_id {
        group["leadId"] = json!(lead);
    }
    group
}

/// The groups this person may open.
async fn of(state: &InboxState, who: &Principal, crew: &Value) -> Result<Vec<Department>, Failure> {
    Ok(std::iter::once(lounge(crew))
        .chain(rooms(state).await?)
        .chain(departments(state, who).await?)
        .filter(|d| belongs(d, who))
        .collect())
}

pub(super) async fn visible(
    state: &InboxState,
    who: &Principal,
) -> Result<Vec<Department>, Failure> {
    let crew = current(state, who).await?;
    of(state, who, &crew).await
}

pub(super) async fn list(
    State(state): State<InboxState>,
    Extension(access): Extension<Access>,
) -> Result<Json<Value>, Failure> {
    let user = person(&access)?;
    let crew = current(&state, &user).await?;
    let groups: Vec<Value> = of(&state, &user, &crew)
        .await?
        .iter()
        .map(|d| summary(d, &crew))
        .collect();
    Ok(Json(json!({ "groups": groups })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Create {
    name: String,
    #[serde(default)]
    members: Vec<String>,
    #[serde(default)]
    department_ids: Vec<String>,
}

fn invalid() -> Failure {
    failure(
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
        "Give the group a name and members",
    )
}

pub(super) async fn create(
    State(state): State<InboxState>,
    Extension(access): Extension<Access>,
    Json(body): Json<Create>,
) -> Result<(StatusCode, Json<Value>), Failure> {
    let user = person(&access)?;
    if state.is_paused() {
        return Err(failure(StatusCode::LOCKED, "paused", "Work is paused"));
    }
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 80 || has_disallowed_control(name) {
        return Err(invalid());
    }
    let crew = current(&state, &user).await?;
    let mut room = Department {
        id: format!("room-{}", super::super::new_claim_id()?),
        name: name.into(),
        person_ids: vec![user.id.clone()],
        ..Department::default()
    };
    for id in body.members {
        if active(&crew).any(|a| a == id) {
            room.agent_ids.push(id);
        } else if crew["members"]
            .as_array()
            .is_some_and(|ms| ms.iter().any(|m| m["id"] == id && m["kind"] == "human"))
        {
            room.person_ids.push(id);
        } else {
            return Err(invalid());
        }
    }
    if !body.department_ids.is_empty() {
        let roster = departments(&state, &user).await?;
        for id in body.department_ids {
            let d = roster.iter().find(|d| d.id == id).ok_or_else(invalid)?;
            if !belongs(d, &user) {
                return Err(not_member());
            }
            room.agent_ids.extend(agents(d, &crew));
            room.person_ids.extend(d.person_ids.iter().cloned());
        }
    }
    room.agent_ids.sort();
    room.agent_ids.dedup();
    room.person_ids.sort();
    room.person_ids.dedup();
    if room.agent_ids.is_empty() && room.person_ids.len() < 2 {
        return Err(invalid());
    }
    let shown = summary(&room, &crew);
    let guard = lock(ROOMS).await;
    let mut saved = rooms(&state).await?;
    saved.push(room);
    let store = state.store;
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        store.write_json(ROOMS, &saved)
    })
    .await
    .map_err(|_| storage())?
    .map_err(|_| storage())?;
    Ok((StatusCode::CREATED, Json(shown)))
}
