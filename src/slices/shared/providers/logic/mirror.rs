//! The mirror of a lane's native TUI (F66): one handler for every CLI.
//!
//! A viewer only attaches to the tmux session that already runs the work. It never starts a
//! CLI and never asks a model. Every answer carries the lane's state, the size of the window
//! that is shown, the lines of history, the model and effort the lane really runs with, and
//! `write`: whether this caller may type into it now.
//!
//! `facts` (F46) answers only the model and effort a live line really runs with, for a card
//! without a terminal: no attach, no connection, nothing started; no live line, `{}`.
//!
//! The local owner types into the pane of the view they attached (`input`): the exact bytes go
//! to that lane's tmux pane and nowhere else; nothing of them is logged, kept or replayed.
//!
//! F73: the duty engineer reads what a live line shows (`screen`, `shot`) and presses one key into it
//! (`press`), through the same checks as `input` and with no view of its own.
use super::{
    Shared, codex, lane,
    profiles::{self, Target},
    runtime::{
        self,
        filters::Redactor,
        terminal::{self, PaneTarget, Viewer},
    },
};
use app_core::{
    activity::{self, Source, State},
    pause,
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Instant};
use tokio::sync::{Mutex, watch};

const INVALID: StatusCode = StatusCode::BAD_REQUEST;
const DENIED: StatusCode = StatusCode::FORBIDDEN;
const BUSY: StatusCode = StatusCode::CONFLICT;
const FAILED: StatusCode = StatusCode::BAD_GATEWAY;
const MISSING: StatusCode = StatusCode::NOT_FOUND;

pub(super) fn agent_id(id: &str) -> bool {
    runtime::filters::agent_id(id)
}

/// The crew record, as the server reads it (replaced in tests).
pub(super) struct Crew(pub Arc<dyn Fn() -> Option<Value> + Send + Sync>);

impl Default for Crew {
    fn default() -> Self {
        Crew(Arc::new(|| {
            app_platform::documents::read_records(&["shared/crew"])?
                .values
                .get("shared/crew")
                .cloned()
        }))
    }
}

/// Whether `agent` is a member of the crew whose subscription is this profile.
pub(super) fn member_has_profile(crew: &Value, agent: &str, profile: &str) -> bool {
    let Some(member) = crew["members"]
        .as_array()
        .and_then(|m| m.iter().find(|m| m["id"] == agent))
    else {
        return false;
    };
    let Some(subscription) = member["subscriptionId"].as_str() else {
        return false;
    };
    crew["subscriptions"].as_array().is_some_and(|rows| {
        rows.iter()
            .any(|s| s["id"] == subscription && s["profileId"] == profile)
    })
}

/// What the mirror needs from a lane of any kind.
pub(super) struct Pane {
    pub target: Arc<dyn PaneTarget>,
    pub redactor: Redactor,
    pub life: watch::Receiver<bool>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub busy: bool,
}

pub(super) enum Found {
    Pane(Box<Pane>),
    /// No frames are served; the state says why.
    Gone(&'static str),
}

struct Slot {
    viewer: Arc<Viewer>,
    history: u32,
    kind: String,
    /// The last `seq` typed through this view: a repeat or an older one is refused.
    typed: Option<u64>,
}

/// The turn of one work: whoever holds it is the one step of that work running.
type Turn = Arc<Mutex<()>>;

#[derive(Default)]
pub(super) struct Mirrors {
    /// The open views. Held only to look up, insert or remove a slot, never across a wait.
    slots: Mutex<HashMap<(String, String), Slot>>,
    /// One turn per work: the steps of one view (an attach, a read that waits for output) follow
    /// each other, and never hold up the view of another work.
    gates: Mutex<HashMap<(String, String), Turn>>,
    /// One turn per work for the owner's keystrokes: they go in the order they were sent, and wait
    /// neither for a read of the same view (it may wait for output) nor for another work.
    typing: Mutex<HashMap<(String, String), Turn>>,
    /// The lines being started because their owner opened the terminal (`attach` with `start`),
    /// and the starts that failed lately: one start per work, and a CLI that cannot start is not
    /// started again on every poll of the view.
    starts: std::sync::Mutex<HashMap<(String, String), Start>>,
    /// The stand-in CLI a test starts in place of the installed one.
    #[cfg(test)]
    bin: std::sync::Mutex<Option<std::path::PathBuf>>,
}

/// A start of a work's line for its owner's terminal.
enum Start {
    Running,
    /// The view is told `unavailable` with this machine reason until `RETRY` has passed.
    Failed(&'static str, Instant),
}

/// How long a failed start answers for itself before the owner's next open tries again.
const RETRY: std::time::Duration = std::time::Duration::from_secs(15);

fn starts(state: &Shared) -> std::sync::MutexGuard<'_, HashMap<(String, String), Start>> {
    state
        .mirrors
        .starts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

async fn turn(map: &Mutex<HashMap<(String, String), Turn>>, key: &(String, String)) -> Turn {
    map.lock().await.entry(key.clone()).or_default().clone()
}

impl Mirrors {
    pub(super) async fn close_agent(&self, agent: &str) {
        let removed = {
            let mut slots = self.slots.lock().await;
            let keys = slots
                .keys()
                .filter(|(_, a)| a == agent)
                .cloned()
                .collect::<Vec<_>>();
            keys.into_iter()
                .filter_map(|key| slots.remove(&key))
                .collect::<Vec<_>>()
        };
        for slot in removed {
            slot.viewer.close().await;
        }
    }

    async fn gate(&self, key: &(String, String)) -> Turn {
        turn(&self.gates, key).await
    }

    async fn typing(&self, key: &(String, String)) -> Turn {
        turn(&self.typing, key).await
    }

    /// Holds a work's view gate (`typing: false`) or keystroke turn (`typing: true`), as a slow
    /// read or a hung send would.
    #[cfg(test)]
    pub(super) async fn hold_for_test(
        &self,
        profile: &str,
        agent: &str,
        typing: bool,
    ) -> tokio::sync::OwnedMutexGuard<()> {
        let key = (profile.to_owned(), agent.to_owned());
        let turn = if typing {
            self.typing(&key).await
        } else {
            self.gate(&key).await
        };
        turn.lock_owned().await
    }

