//! What `contract/operations.json` lets the agents do.
use super::api;
use app_core::access::Principal;
use app_platform::{documents, operations::OperationError};
use serde_json::{Value, json};

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    let agent = documents::crew_actor(who);
    match op {
        "set_module" => {
            let officer = documents::first_officer("shared/crew");
            let Some(agent) = agent.filter(|a| officer.as_deref() == Some(a)) else {
                return Ok(json!({ "refused": "modules are the first officer's" }));
            };
            if !app_platform::tools::allowed(app_platform::operations::call(
                "shared/crew",
                who,
                "may",
                json!({}),
                super::resources(),
            )) {
                return Ok(json!({ "refused": app_platform::tools::NOT_A_MEMBERS }));
            }
            Ok(api::set(agent, input).unwrap_or_else(|e| json!({ "refused": e.message })))
        }
        _ => Err(OperationError::UnknownOperation),
    }
}
