//! Small helpers of the scenarios that are not about the stand itself: a reach, the owner connecting the app.

use super::super::engine::Reach;
use super::stand::*;
use serde_json::{Value, json};

/// What the agents of `reach` and their orchestrator are, as the company names them.
pub fn reach_of(agents: &[(&str, &str)], orchestrator: Option<&str>) -> Reach {
    Reach {
        agents: agents
            .iter()
            .map(|(id, name)| ((*id).into(), (*name).into()))
            .collect(),
        orchestrator: orchestrator.map(str::to_owned),
    }
}

/// The owner puts a token in, as in the app.
pub async fn put_app(stand: &Stand, token: &str) -> (u16, Value) {
    call(stand, "PUT", "/app", json!({ "token": token }), captain()).await
}

/// The owner connects the app with this token; Slack knows the token.
pub async fn connect_with(stand: &Stand, token: &str) -> (u16, Value) {
    stand.fake.set("auth_test", auth_ok());
    put_app(stand, token).await
}
