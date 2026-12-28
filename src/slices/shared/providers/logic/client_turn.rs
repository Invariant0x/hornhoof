//! F94: the last step of a downloaded client's trial: one short turn against the model on this machine
//! (`trial_model.rs`), read by the code that reads a turn in work. A client that starts and signs in but
//! whose replies Hornhoof no longer reads is not put in use. No sign-in of anybody is near: the client has
//! the trial's own home and a made-up key.
use super::super::Dir;
use super::client_update::Verdict;
use super::clients::Client;
use super::places;
use super::trial_model::{self as model, ASKED, TEXT};
use super::{program, runtime};
use app_platform::aicore::{Aicore, State, letter_turn};
use serde_json::{Map, Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// How often the program is asked where the trial's turn stands.
const LOOK: Duration = Duration::from_millis(200);

/// What the core's program is told of a client it drives: its name of the console, the settings it is started
/// with and what it is told besides in its environment.
struct Driven {
    console: &'static str,
    /// Whether the console keeps a talk in a folder of its own: the program refuses it of one that does not.
    apart: bool,
    settings: fn(&str) -> Value,
    env: fn(&str) -> Vec<(&'static str, String)>,
}

/// The clients whose trial turn the program takes; `url`: where the model of the trial listens.
fn driven(client: Client) -> Option<Driven> {
    let none: fn(&str) -> Vec<(&'static str, String)> = |_| Vec::new();
    match client {
        Client::Claude => Some(Driven {
            console: "claude_code",
            apart: true,
            settings: |_| serde_json::from_str(places::CLAUDE_SETTINGS).unwrap_or_default(),
            env: places::claude_env,
        }),
        Client::Codex => Some(Driven {
            console: "codex",
            apart: true,
            settings: codex_settings,
            env: none,
        }),
        Client::Kimi => Some(Driven {
            console: "kimi",
            apart: false,
            settings: |_| json!({}),
            env: none,
        }),
        Client::OpenCode | Client::Antigravity => None,
    }
}

/// Nothing listens there: what a client would send elsewhere by a proxy goes nowhere.
const NOWHERE: &str = "http://127.0.0.1:9";

/// The trial's places: `home` of the client, `serve` for OpenCode's session.
pub(super) struct Places {
    pub home: PathBuf,
    /// The folder the client works in.
    pub work: PathBuf,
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

/// Codex's own model provider, and its command tool as the models it works with have it: run by the host
/// program beside it.
fn codex_settings(url: &str) -> Value {
    let mut settings = program::codex_settings();
    for (name, value) in [
        ("model_provider", json!("hhtrial")),
        ("model", json!("stub")),
        ("model_providers.hhtrial.name", json!("Trial")),
        (
            "model_providers.hhtrial.base_url",
            json!(format!("{url}/v1")),
        ),
        ("model_providers.hhtrial.wire_api", json!("responses")),
        ("model_providers.hhtrial.requires_openai_auth", json!(false)),
        ("features.code_mode_only", json!(true)),
    ] {
        settings.insert(name.to_owned(), value);
    }
    settings.into()
}

/// `patience`: how long the start and the turn are each waited for.
pub(super) async fn run(
    client: Client,
    file: &Path,
    places: Places,
    patience: Duration,
    program: Option<&Aicore>,
) -> Verdict {
    let Some(stub) = model::start().await else {
        return Verdict::Silent;
    };
    let env = led_to(client, &stub.url);
    let reply = match driven(client) {
        Some(told) => match program {
            Some(program) => turn_of(program, told, file, &places, &stub.url, env, patience).await,
            None => None,
        },
        None if client == Client::OpenCode => {
            let url = format!("{}/v1", stub.url);
            runtime::opencode_turn(file, &places.serve, &url, ASKED, patience).await
        }
        None => None,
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

/// One turn of a downloaded client in the core's program, declared and sent as an agent's is. `None`: it did not
/// answer in time.
async fn turn_of(
    program: &Aicore,
    client: Driven,
    file: &Path,
    places: &Places,
    url: &str,
    led: Vec<(String, String)>,
    patience: Duration,
) -> Option<String> {
    let home = places.home.to_string_lossy().into_owned();
    let env: Map<String, Value> = places::screen_env(&home)
        .into_iter()
        .chain((client.env)(&home))
        // The program's own to set, from `home`.
        .filter(|(name, _)| !matches!(*name, "HOME" | "CLAUDE_CONFIG_DIR"))
        .map(|(name, value)| (name.to_owned(), value))
        .chain(led)
        .map(|(name, value)| (name, json!(value)))
        .collect();
    let id = super::task_copy::new_token();
    // One name for each client, whose trials never go side by side: the program keeps no more of them than that.
    let agent = format!("trial-{}", client.console);
    let declared = json!({
        "console": client.console,
        "program": file,
        "home": home,
        "work": places.work,
        "project": true,
        "system": "keep",
        "mind": "off",
        "env": env,
        "settings": (client.settings)(url),
        // As an agent's: in a terminal, its talk in a folder of its own where the console has one.
        "terminal": true,
        "apart": client.apart,
    });
    let refused = |error: &_| eprintln!("providers: {agent} was not declared: {error:?}");
    let taken = program.put_agent(&agent, &declared).await;
    taken.inspect_err(refused).ok()?;
    // Its own life, above the one taken back after the trial before.
    let life = u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or_default();
    let said = json!({ "message": ASKED, "life": life });
    let turn = letter_turn(&agent, None, false, &said, 0);
    program.put_turn(&id, &turn).await.ok()?;
    let answered = async {
        loop {
            match program.turn(&id).await {
                Ok(Some(told)) if matches!(told.state, State::Waiting | State::Asked) => {}
                Ok(Some(told)) => return told.text.filter(|_| told.state == State::Answered),
                _ => return None,
            }
            tokio::time::sleep(LOOK).await;
        }
    };
    let answer = tokio::time::timeout(patience, answered).await;
    // Whatever it came to, nothing of the trial goes on.
    let _ = program.stop(&id).await;
    // Its console and its talk end with what is taken back.
    let floors = json!({ "life": life + 1, "generation": 0, "audiences": {} });
    let _ = program.floors(&agent, &floors).await;
    answer.ok().flatten().filter(|text| !text.is_empty())
}
