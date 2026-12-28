//! Server startup hook for shared/schedules: the staff from the platform, the mailbox of
//! shared/inbox through its operations, and the one scheduling loop.

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::api::{Mailbox, WorkerDispatch, WorkerInfo};

impl WorkerDispatch for app_platform::work::Dispatch {
    fn staff(&self) -> Result<Vec<WorkerInfo>, StatusCode> {
        app_platform::work::Dispatch::staff(self)
    }
}

struct LiveMailbox;

fn inbox(op: &str, input: Value) -> Option<Value> {
    let service = app_platform::documents::crew_principal("schedules", "Schedules");
    app_platform::operations::call("shared/inbox", &service, op, input, super::resources()).ok()
}

impl Mailbox for LiveMailbox {
    fn send(&self, agent: &str, id: &str, text: &str) -> bool {
        inbox("send", json!({"agent": agent, "id": id, "text": text})).is_some()
    }

    fn state(&self, agent: &str, id: &str) -> Option<String> {
        let asked = inbox("answer", json!({"agent": agent, "requestIds": [id]}))?;
        let answer = &asked["answers"][0];
        // `absent` and `gone` alike: the mailbox no longer holds it.
        let state = match answer["state"].as_str()? {
            "waiting" => "pending",
            "completed" => "completed",
            _ => "absent",
        };
        Some(state.to_owned())
    }
}

pub(super) fn start(worker: app_platform::work::Dispatch) {
    app_platform::ports::timers::give(super::api::set);
    super::api::start_live(Arc::new(worker), Arc::new(LiveMailbox));
}
