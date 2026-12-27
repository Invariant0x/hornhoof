//! F07/F66: OpenCode in a task's copy (handoff20/agents/f07-opencode-junction.md). The lane runs the official
//! TUI in its tmux window through the copy's entry (`Lent::enter`), never `opencode serve`: `serve` checks its
//! caller only by a password in its environment, which any process of the same user reads (step 0, F65). The
//! TUI without `--port`, `--hostname` or mDNS keeps its server in a Worker of its own process and listens on
//! no socket, so the enter line stands on the very process that serves the turn.
//!
//! Every OpenCode run of the lane (the TUI, `export`, `session list`) has the same cleared environment: its
//! home and XDG folders in `<lane dir>/opencode/`, no server password. The copy's own `opencode.json` and
//! `.opencode/` are read, plugins and MCP servers included; the lane's config goes in
//! `OPENCODE_CONFIG_CONTENT`, which wins over them, so the provider stays the lane's gateway with the lane's
//! token: the provider's key stays in the server.
//!
//! The reply comes from `opencode export`, what the CLI itself recorded. The model that ran a turn does not:
//! export names only the gateway's alias (`project/<id>`), and F91 needs the model confirmed for that very
//! turn, which the gateway the lane calls with its own token knows.
use super::super::super::{Dir, Lent};
use super::super::runtime::gateway::Limits;
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

/// The lane's own folder for OpenCode, beside its socket.
pub(super) const DIR: &str = "opencode";

/// Takes the place of OpenCode's own text for a coding CLI, which argued with how an agent writes to people
/// ("fewer than 4 lines"): only what makes it work well with its tools.
pub(in super::super) const AGENT_PROMPT: &str = "You work on a computer of your own with tools. See a task through to the end.\nLook before you say: search and read before you answer about files, and read a file before you change it.\nFollow the conventions of the code you are in, check that a library is there before you use it, and never expose or commit secrets.\nAfter changing code run the project's checks (tests, lint, type check) and say plainly what failed.\nRun tool calls that do not depend on each other together.";

/// The server's gateway for this lane: its address, the token it gives this lane alone, and the model it
/// relays to. OpenCode never sees the provider's key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) struct Gateway {
    pub url: String,
    pub token: String,
    pub model: String,
    /// The gateway speaks Anthropic's protocol (else OpenAI's).
    pub anthropic: bool,
    pub limits: Limits,
}

/// The TUI's own arguments: the gateway's model.
pub(in super::super) fn args(model: &str) -> [String; 2] {
    ["--model".to_owned(), format!("project/{model}")]
}

