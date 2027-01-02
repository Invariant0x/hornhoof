//! What came from outside to a connection of the core: the slice that made the connection takes it.

use serde_json::{Value, json};
use std::{future::Future, pin::Pin, sync::RwLock};

/// Whether the ship accepted an event or refused it for good; `None`: not now, and the core gives it again.
pub type Taken = Pin<Box<dyn Future<Output = Option<bool>> + Send>>;

type Take = fn(Value) -> Taken;
static TAKERS: RwLock<Vec<(&str, Take)>> = RwLock::new(Vec::new());

/// `take` gets each event of the connections named `<kind>-…`.
pub fn on_inbound(kind: &'static str, take: Take) {
    if let Ok(mut takers) = TAKERS.write() {
        takers.push((kind, take));
    }
}

pub(super) async fn take(event: Value) -> Value {
    let connection = event["connection_id"].as_str().unwrap_or_default();
    let kind = connection.split('-').next().unwrap_or_default();
    let take = TAKERS.read().ok().and_then(|takers| {
        let found = takers.iter().find(|(of, _)| *of == kind);
        found.map(|(_, take)| *take)
    });
    let accepted = match take {
        Some(take) => take(event).await,
        None => None,
    };
    match accepted {
        Some(true) => json!({ "result": { "status": "accepted" } }),
        Some(false) => json!({ "result": { "status": "rejected" } }),
        None => json!({ "error": { "code": "unavailable", "retryable": true } }),
    }
}
