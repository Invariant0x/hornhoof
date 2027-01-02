//! Server startup hook for shared/schedules: the staff from the platform, the mailbox of
//! shared/inbox through its operations, and the one scheduling loop.

use std::sync::Arc;

use app_platform::aicore::Said;
use axum::http::StatusCode;
use serde_json::{Value, json};

use super::api::{Mailbox, WorkerDispatch, WorkerInfo};

impl WorkerDispatch for app_platform::work::Dispatch {
    fn staff(&self) -> Result<Vec<WorkerInfo>, StatusCode> {
        app_platform::work::Dispatch::staff(self)
    }

    fn core(&self, op: &'static str, body: Value) -> Said {
        Box::pin(app_platform::aicore::ask(op, body))
    }
}

struct LiveMailbox;

fn inbox(op: &str, input: Value) -> Option<Value> {
    let service = app_platform::documents::crew_principal("schedules", "Schedules");
    app_platform::operations::call("shared/inbox", &service, op, input, super::resources()).ok()
}

impl Mailbox for LiveMailbox {
    fn send(&self, agent: &str, id: &str, text: &str) -> bool {
        inbox("send", json!({"to": [agent], "id": id, "text": text})).is_some()
    }

    fn unread(&self, agent: &str, id: &str) -> Option<bool> {
        let asked = inbox(
            "unread",
            json!({"from": "schedules", "to": agent, "id": id}),
        )?;
        asked["unread"].as_bool()
    }
}

pub(super) fn start(worker: app_platform::work::Dispatch) {
    super::api::start_live(Arc::new(worker), Arc::new(LiveMailbox));
}
