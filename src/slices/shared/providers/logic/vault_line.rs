//! A2: a line of an agent takes keys from the vault. It is told the vault's address and a token of its
//! own in its environment; the token dies with the line. Which keys there are is the vault's; what git of
//! the line is told about the ship's repository is the repository's.
use serde_json::{Value, json};

const VAULT: &str = "shared/vault";
const REPOSITORY: &str = "shared/repository";
/// F70: the phones give a line a token and an address of their own.
const PHONES: &str = "shared/phones";
/// The files the agent may see, take and hand in.
const FILES: &str = "shared/message-media";

fn itself() -> app_core::access::Principal {
    app_platform::documents::crew_principal("providers", "Service")
}

/// The address and the token of a new line, as its owner answered.
fn address(answer: Value) -> Option<(String, String)> {
    let said = |key: &str| answer[key].as_str().map(str::to_owned);
    Some((said("url")?, said("token")?))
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
    phones: Option<(String, String)>,
    files: Option<(String, String)>,
}

/// The mark of the task the running turn is about: an agent's line told of no task works with it (a client's
/// session keeps the line it was started with over many turns). Taken away when the turn ends, however it does.
pub(super) struct OnTask(String);

impl OnTask {
    /// None for a turn without a task. Without an answer the files go to the agent's own talk.
    pub(super) fn mark(agent: &str, task: Option<&str>) -> Option<Self> {
        tell_task(agent, Some(task?));
        Some(Self(agent.to_owned()))
    }
}

impl Drop for OnTask {
    fn drop(&mut self) {
        tell_task(&self.0, None);
    }
}

fn tell_task(agent: &str, task: Option<&str>) {
    let asked = json!({ "agent": agent, "task": task });
    let resources = super::super::resources();
    let _ = app_platform::operations::call(FILES, &itself(), "on", asked, resources);
}

impl VaultLine {
    /// None when the vault does not answer: the line runs, and has nothing to take from.
    pub(super) fn open(agent: &str, task: Option<&str>) -> Option<Self> {
        let asked = json!({ "agent": agent, "task": task });
        let resources = super::super::resources;
        let vault =
            app_platform::operations::call(VAULT, &itself(), "line", asked.clone(), resources());
        let (url, token) = address(vault.ok()?)?;
        let phones =
            app_platform::operations::call(PHONES, &itself(), "line", asked.clone(), resources());
        let files = app_platform::operations::call(FILES, &itself(), "line", asked, resources());
        Some(Self {
            url,
            token,
            repository: repository().unwrap_or_default(),
            phones: phones.ok().and_then(address),
            files: files.ok().and_then(address),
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
        env
    }
}

impl Drop for VaultLine {
    fn drop(&mut self) {
        let resources = super::super::resources;
        // A line that is not told of its end changes nothing here.
        let _ = app_platform::operations::call(
            VAULT,
            &itself(),
            "line_end",
            json!({ "token": self.token }),
            resources(),
        );
        if let Some((_, token)) = &self.phones {
            let _ = app_platform::operations::call(
                PHONES,
                &itself(),
                "line_end",
                json!({ "token": token }),
                resources(),
            );
        }
        if let Some((_, token)) = &self.files {
            let _ = app_platform::operations::call(
                FILES,
                &itself(),
                "line_end",
                json!({ "token": token }),
                resources(),
            );
        }
    }
}
