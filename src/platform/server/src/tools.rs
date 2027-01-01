//! What an agent does by calling a function of the ship. A call comes as the agent, the name and the arguments;
//! what the functions are and what they do is their owners' alone (`operations`).
use crate::{
    operations::{self, OperationError},
    ports::{call::Waiting, call::within, ship_vault},
};
use serde_json::{Value, json};

const FAILED: &str = "The ship could not do it.";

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