    #[cfg(test)]
    pub(super) async fn age_for_test(
        &self,
        profile: &str,
        agent: &str,
        age: std::time::Duration,
    ) -> bool {
        let slots = self.slots.lock().await;
        let Some(slot) = slots.get(&(profile.to_owned(), agent.to_owned())) else {
            return false;
        };
        slot.viewer
            .set_last_active_for_test(Instant::now().checked_sub(age).unwrap_or_else(Instant::now));
        true
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    expected_profile: String,
    agent_id: String,
    action: String,
    #[serde(alias = "connectionId")]
    connection: Option<String>,
    cursor: Option<i64>,
    cols: Option<u16>,
    rows: Option<u16>,
    #[serde(default)]
    takeover: bool,
    /// `attach`: the owner opened the terminal and wants the work's line up (TERMINAL-ETA p.1).
    /// Without it an attach only looks, so a glance from another device starts nothing.
    #[serde(default)]
    start: bool,
    /// `input`: grows with every keystroke call of one connection.
    seq: Option<u64>,
    /// `input`: the keystrokes as xterm gives them (text, `\r`, `\x1b[A`, control codes).
    data: Option<String>,
    /// `input`: `data` is pasted text, not keys. It goes through [`pasted`], between the marks of a bracketed
    /// paste when the program in the pane asked for them; when it did not, its line breaks are plain text.
    #[serde(default)]
    paste: bool,
    /// `input` from the ship, for its agent on this computer: its subscription is at the project's
    /// threshold, which this computer does not know.
    #[serde(default, rename = "atThreshold")]
    at_threshold: bool,
    // Viewing never changes a lane's model or effort. A paired machine that opens a terminal names what its
    // agent is assigned, for the line that starts; older clients send them too, and they are ignored.
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
}

/// The most bytes one `input` call carries.
pub(super) const INPUT_MAX: usize = 4096;

fn parameters(v: &Value) -> Result<Request, StatusCode> {
    let req: Request = serde_json::from_value(v.clone()).map_err(|_| INVALID)?;
    if !agent_id(&req.agent_id)
        || !profiles::safe_id(&req.expected_profile)
        || req
            .connection
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 256 || s.chars().any(char::is_control))
        || req.cols.is_some_and(|v| !(1..=500).contains(&v))
        || req.rows.is_some_and(|v| !(1..=300).contains(&v))
    {
        return Err(INVALID);
    }
    let typing = req.seq.is_some() || req.data.is_some();
    let open = req.connection.is_some();
    // Every action of the mirror and what it needs: a new action is one more arm.
    let fits = match req.action.as_str() {
        "attach" => !typing,
        "read" => !typing && open && req.cursor.is_some_and(|c| c >= 0),
        "resize" => !typing && open && req.cols.is_some() && req.rows.is_some(),
        "detach" => !typing && open,
        "facts" => {
            !typing
                && !open
                && req.cursor.is_none()
                && req.cols.is_none()
                && req.rows.is_none()
                && !req.takeover
        }
        "screen" => {
            !typing
                && !open
                && req.cursor.is_none()
                && req.cols.is_none()
                && req.rows.is_none()
                && !req.takeover
        }
        "press" => {
            !open
                && req.seq.is_none()
                && req.data.as_deref().is_some_and(key)
                && req.cursor.is_none()
                && req.cols.is_none()
                && req.rows.is_none()
                && !req.takeover
        }
        "input" => {
            open && req.seq.is_some()
                && req
                    .data
                    .as_ref()
                    .is_some_and(|d| !d.is_empty() && d.len() <= INPUT_MAX)
                && req.cursor.is_none()
                && req.cols.is_none()
                && req.rows.is_none()
                && !req.takeover
        }
        _ => false,
    };
    if !fits || (req.start && req.action != "attach") || (req.paste && req.action != "input") {
        return Err(INVALID);
    }
    Ok(req)
}

/// One key `press` takes: Enter, Esc, Tab, an arrow or a digit. No text: a prompt is a letter.
fn key(data: &str) -> bool {
    matches!(
        data,
        "\r" | "\x1b" | "\t" | "\x1b[A" | "\x1b[B" | "\x1b[C" | "\x1b[D"
    ) || (data.len() == 1 && data.as_bytes()[0].is_ascii_digit())
}

/// How many lines of a screen `screen` answers.
const SHOT: usize = 20;

/// What `screen` answers: the question the CLI stands at and the last lines of its pane, secrets masked.
/// A sign-in screen holds its address and code, so only its kind is told.
pub(super) fn shot(question: Option<&str>, screen: &str, redactor: &Redactor) -> Value {
    if question == Some("login") {
        return json!({ "question": "login" });
    }
    let lines: Vec<&str> = screen.trim_end().lines().collect();
    let last = lines[lines.len().saturating_sub(SHOT)..].join("\n");
    let masked = Redactor::with_token_scrub(&[]).scrub(&redactor.scrub(&last));
    json!({ "question": question, "screen": masked })
}

/// The text of a paste as it goes to the pane: its line ends as LF and no control character but LF and TAB, so
/// nothing in it closes the paste or stands for the Enter.
fn pasted(data: &str) -> String {
    data.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// Who calls, as the server knows it (never as the request says).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Caller {
    /// The local owner with the owner's authority.
    Owner,
    /// A paired machine through the private port.
    Delegated,
    /// Anyone else the route let through: views, never types.
    Other,
}

/// The states in which the owner's keystrokes reach the CLI (an `owner-action` screen is
/// answered by the owner typing).
fn writable(state: &Value) -> bool {
    matches!(state.as_str(), Some("live" | "owner-action"))
}

/// `write` is the server's word: only the owner (here or from the ship), out of pause, on their live line.
fn stamp(mut reply: Value, caller: Caller) -> Value {
    if reply.is_object() {
        reply["write"] =
            json!(caller != Caller::Other && writable(&reply["state"]) && !pause::is_paused());
    }
    reply
}

/// The contract name of a profile's kind.
fn kind_name(t: &Target) -> &str {
    &t.kind
}

async fn lookup(state: &Shared, t: &Target, agent: &str) -> Found {
    if let Some(cli) = lane::Cli::of(&t.kind) {
        return match state.lanes.status(&t.id, agent, cli).await {
            lane::Status::Live(l) => {
                // What the line really runs with: the CLI's report, else its setting (F46).
                let facts = l.actual().await;
                // What the mirror sees the CLI report (Antigravity's status line is on its first
                // screen) is kept for the card at once, before any answer: once a change.
                if l.newly_reported(&facts) {
                    keep_reported(state, &t.id, agent, &facts).await;
                }
                Found::Pane(Box::new(Pane {
                    redactor: l.redactor(),
                    life: l.life(),
                    model: facts.model,
                    effort: facts.effort,
                    busy: l.busy(),
                    target: l,
                }))
            }
            lane::Status::Ended(lane::End::Revoked) => Found::Gone("revoked"),
            lane::Status::Ended(lane::End::Stopped) => Found::Gone("stopped"),
            lane::Status::Ended(lane::End::Unavailable) => Found::Gone("unavailable"),
            lane::Status::None => Found::Gone("no-lane"),
        };
    }
    if codex::takes_copy(&t.kind) {
        return match state.codex.pane(&t.id, agent) {
            Some(p) => Found::Pane(Box::new(p)),
            None if state.codex.starting(&t.id, agent) => Found::Gone("starting"),
            None => Found::Gone("no-lane"),
        };
    }
    match state.runtime.pane(&t.id, agent).await {
        Some(p) => Found::Pane(Box::new(p)),
        None => Found::Gone("no-lane"),
    }
}

/// Keeps what a live line's CLI reported (`facts_cache::observe`: source `cli` only, never a
/// setting) under the member's current choice: one entry for the member, told as `cli-cached`
/// once the line has ended or the server restarted.
async fn keep_reported(state: &Shared, profile: &str, agent: &str, facts: &lane::RuntimeFacts) {
    let choice = lane::assignment::choice(&member_of(state, agent).await.0);
    let (profile, agent, facts) = (profile.to_owned(), agent.to_owned(), facts.clone());
    let _ = tokio::task::spawn_blocking(move || {
        lane::facts_cache::observe(&profile, &agent, &choice, &facts)
    })
    .await;
}

/// The pane's real facts once the window has taken the size that was asked for (tmux applies a
/// client's size a moment after the request); whatever it has by then is what is reported.
async fn settled(t: &dyn PaneTarget, want: (u16, u16)) -> Option<terminal::Facts> {
    let mut last = None;
    for _ in 0..20 {
        last = terminal::facts(t).await;
        if last.is_some_and(|f| (f.cols, f.rows) == want) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    last
}

struct Shown<'a> {
    state: &'a str,
    cols: u16,
    rows: u16,
    history: u32,
    busy: bool,
    model: Option<&'a str>,
    effort: Option<&'a str>,
}

fn answer(t: &Target, agent: &str, s: Shown) -> Value {
    let mut v = json!({
        "state": s.state,
        "profileId": t.id,
        "agentId": agent,
        "kind": kind_name(t),
        "cols": s.cols,
        "rows": s.rows,
        "historyLines": s.history,
        "busy": s.busy,
        "write": false,
    });
    if let Some(m) = s.model {
        v["model"] = json!(m);
    }
    if let Some(e) = s.effort {
        v["effort"] = json!(e);
    }
    v
}

#[cfg(test)]
pub(super) async fn handle(state: &Shared, v: Value) -> Result<Value, StatusCode> {
    handle_with(state, v, Caller::Owner).await
}

/// `delegated`: the request came from a paired machine through the private port. Such a member has no seat in
/// this crew; its work is the line of this profile under the alias the machine derived from the pair's grant.
pub(super) async fn handle_with(state: &Shared, v: Value, caller: Caller) -> Reply {
    // Keystrokes have their own entry (`input`) with their own answers.
    if matches!(v["action"].as_str(), Some("input" | "press")) {
        return Err(DENIED);
    }
    let req = parameters(&v)?;
    state.reconcile_memory(&req.agent_id).await;
    // An excluded member keeps no live access: its lanes end, an open view is told `revoked`.
    if app_core::exclusion::is_excluded(&req.agent_id) {
        state.lanes.revoke_excluded().await;
        if req.action == "facts" {
            return Ok(json!({}));
        }
        return revoked_view(state, &req).await.ok_or(DENIED);
    }
    let Ok(t) = profiles::confirmed(&req.expected_profile) else {
        // A profile that changed or was removed under an open view: told, not refused.
        return revoked_view(state, &req).await.ok_or(DENIED);
    };
    let facts = req.action == "facts";
    let reply = serve(state, &t, req, caller).await?;
    Ok(if facts { reply } else { stamp(reply, caller) })
}

/// F46 v2: the model and effort of this work, each with its source: what the live line's CLI
/// reported (`cli`), else what it reported before under the member's current choice
/// (`cli-cached`), else the assignment (`setting`): the live line's own, or with no live line the
/// member's choice fitted by `effortFor`. "Auto" with nothing reported has no field. No viewer, no
/// slot, nothing started; what the live line's CLI reported (`cli` only) is kept, as after an answer.
async fn facts_of(state: &Shared, t: &Target, agent: &str) -> Value {
    let (member, officer) = member_of(state, agent).await;
    let choice = lane::assignment::choice(&member);
    let kept = tokio::task::spawn_blocking({
        let (profile, agent, choice) = (t.id.clone(), agent.to_owned(), choice.clone());
        move || lane::facts_cache::kept(&profile, &agent, &choice)
    })
    .await
    .ok()
    .flatten();
    let live = live_facts(state, t, agent).await;
    // Antigravity's status line is on screen from the start, before any answer: what an open
    // terminal showed is still told (`cli-cached`) once the line has ended. `observe` keeps only
    // values with source `cli`, never a setting.
    if let Some(f) = live.clone() {
        let (profile, agent, choice) = (t.id.clone(), agent.to_owned(), choice.clone());
        let _ = tokio::task::spawn_blocking(move || {
            lane::facts_cache::observe(&profile, &agent, &choice, &f)
        })
        .await;
    }
    let setting = match &live {
        // The live line runs with what it was started with: its own setting.
        Some(f) => (
            f.model
                .clone()
                .filter(|_| f.model_source == Some(lane::FactSource::Setting)),
            f.effort
                .clone()
                .filter(|_| f.effort_source == Some(lane::FactSource::Setting)),
        ),
        // OpenCode (API, local model, GLM): the model the profile names; it takes no effort.
        None if runtime::handles(&t.kind) => (state.runtime.profile_model(t, agent), None),
        None => lane::assignment::assigned(
            &t.kind,
            choice.0.as_deref(),
            choice.1.as_deref(),
            &lane::assignment::catalog(&t.id),
            lane::assignment::role_effort(&member, officer.as_deref()),
        ),
    };
    live.and_then(|f| f.reported_only())
        .unwrap_or_default()
        .or_cached(kept.as_ref())
        .or_setting(setting.0.as_deref(), setting.1.as_deref())
        .to_json()
}

/// This member as the crew record has them (`Null` when there is none), and the officer it names.
async fn member_of(state: &Shared, agent: &str) -> (Value, Option<String>) {
    let crew = state.crew.0.clone();
    let crew = tokio::task::spawn_blocking(move || crew())
        .await
        .ok()
        .flatten()
        .unwrap_or(Value::Null);
    let member = crew["members"]
        .as_array()
        .and_then(|m| m.iter().find(|m| m["id"] == agent))
        .cloned()
        .unwrap_or(Value::Null);
    let officer = app_platform::documents::officer_of(&crew).map(str::to_owned);
    (member, officer)
}

/// The kinds whose line an open terminal starts.
fn opens(kind: &str) -> bool {
    // Codex (`plan`) and OpenCode (`runtime::handles`): fork-f02's `open_lane`, one arm each below.
    lane::Cli::of(kind).is_some() || codex::takes_copy(kind) || runtime::handles(kind)
}

/// Starts this work's line in the background for its owner's terminal, unless a start runs. The
/// view is told `starting` meanwhile: a native start waits for the CLI's first screen, and that
/// wait holds the lanes, so it is never waited for inside a view's step.
fn open(state: &Shared, t: &Target, agent: &str, told: Option<Value>) {
    let key = (t.id.clone(), agent.to_owned());
    {
        let mut starts = starts(state);
        if matches!(starts.get(&key), Some(Start::Running)) {
            return;
        }
        starts.insert(key.clone(), Start::Running);
    }
    /// Whatever ends the start (an answer, a panic, the runtime closing) leaves no `Running`.
    struct Opening(Shared, (String, String));
    impl Drop for Opening {
        fn drop(&mut self) {
            let mut starts = starts(&self.0);
            if matches!(starts.get(&self.1), Some(Start::Running)) {
                starts.remove(&self.1);
            }
        }
    }
    let opening = Opening(state.clone(), key);
    let (t, agent) = (t.clone(), agent.to_owned());
    tokio::spawn(async move {
        match open_lane(&opening.0, &t, &agent, told).await {
            // A pause is not a failure of the CLI: after it the next open starts at once.
            Ok(()) | Err("paused") => {}
            Err(reason) => {
                starts(&opening.0).insert(opening.1.clone(), Start::Failed(reason, Instant::now()));
            }
        }
    });
}

/// Starts the line of this work with what the member is assigned (F46 v2: the model chosen and the
/// effort of `effortFor`, as a card shows it and a chat runs it). Nothing is asked of the model and
/// nothing is typed: a CLI that waits for sign-in, terms or trust stays up as `owner-action`. Only
/// the line's own CLI runs, as for a chat; an existing live line is kept as it is. The error is
/// the machine `reason` of `unavailable` (never the CLI's text), or `paused`.
async fn open_lane(
    state: &Shared,
    t: &Target,
    agent: &str,
    told: Option<Value>,
) -> Result<(), &'static str> {
    /// The CLI did not start (it exited, its tmux did not, no room for another line, no disk).
    const UNAVAILABLE: &str = "start_failed";
    /// The assignment is not one the CLI takes.
    const ASSIGNMENT: &str = "assignment_invalid";
    /// The profile's CLI is not installed.
    const NO_CLI: &str = "cli_missing";
    if pause::is_paused() {
        return Err("paused");
    }
    // An agent another machine is named for runs there: no CLI of theirs is started here.
    if super::works_elsewhere(state, agent).await {
        return Err("other_machine");
    }
    // `told`: the assignment of a paired machine's agent, whom this crew does not know.
    let (own, officer) = member_of(state, agent).await;
    let member = told.unwrap_or(own);
    let (model, effort) = lane::assignment::choice(&member);
    let (model, effort) = lane::assignment::assigned(
        &t.kind,
        model.as_deref(),
        effort.as_deref(),
        &lane::assignment::catalog(&t.id),
        lane::assignment::role_effort(&member, officer.as_deref()),
    );
    super::client_api::ready(super::clients::Client::of_profile(&t.kind))
        .await
        .map_err(|_| NO_CLI)?;
    if let Some(cli) = lane::Cli::of(&t.kind) {
        let body = json!({"model": model, "effort": effort});
        let spec = match cli {
            lane::Cli::Claude => {
                let (model, effort) = super::claude::options(&body).map_err(|_| ASSIGNMENT)?;
                lane::Spec {
                    cli,
                    bin: super::claude::Client::installed().binary().to_path_buf(),
                    lead: vec![],
                    model: model.map(str::to_owned),
                    effort: effort.map(str::to_owned),
                }
            }
            _ => super::native::lane_spec(cli, &body).map_err(|_| NO_CLI)?,
        };
        let spec = state.mirrors.cli_for(spec);
        if !spec.bin.is_absolute() || !spec.bin.is_file() {
            return Err(NO_CLI);
        }
        // A chat of this work holds its turn and starts the line itself.
        let Ok(turn) = state.hub.reserve(&t.id, agent) else {
            return Ok(());
        };
        let (_, fresh) = state
            .lanes
            .ensure(t, agent, spec)
            .await
            .map_err(|_| UNAVAILABLE)?;
        if fresh {
            // As a chat that starts a line: the new line has seen none of the conversation.
            turn.reset_completed();
        }
        return Ok(());
    }
    // Codex and OpenCode start their own lane: no turn, no prompt (fork-f02).
    let failed = |_: StatusCode| {
        if pause::is_paused() {
            "paused"
        } else {
            UNAVAILABLE
        }
    };
    if codex::takes_copy(&t.kind) {
        return state
            .codex
            .open_lane(t, agent, model, effort)
            .await
            .map_err(failed);
    }
    if runtime::handles(&t.kind) {
        return state
            .runtime
            .open_lane(t, agent, model)
            .await
            .map_err(failed);
    }
    Err("no-lane")
}

impl Mirrors {
    #[cfg(not(test))]
    fn cli_for(&self, spec: lane::Spec) -> lane::Spec {
        spec
    }

