//! The one place that knows the socket of `aicore`, the core's program that holds the consoles: it starts the
//! program and carries requests to it. It decides nothing about a turn.

use std::{
    path::PathBuf,
    process::Stdio,
    sync::{Arc, OnceLock},
    time::Duration,
};

use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::work::stopping;
use tokio::{
    process::{Child, Command},
    sync::Mutex,
};

/// The subscriptions whose consoles the program holds: their turns go to it, and their terminals are its views.
/// Named as the crew names the provider of a subscription, not as a profile names its kind.
pub const MOVED: &[&str] = &[
    "Claude",
    "Codex",
    "Kimi",
    "GLM",
    "Antigravity",
    "API",
    "Local model",
    "ChatGPT",
    "OpenAI API",
];
/// What the program is handed of the server's environment: the same it hands on to a console.
const HANDED_ON: [&str; 5] = ["PATH", "LANG", "LC_ALL", "TZ", "TMPDIR"];
/// How often a program that is coming up is asked whether it answers.
const COMING_UP: Duration = Duration::from_millis(20);
/// The most a program has to answer after it is started, as a client of an agent has; then it is ended.
const START_MOST: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 180 });

#[derive(Debug)]
pub enum Error {
    /// The program's own no, as `{refused, why}`.
    Refused { refused: String, why: String },
    /// No answer that can be read. A request may or may not have been taken: the same one is safe to send again.
    Unreached(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Waiting,
    Asked,
    Answered,
    Failed,
    Cut,
    /// Also what is taken of a turn the program no longer has: `Turn::default()`.
    #[default]
    Unknown,
    Stopped,
}

#[derive(Debug, Default, Deserialize)]
pub struct Turn {
    pub state: State,
    pub n: u64,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub tries: u32,
    #[serde(default)]
    pub usage: Option<Value>,
    #[serde(default)]
    pub until: Option<Value>,
    /// The client's own words of a failure.
    #[serde(default)]
    pub said: Option<String>,
}

/// What changed after some `n`: which turns, and up to where this answer goes.
#[derive(Debug, Deserialize)]
pub struct Changes {
    pub n: u64,
    pub turns: Vec<Changed>,
}

#[derive(Debug, Deserialize)]
pub struct Changed {
    pub turn: String,
}

/// The ship's own program, one for everyone who asks it: `aicore` in the web files the server runs with, so that
/// it travels with a release, and its folder in the data. `None` without web files (development) or the folder's
/// client.
pub fn ship() -> Option<Arc<Aicore>> {
    static SHIP: OnceLock<Option<Arc<Aicore>>> = OnceLock::new();
    SHIP.get_or_init(|| {
        let dist = std::env::var_os("APP_DIST").filter(|v| !v.is_empty())?;
        let program = PathBuf::from(dist).join("aicore");
        let folder = crate::storage::Store::configured()
            .data_dir()
            .join("aicore");
        Aicore::new(program, folder).ok().map(Arc::new)
    })
    .clone()
}

/// What stands in the files an agent was given its secrets in, for what must hide them.
pub fn secret_values<'a>(files: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let values = files.into_iter();
    values
        .filter_map(|file| std::fs::read_to_string(file).ok())
        .collect()
}

/// The name the program knows the agent by: each task's work has one of its own, for its own folder and talk.
pub fn known_as(agent: &str, task: Option<&str>) -> String {
    match task {
        Some(task) => format!("{agent}:{task}"),
        None => agent.to_owned(),
    }
}

/// The turn of one letter, to the agent the program was told of as `said` (the answer of `declare`) says.
/// `crew`: the letter of a colleague, which has a talk of its own.
pub fn letter_turn(
    agent: &str,
    task: Option<&str>,
    crew: bool,
    said: &Value,
    generation: u64,
) -> Value {
    let talk = match task {
        Some(task) => format!("task:{task}"),
        None if crew => "crew".to_owned(),
        None => "talk".to_owned(),
    };
    json!({
        "agent": known_as(agent, task),
        "talk": talk,
        "message": said["message"],
        "opening": said["opening"].as_str().unwrap_or_default(),
        "tools": true,
        "rests": { "life": said["life"].as_u64().unwrap_or(1), "generation": generation, "audiences": {} },
    })
}

