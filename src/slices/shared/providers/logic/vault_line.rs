//! A2: a line of an agent takes keys from the vault. It is told the vault's address and a token of its
//! own in its environment; the token dies with the line. Which keys there are is the vault's; what git of
//! the line is told about the ship's repository is the repository's.
use serde_json::{Value, json};

const VAULT: &str = "shared/vault";
const REPOSITORY: &str = "shared/repository";

fn itself() -> app_core::access::Principal {
    app_platform::documents::crew_principal("providers", "Service")
}

fn vault(op: &str, input: Value) -> Option<Value> {
    app_platform::operations::call(VAULT, &itself(), op, input, super::super::resources()).ok()
}

/// The variables of a line for the ship's repository; none when the ship has none.
fn repository() -> Option<Vec<(String, String)>> {
    let who = itself();
    let resources = super::super::resources();
    let answer =
        app_platform::operations::call(REPOSITORY, &who, "line", json!({}), resources).ok()?;
    let env = answer["env"].as_object()?.iter();
    Some(
        env.filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect(),
    )
}

pub(super) struct VaultLine {
    url: String,
    token: String,
    repository: Vec<(String, String)>,
}

impl VaultLine {
    /// None when the vault does not answer: the line runs, and has nothing to take from.
    pub(super) fn open(agent: &str, task: Option<&str>) -> Option<Self> {
        let answer = vault("line", json!({ "agent": agent, "task": task }))?;
        Some(Self {
            url: answer["url"].as_str()?.to_owned(),
            token: answer["token"].as_str()?.to_owned(),
            repository: repository().unwrap_or_default(),
        })
    }

    pub(super) fn env(&self) -> Vec<(String, String)> {
        // Codex hides variables named *TOKEN*, *KEY*, *SECRET* from the commands it runs.
        let mut env = vec![
            ("HORNHOOF_VAULT".into(), self.url.clone()),
            ("HORNHOOF_VAULT_LINE".into(), self.token.clone()),
        ];
        env.extend(self.repository.iter().cloned());
        env
    }
}

impl Drop for VaultLine {
    fn drop(&mut self) {
        vault("line_end", json!({ "token": self.token }));
    }
}
