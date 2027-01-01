//! The timers an agent set by its core's own `intent.set`: asked of the core it sits at when the page looks, and
//! cancelled there. The ship keeps nothing of them.

use std::{sync::Arc, time::Duration};

use serde_json::{Map, Value, json};
use tokio::{task::JoinSet, time::timeout};

use super::runner::WorkerDispatch;

/// How long the page waits for the cores; all are asked at once, so a silent computer holds it no longer.
const WAIT: Duration = Duration::from_secs(3);

/// The timers of these agents, and which of them could not be asked now.
pub async fn read(core: Arc<dyn WorkerDispatch>, agents: Vec<String>) -> (Vec<Value>, Vec<String>) {
    let mut asked = JoinSet::new();
    for (n, agent) in agents.into_iter().enumerate() {
        let said = core.core("intent.list", json!({ "agent_id": agent }));
        asked.spawn(async move { (n, agent, timeout(WAIT, said).await) });
    }
    let mut answers = asked.join_all().await;
    answers.sort_by_key(|(n, ..)| *n);
    let (mut own, mut unread) = (Vec::new(), Vec::new());
    for (_, agent, said) in answers {
        let Ok(said) = said else {
            unread.push(agent);
            continue;
        };
        match said {
            Ok(list) => {
                let items = list["items"].as_array().into_iter().flatten();
                own.extend(items.map(|item| told(&agent, item)));
            }
            // An agent the core was never told of has set nothing there.
            Err(refused) if refused.code == "not_found" => {}
            Err(_) => unread.push(agent),
        }
    }
    (own, unread)
}

/// What the page is told of one of them.
fn told(agent: &str, item: &Value) -> Value {
    let mut told = Map::new();
    told.insert("agentId".into(), json!(agent));
    let named = [
        ("id", "intent_id"),
        ("text", "text"),
        ("dueAt", "due_at"),
        ("schedule", "schedule"),
    ];
    for (name, of) in named {
        if !item[of].is_null() {
            told.insert(name.into(), item[of].clone());
        }
    }
    Value::Object(told)
}

/// Cancels one at its agent's core. `false`: the core did not take it. One that has already rung is gone anyway.
pub async fn cancel(core: &dyn WorkerDispatch, agent: &str, id: &str) -> bool {
    let body = json!({ "agent_id": agent, "call_id": format!("page-{id}"), "intent_id": id });
    match core.core("intent.cancel", body).await {
        Ok(_) => true,
        Err(refused) => refused.code == "not_found",
    }
}