/// One request to the program of another computer, as `{method, path, body}`, and its `{status, body}`.
/// `None`: nothing of the program answered (the computer is away, or of a version without one). Blocks.
pub type Elsewhere = Arc<dyn Fn(Value) -> Option<Value> + Send + Sync>;

pub struct Aicore {
    /// The computer the program is on, when it is not this one: nothing is started here.
    elsewhere: Option<Elsewhere>,
    program: PathBuf,
    folder: PathBuf,
    client: reqwest::Client,
    child: Arc<Mutex<Option<Child>>>,
}

impl Aicore {
    /// Nothing is started before something is asked.
    pub fn new(program: PathBuf, folder: PathBuf) -> Result<Self, Error> {
        let client = reqwest::Client::builder().unix_socket(folder.join("socket"));
        Ok(Self {
            elsewhere: None,
            client: client.build().map_err(unreached)?,
            program,
            folder,
            child: Arc::default(),
        })
    }

    /// The same program on another computer, asked in the same words by `send`.
    pub fn elsewhere(send: Elsewhere) -> Result<Self, Error> {
        let mut there = Self::new(PathBuf::new(), PathBuf::new())?;
        there.elsewhere = Some(send);
        Ok(there)
    }

    pub async fn put_agent(&self, agent: &str, declared: &Value) -> Result<(), Error> {
        let path = format!("agents/{agent}");
        self.ask(Method::PUT, &path, Some(declared)).await.map(drop)
    }

    pub async fn floors(&self, agent: &str, floors: &Value) -> Result<(), Error> {
        let path = format!("agents/{agent}/floors");
        self.ask(Method::PUT, &path, Some(floors)).await.map(drop)
    }

    pub async fn put_turn(&self, id: &str, turn: &Value) -> Result<Turn, Error> {
        let path = format!("turns/{id}");
        read(self.ask(Method::PUT, &path, Some(turn)).await?)
    }

    /// `None`: the program has no turn of this id.
    pub async fn turn(&self, id: &str) -> Result<Option<Turn>, Error> {
        let path = format!("turns/{id}");
        let (status, said) = self.request(Method::GET, &path, None).await?;
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        read(accepted(status, said)?).map(Some)
    }

    pub async fn again(&self, id: &str, note: Option<&str>) -> Result<(), Error> {
        let note = note.map_or_else(|| json!({}), |note| json!({ "note": note }));
        let path = format!("turns/{id}/again");
        self.ask(Method::POST, &path, Some(&note)).await.map(drop)
    }

    pub async fn stop(&self, id: &str) -> Result<(), Error> {
        let path = format!("turns/{id}/stop");
        self.ask(Method::POST, &path, None).await.map(drop)
    }

