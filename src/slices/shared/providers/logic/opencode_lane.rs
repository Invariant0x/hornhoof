//! F07/F66: OpenCode in a task's copy (handoff20/agents/f07-opencode-junction.md). The lane runs the official
//! TUI in its tmux window through the copy's entry (`Lent::enter`), never `opencode serve`: `serve` checks its
//! caller only by a password in its environment, which any process of the same user reads (step 0, F65). The
//! TUI without `--port`, `--hostname` or mDNS keeps its server in a Worker of its own process and listens on
//! no socket, so the enter line stands on the very process that serves the turn.
//!
//! Every OpenCode run of the lane (the TUI, `export`, `session list`) has the same cleared environment: its
//! home, XDG folders and config in `<lane dir>/opencode/`, the project's own config switched off (a copy is
//! someone's code: its `opencode.json` and `.opencode/` could allow anything and load plugins), no server
//! password. The config knows no MCP server and takes no snapshots. Its only
//! sign-in is the gateway's token for this lane: the provider's key stays in the server.
//!
//! The reply comes from `opencode export`, what the CLI itself recorded. The model that ran a turn does not:
//! export names only the gateway's alias (`project/<id>`), and F91 needs the model confirmed for that very
//! turn, which the gateway the lane calls with its own token knows. Only the Docker node runs tools.
use super::super::super::{Dir, Lent, resources};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

/// The lane's own folder for OpenCode, beside its socket. Not `home`: rule (a) removes that one from a lane
/// in a lent copy.
pub(super) const DIR: &str = "opencode";
/// The config the lane's OpenCode reads (`OPENCODE_CONFIG`), in [`DIR`].
pub(super) const CONFIG: &str = "opencode.json";

/// The server's gateway for this lane: its address, the token it gives this lane alone, and the model it
/// relays to. OpenCode never sees the provider's key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) struct Gateway {
    pub url: String,
    pub token: String,
    pub model: String,
    /// The gateway speaks Anthropic's protocol (else OpenAI's).
    pub anthropic: bool,
}

/// The TUI's own arguments: the lane's session when it has one, and the gateway's model.
pub(in super::super) fn args(session: Option<&str>, model: &str) -> Vec<String> {
    let mut a = Vec::new();
    if let Some(id) = session {
        a.extend(["--session".to_owned(), id.to_owned()]);
    }
    a.extend(["--model".to_owned(), format!("project/{model}")]);
    a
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
pub(in super::super) fn env(lane: &Path) -> Vec<(String, String)> {
    let own = folder(lane).to_string_lossy().into_owned();
    let config = format!("{own}/{CONFIG}");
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
        ("PATH", "/usr/bin:/bin"),
        ("TERM", "xterm-256color"),
        ("LANG", "C.UTF-8"),
        ("COLORTERM", "truecolor"),
        ("npm_config_offline", "true"),
        ("OPENCODE_CONFIG", config.as_str()),
        // A copy is someone's code: its `opencode.json`, `.opencode/` and AGENTS.md are not the lane's.
        ("OPENCODE_DISABLE_PROJECT_CONFIG", "1"),
        ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
        ("OPENCODE_DISABLE_MODELS_FETCH", "1"),
        ("OPENCODE_DISABLE_DEFAULT_PLUGINS", "1"),
        ("OPENCODE_DISABLE_LSP_DOWNLOAD", "1"),
    ] {
        v.push((k.to_owned(), x.to_owned()));
    }
    v
}

/// The task uses the same Docker boundary as the regular client.
pub(super) fn config(gateway: &Gateway, tools: bool) -> Value {
    let action = if tools { "allow" } else { "deny" };
    let sdk = if gateway.anthropic {
        "@ai-sdk/anthropic"
    } else {
        "@ai-sdk/openai-compatible"
    };
    let model = format!("project/{}", gateway.model);
    let mut models = serde_json::Map::new();
    models.insert(gateway.model.clone(), json!({"name": gateway.model}));
    json!({
        "model": model, "small_model": model,
        "enabled_providers": ["project"], "default_agent": "task",
        "share": "disabled", "autoupdate": false, "snapshot": false,
        "permission": {"*": action, "external_directory": action},
        "mcp": {},
        "provider": {"project": {"npm": sdk, "name": "Project",
            "options": {"baseURL": gateway.url, "apiKey": gateway.token},
            "models": models}},
        "agent": {"task": {"mode": "primary", "tools": {"*": tools},
            "permission": {"*": action, "external_directory": action}}}
    })
}

/// Writes the lane's OpenCode folder (0700) and its config (0600) through the lane's held folder, without
/// following a link. Nothing else is put there, and nothing is read back.
pub(in super::super) fn seed(lane: &Dir, gateway: &Gateway) -> io::Result<()> {
    lane.create_dir_all(DIR, 0o700)?;
    let bytes = serde_json::to_vec(&config(gateway, resources().in_container()))
        .map_err(io::Error::other)?;
    lane.write(Path::new(DIR).join(CONFIG), &bytes, 0o600)
}

/// The id of the newest session in `session list --format json`.
pub(super) fn session_of(list: &[u8]) -> Option<String> {
    let list: Value = serde_json::from_slice(list).ok()?;
    let id = list.as_array()?.first()?["id"].as_str()?;
    (!id.is_empty()).then(|| id.to_owned())
}

/// The text of the last assistant message of an export, once it is completed and without an error.
pub(super) fn reply_of(export: &[u8]) -> Option<String> {
    let doc: Value = serde_json::from_slice(export).ok()?;
    let answer = last_answer(&doc)?;
    let text: Vec<&str> = answer["parts"]
        .as_array()?
        .iter()
        .filter(|p| p["type"] == "text")
        .filter_map(|p| p["text"].as_str())
        .collect();
    (!text.is_empty()).then(|| text.join("\n"))
}

/// The model that answer names (F91).
pub(super) fn model_of(export: &[u8]) -> Option<String> {
    let doc: Value = serde_json::from_slice(export).ok()?;
    super::super::ran::opencode_model(&last_answer(&doc)?["info"])
}

/// The last assistant message of an export, if it is completed and has no error; an answer still running
/// or failed gives nothing, and an earlier one never stands for it.
fn last_answer(doc: &Value) -> Option<&Value> {
    let last = doc["messages"]
        .as_array()?
        .iter()
        .rev()
        .find(|m| m["info"]["role"] == "assistant")?;
    let info = &last["info"];
    let completed = info["time"]["completed"].as_u64().unwrap_or(0) > 0;
    (completed && info["error"].is_null()).then_some(last)
}

/// The lane's OpenCode folder inside the lane's folder.
pub(super) fn folder(lane: &Path) -> PathBuf {
    lane.join(DIR)
}

#[cfg(test)]
#[path = "../tests/opencode_lane_tests.rs"]
mod tests;
