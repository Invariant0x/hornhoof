//! The read-only mirror of a lane's native TUI (F66): one handler for every CLI.
//!
//! A viewer only attaches to the tmux session that already runs the work. It never starts a
//! CLI, never sends input and never asks a model. Every answer carries the lane's state, the
//! size of the window that is shown, the lines of history and the model and effort the lane
//! really runs with.
use super::{
    Shared, lane,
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
            app_platform::documents::read_records(&["workspace/crew"])?
                .values
                .get("workspace/crew")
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
}

#[derive(Default)]
pub(super) struct Mirrors {
    slots: Mutex<HashMap<(String, String), Slot>>,
}

impl Mirrors {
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
    // Older clients still send them (unknown fields are refused); viewing never changes a
    // lane's model or effort, so they are accepted and ignored.
    #[serde(default, rename = "model")]
    _model: Option<String>,
    #[serde(default, rename = "effort")]
    _effort: Option<String>,
}

fn parameters(v: &Value) -> Result<Request, StatusCode> {
    if v["action"] == "input" {
        return Err(DENIED);
    }
    let req: Request = serde_json::from_value(v.clone()).map_err(|_| INVALID)?;
    if !agent_id(&req.agent_id)
        || !profiles::safe_id(&req.expected_profile)
        || !matches!(req.action.as_str(), "attach" | "read" | "resize" | "detach")
        || req
            .connection
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 256 || s.chars().any(char::is_control))
        || req.cols.is_some_and(|v| !(1..=500).contains(&v))
        || req.rows.is_some_and(|v| !(1..=300).contains(&v))
        || (req.action == "resize" && (req.cols.is_none() || req.rows.is_none()))
        || (req.action == "read" && req.cursor.is_none_or(|c| c < 0))
        || (matches!(req.action.as_str(), "read" | "resize" | "detach") && req.connection.is_none())
    {
        return Err(INVALID);
    }
    Ok(req)
}

/// The contract name of a profile's kind.
fn kind_name(t: &Target) -> &str {
    &t.kind
}

async fn lookup(state: &Shared, t: &Target, agent: &str) -> Found {
    if let Some(cli) = lane::Cli::of(&t.kind) {
        return match state.lanes.status(&t.id, agent, cli).await {
            lane::Status::Live(l) => Found::Pane(Box::new(Pane {
                redactor: l.redactor(),
                life: l.life(),
                model: l.model().map(str::to_owned),
                effort: l.effort().map(str::to_owned),
                busy: l.busy(),
                target: l,
            })),
            lane::Status::Ended(lane::End::Revoked) => Found::Gone("revoked"),
            lane::Status::Ended(lane::End::Stopped) => Found::Gone("stopped"),
            lane::Status::Ended(lane::End::Unavailable) => Found::Gone("unavailable"),
            lane::Status::None => Found::Gone("no-lane"),
        };
    }
    if t.kind == "plan" {
        return match state.codex.pane(&t.id, agent) {
            Some(p) => Found::Pane(Box::new(p)),
            None => Found::Gone("no-lane"),
        };
    }
    match state.runtime.pane(&t.id, agent).await {
        Some(p) => Found::Pane(Box::new(p)),
        None => Found::Gone("no-lane"),
    }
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
    handle_with(state, v, false).await
}

/// `delegated`: the request came from a paired machine through the private port. Such a member has no seat in
/// this crew; its work is the line of this profile under the alias the machine derived from the pair's grant.
pub(super) async fn handle_with(
    state: &Shared,
    v: Value,
    delegated: bool,
) -> Result<Value, StatusCode> {
    let req = parameters(&v)?;
    // An excluded member keeps no live access: its lanes end, an open view is told `revoked`.
    if app_core::exclusion::is_excluded(&req.agent_id) {
        state.lanes.revoke_excluded().await;
        return revoked_view(state, &req).await.ok_or(DENIED);
    }
    let Ok(t) = profiles::confirmed(&req.expected_profile) else {
        // A profile that changed or was removed under an open view: told, not refused.
        return revoked_view(state, &req).await.ok_or(DENIED);
    };
    serve(state, &t, req, delegated).await
}