    /// One request of the protocol and its answer, whatever the status; every request is one.
    pub async fn request(
        &self,
        method: Method,
        path: &str,
        sent: Option<&Value>,
    ) -> Result<(StatusCode, Value), Error> {
        if let Some(send) = self.elsewhere.clone() {
            let asked = json!({ "method": method.as_str(), "path": path, "body": sent });
            let told = tokio::task::spawn_blocking(move || send(asked))
                .await
                .ok()
                .flatten();
            let told =
                told.ok_or_else(|| Error::Unreached("the computer did not answer".into()))?;
            let status = told["status"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .and_then(|n| StatusCode::from_u16(n).ok())
                .ok_or_else(|| Error::Unreached("the computer's answer has no status".into()))?;
            return Ok((status, told["body"].clone()));
        }
        let response = self.send(method, path, sent).await?;
        let status = response.status();
        Ok((status, response.json().await.unwrap_or_default()))
    }

    /// Asked and answered at once; the words of a changed turn come with `turn`.
    pub async fn events(&self, after: u64) -> Result<Changes, Error> {
        let path = format!("events?after={after}&wait=0");
        read(self.ask(Method::GET, &path, None).await?)
    }

    /// As [`Self::events`], answered only once something is new, or after the program's longest wait.
    pub async fn news(&self, after: u64) -> Result<Changes, Error> {
        let path = format!("events?after={after}&wait=25000");
        read(self.ask(Method::GET, &path, None).await?)
    }

    /// Ends the program as the ship stops: `SIGTERM`, which ends no console.
    pub async fn end(&self) {
        end(&self.child).await;
    }

    async fn ask(&self, method: Method, path: &str, sent: Option<&Value>) -> Result<Value, Error> {
        let (status, said) = self.request(method, path, sent).await?;
        accepted(status, said)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        sent: Option<&Value>,
    ) -> Result<reqwest::Response, Error> {
        match self.send_once(method.clone(), path, sent).await {
            // Nothing was delivered: the program is not up.
            Err(error) if error.is_connect() => {
                self.start().await?;
                self.send_once(method, path, sent).await.map_err(unreached)
            }
            other => other.map_err(unreached),
        }
    }

    async fn send_once(
        &self,
        method: Method,
        path: &str,
        sent: Option<&Value>,
    ) -> Result<reqwest::Response, reqwest::Error> {
        let url = format!("http://aicore/v1/{path}");
        let request = self.client.request(method, url);
        match sent {
            Some(sent) => request.json(sent).send().await,
            None => request.send().await,
        }
    }

    /// Starts the program unless one is running, and waits until it answers or has ended. One that ends
    /// before it answers is started again only when something is asked again. The child is locked only for a
    /// look at it, so that `end` never waits for a start.
    async fn start(&self) -> Result<(), Error> {
        let ended = |child: &mut Child| !matches!(child.try_wait(), Ok(None));
        {
            let mut child = self.child.lock().await;
            if child.as_mut().is_none_or(ended) {
                let mut stopping = stopping::watch();
                if *stopping.borrow() {
                    return Err(Error::Unreached("the ship is stopping".into()));
                }
                let first = child.is_none();
                let mut command = Command::new(&self.program);
                command
                    .env_clear()
                    .envs(
                        HANDED_ON
                            .iter()
                            .filter_map(|name| std::env::var_os(name).map(|value| (name, value))),
                    )
                    .env("AICORE_FOLDER", &self.folder)
                    .stdin(Stdio::null());
                let started = command.spawn();
                *child = Some(started.map_err(|e| Error::Unreached(e.to_string()))?);
                // The stop of the ship waits for it: left alone, it would be killed as the container ends.
                if first {
                    let held = self.child.clone();
                    tokio::spawn(async move {
                        let _ = stopping.wait_for(|stopping| *stopping).await;
                        end(&held).await;
                    });
                }
            }
        }
        // `ready` is answered at once, with 503 until the program can be asked; `hello` asks every client for its
        // version first, which takes minutes on a slow computer.
        let answers = async {
            let ready = || self.client.get("http://aicore/ready").send();
            while !ready().await.is_ok_and(|told| told.status().is_success()) {
                if self.child.lock().await.as_mut().is_none_or(ended) {
                    return Err(Error::Unreached("the program ended as it started".into()));
                }
                tokio::time::sleep(COMING_UP).await;
            }
            Ok(())
        };
        match tokio::time::timeout(START_MOST, answers).await {
            Ok(told) => told,
            Err(_) => {
                if let Some(running) = self.child.lock().await.as_mut() {
                    let _ = running.kill().await;
                }
                Err(Error::Unreached(
                    "the program did not answer in time".into(),
                ))
            }
        }
    }
}

async fn end(child: &Mutex<Option<Child>>) {
    let Some(mut child) = child.lock().await.take() else {
        return;
    };
    let pid = child.id().and_then(|id| i32::try_from(id).ok());
    if let Some(pid) = pid.and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
    }
    let _ = child.wait().await;
}

fn unreached(error: reqwest::Error) -> Error {
    Error::Unreached(error.to_string())
}

/// The answer unless it is a refusal or no answer of the program's.
fn accepted(status: StatusCode, said: Value) -> Result<Value, Error> {
    if status.is_success() {
        return Ok(said);
    }
    match said["refused"].as_str() {
        Some(refused) => Err(Error::Refused {
            refused: refused.to_owned(),
            why: said["why"].as_str().unwrap_or_default().to_owned(),
        }),
        None => Err(Error::Unreached(status.to_string())),
    }
}

fn read<T: DeserializeOwned>(said: Value) -> Result<T, Error> {
    serde_json::from_value(said).map_err(|e| Error::Unreached(e.to_string()))
}

#[cfg(test)]
#[path = "aicore_tests.rs"]
mod tests;
