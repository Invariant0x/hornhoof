//! What `contract/operations.json` lets other slices ask.
use app_core::access::Principal;
use app_platform::operations::{OperationError, text};
use serde_json::{Value, json};

use super::api::{declare, screen, ways};

pub(super) fn handle(_: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    let agent = text(&input["agent"], "agent")?;
    let ways = ways::ours();
    let said = match op {
        "declare" => declare::declare(ways, agent).map(|()| json!({})),
        "screen" => screen::screen(ways, agent),
        "type" => screen::typed(ways, agent, &input),
        _ => return Err(OperationError::UnknownOperation),
    };
    Ok(said.unwrap_or_else(|refused| json!({ "refused": refused })))
}
