//! Operations a slice offers to other slices and to the platform, called by the owner's public ID.
//! The host binds the caller's identity to its resources, outside the request and its payload.
//! Each owner declares who may reach each operation. Its handler still checks the person's rights.
use crate::{
    documents::crew_actor,
    resources::{Lent, Resources},
};
use app_core::{FeatureId, access::Principal};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// One owner's entry point: the principal on whose behalf it runs, the operation name and its input.
pub type Handler = fn(&Principal, &str, Value) -> Result<Value, OperationError>;

/// A held folder is separate from JSON and can never be opened by trusting a path in a reply.
pub type OpenHandler = fn(&Principal, &str, Value) -> Result<Lent, OperationError>;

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

/// A field of an operation's input that must be a text with something in it.
pub fn text<'a>(value: &'a Value, field: &'static str) -> Result<&'a str, OperationError> {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(OperationError::Invalid(field))
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Output {
    #[default]
    Json,
    Dir,
}

#[derive(Deserialize)]
struct Rule {
    #[serde(default)]
    returns: Output,
    callers: Vec<String>,
    #[serde(default, rename = "serviceActors")]
    service_actors: BTreeMap<String, String>,
}

impl Rule {
    fn permits(&self, from: &str, person: &Principal) -> bool {
        if !self.callers.iter().any(|id| id == from) {
            return false;
        }
        let actor = crew_actor(person);
        match self.service_actors.get(from) {
            Some(id) => !person.owner && actor == Some(id.as_str()),
            None => !self
                .service_actors
                .values()
                .any(|id| actor == Some(id.as_str())),
        }
    }
}

/// The catalog entry for one owner. Rules and handler travel together.
pub struct Service {
    handler: Handler,
    open: Option<OpenHandler>,
    rules: BTreeMap<String, Rule>,
}

impl Service {
    /// Called by the generated host with the owner's checked-in contract, never with a request.
    pub fn new(handler: Handler, manifest: &str) -> Self {
        let rules: BTreeMap<String, Rule> =
            serde_json::from_str(manifest).expect("invalid operation contract");
        for (op, rule) in &rules {
            assert!(
                !rule.callers.is_empty()
                    && rule.callers.iter().all(|id| FeatureId::parse(id).is_some())
                    && rule
                        .service_actors
                        .iter()
                        .all(|(id, name)| { rule.callers.contains(id) && !name.trim().is_empty() }),
                "invalid callers of {op}"
            );
        }
        Self {
            handler,
            open: None,
            rules,
        }
    }

    /// Installed only when the owner declared a directory operation.
    pub fn with_open(mut self, open: OpenHandler) -> Self {
        assert!(self.rules.values().any(|rule| rule.returns == Output::Dir));
        self.open = Some(open);
        self
    }

    fn authorize(
        &self,
        from: &Resources,
        person: &Principal,
        op: &str,
        output: Output,
    ) -> Result<(), OperationError> {
        let rule = self
            .rules
            .get(op)
            .filter(|rule| rule.returns == output)
            .ok_or(OperationError::UnknownOperation)?;
        if !rule.permits(from.slice(), person) {
            return Err(OperationError::Forbidden);
        }
        Ok(())
    }
}

pub fn call(
    owner: &str,
    principal: &Principal,
    op: &str,
    input: Value,
    from: &Resources,
) -> Result<Value, OperationError> {
    let service = crate::catalog::get()
        .operation_service(owner)
        .ok_or(OperationError::UnknownOwner)?;
    service.authorize(from, principal, op, Output::Json)?;
    (service.handler)(principal, op, input)
}

/// The owner returns its own held subfolder. The grant comes only from the generated host.
pub fn open(
    owner: &str,
    principal: &Principal,
    op: &str,
    input: Value,
    from: &Resources,
) -> Result<Lent, OperationError> {
    let service = crate::catalog::get()
        .operation_service(owner)
        .ok_or(OperationError::UnknownOwner)?;
    let handler = service.open.ok_or(OperationError::UnknownOwner)?;
    service.authorize(from, principal, op, Output::Dir)?;
    handler(principal, op, input)
}

#[cfg(test)]
#[path = "operations/tests/open.rs"]
pub(crate) mod open_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_owner_without_operations_is_unknown() {
        let principal = crate::documents::crew_principal("a", "A");
        assert_eq!(
            call(
                "shared/nobody",
                &principal,
                "x",
                Value::Null,
                &Resources::new("shared/x", &[], &[])
            ),
            Err(OperationError::UnknownOwner)
        );
    }

    #[test]
    fn the_grant_and_the_service_account_must_both_match() {
        let port = Service::new(
            |_, _, _| panic!("the policy check never runs the owner"),
            r#"{"list": {"callers":["shared/local","shared/bridge"],"serviceActors":{"shared/bridge":"relay"}}}"#,
        );
        let local = Resources::new("shared/local", &[], &[]);
        let foreign = Resources::new("directions/example/local", &[], &[]);
        let bridge = Resources::new("shared/bridge", &[], &[]);
        let agent = crate::documents::crew_principal("agent", "Agent");
        let mut relay = crate::documents::crew_principal("relay", "Service");
        let no = Err(OperationError::Forbidden);
        assert_eq!(port.authorize(&local, &agent, "list", Output::Json), Ok(()));
        assert_eq!(port.authorize(&foreign, &agent, "list", Output::Json), no);
        assert_eq!(port.authorize(&local, &relay, "list", Output::Json), no);
        assert_eq!(port.authorize(&bridge, &agent, "list", Output::Json), no);
        assert_eq!(
            port.authorize(&bridge, &relay, "list", Output::Json),
            Ok(())
        );
        assert_eq!(
            port.authorize(&bridge, &relay, "other", Output::Json),
            Err(OperationError::UnknownOperation)
        );
        relay.owner = true;
        assert_eq!(port.authorize(&bridge, &relay, "list", Output::Json), no);
    }

    #[test]
    #[should_panic(expected = "invalid operation contract")]
    fn prose_alone_cannot_grant_access() {
        Service::new(|_, _, _| Ok(Value::Null), r#"{"list":{"caller":"any"}}"#);
    }
}
