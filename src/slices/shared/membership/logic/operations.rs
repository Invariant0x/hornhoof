//! What membership offers to other slices (see `contract/operations.json`): whether a person still belongs
//! to the project (F89 port M1), and who that person may write to (`may_reach`, `may_join`, `reachable`:
//! the one rule of access, `reach.rs`). Only the account id's status, the owner flag and the display name
//! leave this slice; emails, invitations, links and sessions never do. There is no HTTP route: only the
//! server code of another slice calls it, through `app_platform::operations::call`.
use app_core::access::Principal;
use app_platform::documents::read_records;
use app_platform::{
    documents::crew_snapshot,
    operations::{OperationError, call},
    storage::Store,
};
use serde_json::{Value, json};

use super::api::stored_member;

#[path = "reach.rs"]
pub(super) mod reach;
use reach::Company;

const DEPARTMENTS: &str = "shared/departments";

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "person" => {
            let id = account(&input["id"], "id")?;
            // The stored record, not a cached list: a person removed from the team is inactive at once.
            let user = stored_member(id).map_err(|_| OperationError::Internal)?;
            Ok(person(user))
        }
        "may_reach" => {
            let id = account(&input["person"], "person")?;
            let agent = account(&input["agent"], "agent")?;
            let (user, company) = records(who, id)?;
            Ok(reach::may_reach(user.as_ref(), agent, &company))
        }
        "may_join" => {
            let id = account(&input["person"], "person")?;
            let department = group(&input["conversation"])?;
            let (user, company) = records(who, id)?;
            Ok(reach::may_join(user.as_ref(), department, &company))
        }
        "reachable" => {
            let id = account(&input["person"], "person")?;
            let (user, company) = records(who, id)?;
            Ok(reach::reachable(user.as_ref(), &company))
        }
        _ => Err(OperationError::UnknownOperation),
    }
}

/// An id of an account or an agent: a non-empty string of at most 200 characters.
fn account<'a>(value: &'a Value, name: &'static str) -> Result<&'a str, OperationError> {
    value
        .as_str()
        .filter(|id| !id.is_empty() && id.chars().count() <= 200)
        .ok_or(OperationError::Invalid(name))
}

/// The department of a `group:<department id>` conversation; any other conversation is refused.
fn group(value: &Value) -> Result<&str, OperationError> {
    value
        .as_str()
        .and_then(|c| c.strip_prefix("group:"))
        .filter(|id| !id.is_empty() && id.chars().count() <= 200)
        .ok_or(OperationError::Invalid("conversation"))
}

/// The person's stored account and the company, both read now. A record that cannot be read is
/// `Internal`: the caller waits and asks again, it does not take it for a no.
fn records(who: &Principal, id: &str) -> Result<(Option<Principal>, Company), OperationError> {
    let user = stored_member(id).map_err(|_| OperationError::Internal)?;
    let members = crew_snapshot(&Store::configured())
        .map_err(|_| OperationError::Internal)?
        .map(|crew| crew.members)
        .unwrap_or_default();
    let roster = call(DEPARTMENTS, who, "roster", json!({}), super::resources())
        .map_err(|_| OperationError::Internal)?;
    let record = read_records(&["shared/crew"]).ok_or(OperationError::Internal)?;
    let officer = record
        .values
        .get("shared/crew")
        .and_then(app_platform::documents::officer_of);
    Ok((user, Company::from_records(&members, &roster, officer)))
}

/// `{active: true, owner, name}` for an account of the project, `{active: false}` otherwise.
fn person(user: Option<Principal>) -> Value {
    match user {
        Some(user) => json!({ "active": true, "owner": user.owner, "name": user.name }),
        None => json!({ "active": false }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_is_active_with_the_owner_flag_and_the_name_and_nothing_else() {
        let user = |id: &str, name: &str, owner| Principal {
            id: id.into(),
            name: name.into(),
            email: format!("{id}@example.test"),
            owner,
        };
        assert_eq!(
            person(Some(user("captain", "Ana", true))),
            json!({"active": true, "owner": true, "name": "Ana"})
        );
        // The email (and anything else of the account) never leaves.
        assert_eq!(
            person(Some(user("member-1", "Bo", false))),
            json!({"active": true, "owner": false, "name": "Bo"})
        );
        assert_eq!(person(None), json!({"active": false}));
    }
}
