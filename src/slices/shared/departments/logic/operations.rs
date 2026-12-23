//! What the departments slice offers to other slices (see `contract/operations.json`), read only:
//! whether a repository is allowed to a department (`repository_of`), who is in each
//! department's group (`roster`, for membership and inbox groups), and only which group
//! conversations there are (`conversations`, for the slices of outside services).

use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::Value;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    match op {
        "repository_of" => {
            let department = id(&input["departmentId"], "departmentId")?;
            let repository = id(&input["repositoryId"], "repositoryId")?;
            super::api::repository_of(department, repository).ok_or(OperationError::Internal)
        }
        // Any signed-in principal sees every group (inbox filters by personIds itself); no id, no roster.
        "roster" if who.id.trim().is_empty() => Err(OperationError::Forbidden),
        "roster" => super::api::roster().ok_or(OperationError::Internal),
        "conversations" if who.id.trim().is_empty() => Err(OperationError::Forbidden),
        "conversations" => super::api::conversations().ok_or(OperationError::Internal),
        _ => Err(OperationError::UnknownOperation),
    }
}

fn id<'a>(value: &'a Value, name: &'static str) -> Result<&'a str, OperationError> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 120)
        .ok_or(OperationError::Invalid(name))
}
