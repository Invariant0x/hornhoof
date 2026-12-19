//! Subscription limits. The interactive TUI journal carries no rate-limit events and nothing
//! here initiates a request or reads a credential store, so the windows are always unavailable
//! (an honest F66 boundary, see the report).
use serde_json::{Value, json};

pub(super) fn unavailable() -> Value {
    json!({"available":false,"status":"unavailable","windows":[]})
}
