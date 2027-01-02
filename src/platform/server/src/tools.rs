//! What an agent does by calling a function of the ship. A call comes as the agent, the name and the arguments;
//! what the functions are and what they do is their owners' alone (`operations`).
use crate::{
    operations::{self, OperationError},
    ports::{call::Waiting, call::within, ship_vault},
};
use serde_json::{Value, json};
use std::future::Future;

const FAILED: &str = "The ship could not do it.";

/// What an agent is told when it does for a member what is the captain's.
pub const NOT_A_MEMBERS: &str = "A member asked, and this is the captain's.";

/// Whose rights an agent acts with, by the crew's `members` and what `askers` of the mailbox said of its turns:
/// `Some(None)` the captain's, `Some(Some)` that member's, `None` nobody's, for two members or one off the crew.
pub fn rights_of(members: &[Value], askers: &Value) -> Option<Option<String>> {
    let mut asking: Vec<&str> = Vec::new();
    let people = askers["people"].as_array().into_iter().flatten();
    let others = people.filter_map(|p| p["id"].as_str());
    for id in others.filter(|id| *id != "captain") {
        match members.iter().find(|m| m["id"] == id) {
            Some(m) if m["kind"] == "agent" => {}
            Some(m) if m["kind"] == "human" && m["excluded"].is_null() => asking.push(id),
            _ => return None,
        }
    }
    asking.dedup();
    match asking.as_slice() {
        [] => Some(None),
        [one] => Some(Some((*one).to_owned())),
        _ => None,
    }
}

/// Whether `agent` acts with the captain's rights now, by the record `crew` and what the mailbox says of its turns:
/// for a slice that cannot ask the crew's `may` without a ring.
pub fn captains(crew: &str, agent: &str) -> bool {
    let records = crate::documents::read_records(&[crew]);
    let rights = records.and_then(|r| {
        let members = r.values[crew]["members"].as_array()?;
        rights_of(members, &crate::ports::askers::ask(agent)?)
    });
    rights == Some(None)
}

/// What a tool is answered when what it works by is not there.
pub fn not_now() -> Value {
    json!({ "refused": "The ship cannot do it now." })
}

/// The answer of `work`, waited for on the server's runtime: a tool is asked on a blocking thread of it.
pub fn waited(work: impl Future<Output = Value>) -> Value {
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => runtime.block_on(work),
        Err(_) => not_now(),
    }
}

/// The key in the answer of `secret` of the vault.
pub fn key_of(got: Result<Value, OperationError>) -> Option<String> {
    got.ok()?["secret"].as_str().map(str::to_owned)
}

/// Whether the answer of `may` of the crew lets it; no answer does not. The call stays with the slice that asks:
/// the boundary check reads there who calls whom.
pub fn allowed(may: Result<Value, OperationError>) -> bool {
    may.is_ok_and(|said| said["allowed"] == true)
}

/// One call of `agent`. Ok: the words of what was done; Err: the words of why not.
pub async fn call(agent: &str, name: &str, arguments: Value) -> Result<String, String> {
    // On a joined computer the ship is elsewhere: it is asked.
    let far = json!({ "agent": agent, "tool": { "name": name, "arguments": arguments } });
    if let Some(answer) = ship_vault::ask(far) {
        let (_, body) = answer.await;
        return match body["error"].as_str() {
            Some(why) => Err(why.to_owned()),
            None => told(Ok(body)),
        };
    }
    let waiting = Waiting(Default::default());
    let gone = waiting.0.clone();
    let (agent, name) = (agent.to_owned(), name.to_owned());
    let answered =
        tokio::task::spawn_blocking(move || within(gone, || answer(&agent, &name, &arguments)));
    answered.await.unwrap_or_else(|_| Err(FAILED.to_owned()))
}

/// The same, asked here. Blocks: the owner of the tool is asked. An excluded agent does nothing more on the ship.
pub fn answer(agent: &str, name: &str, arguments: &Value) -> Result<String, String> {
    if app_core::exclusion::is_excluded(agent) {
        return told(Err(OperationError::Forbidden));
    }
    told(operations::use_tool(agent, name, arguments.clone()))
}

/// Who asks is not the caller's to say: no argument of these names is taken.
const OF_THE_SERVER: [&str; 2] = ["agent", "from"];

/// The arguments as an owner gets them: every text of theirs without what looks like a secret, but for the fields
/// of `whole`, which go as they were said.
pub(crate) fn cleaned(said: &Value, whole: &[String]) -> Result<Value, OperationError> {
    fn each(value: &Value, clean: &dyn Fn(&str) -> String) -> Value {
        match value {
            Value::String(text) => clean(text).into(),
            Value::Array(list) => list.iter().map(|value| each(value, clean)).collect(),
            Value::Object(map) => map
                .iter()
                .map(|(key, value)| (key.clone(), each(value, clean)))
                .collect::<serde_json::Map<_, _>>()
                .into(),
            other => other.clone(),
        }
    }
    if said.is_null() {
        return Ok(json!({}));
    }
    if OF_THE_SERVER.iter().any(|name| said.get(name).is_some()) {
        return Err(OperationError::Invalid(
            "agent and from are not said by the caller",
        ));
    }
    let clean = |text: &str| app_core::secrets::hide(text, "[private]");
    let mut got = each(said, &clean);
    if let (Value::Object(got), Value::Object(said)) = (&mut got, said) {
        for (key, value) in said.iter().filter(|(key, _)| whole.contains(key)) {
            got.insert(key.clone(), value.clone());
        }
    }
    Ok(got)
}

/// What a tool came to, in words the agent reads.
fn told(came: Result<Value, OperationError>) -> Result<String, String> {
    Err(match &came {
        Ok(said) => match (said["done"].as_str(), said["refused"].as_str()) {
            (Some(done), _) => return Ok(done.to_owned()),
            (None, Some(refused)) => refused.to_owned(),
            (None, None) => FAILED.to_owned(),
        },
        Err(OperationError::UnknownOperation) => "There is no such tool.".to_owned(),
        Err(OperationError::Invalid(field)) => format!("Not accepted: {field}."),
        Err(OperationError::Forbidden) => "You may not do this.".to_owned(),
        Err(_) => FAILED.to_owned(),
    })
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
