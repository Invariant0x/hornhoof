//! Optional server startup hook for workspace/schedules.
//!
//! Connects the slice to `app_platform::work::Dispatch` and spawns the single
//! asynchronous scheduling loop once during real server startup.

use std::{future::Future, pin::Pin, sync::Arc};

use axum::http::StatusCode;
use serde_json::Value;

use super::api::{WorkerDispatch, WorkerInfo};

struct LiveDispatch(app_platform::work::Dispatch);

impl WorkerDispatch for LiveDispatch {
    fn staff(&self) -> Result<Vec<WorkerInfo>, StatusCode> {
        self.0.staff().map(|workers| {
            workers
                .into_iter()
                .map(|w| WorkerInfo {
                    id: w.id,
                    name: w.name,
                    role: w.role,
                    binding: w.binding,
                    skills: w.skills,
                })
                .collect()
        })
    }

    fn ask<'a>(
        &'a self,
        agent: &'a str,
        binding: &'a str,
        order: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, StatusCode>> + Send + 'a>> {
        Box::pin(self.0.ask(agent, binding, order))
    }

    fn inspect<'a>(
        &'a self,
        agent: &'a str,
        binding: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Value, StatusCode>> + Send + 'a>> {
        Box::pin(self.0.inspect(agent, binding))
    }
}

pub(super) fn start(worker: app_platform::work::Dispatch) {
    super::api::start_live(Arc::new(LiveDispatch(worker)));
}
