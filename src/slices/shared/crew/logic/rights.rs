//! Whose rights an agent acts with: the captain's, unless another person aboard has a letter in the turn now at
//! work. Then that person's own: they hire and move what is theirs, and nothing else.

use app_core::access::Principal;
use app_platform::{documents, operations, operations::OperationError, tools::rights_of};
use serde_json::{Value, json};

/// [`rights_of`] with the askers the mailbox tells: the one check of every tool that takes a person's right.
pub(in super::super) fn of(
    who: &Principal,
    crew: &Value,
) -> Result<Option<Option<String>>, OperationError> {
    let ask = json!({ "agent": documents::crew_actor(who) });
    let from = super::super::resources();
    let said = operations::call("shared/inbox", who, "askers", ask, from)?;
    let members = crew["members"].as_array().map_or(&[][..], Vec::as_slice);
    Ok(rights_of(members, &said))
}

/// Whether the agent acts with the captain's rights now.
pub(in super::super) fn captains(who: &Principal, crew: &Value) -> Result<bool, OperationError> {
    Ok(of(who, crew)? == Some(None))
}

/// The operation `may`, for the tools of other slices.
pub(in super::super) fn may(who: &Principal) -> Result<Value, OperationError> {
    let records = documents::read_records(&["shared/crew"]).ok_or(OperationError::Internal)?;
    let crew = records
        .values
        .get("shared/crew")
        .ok_or(OperationError::Internal)?;
    Ok(json!({ "allowed": captains(who, crew)? }))
}
