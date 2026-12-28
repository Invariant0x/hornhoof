//! What a page or another computer asks of a work's console (F66): it is the core's program's, and here is who
//! may ask what of it.
//!
//! `facts` (F46) answers only the model and effort of a member, for a card without a terminal.
//!
//! The captain types into the view they attached (`input`): nothing of the keys is logged, kept or replayed.
//!
//! F73: the duty engineer reads what a console shows (`screen`, `shot`) and presses one key into it (`press`).
use super::{
    Shared, assignment, core_view, crew_now,
    profiles::{self, Target},
    program,
    runtime::{self, filters::Redactor},
    runtime_facts::RuntimeFacts,
};
use app_core::pause;
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

pub(super) const COLS: u16 = 120;
pub(super) const ROWS: u16 = 36;

pub(super) type Refusal = (StatusCode, &'static str);

const INVALID: StatusCode = StatusCode::BAD_REQUEST;

const BUSY: StatusCode = StatusCode::CONFLICT;

const DENIED: StatusCode = StatusCode::FORBIDDEN;

const FAILED: StatusCode = StatusCode::BAD_GATEWAY;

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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    expected_profile: String,
    agent_id: String,
    action: String,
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
    #[serde(rename = "model")]
    _model: Option<String>,
    #[serde(default, rename = "effort")]
    _effort: Option<String>,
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
        "facts" | "screen" => {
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

/// What `screen` answers: the question the CLI stands at and its pane, secrets masked. The whole pane: a client may
/// keep a short talk at the top and its input box at the bottom.
/// A sign-in screen holds its address and code, so only its kind is told.
pub(super) fn shot(question: Option<&str>, screen: &str, redactor: &Redactor) -> Value {
    if question == Some("login") {
        return json!({ "question": "login" });
    }
    let shown = screen.trim_end();
    let masked = Redactor::with_token_scrub(&[]).scrub(&redactor.scrub(shown));
    json!({ "question": question, "screen": masked })
}

#[cfg(test)]
#[path = "../tests/screen_shot.rs"]
mod tests;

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
    /// The captain with the owner's authority.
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

/// `write` is the server's word: only the captain (here or from the ship), out of pause, on their live line.
fn stamp(mut reply: Value, caller: Caller) -> Value {
    if reply.is_object() {
        reply["write"] =
            json!(caller != Caller::Other && writable(&reply["state"]) && !pause::is_paused());
    }
    reply
}

/// One key at a time for each work: keys of one view reach its console in their order.
#[derive(Default)]
pub(super) struct Typing(Mutex<HashMap<(String, String), Key>>);

/// One work's turn to type.
type Key = Arc<tokio::sync::Mutex<()>>;

impl Typing {
    fn of(&self, work: (String, String)) -> Key {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.entry(work).or_default().clone()
    }
}

type Reply = Result<Value, StatusCode>;

/// No console to show; the state says why.
fn gone(t: &Target, agent: &str, why: &str) -> Value {
    json!({
        "state": why,
        "profileId": t.id,
        "agentId": agent,
        "kind": t.kind,
        "cols": COLS,
        "rows": ROWS,
        "historyLines": 0,
        "busy": false,
        "write": false,
    })
}

/// `delegated`: the request came from a paired machine through the private port. Such a member has no seat in
/// this crew; its work is the console of this profile under the alias the machine derived from the pair's grant.
pub(super) async fn handle_with(state: &Shared, v: Value, caller: Caller) -> Reply {
    handle_of(state, v, caller, profiles::confirmed).await
}

/// `profile`: the confirmed profile of this id (a test gives its own).
async fn handle_of(
    state: &Shared,
    v: Value,
    caller: Caller,
    profile: impl FnOnce(&str) -> Result<Target, String>,
) -> Reply {
    // Keystrokes have their own entry (`input`) with their own answers.
    if matches!(v["action"].as_str(), Some("input" | "press")) {
        return Err(DENIED);
    }
    let req = parameters(&v)?;
    state.reconcile_memory(&req.agent_id).await;
    // An excluded member keeps no live access.
    if app_core::exclusion::is_excluded(&req.agent_id) {
        return match req.action.as_str() {
            "facts" => Ok(json!({})),
            _ => Err(DENIED),
        };
    }
    let t = profile(&req.expected_profile).map_err(|_| DENIED)?;
    admit(state, &t, &req, caller == Caller::Delegated).await?;
    if req.action == "facts" {
        return Ok(facts_of(state, &t, &req.agent_id).await);
    }
    // F73: nothing is started for a look; no console, `{}`.
    let reply = if req.action == "screen" {
        let work = work_of(&t, &req);
        let Some(seen) = core_view::screen(state, work.agent).await else {
            return Ok(json!({}));
        };
        let screen = seen.said["screen"].as_str().unwrap_or_default();
        shot(seen.said["for"].as_str(), screen, &work.redactor())
    } else {
        in_core(state, &t, &req, caller).await?
    };
    Ok(stamp(reply, caller))
}

/// The employee must be a crew member who works with this profile; a paired machine's, its alias.
async fn admit(
    state: &Shared,
    t: &Target,
    req: &Request,
    delegated: bool,
) -> Result<(), StatusCode> {
    if delegated {
        return peer_alias(&req.agent_id).then_some(()).ok_or(DENIED);
    }
    let crew = state.crew.0.clone();
    let crew = tokio::task::spawn_blocking(move || crew())
        .await
        .map_err(|_| FAILED)?;
    let member = crew.is_some_and(|c| member_has_profile(&c, &req.agent_id, &t.id));
    member.then_some(()).ok_or(DENIED)
}

/// F46: the model and effort of this member as the assignment has them.
async fn facts_of(state: &Shared, t: &Target, agent: &str) -> Value {
    let crew = crew_now(state).await;
    let member = crew.as_ref().and_then(|c| {
        let members = c["members"].as_array()?;
        members.iter().find(|m| m["id"] == agent)
    });
    let member = member.cloned().unwrap_or_default();
    let officer = app_platform::documents::first_officer("shared/crew");
    // OpenCode (API, local model, GLM): the model the profile names; it takes no effort.
    let (model, effort) = match runtime::handles(&t.kind) {
        true => (state.runtime.profile_model(t, agent), None),
        false => {
            let (model, effort) = assignment::choice(&member);
            assignment::assigned(
                &t.kind,
                model.as_deref(),
                effort.as_deref(),
                &assignment::catalog(&t.id),
                assignment::role_effort(&member, officer.as_deref()),
            )
        }
    };
    RuntimeFacts::default()
        .or_setting(model.as_deref(), effort.as_deref())
        .to_json()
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

/// The work a request names, for a console of the core's program.
fn work_of<'a>(t: &'a Target, req: &'a Request) -> core_view::Work<'a> {
    core_view::Work {
        profile: &t.id,
        kind: &t.kind,
        home: &t.home,
        agent: &req.agent_id,
    }
}

/// The mirror's requests for a console of the core's program.
async fn in_core(state: &Shared, t: &Target, req: &Request, caller: Caller) -> Reply {
    let work = work_of(t, req);
    let size = (req.cols.unwrap_or(COLS), req.rows.unwrap_or(ROWS));
    let view = req.connection.as_deref().unwrap_or_default();
    if pause::is_paused() {
        let mut out = gone(t, &req.agent_id, "paused");
        if let Some(cursor) = req.cursor {
            out["connection"] = json!(view);
            out["cursor"] = json!(cursor);
        }
        return Ok(out);
    }
    let mut out = match req.action.as_str() {
        // Only the captain, opening the terminal and asking for it, brings it up.
        "attach" if caller == Caller::Other => core_view::attach(state, &work, size, false).await,
        "attach" if req.start => {
            // A joined computer is not told the crew: its program keeps what the last turn declared.
            if caller == Caller::Owner {
                program::declare_at_open(state, work.agent).await;
            }
            core_view::attach(state, &work, size, true).await
        }
        "attach" => Ok(gone(t, &req.agent_id, "no-lane")),
        "read" => core_view::read(state, &work, view, req.cursor.unwrap_or(0)).await,
        // One who only looks neither resizes nor closes what the captain may be reading.
        _ if caller == Caller::Other => core_view::kept(state, &work, view),
        "resize" => core_view::resize(state, &work, view, size).await,
        _ => core_view::detach(state, &work, view).await,
    }?;
    // What the ship declared, not what a screen shows.
    let (model, effort) = program::told(work.agent);
    if let Some(model) = model {
        out["model"] = json!(model);
    }
    if let Some(effort) = effort {
        out["effort"] = json!(effort);
    }
    Ok(out)
}

pub(super) async fn input(state: &Shared, v: Value, caller: Caller) -> Result<Value, Refusal> {
    let req = keystrokes(state, &v, caller).await?;
    let t = profiles::confirmed(&req.expected_profile).map_err(|_| INPUT_DENIED)?;
    type_in(state, &t, &req, caller).await
}

/// Who may type and whether the call is well formed, before any profile or lane is looked at.
async fn keystrokes(state: &Shared, v: &Value, caller: Caller) -> Result<Request, Refusal> {
    // The captain, or the ship's captain through the road of a joined computer: the machines slice lets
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
    // The road of a joined computer reaches only an alias of its own, never a member of this crew.
    match admit(state, t, req, caller == Caller::Delegated).await {
        Ok(()) => {}
        Err(FAILED) => return Err(INPUT_FAILED),
        Err(_) => return Err(INPUT_DENIED),
    }
    // A console opened before the agent's machine changed stays to be read; nothing is typed into it.
    if super::works_elsewhere(state, &req.agent_id).await {
        return Err(INPUT_DENIED);
    }
    if pause::is_paused() {
        return Err(INPUT_PAUSED);
    }
    match req.action.as_str() {
        "press" => press_in_core(state, t, req).await,
        _ => type_in_core(state, t, req).await,
    }
}

/// The duty engineer's one key into a console of the core's program.
async fn press_in_core(state: &Shared, t: &Target, req: &Request) -> Result<Value, Refusal> {
    let Some(data) = req.data.as_deref() else {
        return Err(INPUT_INVALID);
    };
    let Some(at) = core_view::screen(state, work_of(t, req).agent).await else {
        return Err(INPUT_STALE);
    };
    let seen = &at.said;
    // Nobody presses anything on a sign-in: it is the owner's.
    if seen["for"] == "login" {
        return Err(INPUT_DENIED);
    }
    if submits(req)
        && seen.get("turn").is_none()
        && seen["state"] != "needs_person"
        && super::at_threshold(state, t).await
    {
        return Err(INPUT_LIMIT);
    }
    match core_view::press(state, &at, data).await {
        true => Ok(json!({ "pressed": true })),
        false => Err(INPUT_FAILED),
    }
}

/// The keystrokes of a view of the core's program.
async fn type_in_core(state: &Shared, t: &Target, req: &Request) -> Result<Value, Refusal> {
    let (Some(seq), Some(view), Some(data)) =
        (req.seq, req.connection.as_deref(), req.data.as_deref())
    else {
        return Err(INPUT_INVALID);
    };
    // The marks of a bracketed paste: a client on a screen asks for them.
    let text = match req.paste {
        true => format!("\x1b[200~{}\x1b[201~", pasted(data)),
        false => data.to_owned(),
    };
    if submits(req)
        && (req.at_threshold || super::at_threshold(state, t).await)
        && core_view::would_begin_a_turn(state, view).await
    {
        return Err(INPUT_LIMIT);
    }
    let turn = state.typing.of((t.id.clone(), req.agent_id.clone()));
    let _turn = turn.lock().await;
    match core_view::keys(state, &work_of(t, req), view, seq, &text).await {
        core_view::Typed::Sent => Ok(json!({ "accepted": data.len(), "seq": seq })),
        core_view::Typed::Gone => Err(INPUT_STALE),
        core_view::Typed::Repeated => Err(INPUT_REPEATED),
        core_view::Typed::Denied => Err(INPUT_DENIED),
        core_view::Typed::Failed => Err(INPUT_FAILED),
    }
}
