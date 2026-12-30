//! The variables of an agent's terminal: what `shared/repository` says of its commits and its repository, and
//! the addresses of what it may ask the ship, each with the file that holds the token of its line.
use app_platform::{access::lines, documents, operations::call};
use serde_json::{Map, Value, json};

use super::super::resources;

pub(super) fn ours(agent: &str) -> Value {
    let who = documents::crew_principal("terminals", "Service");
    let asked = || json!({ "agent": agent });
    let repository = call("shared/repository", &who, "line", asked(), resources()).ok();
    let kept = || call("shared/task-copies", &who, "own", asked(), resources()).ok();
    of(agent, repository, kept, lines::ship().open(agent, None))
}

/// A repository with no address is the one the ship keeps: `kept` names it, and makes it when there is none.
/// An agent lent to another ship (`peer_`) is not told of this one's repository.
fn of(
    agent: &str,
    repository: Option<Value>,
    kept: impl FnOnce() -> Option<Value>,
    line: Option<Value>,
) -> Value {
    let said = repository.as_ref().and_then(|r| r["env"].as_object().cloned());
    let mut env: Map<String, Value> = said.unwrap_or_default();
    if agent.starts_with("peer_") {
        env.retain(|name, _| !name.starts_with("HORNHOOF_REPOSITORY"));
    } else if repository.is_some() && !env.contains_key("HORNHOOF_REPOSITORY") {
        let kept = kept().unwrap_or_default();
        for (key, end) in [("url", ""), ("branch", "_BRANCH")] {
            if kept[key].is_string() {
                env.insert(format!("HORNHOOF_REPOSITORY{end}"), kept[key].clone());
            }
        }
    }
    if let Some(line) = line {
        let url = line["url"].as_str().unwrap_or_default();
        let served = line["served"].as_array().into_iter().flatten();
        for name in served.filter_map(Value::as_str) {
            let variable = format!("HORNHOOF_{}", name.to_uppercase());
            env.insert(format!("{variable}_LINE_FILE"), line["file"].clone());
            env.insert(variable, json!(format!("{url}/{name}")));
        }
    }
    Value::Object(env)
}

#[cfg(test)]
#[path = "../tests/environment_tests.rs"]
mod tests;
