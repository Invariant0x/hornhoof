//! The terminal of a console that lives in the core's program (`aicore`): the mirror's requests become the
//! program's, and the page is told the states the program names. Nothing about a console is decided here.
//!
//! One thing is remembered: whose each open view is, so that nobody types into another's by naming its id, and
//! which one a person who only looks reads along. A restart of the server forgets it, the page attaches again
//! and the program brings the console up.

use super::{Shared, program, runtime::filters::Redactor};
use app_platform::aicore::{self, Aicore};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// The history a view's first drawing brings, at most.
const HISTORY: u32 = 10_000;
/// How long a read waits for the console to print.
const WAIT_MS: u32 = 1_000;
/// The most bytes one request of keys carries.
const KEYS_MOST: usize = 4096;

#[derive(Clone)]
pub(super) struct Held {
    profile: String,
    agent: String,
    size: (u16, u16),
    /// The state the last answer about the console told.
    shown: &'static str,
    /// What the last read asked for: asked again, it gives the same piece and the state now.
    after: i64,
    /// The last `seq` typed through this view: a repeat or an older one is refused.
    typed: Option<u64>,
    /// The work's latest view, which the program has not taken over.
    current: bool,
}

pub(super) struct Views {
    pub program: Option<Arc<Aicore>>,
    held: Mutex<HashMap<String, Held>>,
}

impl Default for Views {
    fn default() -> Self {
        Views {
            program: aicore::ship(),
            held: Mutex::default(),
        }
    }
}

impl Views {
    fn held(&self) -> MutexGuard<'_, HashMap<String, Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The view `id`, if it is this work's.
    fn of(&self, id: &str, profile: &str, agent: &str) -> Option<Held> {
        let held = self.held().get(id).cloned()?;
        (held.profile == profile && held.agent == agent).then_some(held)
    }
}

/// The work a request of the page names.
pub(super) struct Work<'a> {
    pub profile: &'a str,
    pub kind: &'a str,
    pub agent: &'a str,
    pub home: &'a Path,
}

impl Work<'_> {
    /// What a screen of this work is shown without: the ship's private folder, tokens and its secrets.
    pub(super) fn redactor(&self) -> Redactor {
        program::redactor(self.agent, &[&self.home.to_string_lossy()])
    }

    fn answer(&self, state: &str, (cols, rows): (u16, u16)) -> Value {
        json!({
            "state": state, "profileId": self.profile, "agentId": self.agent, "kind": self.kind,
            "cols": cols, "rows": rows, "historyLines": HISTORY, "busy": false, "write": false,
        })
    }
}

async fn ask(
    state: &Shared,
    method: Method,
    path: &str,
    sent: Option<&Value>,
) -> Result<(StatusCode, Value), StatusCode> {
    let program = state.views.program.as_ref();
    let program = program.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let asked = program.request(method, path, sent).await;
    asked.map_err(|_| StatusCode::BAD_GATEWAY)
}

/// The talk whose console a person or the duty engineer is shown: the chat's, or the crew's when only that one
/// works or asks.
async fn talk_of(state: &Shared, agent: &str) -> &'static str {
    let mut up = None;
    for talk in ["talk", "crew"] {
        let path = format!("terminals/{agent}/{talk}");
        let Ok((_, said)) = ask(state, Method::GET, &path, None).await else {
            break;
        };
        // A question at a start waits for somebody and has no turn yet.
        if said.get("turn").is_some() || said["state"] == "needs_person" {
            return talk;
        }
        if said["state"].as_str().is_some_and(|s| s != "down") {
            up = up.or(Some(talk));
        }
    }
    up.unwrap_or("talk")
}

