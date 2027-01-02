//! What the crew slice offers to other slices (see `contract/operations.json`): an agent joins the
//! crew and an unsubscribed agent leaves it. The crew record stays written only here, through its own
//! rule (`document::save`, via `documents::commit_as`) as the principal the caller names.

#[path = "agents.rs"]
mod agents;
use agents::{Enrolled, Enrollment};
use app_core::access::Principal;
use app_platform::{
    documents,
    operations::{OperationError, call, text},
};
use serde_json::{Value, json};
use std::cell::RefCell;

const KEY: &str = "shared/crew";
const REPOSITORY: &str = "shared/repository";

/// Written by the server for the one who has just joined, as their own row at `/own` is. A failure is only
/// said in the log: the person is written in with the first thing they save of the crew.
pub(super) fn join(who: &Principal) {
    let writer = Principal {
        owner: true,
        ..who.clone()
    };
    if let Err((status, message)) = documents::commit_as(KEY, &writer, |old| joined(old, who)) {
        eprintln!("crew: the new person was not taken: {status} {message}");
    }
}

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "vote" => Ok(super::api::decisions::vote(who, input)),
        "may" => super::api::rights::may(who),
        "repository_shown" => call(
            REPOSITORY,
            who,
            "repository_shown",
            Value::Null,
            super::resources(),
        ),
        "name_repository" => name_repository(who, input),
        "game_mode" => game_mode(who, &input),
        "hire"
        | "configure_member"
        | "move_agent"
        | "clear_memory"
        | "dismiss_member"
        | "configure_subscription"
        | "rename_computer"
        | "rename_department" => super::api::hire::tool(who, op, input),
        "join_plan" => super::api::hire::join(who, &input),
        "enroll_agent" => {
            let spec = parse_enroll(&input)?;
            let seen = RefCell::new(None);
            let written = documents::commit_as(KEY, who, |old| agents::enroll(old, &spec, &seen));
            Ok(match (written, seen.into_inner()) {
                (Err((status, message)), _) => refused(status.as_u16(), &message),
                (Ok(_), Some(Enrolled::Added(name))) => {
                    json!({ "outcome": "enrolled", "name": name })
                }
                (Ok(_), Some(Enrolled::Exists)) => json!({ "outcome": "exists" }),
                (Ok(_), Some(Enrolled::Collision)) => json!({ "outcome": "collision" }),
                (Ok(_), None) => json!({ "outcome": "unchanged" }),
            })
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// `game_mode`: the switch of the crew's life, which the record holds.
fn game_mode(who: &Principal, input: &Value) -> Result<Value, OperationError> {
    documents::crew_actor(who).ok_or(OperationError::Forbidden)?;
    let on = input["on"].as_bool().ok_or(OperationError::Invalid("on"))?;
    if super::api::rights::may(who)?["allowed"] != true {
        return Ok(json!({ "refused": app_platform::tools::NOT_A_MEMBERS }));
    }
    let why = super::api::hire::write(who, &|old| {
        let mut next = old.clone();
        next.as_object_mut()?.insert("gameMode".into(), json!(on));
        Some(next)
    })?;
    let words = if on {
        "The game mode is on."
    } else {
        "The game mode is off."
    };
    Ok(why.map_or_else(|| json!({ "done": words }), |why| json!({ "refused": why })))
}

/// A vault entry is not a member's to supply. The repository checks who heads the department.
fn name_repository(who: &Principal, input: Value) -> Result<Value, OperationError> {
    documents::crew_actor(who).ok_or(OperationError::Forbidden)?;
    if input["entry"]
        .as_str()
        .is_some_and(|e| !e.trim().is_empty())
        && super::api::rights::may(who)?["allowed"] != true
    {
        return Ok(json!({ "refused": app_platform::tools::NOT_A_MEMBERS }));
    }
    let from = super::resources();
    let mut answer = call(REPOSITORY, who, "name", input, from)?;
    // Only a successful naming returns an id. Prepare the mirror for other departments before
    // this one's first turn, without holding up the reply while the mirror is busy.
    if let Some(id) = answer.as_object_mut().and_then(|a| a.remove("department")) {
        std::thread::spawn(move || {
            let service = documents::crew_principal("crew", "Service");
            let input = json!({ "department": id });
            let _ = call("shared/task-copies", &service, "own", input, from);
        });
    }
    Ok(answer)
}

/// The record with the person in it; `None` when there is nothing to write: no record yet, or they are there.
fn joined(old: &Value, who: &Principal) -> Option<Value> {
    let mut next = old.clone();
    let members = next.get_mut("members")?.as_array_mut()?;
    super::api::own::write_in(members, who).then_some(next)
}

fn refused(status: u16, message: &str) -> Value {
    json!({ "outcome": "refused", "status": status, "message": message })
}

fn parse_enroll(input: &Value) -> Result<Enrollment<'_>, OperationError> {
    let member = &input["member"];
    text(&member["id"], "member.id")?;
    text(&member["name"], "member.name")?;
    if member["kind"] != "agent" {
        return Err(OperationError::Invalid("member.kind"));
    }
    Ok(Enrollment {
        member,
        name_suffix: text(&input["nameSuffix"], "nameSuffix")?,
        origin_prefix: text(&input["originPrefix"], "originPrefix")?,
        origin_contains: text(&input["originContains"], "originContains")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner() -> Principal {
        Principal {
            id: "captain".into(),
            name: "Captain".into(),
            email: String::new(),
            owner: true,
        }
    }

    #[test]
    fn naming_a_repository_is_only_offered_with_the_repository_owner() {
        use app_platform::operations::{tools, use_tool};

        super::super::ensure_catalog();
        let agent = documents::crew_principal("lev", "Lev");
        let input = json!({ "department": "Ops", "entry": "example" });
        assert_eq!(
            handle(&owner(), "name_repository", input.clone()),
            Err(OperationError::Forbidden)
        );
        let listed = tools("lev");
        let names = listed
            .iter()
            .filter(|tool| tool["name"] == "name_repository");
        match handle(&agent, "repository_shown", input.clone()) {
            Ok(answer) => {
                assert_eq!(answer, json!({ "shown": true }));
                assert_eq!(names.count(), 1);
                assert_eq!(
                    handle(&owner(), "repository_shown", input),
                    Ok(json!({ "shown": false }))
                );
            }
            Err(OperationError::UnknownOwner) => {
                assert_eq!(names.count(), 0);
                assert_eq!(
                    use_tool("lev", "name_repository", input),
                    Err(OperationError::Forbidden)
                );
            }
            other => panic!("Unexpected repository visibility: {other:?}"),
        }
    }

    #[test]
    fn a_person_who_joined_is_written_in_once() {
        let who = Principal {
            id: "bo".into(),
            name: "Bo".into(),
            email: String::new(),
            owner: false,
        };
        let crew = json!({"members": [{"id": "captain", "kind": "human", "name": "Ana"}]});
        let next = joined(&crew, &who).unwrap();
        assert_eq!(
            next["members"][1],
            json!({"id": "bo", "kind": "human", "name": "Bo", "role": "Member"})
        );
        assert_eq!(joined(&next, &who), None);
        assert_eq!(joined(&Value::Null, &who), None);
    }

    #[test]
    fn unknown_operations_and_malformed_input_are_refused_before_any_write() {
        assert_eq!(
            handle(&owner(), "approve", json!({})),
            Err(OperationError::UnknownOperation)
        );
        assert_eq!(
            handle(&owner(), "enroll_agent", json!({})),
            Err(OperationError::Invalid("member.id"))
        );
        let human = json!({"member": {"id": "a", "name": "A", "kind": "human"}});
        assert_eq!(
            handle(&owner(), "enroll_agent", human),
            Err(OperationError::Invalid("member.kind"))
        );
        let no_origin =
            json!({"member": {"id": "a", "name": "A", "kind": "agent"}, "nameSuffix": "p"});
        assert_eq!(
            handle(&owner(), "enroll_agent", no_origin),
            Err(OperationError::Invalid("originPrefix"))
        );
    }
}
