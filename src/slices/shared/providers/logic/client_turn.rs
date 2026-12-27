//! F94: the last step of a downloaded client's trial: one short turn against the model on this machine
//! (`trial_model.rs`), read by the code that reads a turn in work. A client that starts and signs in but
//! whose replies Hornhoof no longer reads is not put in use. No sign-in of anybody is near: the client has
//! the trial's own home and a made-up key.
use super::super::Dir;
use super::client_update::Verdict;
use super::clients::Client;
use super::lane::{self, Cli, Spec};
use super::profiles::Target;
use super::trial_model::{self as model, ASKED, TEXT};
use super::{codex, runtime};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Nothing listens there: what a client would send elsewhere by a proxy goes nowhere.
const NOWHERE: &str = "http://127.0.0.1:9";

/// The trial's places: `home` of the client (`held`: the same folder, for what Hornhoof writes there),
/// `serve` for OpenCode's session.
pub(super) struct Places {
    pub home: PathBuf,
    pub held: Dir,
    pub serve: Dir,
}

/// The environment that leads a lane's client to the model at `url`.
fn led_to(client: Client, url: &str) -> Vec<(String, String)> {
    let mut env = match client {
        Client::Claude => vec![
            ("ANTHROPIC_BASE_URL", url.to_owned()),
            ("ANTHROPIC_AUTH_TOKEN", "hh-trial".to_owned()),
        ],
        _ => vec![
            ("KIMI_MODEL_NAME", "stub".to_owned()),
            ("KIMI_MODEL_BASE_URL", format!("{url}/v1")),
            ("KIMI_MODEL_API_KEY", "hh-trial".to_owned()),
            ("KIMI_MODEL_PROVIDER_TYPE", "openai".to_owned()),
        ],
    };
    env.extend([
        ("HTTP_PROXY", NOWHERE.to_owned()),
        ("HTTPS_PROXY", NOWHERE.to_owned()),
        ("NO_PROXY", "127.0.0.1,localhost".to_owned()),
    ]);
    env.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// Codex's own model provider, in the config of the trial's home, and its command tool as the models it works
/// with have it: run by the host program beside it.
fn codex_config(url: &str) -> String {
    format!(
        "model_provider = \"hhtrial\"\nmodel = \"stub\"\n[model_providers.hhtrial]\nname = \"Trial\"\n\
         base_url = \"{url}/v1\"\nwire_api = \"responses\"\nrequires_openai_auth = false\n\
         [features]\ncode_mode_only = true\n"
    )
}

/// `file` with `node` to run it when it is a script; `patience`: how long the start and the turn are each waited for.
pub(super) async fn run(
    client: Client,
    file: &Path,
    node: &Path,
    places: Places,
    patience: Duration,
) -> Verdict {
    let Some(stub) = model::start().await else {
        return Verdict::Silent;
    };
    let reply = match client {
        Client::Claude | Client::Kimi => {
            let script = file.to_string_lossy().into_owned();
            let (cli, bin, lead) = match client {
                Client::Kimi => (Cli::Kimi, node.to_owned(), vec![script]),
                _ => (Cli::Claude, file.to_owned(), vec![]),
            };
            let spec = Spec {
                cli,
                bin,
                lead,
                model: None,
                effort: None,
            };
            let target = Target {
                id: format!("trial-{}", client.name()),
                kind: client.name().into(),
                home: places.home,
            };
            lane::trial(spec, &target, led_to(client, &stub.url), ASKED, patience).await
        }
        Client::Codex => {
            let config = codex_config(&stub.url);
            match places.held.write("config.toml", config.as_bytes(), 0o600) {
                Ok(()) => codex::turn(file, &places.home, ASKED, patience).await,
                Err(_) => None,
            }
        }
        Client::OpenCode => {
            let url = format!("{}/v1", stub.url);
            runtime::opencode_turn(file, &places.serve, &url, ASKED, patience).await
        }
        Client::Antigravity => None,
    };
    // A client that runs no command is not put in use, whatever it says.
    let worked = !matches!(client, Client::Claude | Client::Codex) || stub.ran();
    // No reply in time, or none at all: an attempt, final after three.
    match reply {
        Some(read) if read == TEXT && worked => Verdict::Fit,
        Some(_) => Verdict::Unfit,
        None => Verdict::Silent,
    }
}