/// `may_type`: the captain, here or from the ship. They open a view, which takes over the one before. Anyone
/// else reads along the view there is, and begins no console.
pub(super) async fn attach(
    state: &Shared,
    work: &Work<'_>,
    size: (u16, u16),
    may_type: bool,
) -> Result<Value, StatusCode> {
    let told = |view: &str, after: i64, size| {
        let mut told = work.answer("starting", size);
        told["connection"] = json!(view);
        told["cursor"] = json!(after);
        told
    };
    if !may_type {
        let current = state.views.held().iter().find_map(|(view, held)| {
            let its = held.profile == work.profile && held.agent == work.agent;
            (its && held.current).then(|| (view.clone(), held.size))
        });
        if let Some((view, size)) = current {
            return Ok(told(&view, 0, size));
        }
    }
    let path = format!(
        "terminals/{}/{}",
        work.agent,
        talk_of(state, work.agent).await
    );
    let mut sent = json!({ "cols": size.0, "rows": size.1, "write": may_type });
    if !may_type {
        sent["start"] = json!(false);
    }
    let (status, said) = ask(state, Method::POST, &path, Some(&sent)).await?;
    let Some(view) = said["view"].as_str().filter(|_| status.is_success()) else {
        // No console to show: none is up, or the agent was never told to the program.
        return Ok(work.answer("no-lane", size));
    };
    let after = said["n"].as_i64().unwrap_or(0);
    let held = Held {
        profile: work.profile.into(),
        agent: work.agent.into(),
        size,
        shown: "starting",
        after,
        typed: None,
        current: true,
    };
    let mut views = state.views.held();
    for other in views.values_mut() {
        other.current &= other.profile != work.profile || other.agent != work.agent;
    }
    views.insert(view.to_owned(), held);
    drop(views);
    Ok(told(view, after, size))
}

pub(super) async fn read(
    state: &Shared,
    work: &Work<'_>,
    view: &str,
    after: i64,
) -> Result<Value, StatusCode> {
    let held = state.views.of(view, work.profile, work.agent);
    let held = held.ok_or(StatusCode::NOT_FOUND)?;
    let path = format!("views/{view}?after={after}&wait={WAIT_MS}");
    let (status, said) = ask(state, Method::GET, &path, None).await?;
    if status == StatusCode::NOT_FOUND {
        state.views.held().remove(view);
        return Err(StatusCode::NOT_FOUND);
    }
    if !status.is_success() {
        return Err(StatusCode::BAD_GATEWAY);
    }
    let shown = match said["state"].as_str() {
        Some("starting") => "starting",
        Some("live") => "live",
        Some("needs_person") => "owner-action",
        Some("ended") if said["why"] == "taken_over" => "busy-elsewhere",
        Some("ended") => "stopped",
        _ => return Err(StatusCode::BAD_GATEWAY),
    };
    if let Some(held) = state.views.held().get_mut(view) {
        held.after = after;
        held.shown = shown;
    }
    if said["state"] == "ended" {
        state.views.held().remove(view);
    }
    let mut told = work.answer(shown, held.size);
    // Also `null`: a turn the person typed.
    told["busy"] = json!(said.get("turn").is_some());
    told["connection"] = json!(view);
    told["cursor"] = said["n"].clone();
    if let Some(data) = said["data"].as_str().filter(|data| !data.is_empty()) {
        told["data"] = json!(work.redactor().scrub_screen(data));
    }
    if shown == "owner-action" {
        told["ownerAction"] = json!({ "kind": said["for"], "provider": work.kind });
    }
    Ok(told)
}

pub(super) async fn resize(
    state: &Shared,
    work: &Work<'_>,
    view: &str,
    size: (u16, u16),
) -> Result<Value, StatusCode> {
    let held = state.views.of(view, work.profile, work.agent);
    let shown = held.ok_or(StatusCode::NOT_FOUND)?.shown;
    let sent = json!({ "cols": size.0, "rows": size.1 });
    let path = format!("views/{view}/size");
    let (status, _) = ask(state, Method::PUT, &path, Some(&sent)).await?;
    if !status.is_success() {
        return Err(StatusCode::CONFLICT);
    }
    if let Some(held) = state.views.held().get_mut(view) {
        held.size = size;
    }
    let mut told = work.answer(shown, size);
    told["connection"] = json!(view);
    Ok(told)
}

