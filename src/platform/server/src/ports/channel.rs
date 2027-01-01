//! What both messengers ask the core about their connection and what they handed to it.

use super::company::Fut;
use crate::aicore::{Refused, handed};
use serde_json::{Value, json};
use std::sync::Arc;

/// One request to the core: the operation and its body.
pub type Core =
    Arc<dyn Fn(&'static str, Value) -> Fut<'static, Result<Value, Refused>> + Send + Sync>;

/// How many of the latest lines, letters or reactions of a chat a messenger still remembers.
const KEPT: usize = 100;

/// Adds `item` to what is remembered and lets go of the oldest beyond [`KEPT`].
pub fn keep_latest<T>(list: &mut Vec<T>, item: T) {
    list.push(item);
    list.drain(..list.len().saturating_sub(KEPT));
}

/// Whether an [`outcome`] says that the messenger would not take the send.
pub fn turned_down(said: &Value) -> bool {
    matches!(said["status"].as_str(), Some("rejected" | "unsupported"))
}

/// One question to the adapter of a connection. `request` names it: under the same id the core gives the former
/// answer.
pub async fn manage(
    core: &Core,
    connection: &str,
    revision: &Value,
    request: &str,
    action: &str,
    args: Value,
) -> Result<Value, Refused> {
    let asked = json!({
        "connection_id": connection,
        "revision": revision,
        "request_id": request,
        "action": action,
        "args": args,
    });
    core("channel.manage", asked).await
}

/// How a connection stands at the core; `None`: the core does not say.
pub async fn standing(core: &Core, connection: &str) -> Option<Value> {
    let asked = json!({ "connection_id": connection });
    core("channel.status", asked).await.ok()
}

/// What the core was told by the messenger about one send. `Some(None)`: it will never say; `None`: ask again.
pub async fn receipt(
    core: &Core,
    connection: &str,
    sender: &str,
    key: &str,
) -> Option<Option<Value>> {
    let said = outcome(core, connection, sender, key).await?;
    Some(said.map(|mut said| said["receipt"].take()))
}

/// The whole of what became of a send: its `status`, the `reason` of a refusal and the `receipt`. `None`s as in
/// [`receipt`].
pub async fn outcome(
    core: &Core,
    connection: &str,
    sender: &str,
    key: &str,
) -> Option<Option<Value>> {
    let asked = json!({
        "connection_id": connection,
        "agent_id": sender,
        "outgoing_id": key,
    });
    match core("channel.status", asked).await {
        Ok(said) => Some(Some(said)),
        // A send the core does not know was never taken.
        Err(refused) if refused.code == "not_found" => Some(None),
        Err(refused) => handed(Err(refused)).map(|()| None),
    }
}

/// Whether a send that has ended was turned down; `Some(None)`: it has not ended, or the core says `unknown`, as it
/// does while it sends. `None` as in [`receipt`].
pub async fn refused(
    core: &Core,
    connection: &str,
    sender: &str,
    key: &str,
) -> Option<Option<bool>> {
    Some(match outcome(core, connection, sender, key).await? {
        Some(said) if turned_down(&said) => Some(true),
        Some(said) if said["status"] != "sent" => None,
        _ => Some(false),
    })
}

/// The number of the next change of a connection: the core takes no smaller one.
pub async fn revision(core: &Core, connection: &str) -> Result<u64, Refused> {
    let asked = json!({ "connection_id": connection });
    match core("channel.status", asked).await {
        Ok(state) => Ok(state["revision"].as_u64().unwrap_or_default() + 1),
        Err(refused) if refused.code == "not_found" => Ok(1),
        Err(refused) => Err(refused),
    }
}

/// Takes a connection off the core, which forgets what it was given.
pub async fn disconnect(core: &Core, connection: &str) -> Result<(), Refused> {
    let revision = revision(core, connection).await?;
    if revision == 1 {
        return Ok(());
    }
    let asked = json!({ "connection_id": connection, "revision": revision });
    core("channel.disconnect", asked).await.map(drop)
}

/// The connection an event is taken on, or what the core is told at once. A pause holds the event there, before
/// any of its files is kept or a word is said; without a connection of its own it is not given again.
pub fn inbound(
    connection: Option<String>,
    event: &Value,
    paused: bool,
) -> Result<String, Option<bool>> {
    let connection = connection.ok_or(Some(false))?;
    if paused {
        return Err(None);
    }
    match event["connection_id"] == connection.as_str() {
        true => Ok(connection),
        false => Err(Some(false)),
    }
}
