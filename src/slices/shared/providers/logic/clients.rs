//! The programs of the agents. The core brings, checks and keeps them; the page is told how that stands.
use super::{core::Core, signin::No};
use app_platform::aicore::Refused;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::collections::HashMap;
use tokio::task::JoinHandle;

const PROGRAMS: [&str; 5] = ["claude", "codex", "kimi", "opencode", "antigravity"];
const FAILED: &str = "client_update_failed";

/// The programs the core was asked to bring for a sign-in, until the page has heard what came of it.
#[derive(Default)]
pub(super) struct Coming(HashMap<&'static str, JoinHandle<Result<Value, Refused>>>);

impl Coming {
    /// `None`: the program is there. Else what the page shows while it comes; a failure is told once, and the next
    /// press tries again.
    pub(super) async fn wait(
        &mut self,
        core: &Core,
        program: &'static str,
    ) -> Result<Option<Value>, No> {
        if self.0.get(program).is_some_and(JoinHandle::is_finished)
            && let Some(done) = self.0.remove(program)
            && !matches!(done.await, Ok(Ok(_)))
        {
            let why = "Could not download the provider's program. Try again.";
            return Err(No::coded(StatusCode::BAD_GATEWAY, why, FAILED));
        }
        let asked = json!({ "program": program });
        let now = core("client.status", asked.clone()).await?;
        if matches!(now["status"].as_str(), Some("ready" | "external")) {
            return Ok(None);
        }
        let bring = || tokio::spawn(core("client.update", asked));
        self.0.entry(program).or_insert_with(bring);
        Ok(Some(json!({ "status": "fetching", "client": program, "version": now["version"] })))
    }
}

/// The rows of `ClientVersion`. A newer version comes with the core, so none is ever offered.
pub(super) async fn versions(core: &Core) -> Result<Value, Refused> {
    let mut rows = Vec::new();
    for program in PROGRAMS {
        let now = core("client.status", json!({ "program": program })).await?;
        let (state, there) = match now["status"].as_str() {
            Some("ready" | "unchecked" | "external") => ("current", true),
            Some("failed") => ("failed", false),
            Some("missing") => ("current", false),
            _ => ("downloading", false),
        };
        rows.push(json!({
            "client": program,
            "inUse": now["version"].as_str().filter(|_| there),
            "available": null,
            "state": state,
            "error": (state == "failed").then_some(FAILED),
        }));
    }
    Ok(json!({ "clients": rows }))
}

#[cfg(test)]
#[path = "../tests/clients_tests.rs"]
mod tests;