pub(super) async fn detach(
    state: &Shared,
    work: &Work<'_>,
    view: &str,
) -> Result<Value, StatusCode> {
    let held = state.views.of(view, work.profile, work.agent);
    let size = held.ok_or(StatusCode::NOT_FOUND)?.size;
    state.views.held().remove(view);
    // A view nobody asks about is closed by the program too.
    let _ = ask(state, Method::DELETE, &format!("views/{view}"), None).await;
    Ok(work.answer("live", size))
}

pub(super) enum Typed {
    Sent,
    /// The view is not this work's, or the program no longer has it.
    Gone,
    Repeated,
    /// The program does not let this view type.
    Denied,
    Failed,
}

/// The answer about a view that stays as it is: what one who only looks asks to change is not done.
pub(super) fn kept(state: &Shared, work: &Work<'_>, view: &str) -> Result<Value, StatusCode> {
    let held = state.views.of(view, work.profile, work.agent);
    let held = held.ok_or(StatusCode::NOT_FOUND)?;
    let mut told = work.answer(held.shown, held.size);
    told["connection"] = json!(view);
    Ok(told)
}

/// A console the duty engineer is at: the agent and the talk as the program names them, and what it says of it.
pub(super) struct Seen {
    agent: String,
    talk: String,
    pub said: Value,
}

/// The duty engineer's look, without a view: at the console of the task whose turn is open, else at the chat's
/// or the crew's. None where the program has no console.
pub(super) async fn screen(state: &Shared, agent: &str) -> Option<Seen> {
    let mut consoles = Vec::new();
    if let Some(task) = program::open_task(agent) {
        consoles.push((format!("{agent}:{task}"), format!("task:{task}")));
    }
    consoles.push((agent.to_owned(), talk_of(state, agent).await.to_owned()));
    for (agent, talk) in consoles {
        let path = format!("terminals/{agent}/{talk}");
        let (status, said) = ask(state, Method::GET, &path, None).await.ok()?;
        if status.is_success() && said["state"] != "down" {
            return Some(Seen { agent, talk, said });
        }
    }
    None
}

/// The duty engineer's key, without a view.
pub(super) async fn press(state: &Shared, at: &Seen, key: &str) -> bool {
    let path = format!("terminals/{}/{}/keys", at.agent, at.talk);
    let sent = json!({ "keys": key });
    ask(state, Method::POST, &path, Some(&sent))
        .await
        .is_ok_and(|(status, _)| status.is_success())
}

/// Whether the console takes a prompt now that no turn of ours runs: not at a question on its screen.
pub(super) async fn would_begin_a_turn(state: &Shared, view: &str) -> bool {
    let Some(after) = state.views.held().get(view).map(|held| held.after) else {
        return false;
    };
    let path = format!("views/{view}?after={after}&wait=0");
    ask(state, Method::GET, &path, None)
        .await
        .is_ok_and(|(_, said)| said.get("turn").is_none() && said["state"] != "needs_person")
}

pub(super) async fn keys(
    state: &Shared,
    work: &Work<'_>,
    view: &str,
    seq: u64,
    keys: &str,
) -> Typed {
    {
        let mut held = state.views.held();
        let held = held
            .get_mut(view)
            .filter(|held| held.profile == work.profile && held.agent == work.agent);
        let Some(held) = held else {
            return Typed::Gone;
        };
        if held.typed.is_some_and(|last| seq <= last) {
            return Typed::Repeated;
        }
        // Taken before the bytes go: a call that failed half-way is not typed twice.
        held.typed = Some(seq);
    }
    let path = format!("views/{view}/keys");
    let mut rest = keys;
    while !rest.is_empty() {
        let (piece, more) = rest.split_at(rest.floor_char_boundary(KEYS_MOST));
        rest = more;
        match ask(state, Method::POST, &path, Some(&json!({ "keys": piece }))).await {
            Ok((status, _)) if status.is_success() => {}
            Ok((StatusCode::NOT_FOUND, _)) => return Typed::Gone,
            Ok((StatusCode::CONFLICT, _)) => return Typed::Denied,
            _ => return Typed::Failed,
        }
    }
    Typed::Sent
}