    #[cfg(test)]
    fn cli_for(&self, mut spec: lane::Spec) -> lane::Spec {
        if let Some(bin) = self.bin.lock().unwrap().clone() {
            spec.bin = bin;
        }
        spec
    }

    /// An open terminal starts this stand-in CLI in place of the installed one.
    #[cfg(test)]
    pub(super) fn start_with_for_test(&self, bin: std::path::PathBuf) {
        *self.bin.lock().unwrap() = Some(bin);
    }
}

/// The facts of the live line of this work, with its own setting; `None` without one.
async fn live_facts(state: &Shared, t: &Target, agent: &str) -> Option<lane::RuntimeFacts> {
    if let Some(cli) = lane::Cli::of(&t.kind) {
        return match state.lanes.status(&t.id, agent, cli).await {
            lane::Status::Live(l) => Some(l.actual().await),
            _ => None,
        };
    }
    if codex::takes_copy(&t.kind) {
        return state.codex.actual(&t.id, agent);
    }
    // OpenCode reports nothing of its own: the setting its line runs with.
    let p = state.runtime.pane(&t.id, agent).await?;
    Some(lane::RuntimeFacts::default().or_setting(p.model.as_deref(), p.effort.as_deref()))
}

/// A refusal of keystrokes: the status and the machine code the host words.
pub(super) type Refusal = (StatusCode, &'static str);
const INPUT_DENIED: Refusal = (DENIED, "input_denied");
const INPUT_PAUSED: Refusal = (StatusCode::LOCKED, "paused");
const INPUT_LIMIT: Refusal = (
    StatusCode::TOO_MANY_REQUESTS,
    super::threshold::REACHED_CODE,
);
const INPUT_STALE: Refusal = (BUSY, "connection_stale");
const INPUT_REPEATED: Refusal = (BUSY, "duplicate_input");
const INPUT_INVALID: Refusal = (INVALID, "invalid_input");
const INPUT_FAILED: Refusal = (FAILED, "input_failed");

/// The owner's keystrokes into the lane their view watches (`action: "input"`).
///
/// Only the local owner, only through their own open view (same profile, agent, line and
/// connection as at the attach), only out of pause. The bytes go to that tmux pane as they are (a paste as
/// [`pasted`] leaves it); they are not logged, not kept and never replayed: a new attach is a new connection.
pub(super) async fn input(state: &Shared, v: Value, caller: Caller) -> Result<Value, Refusal> {
    let req = keystrokes(state, &v, caller).await?;
    let Ok(t) = profiles::confirmed(&req.expected_profile) else {
        revoked_view(state, &req).await;
        return Err(INPUT_DENIED);
    };
    type_in(state, &t, &req, caller).await
}

/// Who may type and whether the call is well formed, before any profile or lane is looked at.
async fn keystrokes(state: &Shared, v: &Value, caller: Caller) -> Result<Request, Refusal> {
    // The local owner, or the ship's owner through the road of a joined computer: the machines slice lets
    // only a machine of the fleet send keystrokes (never a paired one). Anyone else: never.
    if caller == Caller::Other {
        return Err(INPUT_DENIED);
    }
    let req = parameters(v)
        .ok()
        .filter(|r| matches!(r.action.as_str(), "input" | "press"))
        .ok_or(INPUT_INVALID)?;
    state.reconcile_memory(&req.agent_id).await;
    if app_core::exclusion::is_excluded(&req.agent_id) {
        state.lanes.revoke_excluded().await;
        revoked_view(state, &req).await;
        return Err(INPUT_DENIED);
    }
    Ok(req)
}

/// Whether the keystrokes send a prompt: Enter outside a paste, which alone never sends one.
fn submits(req: &Request) -> bool {
    !req.paste && req.data.as_deref().is_some_and(|d| d.contains('\r'))
}

async fn type_in(
    state: &Shared,
    t: &Target,
    req: &Request,
    caller: Caller,
) -> Result<Value, Refusal> {
    state.lanes.revoke_excluded().await;
    // The road of a joined computer reaches only an alias of its own, never a member of this crew.
    match admit(state, t, req, caller == Caller::Delegated).await {
        Ok(()) => {}
        Err(Err(FAILED)) => return Err(INPUT_FAILED),
        // Not a member of this profile's crew (an open view was closed and told `revoked`).
        Err(_) => return Err(INPUT_DENIED),
    }
    // A line opened before the agent's machine changed stays to be read; nothing is typed into it.
    if super::works_elsewhere(state, &req.agent_id).await {
        return Err(INPUT_DENIED);
    }
    if pause::is_paused() {
        return Err(INPUT_PAUSED);
    }
    let text = req.data.as_deref().filter(|_| req.paste).map(pasted);
    // Nothing left of a paste: said before a line is looked for or a `seq` is taken.
    if text.as_deref() == Some("") {
        return Err(INPUT_INVALID);
    }
    // A Codex or OpenCode lane is not seen while its start-up lock is held for a moment: that
    // is asked again a few times before the view is called stale.
    let mut tries = 0;
    let pane = loop {
        match lookup(state, t, &req.agent_id).await {
            Found::Pane(p) => break p,
            Found::Gone("revoked") => return Err(INPUT_DENIED),
            Found::Gone("no-lane") if tries < 4 => tries += 1,
            Found::Gone(_) => return Err(INPUT_STALE),
        }
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    };
    let Some(data) = req.data.as_deref() else {
        return Err(INPUT_INVALID);
    };
    // F45: at the project's threshold no new turn is typed in; a running one is still answered, and so is
    // the CLI's own question, where its screen is recognised.
    if submits(req)
        && !pane.busy
        && (req.at_threshold || super::at_threshold(state, t).await)
        && super::consent::seen(pane.target.as_ref(), &t.kind, true)
            .await
            .is_none()
    {
        return Err(INPUT_LIMIT);
    }
    let key = (t.id.clone(), req.agent_id.clone());
    // This work's keystrokes one after another; nothing else waits for them.
    let turn = state.mirrors.typing(&key).await;
    let _turn = turn.lock().await;
    if req.action == "press" {
        // Nobody presses anything on a sign-in: it is the owner's.
        if super::consent::seen(pane.target.as_ref(), &t.kind, true).await == Some("login") {
            return Err(INPUT_DENIED);
        }
        if let Err(why) = terminal::put_in(pane.target.as_ref(), data.as_bytes(), false).await {
            #[cfg(test)]
            eprintln!("input_failed: {why}");
            #[cfg(not(test))]
            let _ = why;
            return Err(INPUT_FAILED);
        }
        return Ok(json!({ "pressed": true }));
    }
    let (Some(seq), Some(connection)) = (req.seq, req.connection.as_deref()) else {
        return Err(INPUT_INVALID);
    };
    let viewer = {
        // The shared list only for the check and the seq, never across the send.
        let mut slots = state.mirrors.slots.lock().await;
        let Some(slot) = slots.get_mut(&key).filter(|s| s.viewer.id() == connection) else {
            return Err(INPUT_STALE);
        };
        // The view must still watch the very lane it was attached to.
        if slot.viewer.exited() || !slot.viewer.watches(&pane.target) {
            return Err(INPUT_STALE);
        }
        if slot.typed.is_some_and(|last| seq <= last) {
            return Err(INPUT_REPEATED);
        }
        // Taken before the bytes go: a call that failed half-way is not typed twice.
        slot.typed = Some(seq);
        slot.viewer.clone()
    };
    let bytes = text.as_deref().unwrap_or(data).as_bytes();
    if let Err(why) = viewer.send(bytes, req.paste).await {
        // The cause, never the keystrokes; a test that sees `input_failed` shows it.
        #[cfg(test)]
        eprintln!("input_failed: {why}");
        #[cfg(not(test))]
        let _ = why;
        return Err(INPUT_FAILED);
    }
    viewer.touch();
    Ok(json!({ "accepted": data.len(), "seq": seq }))
}

/// The alias a paired machine's member works under here (`machines/delegation.rs:local_id`): `peer_` and a
/// SHA-256 digest. Only the machines slice derives it, from the pair's current grant; a request cannot name
/// another pair's alias, and a line only exists for the alias that was chatted under.
pub(super) fn peer_alias(agent: &str) -> bool {
    agent.strip_prefix("peer_").is_some_and(|d| {
        d.len() == 64
            && d.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

type Reply = Result<Value, StatusCode>;
type Slots = Mutex<HashMap<(String, String), Slot>>;

/// Who may look at this work: a paired machine's alias, or a crew member of this profile. `Err`
/// carries the answer that ends the request (a refusal, or `revoked` for an open view).
async fn admit(state: &Shared, t: &Target, req: &Request, delegated: bool) -> Result<(), Reply> {
    if delegated {
        // A paired machine's member: only the alias, and only while this profile has its line under it.
        if !peer_alias(&req.agent_id) {
            return Err(Err(DENIED));
        }
        // The alias is derived by the machines slice from the pair that asked, so a `peer_` alias here is this
        // pair's own. Opening its terminal (`attach` with `start`): which agent is on this machine is the pair's
        // side to say, and a revoked pair never gets this far.
        if req.action == "attach" && req.start {
            return Ok(());
        }
        // No line yet: the view says so (nothing is started and nothing is asked of the model).
        // The line ended (the pair was revoked, the work moved): an open view is told, otherwise refused.
        match lookup(state, t, &req.agent_id).await {
            Found::Pane(_) => {}
            Found::Gone("no-lane") => {
                if let Some(told) = revoked_view(state, req).await {
                    return Err(Ok(told));
                }
                let shown = Shown {
                    state: "no-lane",
                    cols: lane::COLS,
                    rows: lane::ROWS,
                    history: 0,
                    busy: false,
                    model: None,
                    effort: None,
                };
                return Err(Ok(answer(t, &req.agent_id, shown)));
            }
            Found::Gone(_) => return Err(revoked_view(state, req).await.ok_or(DENIED)),
        }
        return Ok(());
    }
    // The employee must be a crew member who works with this profile.
    let crew = state.crew.0.clone();
    let crew = tokio::task::spawn_blocking(move || crew())
        .await
        .map_err(|_| Err(FAILED))?;
    let Some(c) = crew else {
        return Err(Err(DENIED));
    };
    if !member_has_profile(&c, &req.agent_id, &t.id) {
        // Taken off the crew or moved to another profile: the lane does not outlive that.
        if let Some(cli) = lane::Cli::of(&t.kind) {
            state.lanes.revoke_agent(&t.id, &req.agent_id, cli).await;
        }
        return Err(revoked_view(state, req).await.ok_or(DENIED));
    }
    Ok(())
}

/// One request against one live pane: what is needed to answer in the mirror's shape.
struct View<'a> {
    t: &'a Target,
    req: &'a Request,
    pane: &'a Pane,
    key: (String, String),
    paused: bool,
    cols: u16,
    rows: u16,
    history: u32,
    /// F54: the owner's decision the CLI's screen waits for (`owner-action`), if any.
    owner: Option<&'static str>,
}

impl View<'_> {
    fn base(&self, state: &'static str, cols: u16, rows: u16, history: u32) -> Value {
        let shown = Shown {
            state,
            cols,
            rows,
            history,
            busy: self.pane.busy,
            model: self.pane.model.as_deref(),
            effort: self.pane.effort.as_deref(),
        };
        let mut out = answer(self.t, &self.req.agent_id, shown);
        super::consent::mark_owner_action(&mut out, self.owner);
        out
    }

    fn signal(&self, state: State) {
        activity::report(Source::Terminal, &self.req.agent_id, state);
    }

    /// Opens the one read-only view of this work (a second one needs `takeover` or a stale one).
    async fn attach(&self, slots: &Slots) -> Reply {
        if self.paused {
            return Ok(self.base("paused", self.cols, self.rows, self.history));
        }
        let existing = slots.lock().await.get(&self.key).map(|s| s.viewer.clone());
        if let Some(existing) = existing {
            if !self.req.takeover && !existing.stale(Instant::now()) {
                return Err(BUSY);
            }
            let old = slots.lock().await.remove(&self.key);
            if let Some(old) = old {
                old.viewer.close().await;
            }
        }
        let pane = self.pane;
        let attached = Viewer::attach(
            pane.target.clone(),
            self.req.cols.unwrap_or(0),
            self.req.rows.unwrap_or(0),
            pane.redactor.clone(),
            pane.life.clone(),
        )
        .await;
        let viewer = match attached {
            Ok(v) => Arc::new(v),
            // The lane ended between the lookup and the attach.
            Err(MISSING) => return Ok(self.base("stopped", self.cols, self.rows, 0)),
            Err(status) => {
                self.signal(State::Failure);
                return Err(status);
            }
        };
        let f = settled(pane.target.as_ref(), viewer.dimensions()).await;
        let history = f.map_or(0, |f| f.history);
        let (c, r) = f.map_or(viewer.dimensions(), |f| (f.cols, f.rows));
        let mut out = self.base("live", c, r, history);
        out["connection"] = json!(viewer.id());
        // The first frame comes with the attach: nobody waits for the next read.
        match viewer.read(0).await {
            Ok(p) if !p.closed => {
                out["cursor"] = json!(p.cursor);
                if !p.data.is_empty() {
                    out["data"] = json!(p.data);
                }
            }
            _ => out["cursor"] = json!(0),
        }
        let kind = kind_name(self.t).to_owned();
        slots.lock().await.insert(
            self.key.clone(),
            Slot {
                viewer,
                history,
                kind,
                typed: None,
            },
        );
        self.signal(State::Working);
        Ok(out)
    }

    async fn detach(&self, slots: &Slots, viewer: &Viewer, history: u32) -> Reply {
        slots.lock().await.remove(&self.key);
        viewer.close().await;
        self.signal(State::Finished);
        let state = if self.paused { "paused" } else { "live" };
        Ok(self.base(state, self.cols, self.rows, history))
    }

    async fn resize(&self, viewer: &Viewer, history: u32) -> Reply {
        if self.paused {
            return Ok(self.base("paused", self.cols, self.rows, history));
        }
        let want = (self.req.cols.unwrap_or(0), self.req.rows.unwrap_or(0));
        viewer.resize(want.0, want.1).await.map_err(|_| BUSY)?;
        // The window size the server really has now, not the one that was asked for.
        let f = settled(self.pane.target.as_ref(), want).await;
        let (c, r) = f.map_or(viewer.dimensions(), |f| (f.cols, f.rows));
        let mut out = self.base("live", c, r, history);
        out["connection"] = json!(viewer.id());
        Ok(out)
    }

    async fn read(&self, slots: &Slots, viewer: &Viewer, history: u32) -> Reply {
        if self.paused {
            return Ok(self.base("paused", self.cols, self.rows, history));
        }
        let asked = self.req.cursor.unwrap_or(0);
        let stale = viewer
            .cursor()
            .is_some_and(|c| asked != c && asked + 1 != c);
        let packet = if stale {
            viewer.resync().await?
        } else {
            viewer.read(asked).await?
        };
        if packet.closed {
            slots.lock().await.remove(&self.key);
            self.signal(State::Finished);
            return Ok(self.base("stopped", self.cols, self.rows, history));
        }
        let mut out = self.base("live", self.cols, self.rows, history);
        out["connection"] = json!(packet.connection_id);
        out["cursor"] = json!(packet.cursor);
        if !packet.data.is_empty() {
            out["data"] = json!(packet.data);
        }
        Ok(out)
    }
}

async fn serve(state: &Shared, t: &Target, req: Request, caller: Caller) -> Reply {
    let delegated = caller == Caller::Delegated;
    state.lanes.revoke_excluded().await;
    if let Err(reply) = admit(state, t, &req, delegated).await {
        // A card asking for facts is told there is no live line, not shown a view's state.
        return match reply {
            Ok(_) if req.action == "facts" => Ok(json!({})),
            other => other,
        };
    }
    if req.action == "facts" {
        return Ok(facts_of(state, t, &req.agent_id).await);
    }
    // F73: nothing is started for a look; no live line, `{}`.
    if req.action == "screen" {
        let Found::Pane(pane) = lookup(state, t, &req.agent_id).await else {
            return Ok(json!({}));
        };
        let target = pane.target.as_ref();
        let question = super::consent::seen(target, &t.kind, true).await;
        let screen = terminal::run(
            target,
            &["capture-pane", "-p", "-t", terminal::SESSION],
            None,
        )
        .await
        .ok_or(FAILED)?;
        let screen = String::from_utf8_lossy(&screen);
        return Ok(shot(question, &screen, &pane.redactor));
    }
    let key = (t.id.clone(), req.agent_id.clone());
    let gate = state.mirrors.gate(&key).await;
    let _turn = gate.lock().await;
    let slots = &state.mirrors.slots;
    let default = (lane::COLS, lane::ROWS);
    let gone = |why: &'static str| Shown {
        state: why,
        cols: default.0,
        rows: default.1,
        history: 0,
        busy: false,
        model: None,
        effort: None,
    };
    // Only the local owner or a paired machine, opening the terminal and asking for it, starts the line.
    let opening = req.action == "attach" && req.start && caller != Caller::Other;
    let started = {
        let mut starts = starts(state);
        match starts.get(&key) {
            // Looking the line up now would wait for its start.
            Some(Start::Running) => Some(("starting", None)),
            Some(Start::Failed(reason, at)) if at.elapsed() < RETRY => {
                opening.then_some(("unavailable", Some(*reason)))
            }
            Some(Start::Failed(..)) => {
                starts.remove(&key);
                None
            }
            None => None,
        }
    };
    if let Some((why, reason)) = started {
        let mut out = answer(t, &req.agent_id, gone(why));
        if let Some(reason) = reason {
            out["reason"] = json!(reason);
        }
        return Ok(out);
    }
    let pane = match lookup(state, t, &req.agent_id).await {
        Found::Pane(p) => p,
        Found::Gone(why) => {
            let old = slots.lock().await.remove(&key);
            if let Some(old) = old {
                old.viewer.close().await;
                // A view closing is not a fault: the lane tells the watch when it really failed.
                activity::report(Source::Terminal, &req.agent_id, State::Finished);
            }
            let why = match why {
                // `revoked` too: `admit` has just found the agent on this profile, so an old line's mark
                // is of a seat that is given back.
                "no-lane" | "stopped" | "unavailable" | "revoked" if opening && opens(&t.kind) => {
                    if pause::is_paused() {
                        "paused"
                    } else {
                        let told = (caller == Caller::Delegated)
                            .then(|| json!({"model": req.model, "effort": req.effort}));
                        open(state, t, &req.agent_id, told);
                        "starting"
                    }
                }
                other => other,
            };
            return Ok(answer(t, &req.agent_id, gone(why)));
        }
    };
    let facts = terminal::facts(pane.target.as_ref()).await;
    let (cols, rows) = facts.map_or(default, |f| (f.cols, f.rows));
    let view = View {
        t,
        req: &req,
        pane: &pane,
        key: key.clone(),
        paused: pause::is_paused(),
        cols,
        rows,
        history: facts.map_or(0, |f| f.history),
        owner: super::consent::seen(pane.target.as_ref(), &t.kind, false).await,
    };
    if req.action == "attach" {
        return view.attach(slots).await;
    }
    let connection = req.connection.as_deref().unwrap_or_default();
    let found = slots
        .lock()
        .await
        .get(&key)
        .filter(|s| s.viewer.id() == connection)
        .map(|s| (s.viewer.clone(), s.history));
    let Some((viewer, history)) = found else {
        return Err(MISSING);
    };
    match req.action.as_str() {
        "detach" => view.detach(slots, &viewer, history).await,
        "resize" => view.resize(&viewer, history).await,
        _ => view.read(slots, &viewer, history).await,
    }
}

/// A crew where the given employees work with `profile`.
/// The open view of a work whose profile or crew place is gone: the slot closes, the answer is
/// `revoked` (200). `None` when nothing was open: that is a stranger, not a revocation.
async fn revoked_view(state: &Shared, req: &Request) -> Option<Value> {
    let key = (req.expected_profile.clone(), req.agent_id.clone());
    // After the step of this work that is running, so a view being opened is not left behind.
    let gate = state.mirrors.gate(&key).await;
    let _turn = gate.lock().await;
    let slot = state.mirrors.slots.lock().await.remove(&key)?;
    let (cols, rows) = slot.viewer.dimensions();
    slot.viewer.close().await;
    // Read only: a revoked work is an owner's decision, not a fault, and needs no signal of its own.
    activity::report(Source::Terminal, &req.agent_id, State::Finished);
    Some(json!({
        "state": "revoked",
        "profileId": req.expected_profile,
        "agentId": req.agent_id,
        "kind": slot.kind,
        "cols": cols,
        "rows": rows,
        "historyLines": slot.history,
        "busy": false,
        "write": false,
    }))
}

/// Test entry: the profile is given, not read from the profile store.
#[cfg(test)]
pub(super) async fn handle_for(state: &Shared, t: &Target, v: Value) -> Result<Value, StatusCode> {
    handle_for_as(state, t, v, false).await
}

#[cfg(test)]
pub(super) async fn handle_for_as(
    state: &Shared,
    t: &Target,
    v: Value,
    delegated: bool,
) -> Result<Value, StatusCode> {
    let caller = if delegated {
        Caller::Delegated
    } else {
        Caller::Owner
    };
    handle_for_caller(state, t, v, caller).await
}

/// Test entry for any caller: the profile is given, not read from the profile store.
#[cfg(test)]
pub(super) async fn handle_for_caller(
    state: &Shared,
    t: &Target,
    v: Value,
    caller: Caller,
) -> Result<Value, StatusCode> {
    if v["action"] == "input" {
        return Err(DENIED);
    }
    let req = parameters(&v)?;
    state.reconcile_memory(&req.agent_id).await;
    if app_core::exclusion::is_excluded(&req.agent_id) {
        state.lanes.revoke_excluded().await;
        if req.action == "facts" {
            return Ok(json!({}));
        }
        return revoked_view(state, &req).await.ok_or(DENIED);
    }
    let facts = req.action == "facts";
    let reply = serve(state, t, req, caller).await?;
    Ok(if facts { reply } else { stamp(reply, caller) })
}

/// Test entry for keystrokes: the profile is given, not read from the profile store.
#[cfg(test)]
pub(super) async fn input_for(
    state: &Shared,
    t: &Target,
    v: Value,
    caller: Caller,
) -> Result<Value, Refusal> {
    let req = keystrokes(state, &v, caller).await?;
    type_in(state, t, &req, caller).await
}

#[cfg(test)]
pub(super) fn test_crew(profile: &str, agents: &[&str]) -> Crew {
    let crew = json!({
        "firstOfficer": "mira",
        "subscriptions": [{"id": "sub", "profileId": profile}],
        "members": agents.iter().map(|a| json!({"id": a, "kind": "agent", "subscriptionId": "sub"})).collect::<Vec<_>>(),
    });
    Crew(Arc::new(move || Some(crew.clone())))
}

#[cfg(test)]
mod gate_tests {
    use super::*;
    use std::time::Duration;
    use tokio::time::timeout;

    fn key(agent: &str) -> (String, String) {
        ("p".into(), agent.into())
    }

    /// A slow step of one work (an attach, a read that waits for output) holds its own gate only:
    /// the list of open views and the view of another work stay free.
    #[tokio::test]
    async fn a_slow_step_of_one_work_does_not_hold_up_another_work() {
        let mirrors = Mirrors::default();
        let a = mirrors.gate(&key("a")).await;
        let _slow = a.lock().await;
        let quick = Duration::from_millis(100);
        assert!(
            timeout(quick, mirrors.slots.lock()).await.is_ok(),
            "the list of views is held"
        );
        let b = mirrors.gate(&key("b")).await;
        assert!(
            timeout(quick, b.lock()).await.is_ok(),
            "another work waits for this one"
        );
        // The same work does follow its own earlier step.
        let again = mirrors.gate(&key("a")).await;
        assert!(
            timeout(quick, again.lock()).await.is_err(),
            "one work is served twice at once"
        );
    }
}
