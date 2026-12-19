//! Operations a slice offers to other slices and to the platform, called by the owner's public ID.
//! A caller never imports the owner: it asks `call(owner, principal, op, input)` and gets a JSON
//! answer or a typed error. The owner registers one handler in the catalog.
use app_core::access::Principal;
use serde_json::Value;

/// One owner's entry point: the principal on whose behalf it runs, the operation name and its input.
pub type Handler = fn(&Principal, &str, Value) -> Result<Value, OperationError>;

#[allow(dead_code)] // Owners add the first operations.
#[derive(Debug, PartialEq, Eq)]
pub enum OperationError {
    /// No slice with that ID registered operations in this build.
    UnknownOwner,
    /// The owner does not offer that operation.
    UnknownOperation,
    /// The input does not satisfy the operation.
    Invalid(&'static str),
    /// The principal may not do this.
    Forbidden,
    /// The owner failed to do it.
    Internal,
}

#[allow(dead_code)] // The first operations are added by their owners.
pub fn call(
    owner: &str,
    principal: &Principal,
    op: &str,
    input: Value,
) -> Result<Value, OperationError> {
    let handler = crate::catalog::get()
        .operation_handler(owner)
        .ok_or(OperationError::UnknownOwner)?;
    handler(principal, op, input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_owner_without_operations_is_unknown() {
        let principal = crate::documents::crew_principal("a", "A");
        assert_eq!(
            call("workspace/nobody", &principal, "x", Value::Null),
            Err(OperationError::UnknownOwner)
        );
    }
}
