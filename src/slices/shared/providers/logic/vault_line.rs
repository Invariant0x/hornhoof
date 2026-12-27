//! A2: a line of an agent takes keys from the vault. It is told the vault's address and a token of its
//! own in its environment; the token dies with the line. Which keys there are is the vault's; what git of
//! the line is told about the ship's repository is the repository's.
use serde_json::{Value, json};

const VAULT: &str = "shared/vault";
const COPIES: &str = "shared/task-copies";
const REPOSITORY: &str = "shared/repository";
/// F70: the phones give a line a token and an address of their own.
const PHONES: &str = "shared/phones";
/// The files the agent may see, take and hand in.
const FILES: &str = "shared/message-media";
/// F104: the computers the ship has full access to, asked with a token of their own too.
const COMPUTERS: &str = "shared/computer-access";

/// The tests' ship: the address of its repository as the line of an agent is told it.
#[cfg(test)]
pub(super) static ADDRESSES: std::sync::Mutex<std::collections::BTreeMap<String, String>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

fn itself() -> app_core::access::Principal {
    app_platform::documents::crew_principal("providers", "Service")
}

/// The address and the token of a new line, as its owner answered.
fn address(answer: Value) -> Option<(String, String)> {
    let said = |key: &str| answer[key].as_str().map(str::to_owned);
    Some((said("url")?, said("token")?))
}

/// The variables of a line of `agent` for its repository, the department's or else the ship's: the address
/// named for it or, with none, the one kept on the ship; `None` when the ship cannot say. A `peer_` line runs for another computer's ship and
/// is not told of this one's.
fn project(agent: &str) -> Option<Vec<(String, String)>> {
    #[cfg(test)]
    if let Some(url) = ADDRESSES.lock().unwrap().get(agent) {
        return Some(vec![("HORNHOOF_REPOSITORY".into(), url.clone())]);
    }
    let mut env = repository(agent)?;
    if env.iter().any(|(k, _)| k == "HORNHOOF_REPOSITORY") || agent.starts_with("peer_") {
        return Some(env);
    }
    let resources = super::super::resources();
    let asked = json!({ "agent": agent });
    let own = app_platform::operations::call(COPIES, &itself(), "own", asked, resources);
    if let Ok(own) = own {
        let names = [("url", ""), ("branch", "_BRANCH")];
        env.extend(names.into_iter().filter_map(|(key, end)| {
            let value = own[key].as_str()?.to_owned();
            Some((format!("HORNHOOF_REPOSITORY{end}"), value))
        }));
    }
    Some(env)
}

/// What the repository says of a line; none when the ship has no such slice.
fn repository(agent: &str) -> Option<Vec<(String, String)>> {
    let who = itself();
    let resources = super::super::resources();
    let asked = json!({ "agent": agent });
    let answer = app_platform::operations::call(REPOSITORY, &who, "line", asked, resources).ok()?;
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
    phones: Option<(String, String)>,
    files: Option<(String, String)>,
    computers: Option<(String, String)>,
}

impl VaultLine {
    /// None when the vault does not answer: the line runs, and has nothing to take from.
    pub(super) fn open(agent: &str, task: Option<&str>) -> Option<Self> {
        #[cfg(test)]
        if ADDRESSES.lock().unwrap().contains_key(agent) {
            return Some(Self {
                url: String::new(),
                token: String::new(),
                repository: project(agent).unwrap_or_default(),
                phones: None,
                files: None,
                computers: None,
            });
        }
        let asked = json!({ "agent": agent, "task": task });
        let resources = super::super::resources;
        let vault =
            app_platform::operations::call(VAULT, &itself(), "line", asked.clone(), resources());
        let (url, token) = address(vault.ok()?)?;
        let phones =
            app_platform::operations::call(PHONES, &itself(), "line", asked.clone(), resources());
        let files =
            app_platform::operations::call(FILES, &itself(), "line", asked.clone(), resources());
        let computers =
            app_platform::operations::call(COMPUTERS, &itself(), "line", asked, resources());
        Some(Self {
            url,
            token,
            repository: project(agent).unwrap_or_default(),
            phones: phones.ok().and_then(address),
            files: files.ok().and_then(address),
            computers: computers.ok().and_then(address),
        })
    }

    /// Whether the ship's repository is no longer the one the line was started with: an address was named
    /// or taken away meanwhile. An address that cannot be told now says nothing.
    pub(super) fn moved(&self, agent: &str) -> bool {
        project(agent).is_some_and(|now| {
            now.iter().any(|(key, _)| key == "HORNHOOF_REPOSITORY") && now != self.repository
        })
    }

    pub(super) fn env(&self) -> Vec<(String, String)> {
        // Codex hides variables named *TOKEN*, *KEY*, *SECRET* from the commands it runs.
        let mut env = vec![
            ("HORNHOOF_VAULT".into(), self.url.clone()),
            ("HORNHOOF_VAULT_LINE".into(), self.token.clone()),
        ];
        env.extend(self.repository.iter().cloned());
        if let Some((url, token)) = &self.phones {
            env.push(("HORNHOOF_PHONES".into(), url.clone()));
            env.push(("HORNHOOF_PHONES_LINE".into(), token.clone()));
        }
        if let Some((url, token)) = &self.files {
            env.push(("HORNHOOF_FILES".into(), url.clone()));
            env.push(("HORNHOOF_FILES_LINE".into(), token.clone()));
        }
        if let Some((url, token)) = &self.computers {
            env.push(("HORNHOOF_COMPUTERS".into(), url.clone()));
            env.push(("HORNHOOF_COMPUTERS_LINE".into(), token.clone()));
        }
        env
    }
}

impl Drop for VaultLine {
    fn drop(&mut self) {
        // A line that is not told of its end changes nothing here.
        let resources = super::super::resources;
        let end = |token: &str| json!({ "token": token });
        let told = end(&self.token);
        let _ = app_platform::operations::call(VAULT, &itself(), "line_end", told, resources());
        if let Some((_, token)) = &self.phones {
            let told = end(token);
            let _ =
                app_platform::operations::call(PHONES, &itself(), "line_end", told, resources());
        }
        if let Some((_, token)) = &self.files {
            let told = end(token);
            let _ = app_platform::operations::call(FILES, &itself(), "line_end", told, resources());
        }
        if let Some((_, token)) = &self.computers {
            let told = end(token);
            let _ =
                app_platform::operations::call(COMPUTERS, &itself(), "line_end", told, resources());
        }
    }
}
