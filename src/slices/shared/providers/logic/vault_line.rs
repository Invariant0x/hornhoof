//! A2: a line of an agent asks the ship for keys, phones, files and computers. It is told the address of each
//! and the token of its line in its environment; the token lasts while the agent does. What git of the line
//! is told about the ship's repository is the repository's.
use serde_json::{Value, json};

const COPIES: &str = "shared/task-copies";
const REPOSITORY: &str = "shared/repository";

/// The tests' ship: the address of its repository as the line of an agent is told it.
#[cfg(test)]
pub(super) static ADDRESSES: std::sync::Mutex<std::collections::BTreeMap<String, String>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

fn itself() -> app_core::access::Principal {
    app_platform::documents::crew_principal("providers", "Service")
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

type Pairs = Vec<(String, String)>;

/// The same for a turn of the core's program: the variables of the addresses and of the repository, and the
/// variables whose values the program reads from a file, the token of the line.
pub(super) fn of_program(agent: &str, task: Option<&str>) -> (Pairs, Pairs) {
    let mut env = project(agent).unwrap_or_default();
    let mut secrets = Vec::new();
    if let Some(said) = app_platform::access::lines::ship().open(agent, task) {
        for (variable, address) in addresses(&said) {
            let file = said["file"].as_str().unwrap_or_default().to_owned();
            secrets.push((format!("{variable}_LINE"), file));
            env.push((variable, address));
        }
    }
    (env, secrets)
}

/// The variable and the address of everything a line may ask.
fn addresses(said: &Value) -> impl Iterator<Item = (String, String)> {
    let url = said["url"].as_str().unwrap_or_default();
    let served = said["served"].as_array().into_iter().flatten();
    served.filter_map(Value::as_str).map(move |name| {
        let variable = format!("HORNHOOF_{}", name.to_uppercase());
        (variable, format!("{url}/{name}"))
    })
}

pub(super) struct VaultLine {
    /// The addresses of the line and its token, by the names the agent is told.
    line: Vec<(String, String)>,
    repository: Vec<(String, String)>,
}

impl VaultLine {
    /// None when the ship has no line to give: the agent runs, and has nothing to ask.
    pub(super) fn open(agent: &str, task: Option<&str>) -> Option<Self> {
        #[cfg(test)]
        if ADDRESSES.lock().unwrap().contains_key(agent) {
            return Some(Self {
                line: Vec::new(),
                repository: project(agent).unwrap_or_default(),
            });
        }
        let said = app_platform::access::lines::ship().open(agent, task)?;
        let token = said["token"].as_str()?;
        // Codex hides variables named *TOKEN*, *KEY*, *SECRET* from the commands it runs.
        let line = addresses(&said).flat_map(|(variable, address)| {
            let token = (format!("{variable}_LINE"), token.to_owned());
            [(variable, address), token]
        });
        Some(Self {
            line: line.collect(),
            repository: project(agent).unwrap_or_default(),
        })
    }

    pub(super) fn env(&self) -> Vec<(String, String)> {
        [self.line.as_slice(), &self.repository].concat()
    }
}