/// What one run of OpenCode beside the TUI printed, when it ends well within `patience`. Its stdout is a
/// regular file, never a pipe: OpenCode 1.19.6 ends before a pipe is emptied, and a long export comes cut.
/// The file (0600, it holds a conversation) loses its name before the run starts, so no two runs share one
/// and nothing stays behind however the run ends.
pub(super) async fn output(
    mut cmd: tokio::process::Command,
    own: &Dir,
    patience: Duration,
) -> Option<Vec<u8>> {
    let name = format!("output-{}", super::uuid());
    let mut write = None;
    own.write_with(&name, 0o600, |file| {
        write = Some(file.try_clone()?);
        Ok(())
    })
    .ok()?;
    let read = own.open_read(&name);
    own.remove_file(&name).ok()?;
    let mut read = read.ok()?;
    cmd.stdout(Stdio::from(write?));
    let status = tokio::time::timeout(patience, cmd.status())
        .await
        .ok()?
        .ok()?;
    if !status.success() {
        return None;
    }
    let mut bytes = Vec::new();
    read.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The line that exports the lane's session as JSON, in the copy, as the TUI runs.
pub(super) fn export_line(copy: &Lent, bin: &Path, session: &str) -> io::Result<Vec<OsString>> {
    copy.enter(bin, &["export", session])
}

/// The line that lists the lane's newest session as JSON (its id once the first turn made it).
pub(super) fn session_line(copy: &Lent, bin: &Path) -> io::Result<Vec<OsString>> {
    copy.enter(
        bin,
        &["session", "list", "--format", "json", "--max-count", "1"],
    )
}

/// The whole environment of every OpenCode run of the lane whose folder is `lane`; the run clears its own.
pub(in super::super) fn env(lane: &Path, gateway: &Gateway) -> Vec<(String, String)> {
    let own = folder(lane).to_string_lossy().into_owned();
    // In the variable, not a file: the copy's own config and plugins are read, and only this wins over them.
    let mut config = config(gateway);
    let standing = lane.join(super::STANDING);
    if standing.is_file() {
        config["instructions"] = json!([standing.to_string_lossy()]);
    }
    let config = config.to_string();
    let path = app_platform::processes::search_path();
    let mut v: Vec<(String, String)> = [
        "HOME",
        "TMPDIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
    ]
    .iter()
    .map(|k| ((*k).to_owned(), own.clone()))
    .collect();
    for (k, x) in [
        ("PATH", path.as_str()),
        ("TERM", "xterm-256color"),
        ("LANG", "C.UTF-8"),
        ("COLORTERM", "truecolor"),
        ("OPENCODE_CONFIG_CONTENT", config.as_str()),
        ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
        ("OPENCODE_DISABLE_MODELS_FETCH", "1"),
        ("OPENCODE_DISABLE_DEFAULT_PLUGINS", "1"),
    ] {
        v.push((k.to_owned(), x.to_owned()));
    }
    v
}

/// Full mode, as every client: the container is the border.
pub(super) fn config(gateway: &Gateway) -> Value {
    let sdk = if gateway.anthropic {
        "@ai-sdk/anthropic"
    } else {
        "@ai-sdk/openai-compatible"
    };
    let model = format!("project/{}", gateway.model);
    let mut models = serde_json::Map::new();
    let Limits { context, output } = gateway.limits;
    models.insert(
        gateway.model.clone(),
        json!({"name": gateway.model, "limit": {"context": context, "output": output}}),
    );
    json!({
        "model": model, "small_model": model,
        "enabled_providers": ["project"], "default_agent": "task",
        "share": "disabled", "autoupdate": false, "snapshot": false,
        "permission": {"*": "allow", "external_directory": "allow"},
        "provider": {"project": {"npm": sdk, "name": "Project",
            // An agent has no time limit for thinking: OpenCode's 5 minutes for the headers and between chunks go.
            "options": {"baseURL": gateway.url, "apiKey": gateway.token,
                "headerTimeout": false, "chunkTimeout": false},
            "models": models}},
        "agent": {"task": {"mode": "primary", "prompt": AGENT_PROMPT, "tools": {"*": true},
            // Its question waits in a terminal nobody may be watching: the agent asks in its answer instead.
            "permission": {"*": "allow", "external_directory": "allow", "question": "deny"}}}
    })
}

/// Makes the lane's OpenCode folder (0700) through the lane's held folder.
pub(in super::super) fn seed(lane: &Dir) -> io::Result<()> {
    plugin_installed(&lane.sub_create(DIR, 0o700)?)
}

/// OpenCode 1.19.6 runs `npm install @opencode-ai/plugin` into every new config folder (`home`/`opencode`):
/// from the network, minutes and twice the memory, and the first turn waits for it. A `node_modules` and a
/// lock that names the package say it is done.
pub(in super::super) fn plugin_installed(home: &Dir) -> io::Result<()> {
    home.create_dir_all("opencode/node_modules", 0o700)?;
    home.write(
        "opencode/package-lock.json",
        br#"{"packages":{"":{"dependencies":{"@opencode-ai/plugin":"*"}}}}"#,
        0o600,
    )
}

/// The id of the newest session in `session list --format json`.
pub(super) fn session_of(list: &[u8]) -> Option<String> {
    let list: Value = serde_json::from_slice(list).ok()?;
    let id = list.as_array()?.first()?["id"].as_str()?;
    (!id.is_empty()).then(|| id.to_owned())
}

/// The text of the last assistant message of an export, once it ended the turn without an error; empty when it
/// said nothing.
pub(in super::super) fn reply_of(export: &[u8]) -> Option<String> {
    let doc: Value = serde_json::from_slice(export).ok()?;
    let answer = last_answer(&doc)?;
    let text: Vec<&str> = answer["parts"]
        .as_array()?
        .iter()
        .filter(|p| p["type"] == "text")
        .filter_map(|p| p["text"].as_str())
        .collect();
    Some(text.join("\n"))
}

/// The model that answer names (F91).
pub(super) fn model_of(export: &[u8]) -> Option<String> {
    let doc: Value = serde_json::from_slice(export).ok()?;
    super::runtime_facts::opencode_model(&last_answer(&doc)?["info"])
}

/// The last assistant message of an export, if it is completed, has no error and OpenCode goes on to no other
/// after it; an answer still running or failed gives nothing, and an earlier one never stands for it.
fn last_answer(doc: &Value) -> Option<&Value> {
    let last = doc["messages"]
        .as_array()?
        .iter()
        .rev()
        .find(|m| m["info"]["role"] == "assistant")?;
    let info = &last["info"];
    let completed = info["time"]["completed"].as_u64().unwrap_or(0) > 0;
    (completed && info["error"].is_null() && !goes_on(last)).then_some(last)
}

/// OpenCode 1.19.6 asks the model again after a message that called a tool and after its own summary of a
/// conversation that grew too long.
fn goes_on(message: &Value) -> bool {
    let info = &message["info"];
    let called = message["parts"].as_array().is_some_and(|parts| {
        parts
            .iter()
            .any(|p| p["type"] == "tool" && p["metadata"]["providerExecuted"] != true)
    });
    called
        || info["summary"] == true
        || matches!(info["finish"].as_str(), Some("tool-calls" | "unknown"))
}

/// The lane's OpenCode folder inside the lane's folder.
pub(super) fn folder(lane: &Path) -> PathBuf {
    lane.join(DIR)
}

#[cfg(test)]
#[path = "../tests/opencode_lane_tests.rs"]
mod tests;
