//! What `contract/operations.json` lets be asked: the tools of the agents, the key the owner names, and the
//! taking of an agent on another computer through the machines.
use super::api;
use app_core::access::Principal;
use app_platform::{operations::OperationError, tools};
use serde_json::{Value, json};

pub(super) fn handle(_who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    let word = |key: &str| input[key].as_str().filter(|w| !w.is_empty());
    match op {
        "list_keys" => Ok(api::keys()),
        "save_key" => {
            let agent = word("agent").ok_or(OperationError::Invalid("agent"))?;
            // Changing a kept key is the captain's. Crew's `may` is not asked: crew reaches the vault through
            // the repository.
            if word("of").is_some() && !tools::captains("shared/crew", agent) {
                return Ok(json!({ "refused": tools::NOT_A_MEMBERS }));
            }
            Ok(api::save_key(agent, &input))
        }
        "take_key" | "agent" => {
            let agent = word("agent").ok_or(OperationError::Invalid("agent"))?;
            let name = word("name").ok_or(OperationError::Invalid("name"))?;
            let reason = word("reason").unwrap_or_default();
            Ok(match op {
                "agent" => api::asked(agent, word("task").map(str::to_owned), name, reason),
                _ => api::take_key(agent, name, reason),
            })
        }
        "secret" => {
            let entry = word("entry").ok_or(OperationError::Invalid("entry"))?;
            let reason = word("reason").ok_or(OperationError::Invalid("reason"))?;
            api::secret_for_owner(entry, reason).ok_or(OperationError::Invalid("entry"))
        }
        "entry" => {
            let name = word("name").ok_or(OperationError::Invalid("name"))?;
            Ok(json!({ "id": api::entry_id(name) }))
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
