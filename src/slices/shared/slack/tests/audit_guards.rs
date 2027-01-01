//! Guard and reset regression tests from the shared/slack audit.

use super::stand::*;
use serde_json::Value;

#[tokio::test]
async fn disconnect_resets_token_revoked_status_to_idle() {
    let stand = Stand::new();
    stand.connect_app();
    stand.engine.set_status("token_revoked");
    let (code, _) = call(&stand, "DELETE", "/app", Value::Null, captain()).await;
    assert_eq!(code, 200);
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    assert_eq!(shown["status"], "idle");
}
