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
    /// Present: agents call this operation by itself, as a tool of the ship.
    tool: Option<Tool>,
}

/// How an operation is shown to the agents. The name of the tool is the name of the operation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// Facts for the agent, in English.
    description: String,
    /// The JSON Schema of the arguments: an object.
    input: Value,
    /// An operation of the same owner that answers `{"shown": false}` to an agent the tool is not for. Without
    /// it every agent sees the tool.
    shown: Option<String>,
    /// Its answer carries a secret: the core keeps neither the arguments nor the answer.
    #[serde(default)]
    secret: bool,
    /// The arguments the owner gets as they were said; every other text loses what looks like a secret.
    #[serde(default)]
    whole: Vec<String>,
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
        for (op, tool) in rules
            .iter()
            .filter_map(|(op, r)| Some((op, r.tool.as_ref()?)))
        {
            assert!(
                !tool.description.trim().is_empty() && tool.input["type"] == "object",
                "invalid tool {op}"
            );
            assert!(
                tool.shown.as_ref().is_none_or(|by| rules.contains_key(by)),
                "no operation says who sees {op}"
            );
        }
        Self {
            handler,
            open: None,
            rules,
        }
    }

    /// The names of the operations that are tools.
    pub(crate) fn tool_names(&self) -> impl Iterator<Item = &str> {
        let tools = self.rules.iter().filter(|(_, rule)| rule.tool.is_some());
        tools.map(|(name, _)| name.as_str())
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

/// What a tool is asked and what it is told: the arguments of the agent, and who asks, which no argument can say.
fn by_agent(
    service: &Service,
    agent: &str,
    op: &str,
    mut input: serde_json::Map<String, Value>,
) -> Result<Value, OperationError> {
    input.insert("agent".into(), agent.into());
    let who = crate::documents::crew_principal(agent, agent);
    (service.handler)(&who, op, Value::Object(input))
}

/// Whether the tool is for `agent`: asked for the list and again for a call by name.
fn shown(service: &Service, tool: &Tool, agent: &str) -> bool {
    tool.shown.as_ref().is_none_or(|by| {
        let said = by_agent(service, agent, by, Default::default());
        said.is_ok_and(|said| said["shown"] == true)
    })
}

fn shown_in<'a>(services: impl Iterator<Item = &'a Service>, agent: &str) -> Vec<Value> {
    let mut list = Vec::new();
    for service in services {
        for (name, rule) in &service.rules {
            let Some(tool) = &rule.tool else { continue };
            if shown(service, tool, agent) {
                list.push(serde_json::json!({
                    "name": name, "description": tool.description, "inputSchema": tool.input,
                    "secret": tool.secret,
                }));
            }
        }
    }
    list
}

fn use_in<'a>(
    mut services: impl Iterator<Item = &'a Service>,
    agent: &str,
    name: &str,
    arguments: Value,
) -> Result<Value, OperationError> {
    let found =
        services.find_map(|service| Some((service, service.rules.get(name)?.tool.as_ref()?)));
    // Cleaned before a name that is no tool is answered: what is said of the caller is refused first.
    let whole = found.map_or(&[][..], |(_, tool)| &tool.whole);
    let arguments = crate::tools::cleaned(&arguments, whole)?;
    let (service, tool) = found.ok_or(OperationError::UnknownOperation)?;
    if !shown(service, tool, agent) {
        return Err(OperationError::Forbidden);
    }
    let Value::Object(arguments) = arguments else {
        return Err(OperationError::Invalid("arguments"));
    };
    by_agent(service, agent, name, arguments)
}

/// The tools an agent sees. Blocks: owners are asked.
pub fn tools(agent: &str) -> Vec<Value> {
    shown_in(crate::catalog::get().operation_services(), agent)
}

/// An agent calls a tool. The declaration of the tool is the permission: its owner checks the rest, and answers
/// `{"done": words}` or `{"refused": words}`. Blocks.
pub fn use_tool(agent: &str, name: &str, arguments: Value) -> Result<Value, OperationError> {
    let services = crate::catalog::get().operation_services();
    use_in(services, agent, name, arguments)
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

#[cfg(test)]
#[path = "operations/tests/tools.rs"]
mod tool_tests;
