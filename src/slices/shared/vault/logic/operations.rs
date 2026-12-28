//! What `contract/operations.json` lets other slices ask: the key the owner names is taken, and an agent
//! on another computer takes through the machines.
use super::api;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Value, json};

pub(super) fn handle(_who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    let word = |key: &str| input[key].as_str().filter(|w| !w.is_empty());
    match op {
        "agent" => {
            let agent = word("agent").ok_or(OperationError::Invalid("agent"))?;
            let task = word("task").map(str::to_owned);
            let reason = word("reason").unwrap_or_default();
            let notes = input.get("notes");
            Ok(api::asked(agent, task, word("name"), reason, notes))
        }
        "secret" => {
            let entry = word("entry").ok_or(OperationError::Invalid("entry"))?;
            let reason = word("reason").ok_or(OperationError::Invalid("reason"))?;
            api::secret_for_owner(entry, reason).ok_or(OperationError::Invalid("entry"))
        }
        "names" => {
            let text = input["text"].as_str();
            let text = text.ok_or(OperationError::Invalid("text"))?;
            let said = api::named(text).ok_or(OperationError::Internal)?;
            Ok(json!({ "text": said }))
        }
        _ => Err(OperationError::Invalid("operation")),
    }
}