/// The alias a paired machine's member works under here (`machines/delegation.rs:local_id`): `peer_` and a
/// SHA-256 digest. Only the machines slice derives it, from the pair's current grant; a request cannot name
/// another pair's alias, and a line only exists for the alias that was chatted under.
fn peer_alias(agent: &str) -> bool {
    agent.strip_prefix("peer_").is_some_and(|d| {
        d.len() == 64
            && d.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

type Reply = Result<Value, StatusCode>;
type Slots = HashMap<(String, String), Slot>;

/// Who may look at this work: a paired machine's alias, or a crew member of this profile. `Err`
/// carries the answer that ends the request (a refusal, or `revoked` for an open view).
async fn admit(state: &Shared, t: &Target, req: &Request, delegated: bool) -> Result<(), Reply> {
    if delegated {
        // A paired machine's member: only the alias, and only while this profile has its line under it.
        if !peer_alias(&req.agent_id) {
            return Err(Err(DENIED));
        }
        // The alias is derived by the machines slice from the pair that asked, so a `peer_` alias here is this
        // pair's own. No line yet: the view says so (nothing is started and nothing is asked of the model).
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
        answer(self.t, &self.req.agent_id, shown)
    }

    fn signal(&self, state: State) {
        activity::report(Source::Terminal, &self.req.agent_id, state);
    }

    /// Opens the one read-only view of this work (a second one needs `takeover` or a stale one).
    async fn attach(&self, slots: &mut Slots) -> Reply {
        if self.paused {
            return Ok(self.base("paused", self.cols, self.rows, self.history));
        }
        if let Some(existing) = slots.get(&self.key) {
            if !self.req.takeover && !existing.viewer.stale(Instant::now()) {
                return Err(BUSY);
            }
            if let Some(old) = slots.remove(&self.key) {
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
        slots.insert(
            self.key.clone(),
            Slot {
                viewer,
                history,
                kind,
            },
        );
        self.signal(State::Working);
        Ok(out)
    }

    async fn detach(&self, slots: &mut Slots, viewer: &Viewer, history: u32) -> Reply {
        slots.remove(&self.key);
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

    async fn read(&self, slots: &mut Slots, viewer: &Viewer, history: u32) -> Reply {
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
            slots.remove(&self.key);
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

async fn serve(state: &Shared, t: &Target, req: Request, delegated: bool) -> Reply {
    // Lanes nobody has used for long end here; one with a reply running never does.
    state.lanes.reap().await;
    state.lanes.revoke_excluded().await;
    if let Err(reply) = admit(state, t, &req, delegated).await {
        return reply;
    }
    let key = (t.id.clone(), req.agent_id.clone());
    let mut slots = state.mirrors.slots.lock().await;
    let default = (lane::COLS, lane::ROWS);
    let pane = match lookup(state, t, &req.agent_id).await {
        Found::Pane(p) => p,
        Found::Gone(why) => {
            if let Some(old) = slots.remove(&key) {
                old.viewer.close().await;
                // A view closing is not a fault: the lane tells the watch when it really failed.
                activity::report(Source::Terminal, &req.agent_id, State::Finished);
            }
            let shown = Shown {
                state: why,
                cols: default.0,
                rows: default.1,
                history: 0,
                busy: false,
                model: None,
                effort: None,
            };
            return Ok(answer(t, &req.agent_id, shown));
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
    };
    if req.action == "attach" {
        return view.attach(&mut slots).await;
    }
    let connection = req.connection.as_deref().unwrap_or_default();
    let Some(slot) = slots.get(&key).filter(|s| s.viewer.id() == connection) else {
        return Err(MISSING);
    };
    let (viewer, history) = (slot.viewer.clone(), slot.history);
    match req.action.as_str() {
        "detach" => view.detach(&mut slots, &viewer, history).await,
        "resize" => view.resize(&viewer, history).await,
        _ => view.read(&mut slots, &viewer, history).await,
    }
}

/// A crew where the given employees work with `profile`.
/// The open view of a work whose profile or crew place is gone: the slot closes, the answer is
/// `revoked` (200). `None` when nothing was open: that is a stranger, not a revocation.
async fn revoked_view(state: &Shared, req: &Request) -> Option<Value> {
    let key = (req.expected_profile.clone(), req.agent_id.clone());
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
    let req = parameters(&v)?;
    if app_core::exclusion::is_excluded(&req.agent_id) {
        state.lanes.revoke_excluded().await;
        return revoked_view(state, &req).await.ok_or(DENIED);
    }
    serve(state, t, req, delegated).await
}

#[cfg(test)]
pub(super) fn test_crew(profile: &str, agents: &[&str]) -> Crew {
    let crew = json!({
        "subscriptions": [{"id": "sub", "profileId": profile}],
        "members": agents.iter().map(|a| json!({"id": a, "kind": "agent", "subscriptionId": "sub"})).collect::<Vec<_>>(),
    });
    Crew(Arc::new(move || Some(crew.clone())))
}
