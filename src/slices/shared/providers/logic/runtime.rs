//! Native Rust OpenCode runtime orchestrating endpoint validation, encrypted
//! private storage, loopback relay gateway, `opencode serve` sessions, and
//! read-only tmux terminal viewers. No Go sidecar, no NDJSON IPC, no unsafe Rust.
#[path = "runtime/endpoint.rs"]
pub(super) mod endpoint;
#[path = "runtime/filters.rs"]
pub(super) mod filters;
#[path = "runtime/fleet_chat.rs"]
pub(super) mod fleet_chat;
#[path = "runtime/gateway.rs"]
pub(super) mod gateway;
#[path = "runtime/opencode.rs"]
mod opencode;
#[path = "runtime/relay.rs"]
pub(super) mod relay;
#[path = "runtime/responses.rs"]
pub(super) mod responses;
#[path = "runtime/store.rs"]
mod store;
#[path = "runtime/terminal.rs"]
pub(super) mod terminal;
#[cfg(test)]
#[path = "../tests/runtime/tests.rs"]
pub(super) mod tests;

/// The slice's one way to the disk and the environment; the files below reach it as `super::resources`.
use super::super::{Dir, resources};
use super::profiles::Target;
use app_core::{
    activity::{self, Source, State},
    pause,
};
use axum::http::StatusCode;
use endpoint::{Endpoint, Kind, Protocol};
use filters::{Redactor, Secret, wipe};
use gateway::{Gateway, Upstream};
use opencode::Session;
use rand_core::{OsRng, RngCore};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::ErrorKind,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex as StdMutex},
    time::{Duration, Instant},
};
use store::{Checkpoints, Location, Roots, Store};
use terminal::Viewer;
use tokio::{
    sync::{Mutex, watch},
    time::timeout,
};

const DEFAULT_OPENCODE_BIN: &str = "/usr/local/bin/opencode";
/// The slice whose store keeps the prompt cache's salt.
const SLICE_ID: &str = "shared/providers";
const IDLE_TTL: Duration = Duration::from_secs(5 * 60);
const LAUNCH_HEADROOM_BYTES: u64 = 4 * 1024 * 1024;

type Response = Result<Value, StatusCode>;

/// The kinds OpenCode runs (their chat, lane and terminal). Not `codex_api`: Codex runs its tasks.
pub(super) fn handles(kind: &str) -> bool {
    keeps(kind) && kind != "codex_api"
}

/// The kinds whose sealed endpoint the runtime keeps (configure, status, forget): those OpenCode runs and
/// `codex_api`, kept by the rules of `api`.
pub(super) fn keeps(kind: &str) -> bool {
    Kind::parse(kind).is_some()
}

fn hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    OsRng.fill_bytes(&mut b);
    let out = b.iter().map(|x| format!("{x:02x}")).collect();
    wipe(&mut b);
    out
}

pub(super) use opencode::turn as opencode_turn;
pub(super) use store::hex as hex_of;

/// `HORNHOOF_OPENCODE_BIN` when it is set (and then only that), else the installed default: an absolute
/// executable regular file, or `FAILED_DEPENDENCY`.
pub(super) fn opencode_bin() -> Result<PathBuf, StatusCode> {
    let host = resources().env_path("HORNHOOF_OPENCODE_BIN").ok().flatten();
    if host.is_none() {
        let client = super::clients::Client::OpenCode;
        if let Some(bin) = super::clients::downloaded(client) {
            return Ok(bin);
        }
    }
    resources()
        .program(Some("HORNHOOF_OPENCODE_BIN"), &[DEFAULT_OPENCODE_BIN])
        .ok()
        .flatten()
        .filter(|bin| bin.is_absolute())
        .ok_or(StatusCode::FAILED_DEPENDENCY)
}

async fn fired(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() || rx.changed().await.is_err() {
            return;
        }
    }
}

struct Live {
    gateway: Option<Arc<Gateway>>,
    session: Option<Arc<Session>>,
    pane: Option<Arc<Viewer>>,
}

struct Room {
    agent: String,
    kind: Kind,
    binding: Endpoint,
    /// The profile folder its tokens are counted to.
    spent: PathBuf,
    /// Whose limit its requests count against.
    profile: String,
    archive: Checkpoints,
    life: watch::Sender<bool>,
    busy: Mutex<()>,
    live: Mutex<Live>,
    last: StdMutex<Instant>,
}

impl Room {
    fn new(
        agent: String,
        kind: Kind,
        binding: Endpoint,
        spent: PathBuf,
        profile: String,
        archive: Checkpoints,
    ) -> Self {
        let (life, _) = watch::channel(false);
        Self {
            agent,
            kind,
            binding,
            spent,
            profile,
            archive,
            life,
            busy: Mutex::new(()),
            live: Mutex::new(Live {
                gateway: None,
                session: None,
                pane: None,
            }),
            last: StdMutex::new(Instant::now()),
        }
    }

    fn touch(&self) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    /// `None`: no server runs here, or it is starting or ending (a start is counted by `capacity::room`, and
    /// asks while it holds `live`). `Some(None)`: one does and is at work or watched; else how long it has
    /// stood idle.
    fn open_idle(&self) -> Option<Option<Duration>> {
        let live = self.live.try_lock().ok()?;
        let session = live.session.as_ref().filter(|s| !s.exited())?;
        let free = self.busy.try_lock().is_ok() && !terminal::watched(session.as_ref());
        Some(free.then(|| self.last_used().elapsed()))
    }

    fn last_used(&self) -> Instant {
        *self.last.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn alive(&self) -> bool {
        if *self.life.borrow() {
            return false;
        }
        let live = self.live.lock().await;
        live.session.as_ref().is_none_or(|s| !s.exited())
    }

    fn redactor(&self, gw: &Gateway, session: &Session) -> Redactor {
        let privs = session.private_strings();
        Redactor::new(&[
            self.binding.key.as_str(),
            gw.token(),
            privs[0],
            privs[1],
            privs[2],
        ])
    }

    async fn open(
        &self,
        rt: &Runtime,
        work: &Dir,
    ) -> Result<(Arc<Gateway>, Arc<Session>), StatusCode> {
        let mut live = self.live.lock().await;
        if *self.life.borrow() {
            return Err(StatusCode::CONFLICT);
        }
        if let (Some(gw), Some(session)) = (&live.gateway, &live.session)
            && !session.exited()
        {
            return Ok((gw.clone(), session.clone()));
        }
        if let Some(old_pane) = live.pane.take() {
            old_pane.close().await;
        }
        if let Some(old_gw) = live.gateway.take() {
            old_gw.stop();
        }
        if let Some(old_session) = live.session.take() {
            old_session.stop().await;
        }
        if pause::is_paused() {
            return Err(StatusCode::CONFLICT);
        }
        let bin = opencode_bin()?;
        rt.ensure_headroom().await?;
        if !super::capacity::room().await {
            return Err(super::capacity::FULL);
        }
        let upstream = rt
            .upstream(&self.binding, self.kind == Kind::LocalModel)
            .await?;
        let gw = Arc::new(
            Gateway::start(upstream, self.binding.clone(), self.archive.id())
                .await
                .map_err(|why| lost("gateway", why))?,
        );
        gw.count_for(&self.spent, rt.charge_of(&self.profile));
        let mut model = gw.model_for(&self.agent);
        model.limits = gw.limits().await;
        let life_check = self.life.subscribe();
        let mut life_rx = self.life.subscribe();
        let open_res = tokio::select! {
            res = timeout(
                super::lane::CLIENT_START,
                Session::open(&bin, self.archive.id(), model, &self.archive, work, &life_check),
            ) => Some(res),
            _ = fired(&mut life_rx) => None,
        };
        let session = match open_res {
            Some(Ok(Ok(s))) => Arc::new(s),
            None => {
                gw.stop();
                return Err(StatusCode::CONFLICT);
            }
            Some(Ok(Err(why))) => {
                gw.stop();
                return Err(lost("open", why));
            }
            Some(Err(late)) => {
                gw.stop();
                return Err(lost("open", late));
            }
        };
        if *self.life.borrow() {
            gw.stop();
            session.stop().await;
            return Err(StatusCode::CONFLICT);
        }
        // The native TUI is part of the lane: it is there before anybody looks.
        if let Err(why) = terminal::start(session.as_ref(), 120, 36).await {
            gw.stop();
            session.stop().await;
            return Err(lost("terminal", why));
        }
        live.gateway = Some(gw.clone());
        live.session = Some(session.clone());
        Ok((gw, session))
    }

    async fn prompt(
        &self,
        rt: &Runtime,
        work: &Dir,
        text: &str,
        whole: Option<&str>,
        schema: Option<Arc<Value>>,
    ) -> Response {
        if pause::is_paused() {
            activity::report(Source::Agent, &self.agent, State::Cancelled);
            return Err(StatusCode::CONFLICT);
        }
        let pause_gen = pause::epoch();
        let Ok(_busy) = self.busy.try_lock() else {
            return Err(StatusCode::CONFLICT);
        };
        self.touch();
        activity::report(Source::Agent, &self.agent, State::Working);
        let mut cancel_activity = ActivityCancelGuard {
            source: Source::Agent,
            subject: self.agent.clone(),
            active: true,
        };
        let (gw, session) = match self.open(rt, work).await {
            Ok(pair) => pair,
            Err(status) => {
                cancel_activity.active = false;
                report_agent_error(&self.agent, status);
                return Err(status);
            }
        };
        if pause::paused_since(pause_gen) || *self.life.borrow() {
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Cancelled);
            return Err(StatusCode::CONFLICT);
        }

        // A session opened with no checkpoint has seen nothing: it gets the whole conversation the caller
        // also sent, not only what the caller's marks say is new.
        let unprimed = session.take_unprimed();
        let text = whole.filter(|_| unprimed).unwrap_or(text);
        let msg_id = format!("msg_{}", hex(16));
        let (turn_cancel, turn_rx) = watch::channel(false);
        let response_schema = (self.kind == Kind::LocalModel
            && self.binding.protocol == Protocol::OpenAi)
            .then_some(schema)
            .flatten();
        gw.begin(turn_rx, response_schema);
        let mut guard = TurnGuard {
            cancel: turn_cancel.clone(),
            life: self.life.clone(),
            gateway: gw.clone(),
            session: session.clone(),
            active: true,
        };

        let mut life_rx = self.life.subscribe();
        let prompt_result = tokio::select! {
            res = session.prompt(&msg_id, text) => Some(res),
            _ = fired(&mut life_rx) => None,
            // The turn watches the pause itself: it must end whoever waits for its answer.
            _ = app_platform::work::wait_paused_since(pause_gen) => None,
        };
        guard.active = false;
        turn_cancel.send_replace(true);
        let status = gw.end();

        if prompt_result.is_none() || *self.life.borrow() || pause::paused_since(pause_gen) {
            // A server whose turn did not end properly is not used again: a cut first turn leaves it
            // failing every prompt after. Killed here, so that no tool it started goes on.
            self.life.send_replace(true);
            session.stop().await;
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Cancelled);
            return Err(StatusCode::CONFLICT);
        }

        // The limit reached in the middle of a turn: what the turn did is kept.
        if status == 429
            && let Ok(mut snapshot) = session.export().await
        {
            let _ = self.archive.write(&snapshot);
            wipe(&mut snapshot);
        }
        // No model was asked: the server itself failed the turn. A provider's refusal has its own status.
        if status == 0 {
            self.life.send_replace(true);
        }
        if !(200..300).contains(&status) {
            let code = endpoint::provider_error(status);
            cancel_activity.active = false;
            report_agent_error(&self.agent, code);
            return Err(code);
        }
        let model = match prompt_result {
            Some(Ok(model)) => model,
            failed => {
                self.life.send_replace(true);
                cancel_activity.active = false;
                activity::report(Source::Agent, &self.agent, State::Failure);
                let why = failed.and_then(Result::err).map(|why| why.to_string());
                return Err(lost("prompt", why.unwrap_or_default()));
            }
        };

        let export_res = tokio::select! {
            res = session.export() => Some(res),
            _ = fired(&mut life_rx) => None,
        };
        if let Some(Err(why)) = &export_res {
            lost("export", why);
        }
        let Some(Ok(mut snapshot)) = export_res else {
            cancel_activity.active = false;
            if *self.life.borrow() || pause::paused_since(pause_gen) {
                activity::report(Source::Agent, &self.agent, State::Cancelled);
                return Err(StatusCode::CONFLICT);
            }
            activity::report(Source::Agent, &self.agent, State::Failure);
            return Err(StatusCode::BAD_GATEWAY);
        };
        if *self.life.borrow() || pause::paused_since(pause_gen) {
            wipe(&mut snapshot);
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Cancelled);
            return Err(StatusCode::CONFLICT);
        }
        let save_res = self.archive.write(&snapshot);
        let answer = opencode::archive_reply(&snapshot, &msg_id);
        wipe(&mut snapshot);
        if save_res.is_err() {
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Failure);
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        let answer = match answer {
            Ok(text) => text,
            Err(opencode::ReplyError::TooLarge) => {
                cancel_activity.active = false;
                activity::report(Source::Agent, &self.agent, State::Failure);
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            Err(opencode::ReplyError::Missing) => {
                cancel_activity.active = false;
                activity::report(Source::Agent, &self.agent, State::Failure);
                return Err(lost("reply", "none in the export"));
            }
        };
        let clean = self.redactor(&gw, &session).scrub(&answer);
        if !filters::reply_within_bounds(&clean) {
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Failure);
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        self.touch();
        cancel_activity.active = false;
        activity::report(Source::Agent, &self.agent, State::Finished);
        Ok(json!({ "reply": clean, "unprimed": unprimed, "model": model }))
    }

    /// The old attach/read/resize/detach protocol, kept for the tests of the viewer itself.
    #[cfg(test)]
    async fn terminal(&self, rt: &Runtime, work: &Dir, op: &str, data: &Value) -> Response {
        self.touch();
        if op == "attach" {
            let (gw, session) = match self.open(rt, work).await {
                Ok(pair) => pair,
                Err(status) => {
                    activity::report(Source::Terminal, &self.agent, State::Failure);
                    return Err(status);
                }
            };
            let takeover = data["takeover"].as_bool().unwrap_or(false);
            let cols = data["cols"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .unwrap_or(0);
            let rows = data["rows"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .unwrap_or(0);
            let mut live = self.live.lock().await;
            if *self.life.borrow() {
                activity::report(Source::Terminal, &self.agent, State::Failure);
                return Err(StatusCode::NOT_FOUND);
            }
            if let Some(existing) = &live.pane {
                if !takeover && !existing.stale(Instant::now()) {
                    return Err(StatusCode::CONFLICT);
                }
                if let Some(old) = live.pane.take() {
                    old.close().await;
                }
            }
            let redactor = self.redactor(&gw, &session);
            let viewer =
                match Viewer::attach(session.clone(), cols, rows, redactor, self.life.subscribe())
                    .await
                {
                    Ok(v) => Arc::new(v),
                    Err(status) => {
                        activity::report(Source::Terminal, &self.agent, State::Failure);
                        return Err(status);
                    }
                };
            let id = viewer.id().to_string();
            let (c, r) = viewer.dimensions();
            live.pane = Some(viewer);
            activity::report(Source::Terminal, &self.agent, State::Working);
            return Ok(json!({
                "connectionId": id,
                "cursor": 0,
                "data": "",
                "write": false,
                "closed": false,
                "cols": c,
                "rows": r,
            }));
        }

        let conn_id = data["connectionId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(StatusCode::BAD_REQUEST)?;
        let viewer = {
            let mut live = self.live.lock().await;
            if *self.life.borrow() || live.session.is_none() {
                return Err(StatusCode::NOT_FOUND);
            }
            if op == "detach" {
                let Some(existing) = live.pane.as_ref().filter(|v| v.id() == conn_id) else {
                    return Err(StatusCode::NOT_FOUND);
                };
                let id = existing.id().to_string();
                let taken = live.pane.take();
                drop(live);
                if let Some(v) = taken {
                    v.close().await;
                }
                activity::report(Source::Terminal, &self.agent, State::Finished);
                return Ok(json!({ "closed": true, "connectionId": id, "write": false }));
            }
            live.pane
                .as_ref()
                .filter(|v| v.id() == conn_id)
                .cloned()
                .ok_or(StatusCode::NOT_FOUND)?
        };

        if op == "read" {
            let cursor = data["cursor"].as_i64().ok_or(StatusCode::BAD_REQUEST)?;
            let packet = viewer.read(cursor).await?;
            self.touch();
            if packet.closed {
                let mut live = self.live.lock().await;
                if live.pane.as_ref().is_some_and(|v| v.id() == viewer.id()) {
                    live.pane = None;
                }
                activity::report(Source::Terminal, &self.agent, State::Offline);
            }
            return serde_json::to_value(&packet).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
        }

        if op == "resize" {
            let cols = data["cols"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .ok_or(StatusCode::BAD_REQUEST)?;
            let rows = data["rows"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .ok_or(StatusCode::BAD_REQUEST)?;
            let (c, r) = viewer.resize(cols, rows).await?;
            self.touch();
            return Ok(json!({
                "connectionId": viewer.id(),
                "cols": c,
                "rows": r,
                "write": false,
                "closed": false,
            }));
        }

        Err(StatusCode::BAD_REQUEST)
    }

    async fn stop(&self) {
        self.life.send_replace(true);
        let _busy = self.busy.lock().await;
        let mut live = self.live.lock().await;
        if let Some(pane) = live.pane.take() {
            pane.close().await;
        }
        if let Some(gw) = live.gateway.take() {
            gw.stop();
        }
        if let Some(session) = live.session.take() {
            session.stop().await;
        }
    }

    fn stop_sync_live(live: &mut Live) {
        live.pane = None;
        if let Some(gw) = live.gateway.take() {
            gw.stop();
        }
        if let Some(session) = live.session.take() {
            session.stop_sync();
        }
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.life.send_replace(true);
        Self::stop_sync_live(self.live.get_mut());
    }
}

struct ActivityCancelGuard {
    source: Source,
    subject: String,
    active: bool,
}

impl Drop for ActivityCancelGuard {
    fn drop(&mut self) {
        if self.active {
            activity::report(self.source, &self.subject, State::Cancelled);
        }
    }
}

struct TurnGuard {
    cancel: watch::Sender<bool>,
    life: watch::Sender<bool>,
    gateway: Arc<Gateway>,
    session: Arc<Session>,
    active: bool,
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        if self.active {
            self.cancel.send_replace(true);
            let _ = self.gateway.end();
            self.life.send_replace(true);
            let session = self.session.clone();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move { session.stop().await });
            }
        }
    }
}

struct ProfileRooms {
    rooms: Mutex<HashMap<String, Arc<Room>>>,
}

impl ProfileRooms {
    fn new() -> Self {
        Self {
            rooms: Mutex::new(HashMap::new()),
        }
    }

    async fn shutdown_all(rooms: &mut HashMap<String, Arc<Room>>) {
        let active: Vec<Arc<Room>> = rooms.drain().map(|(_, r)| r).collect();
        for room in &active {
            room.life.send_replace(true);
        }
        for room in active {
            room.stop().await;
        }
    }
}

impl super::capacity::Lines for ProfileRooms {
    fn look(&self) -> super::capacity::Step<'_, (bool, Option<Duration>)> {
        Box::pin(async move {
            // Rooms held by someone else right now are taken as running and not idle.
            let Ok(rooms) = self.rooms.try_lock() else {
                return (true, None);
            };
            let (runs, idlest) =
                super::capacity::idlest(rooms.iter().map(|(id, room)| (room.open_idle(), id)));
            (runs, idlest.map(|(idle, _)| idle))
        })
    }

    fn end_idlest(&self) -> super::capacity::Step<'_, bool> {
        Box::pin(async move {
            let found = {
                let Ok(mut rooms) = self.rooms.try_lock() else {
                    return false;
                };
                let lines = rooms
                    .iter()
                    .map(|(id, room)| (room.open_idle(), id.clone()));
                let (_, idlest) = super::capacity::idlest(lines);
                idlest.and_then(|(_, id)| rooms.remove(&id))
            };
            let Some(room) = found else {
                return false;
            };
            room.stop().await;
            true
        })
    }
}

pub(super) struct Runtime {
    /// Rooms by profile ID: the ID the crew record names (`profileId`), so the crew reconcile
    /// (`forget_agent_outside`) and the terminal mirror (`pane`) find the same rooms.
    profiles: StdMutex<HashMap<String, Arc<ProfileRooms>>>,
    /// The folder holding `private` and `data` (see [`Roots::under`]) when the store is not the slice's own: a
    /// fleet machine's session ([`Runtime::over`]) or a test.
    custom_roots: Option<Dir>,
    /// How this runtime reads the addresses of its points; `None`: as the process does.
    host: Option<endpoint::HostMode>,
    #[cfg(test)]
    mock_upstream: Option<gateway::MockHandler>,
}

/// Where the store's granted folders are found (the slice's own; a test's under its base).
type RootsOf = Arc<dyn Fn() -> Option<Roots> + Send + Sync>;

/// The slice's granted folders of the store.
fn granted_roots() -> Option<Roots> {
    let granted = resources();
    Some(Roots {
        runtime: granted.dir("runtime").ok()?,
        private: granted.dir("private").ok()?,
        legacy: granted.dir("data").ok(),
    })
}

/// Why the owner's `test` of a `codex_api` profile asked nothing and charged nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Untested {
    /// No sealed endpoint of this profile (or not a `codex_api` one).
    Unavailable,
    /// No client for its address.
    Upstream,
    /// Its limit is reached (the charge refused).
    Limit,
}

/// In a test, the runtime's stand-in provider answers the Responses requests too.
#[cfg(test)]
fn responses_mock(handler: gateway::MockHandler) -> responses::MockHandler {
    Arc::new(move |req: responses::MockReq| {
        let handler = handler.clone();
        Box::pin(async move {
            let auth_header = req
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                .cloned();
            let res = handler(gateway::MockReq {
                url: req.url,
                auth_header,
                body: req.body,
            })
            .await?;
            let (tx, rx) = tokio::sync::mpsc::channel(res.chunks.len().max(1));
            for chunk in res.chunks {
                tx.try_send(chunk).ok()?;
            }
            Some(responses::MockRes {
                status: res.status,
                content_type: res.content_type,
                chunks: rx,
            })
        })
    })
}

/// The endpoint sealed for (`t`, `agent`) now; `None`: not connected (no machine key: nothing is created
/// for it), or it cannot be read.
fn sealed(roots_of: &RootsOf, t: &Target, agent: &str) -> Option<Endpoint> {
    let roots = roots_of()?;
    if !roots.runtime.stat("machine.key").is_ok_and(|s| s.is_file()) {
        return None;
    }
    let store = Store::open(roots).ok()?;
    let loc = store.location(t, agent)?;
    store.read(&loc, false).ok()
}

/// The members whose access has just ended, for the calls that have no room or line to be stopped with.
static FORGOTTEN: LazyLock<tokio::sync::broadcast::Sender<String>> =
    LazyLock::new(|| tokio::sync::broadcast::channel(64).0);

/// Resolves when a call for `agent` is to be broken off: work was paused since `pause_gen`, or the member's
/// access ended. No clock ends one.
pub(super) async fn called_off(pause_gen: u64, agent: &str) {
    let mut forgotten = FORGOTTEN.subscribe();
    let excluded = async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match forgotten.recv().await {
                Ok(gone) if gone == agent => return,
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return std::future::pending().await,
            }
        }
    };
    tokio::select! {
        () = app_platform::work::wait_paused_since(pause_gen) => {}
        () = excluded => {}
    }
}

/// F65 G1: how every lane gateway of the process is revoked, by (profile, agent): `forget_agent*` of any
/// runtime ends them. Lanes hold no runtime of the bridge's, so these stand in one list of the process
/// rather than in a runtime's rooms; a gateway gone is dropped from it. In tests each also holds its
/// runtime's root (the test's own folder), and only a runtime of that root ends it.
static LANE_GATEWAYS: StdMutex<Vec<Held>> = StdMutex::new(Vec::new());

/// A lane gateway in [`LANE_GATEWAYS`].
struct Held {
    profile: String,
    agent: String,
    revoke: Revoke,
    /// In a test: the root of the runtime that started it (`None`: the slice's own).
    #[cfg(test)]
    root: Option<PathBuf>,
}

/// How a held gateway ends: an OpenCode lane's, or a `codex_api` task's line's (Codex seam; the line holds
/// it, so it is gone with the line).
enum Revoke {
    Lane(gateway::Revoke),
    Codex(std::sync::Weak<responses::Responses>),
}

impl Revoke {
    fn revoke(&self) {
        match self {
            Self::Lane(r) => r.revoke(),
            Self::Codex(line) => {
                if let Some(gateway) = line.upgrade() {
                    gateway.revoke();
                }
            }
        }
    }

    fn gone(&self) -> bool {
        match self {
            Self::Lane(r) => r.gone(),
            Self::Codex(line) => line.strong_count() == 0,
        }
    }
}

/// The server's access of a `codex_api` task's line ([`Runtime::codex_access`]).
pub(super) fn codex_task_access(t: &Target, agent: &str, task: &str) -> super::codex::Opening {
    let (t, agent, task) = (t.clone(), agent.to_owned(), task.to_owned());
    Box::pin(async move { Runtime::default().codex_access(&t, &agent, &task).await })
}

/// A `codex_api` task's line's access: its own Responses gateway over the profile's sealed endpoint.
struct CodexAccess {
    gateway: Arc<responses::Responses>,
}

impl super::codex::TaskAccess for CodexAccess {
    fn gateway(&self) -> (String, String) {
        (self.gateway.base_url(), self.gateway.token().to_owned())
    }
    fn begin_turn(&self) -> u64 {
        self.gateway.begin_turn()
    }
    fn ran_model(&self, turn: u64) -> Option<String> {
        self.gateway.ran_model(turn)
    }
    fn end_turn(&self) {
        self.gateway.end_turn();
    }
}

/// F07/F66 O5: the gateway of one task's OpenCode lane ([`Runtime::lane_gateway`]). Its token is the lane's
/// own: another lane's gateway refuses it, and [`LaneGateway::stop`] (or dropping it) revokes it.
pub(super) struct LaneGateway {
    gateway: Gateway,
    url: String,
    model: String,
    anthropic: bool,
    limits: gateway::Limits,
}

impl LaneGateway {
    async fn start(
        upstream: Upstream,
        endpoint: Endpoint,
        current: gateway::Current,
    ) -> std::io::Result<Self> {
        let mut raw = [0u8; 8];
        OsRng.fill_bytes(&mut raw);
        let id = format!(
            "lane-{}",
            raw.iter().map(|b| format!("{b:02x}")).collect::<String>()
        );
        let gateway = Gateway::start_checked(upstream, endpoint, &id, Some(current)).await?;
        let seen = gateway.model_for("");
        let limits = gateway.limits().await;
        Ok(Self {
            limits,
            gateway,
            url: seen.url,
            model: seen.id,
            anthropic: seen.protocol == Protocol::Anthropic,
        })
    }

    /// The base address the lane's OpenCode config names.
    pub(super) fn url(&self) -> &str {
        &self.url
    }

    /// The sizes of that model.
    pub(super) fn limits(&self) -> gateway::Limits {
        self.limits
    }

    /// The lane's own token (its config's `apiKey`).
    pub(super) fn token(&self) -> &str {
        self.gateway.token()
    }

    /// The model the gateway lets through (any other is refused there).
    pub(super) fn model(&self) -> &str {
        &self.model
    }

    pub(super) fn anthropic(&self) -> bool {
        self.anthropic
    }

    /// Revokes the token and closes the gateway.
    pub(super) fn stop(&self) {
        self.gateway.stop();
    }

    /// Opens the lane's turn, until [`Self::end_turn`], or until the returned sender says cancel (or is
    /// dropped).
    pub(super) fn begin_turn(&self) -> watch::Sender<bool> {
        let (tx, rx) = watch::channel(false);
        self.gateway.begin(rx, None);
        tx
    }

    /// Closes the lane's turn: the upstream's status (the first failure, else the last success; 0 when
    /// nothing reached it).
    pub(super) fn end_turn(&self) -> u16 {
        self.gateway.end()
    }

    /// For tests: a lane gateway of model `lane-model` (OpenAI protocol) over a test upstream that counts
    /// the requests reaching it in `hits` and answers 200; no model is called.
    #[cfg(test)]
    pub(super) async fn for_test(hits: Arc<std::sync::atomic::AtomicUsize>) -> Self {
        Self::for_test_answering(move |_: &[u8]| {
            hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            200
        })
        .await
    }

    /// For tests: like [`Self::for_test`], the upstream's status chosen by the request's body.
    #[cfg(test)]
    pub(super) async fn for_test_answering(
        status_of: impl Fn(&[u8]) -> u16 + Send + Sync + 'static,
    ) -> Self {
        let status_of = Arc::new(status_of);
        let upstream: gateway::MockHandler = Arc::new(move |req| {
            let status_of = status_of.clone();
            Box::pin(async move {
                Some(gateway::MockRes {
                    status: status_of(&req.body),
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices": [{"message": {"content": "OK"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        });
        let endpoint = Endpoint {
            model: "lane-model".into(),
            protocol: Protocol::OpenAi,
            base_url: "http://127.0.0.1:11434/v1".into(),
            key: Secret::new("fixture-only-upstream-key".into()),
            revision: String::new(),
        };
        Self::start(Upstream::Mock(upstream), endpoint, Arc::new(|| true))
            .await
            .expect("a test lane gateway")
    }
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            profiles: StdMutex::new(HashMap::new()),
            custom_roots: None,
            host: None,
            #[cfg(test)]
            mock_upstream: None,
        }
    }
}

struct OpCtx<'a> {
    store: &'a Store,
    work: &'a Dir,
    entry: &'a ProfileRooms,
    loc: &'a Location,
    target: &'a Target,
    agent: &'a str,
    op: &'a str,
    data: &'a Value,
}
fn report_agent_error(agent: &str, status: StatusCode) {
    let state = match status {
        StatusCode::UNAUTHORIZED => State::SignIn,
        StatusCode::TOO_MANY_REQUESTS => State::Limit,
        StatusCode::GATEWAY_TIMEOUT => State::Timeout,
        StatusCode::CONFLICT | super::capacity::FULL => State::Cancelled,
        _ => State::Failure,
    };
    activity::report(Source::Agent, agent, state);
}

fn report_subscription_error(profile: &str, status: StatusCode) {
    let state = match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => State::SignIn,
        StatusCode::TOO_MANY_REQUESTS => State::Limit,
        StatusCode::GATEWAY_TIMEOUT => State::Timeout,
        StatusCode::CONFLICT => State::Cancelled,
        _ => State::Failure,
    };
    activity::report(Source::Subscription, profile, state);
}

fn has_disallowed_config_fields(data: &Value) -> bool {
    ["key", "protocol", "baseUrl"].iter().any(|k| {
        data.get(*k)
            .is_some_and(|v| !v.is_null() && v.as_str() != Some(""))
    })
}

fn endpoint_from_request(kind: Kind, data: &Value) -> Result<Endpoint, StatusCode> {
    let protocol = match data.get("protocol").and_then(Value::as_str) {
        Some(raw) if !raw.is_empty() => Protocol::parse(raw).ok_or(StatusCode::BAD_REQUEST)?,
        None | Some("") => match kind {
            Kind::Api => Protocol::OpenAi,
            Kind::Glm => Protocol::Anthropic,
            Kind::CustomApi | Kind::LocalModel => return Err(StatusCode::BAD_REQUEST),
        },
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let mut ep = Endpoint {
        model: data["model"].as_str().unwrap_or_default().to_string(),
        protocol,
        base_url: data["baseUrl"].as_str().unwrap_or_default().to_string(),
        key: Secret::new(data["key"].as_str().unwrap_or_default().to_string()),
        revision: String::new(),
    };
    endpoint::normalize(kind, &mut ep).map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(ep)
}

impl Runtime {
    #[cfg(test)]
    pub(super) fn with_test_mock(handler: gateway::MockHandler) -> Self {
        Self {
            profiles: StdMutex::new(HashMap::new()),
            custom_roots: None,
            host: None,
            mock_upstream: Some(handler),
        }
    }

    #[cfg(test)]
    pub(super) fn with_test_roots(base: &Dir, mock_upstream: Option<gateway::MockHandler>) -> Self {
        // A session takes its line of the vault, and a test's own process has no catalog yet.
        super::super::ensure_catalog();
        Self {
            profiles: StdMutex::new(HashMap::new()),
            custom_roots: Some(base.try_clone().expect("test roots")),
            host: None,
            mock_upstream,
        }
    }

    /// F69 P3: a runtime over one folder of its own (its store, its work folder and its sessions below `root`,
    /// see [`Roots::under`]), for a fleet machine's session. Its point is the machine's relay in this very
    /// process, so its addresses are read as a native host reads them, in a container too: 127.0.0.1 stays
    /// 127.0.0.1. The slice's own runtime ([`Runtime::default`]) is not changed.
    pub(super) fn over(root: &Dir) -> std::io::Result<Self> {
        Ok(Self {
            profiles: StdMutex::new(HashMap::new()),
            custom_roots: Some(root.try_clone()?),
            host: Some(endpoint::HostMode::Native),
            #[cfg(test)]
            mock_upstream: None,
        })
    }

    /// In a test: this runtime with the given stand-in for its upstream.
    #[cfg(test)]
    pub(super) fn with_upstream(mut self, mock: Option<gateway::MockHandler>) -> Self {
        self.mock_upstream = mock;
        self
    }

    /// What counts the requests of this runtime's gateways against `profile`'s limit. A fleet machine's session
    /// ([`Runtime::over`]) has no profile here: the server counts what it spends.
    fn charge_of(&self, profile: &str) -> gateway::Charge {
        match self.host {
            Some(_) => Arc::new(|| Ok(())),
            None => gateway::charge_of(profile),
        }
    }

    /// How this runtime reads the addresses of its points.
    fn mode(&self) -> endpoint::HostMode {
        self.host.unwrap_or_else(endpoint::host_mode)
    }

    /// The store's granted folders: agent-runtime and provider in the private folder (in the data folder
    /// when there is none), and data/provider for the old installation's profiles.
    fn roots(&self) -> Result<Roots, StatusCode> {
        if let Some(ref base) = self.custom_roots {
            return Roots::under(base).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
        }
        granted_roots().ok_or(StatusCode::INTERNAL_SERVER_ERROR)
    }

    /// What an earlier server left of its OpenCode sessions: their terminals and their folders, which hold
    /// the conversation in plain text; and the lines' temporary folders. No other server uses them
    /// (`claim_server`).
    pub(super) fn sweep_left(&self) {
        let Ok((_, work)) = self.open_store() else {
            return;
        };
        for entry in work.list("").unwrap_or_default() {
            let name = entry.name.to_string_lossy();
            if !name.starts_with("oc-") && !name.starts_with("lane-") {
                continue;
            }
            if let Ok(folder) = work.sub(&entry.name)
                && folder.stat("tmux.sock").is_ok()
            {
                terminal::kill_left(&folder);
            }
            let _ = work.remove_dir_all(&entry.name);
        }
    }

    /// The private folder where the lines' temporary folders stand, each `lane-*` ([`Runtime::sweep_left`]).
    pub(super) fn work_dir(&self) -> std::io::Result<Dir> {
        let (_, work) = self
            .open_store()
            .map_err(|_| std::io::Error::other("no store"))?;
        Ok(work)
    }

    fn open_store(&self) -> Result<(Store, Dir), StatusCode> {
        let store = Store::open_with(self.roots()?, self.mode())
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let work = store
            .work_dir()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok((store, work))
    }

    async fn ensure_headroom(&self) -> Result<(), StatusCode> {
        #[cfg(test)]
        if let Some(ref base) = self.custom_roots {
            let private = base.path().join("private");
            let data = base.path().join("data");
            let quota = std::env::var("APP_DATA_QUOTA_BYTES")
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(app_platform::storage::DEFAULT_QUOTA_BYTES);
            return tokio::task::spawn_blocking(move || {
                app_platform::storage::Store::new(data, quota)
                    .with_private_dir(private)
                    .ensure_headroom(LAUNCH_HEADROOM_BYTES)
            })
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .map(|_| ())
            .map_err(|e| {
                if e.is_quota() {
                    StatusCode::INSUFFICIENT_STORAGE
                } else {
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            });
        }
        tokio::task::spawn_blocking(|| {
            app_platform::storage::Store::configured().ensure_headroom(LAUNCH_HEADROOM_BYTES)
        })
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map(|_| ())
        .map_err(|e| {
            if e.is_quota() {
                StatusCode::INSUFFICIENT_STORAGE
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        })
    }

    async fn upstream(&self, ep: &Endpoint, local: bool) -> Result<Upstream, StatusCode> {
        #[cfg(test)]
        if let Some(ref handler) = self.mock_upstream {
            return Ok(Upstream::Mock(handler.clone()));
        }
        let client = endpoint::client_for(ep, local, self.mode())
            .await
            .map_err(|_| lost("upstream", "no client for the address"))?;
        Ok(Upstream::Http(client))
    }

    fn profile_entry(&self, name: &str) -> Arc<ProfileRooms> {
        let mut map = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(name.to_string())
            .or_insert_with(|| {
                let rooms = Arc::new(ProfileRooms::new());
                let held = Arc::downgrade(&rooms);
                super::capacity::register(move || Some(held.upgrade()?));
                rooms
            })
            .clone()
    }

    pub(super) async fn call(
        &self,
        target: &Target,
        agent: &str,
        op: &str,
        data: Value,
    ) -> Response {
        if !keeps(&target.kind) || !data.is_object() || !target.home.is_absolute() {
            return Err(StatusCode::BAD_REQUEST);
        }
        // Codex seam: of a profile OpenCode does not run, only its endpoint is kept here. Its chat and its
        // lane are refused (a user's path answers `profile_not_supported` before this).
        if !handles(&target.kind)
            && !matches!(op, "configure" | "status" | "forget" | "close" | "export")
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        if op == "input" {
            return Err(StatusCode::FORBIDDEN);
        }
        if op != "configure" && has_disallowed_config_fields(&data) {
            return Err(StatusCode::BAD_REQUEST);
        }
        if op == "chat" && !data["prompt"].as_str().is_some_and(filters::prompt) {
            return Err(StatusCode::BAD_REQUEST);
        }
        if op == "chat"
            && data
                .get("whole")
                .is_some_and(|w| !w.as_str().is_some_and(filters::prompt))
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        let schema = if op == "chat" {
            match data.get("responseSchema") {
                None => None,
                Some(v) if super::reply_schema::valid_schema(v) => Some(Arc::new(v.clone())),
                Some(_) => return Err(StatusCode::BAD_REQUEST),
            }
        } else {
            None
        };
        let (store, work) = self.open_store()?;
        let loc = store
            .location(target, agent)
            .ok_or(StatusCode::BAD_REQUEST)?;
        let entry = self.profile_entry(loc.profile());

        let seconds = match op {
            // Above the check of the model inside it.
            "configure" => responses::PROBE_TIME.as_secs() + 40,
            "attach" => 45,
            "open" => 60,
            _ => 12,
        };
        let ctx = OpCtx {
            store: &store,
            work: &work,
            entry: &entry,
            loc: &loc,
            target,
            agent,
            op,
            data: &data,
        };
        let work_fut = async {
            match op {
                "configure" | "status" | "forget" | "close" | "export" => self.manage(&ctx).await,
                #[cfg(test)]
                "attach" | "read" | "resize" | "detach" => {
                    let room = self.bind(&ctx).await?;
                    room.terminal(self, &work, op, &data).await
                }
                // Opening the terminal: the lane, and no prompt.
                "open" => {
                    let room = self.bind(&ctx).await?;
                    room.open(self, &work)
                        .await
                        .map(|_| json!({ "opened": true }))
                }
                "chat" => {
                    let room = self.bind(&ctx).await?;
                    let prompt = data["prompt"].as_str().unwrap_or_default();
                    let whole = data["whole"].as_str();
                    room.prompt(self, &work, prompt, whole, schema).await
                }
                _ => Err(StatusCode::BAD_REQUEST),
            }
        };
        // F54: a turn has no term. The model answers, the client ends, or a person stops it.
        if op == "chat" {
            return work_fut.await;
        }
        timeout(Duration::from_secs(seconds), work_fut)
            .await
            .map_err(|_| {
                if op == "configure" {
                    activity::report(Source::Subscription, &target.id, State::Timeout);
                }
                StatusCode::GATEWAY_TIMEOUT
            })?
    }

    async fn manage(&self, ctx: &OpCtx<'_>) -> Response {
        // Every turn asks this first. It reads one file and touches no room: two turns that start together
        // are both answered.
        if ctx.op == "status" {
            return match ctx.store.read(ctx.loc, false) {
                Ok(_) => Ok(json!({ "connected": true })),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(json!({ "connected": false })),
                Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
            };
        }
        let Ok(mut rooms) = ctx.entry.rooms.try_lock() else {
            return Err(StatusCode::CONFLICT);
        };
        match ctx.op {
            "close" => {
                if let Some(room) = rooms.remove(ctx.agent) {
                    room.stop().await;
                    activity::report(Source::Terminal, ctx.agent, State::Finished);
                }
                Ok(json!({ "closed": true }))
            }
            // F98: what the sealed file holds, for the move of this sign-in to another computer of the owner.
            "export" => {
                let ep = ctx
                    .store
                    .read(ctx.loc, false)
                    .map_err(|_| StatusCode::NOT_FOUND)?;
                Ok(
                    json!({"protocol": ep.protocol.name(), "baseUrl": ep.base_url,
                    "model": ep.model, "key": ep.key.as_str()}),
                )
            }
            "forget" => {
                ProfileRooms::shutdown_all(&mut rooms).await;
                ctx.store
                    .forget(ctx.loc)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                activity::report(Source::Subscription, &ctx.target.id, State::Offline);
                Ok(json!({ "closed": true }))
            }
            "configure" => {
                if ctx.loc.legacy {
                    return Err(StatusCode::FORBIDDEN);
                }
                if pause::is_paused() {
                    activity::report(Source::Subscription, &ctx.target.id, State::Cancelled);
                    return Err(StatusCode::CONFLICT);
                }
                let pause_gen = pause::epoch();
                let ep = endpoint_from_request(ctx.loc.kind, ctx.data)?;
                ctx.store
                    .ensure_profile_dir(ctx.loc)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                // Codex seam (Liza 3a): a `codex_api` endpoint is sealed without OpenCode's check, so no
                // request reaches its provider without the owner's action (its `test`).
                let bin = if handles(&ctx.target.kind) {
                    Some(opencode_bin()?)
                } else {
                    None
                };
                self.ensure_headroom().await?;
                activity::report(Source::Subscription, &ctx.target.id, State::Waiting);
                let mut cancel_activity = ActivityCancelGuard {
                    source: Source::Subscription,
                    subject: ctx.target.id.clone(),
                    active: true,
                };
                if let Some(bin) = bin {
                    let local = ctx.loc.kind == Kind::LocalModel;
                    let upstream = match self.upstream(&ep, local).await {
                        Ok(u) => u,
                        Err(code) => {
                            cancel_activity.active = false;
                            report_subscription_error(&ctx.target.id, code);
                            return Err(code);
                        }
                    };
                    let status = opencode::probe(&bin, &ep, upstream, ctx.work).await;
                    if status != 200 {
                        let code = endpoint::provider_error(status);
                        cancel_activity.active = false;
                        report_subscription_error(&ctx.target.id, code);
                        return Err(code);
                    }
                }
                if pause::paused_since(pause_gen) {
                    cancel_activity.active = false;
                    activity::report(Source::Subscription, &ctx.target.id, State::Cancelled);
                    return Err(StatusCode::CONFLICT);
                }
                // Stop active rooms before committing the new sealed endpoint so
                // dropping this future at any await point never overwrites disk state.
                ProfileRooms::shutdown_all(&mut rooms).await;
                if pause::paused_since(pause_gen) {
                    cancel_activity.active = false;
                    activity::report(Source::Subscription, &ctx.target.id, State::Cancelled);
                    return Err(StatusCode::CONFLICT);
                }
                if ctx.store.save(ctx.loc, &ep).is_err() {
                    cancel_activity.active = false;
                    activity::report(Source::Subscription, &ctx.target.id, State::Failure);
                    return Err(StatusCode::INTERNAL_SERVER_ERROR);
                }
                cancel_activity.active = false;
                activity::report(Source::Subscription, &ctx.target.id, State::Finished);
                Ok(json!({ "connected": true }))
            }
            _ => Err(StatusCode::BAD_REQUEST),
        }
    }

    async fn bind(&self, ctx: &OpCtx<'_>) -> Result<Arc<Room>, StatusCode> {
        let mut rooms = ctx.entry.rooms.lock().await;
        let previous = rooms.get(ctx.agent).cloned();
        if !matches!(ctx.op, "chat" | "attach" | "open") {
            let Some(prev) = previous else {
                return Err(StatusCode::NOT_FOUND);
            };
            prev.touch();
            return Ok(prev);
        }
        let mut model = match ctx.store.read(ctx.loc, true) {
            Ok(ep) => ep,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                activity::report(Source::Subscription, &ctx.target.id, State::SignIn);
                return Err(StatusCode::UNAUTHORIZED);
            }
            Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
        };
        let requested_model = ctx.data["model"].as_str().unwrap_or_default();
        if !requested_model.is_empty() && ctx.loc.kind == Kind::Api {
            model.model = requested_model.to_string();
            endpoint::normalize(ctx.loc.kind, &mut model).map_err(|_| StatusCode::BAD_REQUEST)?;
        } else if let Some(prev) = previous.as_ref()
            && requested_model.is_empty()
            && ctx.loc.kind == Kind::Api
            && prev.binding.revision == model.revision
        {
            model.model = prev.binding.model.clone();
        } else if !requested_model.is_empty() && requested_model != model.model {
            return Err(StatusCode::BAD_REQUEST);
        }
        if let Some(prev) = previous {
            if prev.binding == model && prev.alive().await {
                prev.touch();
                return Ok(prev);
            }
            rooms.remove(ctx.agent);
            prev.stop().await;
        }
        let archive = ctx
            .store
            .archive(ctx.loc, ctx.agent, &model)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let room = Arc::new(Room::new(
            ctx.agent.to_string(),
            ctx.loc.kind,
            model,
            ctx.target.home.clone(),
            ctx.target.id.clone(),
            archive,
        ));
        rooms.insert(ctx.agent.to_string(), room.clone());
        Ok(room)
    }

    /// For tests: the live OpenCode session of this work, as it is (OC1b).
    #[cfg(test)]
    async fn session_for_test(&self, profile: &str, agent: &str) -> Option<Arc<Session>> {
        let entry = self
            .profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(profile)
            .cloned()?;
        let room = entry.rooms.lock().await.get(agent).cloned()?;
        room.live.lock().await.session.clone()
    }

    /// What the mirror shows for this work: the lane's own TUI. Looking never starts anything.
    pub(super) async fn pane(&self, profile: &str, agent: &str) -> Option<super::mirror::Pane> {
        let entry = self
            .profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(profile)
            .cloned()?;
        let room = entry.rooms.lock().await.get(agent).cloned()?;
        if *room.life.borrow() {
            return None;
        }
        let (gw, session) = {
            let live = room.live.try_lock().ok()?;
            (live.gateway.clone()?, live.session.clone()?)
        };
        if session.exited() {
            return None;
        }
        Some(super::mirror::Pane {
            redactor: room.redactor(&gw, &session),
            life: room.life.subscribe(),
            model: Some(room.binding.model.clone()),
            effort: None,
            busy: room.busy.try_lock().is_err(),
            target: session,
        })
    }

    /// Codex seam (Liza 3a): the owner's `test` of a `codex_api` profile, over its sealed endpoint
    /// ([`responses::probe`]). `charge` is asked once, after the endpoint and its client are had and before
    /// the one request; nothing is written here, whatever the provider answers.
    pub(super) async fn test_codex_api(
        &self,
        t: &Target,
        charge: impl FnOnce() -> bool,
    ) -> Result<Result<String, responses::Probe>, Untested> {
        if t.kind != "codex_api" {
            return Err(Untested::Unavailable);
        }
        let roots = self.roots().map_err(|_| Untested::Unavailable)?;
        if !roots.runtime.stat("machine.key").is_ok_and(|s| s.is_file()) {
            return Err(Untested::Unavailable);
        }
        let store = Store::open(roots).map_err(|_| Untested::Unavailable)?;
        let loc = store
            .location(t, "standalone")
            .ok_or(Untested::Unavailable)?;
        let ep = store.read(&loc, false).map_err(|_| Untested::Unavailable)?;
        let upstream = self.responses_upstream(&ep).await?;
        if !charge() {
            return Err(Untested::Limit);
        }
        Ok(responses::probe(&upstream, &ep).await)
    }

    async fn responses_upstream(&self, ep: &Endpoint) -> Result<responses::Upstream, Untested> {
        #[cfg(test)]
        if let Some(ref handler) = self.mock_upstream {
            return Ok(responses::Upstream::Mock(responses_mock(handler.clone())));
        }
        let client = endpoint::client(ep, false)
            .await
            .map_err(|_| Untested::Upstream)?;
        Ok(responses::Upstream::Http(client))
    }

    /// F46 v2: the name of the model this profile's line runs with, never its key or address;
    /// `None` without a connected profile. What a card is told before the line starts. Nothing is
    /// created for it: with no machine key no profile was ever sealed.
    pub(super) fn profile_model(&self, t: &Target, agent: &str) -> Option<String> {
        let model = self.profile_endpoint(t, agent)?.model.clone();
        Some(model).filter(|m| !m.is_empty())
    }

    /// F69: the protocol and the model of the line this profile has for `agent`, as a fleet machine is told them
    /// (never the address or the key); `None` without a connected profile or a model.
    pub(super) fn profile_lane(&self, t: &Target, agent: &str) -> Option<(&'static str, String)> {
        let endpoint = self.profile_endpoint(t, agent)?;
        Some((endpoint.protocol.name(), endpoint.model.clone())).filter(|(_, m)| !m.is_empty())
    }

    /// F69: one model request of a fleet machine's line, sent to the point sealed for (`t`, `agent`) and answered
    /// whole ([`relay::send`]); the sealed model is the one asked, whatever the request says.
    pub(super) async fn relay(
        &self,
        t: &Target,
        agent: &str,
        request: &Value,
        charge: impl FnOnce() -> bool,
    ) -> Result<relay::Relayed, relay::Refused> {
        let endpoint = self
            .profile_endpoint(t, agent)
            .ok_or(relay::Refused::Unavailable)?;
        let upstream = self
            .upstream(&endpoint, t.kind == "local_model")
            .await
            .map_err(|_| relay::Refused::Unavailable)?;
        let relayed = tokio::select! {
            sent = relay::send(&upstream, &endpoint, request, charge) => sent,
            () = called_off(pause::epoch(), agent) => Err(relay::Refused::Unavailable),
        }?;
        super::tokens::Meter::new(Some(&t.home)).push(relayed.body.as_bytes());
        Ok(relayed)
    }

    /// The endpoint sealed for (`t`, `agent`) now, for the callers above that keep only what they name.
    fn profile_endpoint(&self, t: &Target, agent: &str) -> Option<Endpoint> {
        let roots = self.roots().ok()?;
        if !roots.runtime.stat("machine.key").is_ok_and(|s| s.is_file()) {
            return None;
        }
        let store = Store::open(roots).ok()?;
        let loc = store.location(t, agent)?;
        store.read(&loc, false).ok()
    }

    /// F07/F66 O5 (the captain): a gateway of a task's OpenCode lane's own, over this profile's sealed
    /// endpoint: its own address and a fresh token, never the upstream key. It admits nothing until a turn
    /// is opened on it, and its token is refused once it is stopped (the lane's `stop`) or dropped. F65 G1:
    /// it is no second source of truth: every request reads the sealed endpoint anew and is refused, the
    /// token revoked for good, when it is gone, unreadable, or of another revision or model; and
    /// `forget_agent*` revoke the agent's lane gateways as they end its rooms, without the lane's `stop`.
    /// `UNAUTHORIZED`: the profile is not connected; nothing is created for it (no machine key).
    pub(super) async fn lane_gateway(
        &self,
        t: &Target,
        agent: &str,
    ) -> Result<LaneGateway, StatusCode> {
        let roots_of = self.roots_of()?;
        let endpoint = sealed(&roots_of, t, agent).ok_or(StatusCode::UNAUTHORIZED)?;
        let upstream = self.upstream(&endpoint, t.kind == "local_model").await?;
        // F65 G1: every request reads the endpoint anew; it holds only while it is the same.
        let (revision, model) = (endpoint.revision.clone(), endpoint.model.clone());
        let (target, who) = (t.clone(), agent.to_owned());
        let current: gateway::Current = Arc::new(move || {
            sealed(&roots_of, &target, &who)
                .is_some_and(|now| now.revision == revision && now.model == model)
        });
        let lane = LaneGateway::start(upstream, endpoint, current)
            .await
            .map_err(|_| StatusCode::BAD_GATEWAY)?;
        lane.gateway.count_for(&t.home, gateway::charge_of(&t.id));
        let mut held = LANE_GATEWAYS.lock().unwrap_or_else(|e| e.into_inner());
        held.retain(|h| !h.revoke.gone());
        held.push(Held {
            profile: t.id.clone(),
            agent: agent.to_owned(),
            revoke: Revoke::Lane(lane.gateway.revoker()),
            #[cfg(test)]
            root: self.root_key(),
        });
        Ok(lane)
    }

    /// Codex seam (Liza 1–3): the access of a `codex_api` task's line: a Responses gateway of its own over
    /// the profile's sealed endpoint, holding while that endpoint is the same (G1), charging the profile
    /// ([`super::profiles::charge`]), keying the prompt cache by the server's salt over (profile, agent,
    /// task); held in [`LANE_GATEWAYS`], so the agent's assignment moving ends it. Of another kind, or with no endpoint, salt or gateway: `codex_task_unavailable`.
    pub(super) async fn codex_access(
        &self,
        t: &Target,
        agent: &str,
        task: &str,
    ) -> Result<Arc<dyn super::codex::TaskAccess>, &'static str> {
        const UNAVAILABLE: &str = super::codex::TASK_UNAVAILABLE;
        if t.kind != "codex_api" {
            return Err(UNAVAILABLE);
        }
        let roots_of = self.roots_of().map_err(|_| UNAVAILABLE)?;
        let endpoint = sealed(&roots_of, t, agent).ok_or(UNAVAILABLE)?;
        let upstream = self
            .responses_upstream(&endpoint)
            .await
            .map_err(|_| UNAVAILABLE)?;
        let salt = self.cache_salt().await.ok_or(UNAVAILABLE)?;
        // F65 G1: every request reads the endpoint anew; it holds only while it is the same.
        let (revision, model) = (endpoint.revision.clone(), endpoint.model.clone());
        let (target, who) = (t.clone(), agent.to_owned());
        let current: gateway::Current = Arc::new(move || {
            sealed(&roots_of, &target, &who)
                .is_some_and(|now| now.revision == revision && now.model == model)
        });
        let charge = gateway::charge_of(&t.id);
        let line = responses::Line {
            profile: t.id.clone(),
            agent: agent.to_owned(),
            task: task.to_owned(),
        };
        let gateway = responses::Responses::start(upstream, endpoint, line, current, charge, &salt)
            .await
            .map_err(|_| UNAVAILABLE)?;
        gateway.count_for(&t.home);
        let gateway = Arc::new(gateway);
        let mut held = LANE_GATEWAYS.lock().unwrap_or_else(|e| e.into_inner());
        held.retain(|h| !h.revoke.gone());
        held.push(Held {
            profile: t.id.clone(),
            agent: agent.to_owned(),
            revoke: Revoke::Codex(Arc::downgrade(&gateway)),
            #[cfg(test)]
            root: self.root_key(),
        });
        Ok(Arc::new(CodexAccess { gateway }))
    }

    /// The server's salt of the prompt cache (E1), from the slice's store; made once.
    async fn cache_salt(&self) -> Option<Vec<u8>> {
        #[cfg(test)]
        if let Some(ref base) = self.custom_roots {
            let store = app_platform::storage::Store::new(
                base.path().join("data"),
                app_platform::storage::DEFAULT_QUOTA_BYTES,
            )
            .for_slice(SLICE_ID)
            .ok()?;
            return tokio::task::spawn_blocking(move || responses::cache_salt(&store))
                .await
                .ok()
                .flatten();
        }
        let store = app_platform::storage::Store::current()
            .for_slice(SLICE_ID)
            .ok()?;
        tokio::task::spawn_blocking(move || responses::cache_salt(&store))
            .await
            .ok()
            .flatten()
    }

    /// F65 H3: whether a lane's gateway could be had for (`t`, `agent`) now: the profile's sealed endpoint
    /// is there for the agent. Nothing is started or bound; it reads files, so it is called off the async
    /// workers. [`Runtime::lane_gateway`] still decides when the lane starts.
    pub(super) fn lane_gateway_ready(&self, t: &Target, agent: &str) -> bool {
        self.roots_of()
            .is_ok_and(|roots_of| sealed(&roots_of, t, agent).is_some())
    }

    /// In a test: the root this runtime's store is under (`None`: the slice's own).
    #[cfg(test)]
    fn root_key(&self) -> Option<PathBuf> {
        self.custom_roots
            .as_ref()
            .map(|base| base.path().to_path_buf())
    }

    /// Whether a lane gateway in [`LANE_GATEWAYS`] is this runtime's to end: always in the server; in a
    /// test, only one of its own root.
    fn holds(&self, _held: &Held) -> bool {
        #[cfg(test)]
        if _held.root != self.root_key() {
            return false;
        }
        true
    }

    /// Where the store's granted folders are found, for a reader that outlives this call (F65 G1).
    fn roots_of(&self) -> Result<RootsOf, StatusCode> {
        if let Some(ref base) = self.custom_roots {
            let base = base
                .try_clone()
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            return Ok(Arc::new(move || Roots::under(&base).ok()));
        }
        Ok(Arc::new(granted_roots))
    }

    /// Opening the terminal starts the work's lane (TERMINAL-ETA 1): the room, the gateway, the
    /// OpenCode session and its TUI, and no prompt, so nothing is asked of the model. The model is
    /// the one a chat of this member would run with: on an API profile the member's (`model`), on
    /// the others the profile's own (`model` is not theirs to change). A live room is kept as it
    /// is. `UNAUTHORIZED`: the profile is not connected; `CONFLICT`: paused or ending.
    pub(super) async fn open_lane(
        &self,
        target: &Target,
        agent: &str,
        model: Option<String>,
    ) -> Result<(), StatusCode> {
        let mut data = json!({});
        if target.kind == "api"
            && let Some(model) = model
        {
            data["model"] = json!(model);
        }
        let opened = self.call(target, agent, "open", data).await.map(|_| ());
        opened.map_err(super::capacity::for_view)
    }

    pub(super) async fn connected(&self, t: &Target) -> Result<bool, String> {
        self.call(t, "setup", "status", json!({}))
            .await
            .map(|v| v["connected"] == true)
            .map_err(|_| "OpenCode unavailable".into())
    }

    /// The employee's rooms of every profile end (the member was excluded from the crew).
    pub(super) async fn forget_agent(&self, agent: &str) {
        self.forget_agent_outside(agent, None).await;
    }

    /// The employee's rooms of every profile but `keep` end (the assignment moved to another profile).
    pub(super) async fn forget_agent_outside(&self, agent: &str, keep: Option<&str>) {
        if keep.is_none() {
            // Nobody listens when no call of theirs waits.
            let _ = FORGOTTEN.send(agent.to_owned());
        }
        // F65 G1: the agent's lane gateways of those profiles end with its rooms.
        LANE_GATEWAYS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|held| {
                if self.holds(held) && held.agent == agent && Some(held.profile.as_str()) != keep {
                    held.revoke.revoke();
                    return false;
                }
                !held.revoke.gone()
            });
        let entries: Vec<Arc<ProfileRooms>> = self
            .profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(profile, _)| Some(profile.as_str()) != keep)
            .map(|(_, rooms)| rooms.clone())
            .collect();
        for entry in entries {
            let room = entry.rooms.lock().await.remove(agent);
            if let Some(room) = room {
                room.life.send_replace(true);
                room.stop().await;
            }
        }
    }

    /// The agent's room; held by the caller, so a replaced room is never mistaken for a kept one.
    #[cfg(test)]
    async fn room_for_test(&self, target: &Target, agent: &str) -> Option<Arc<Room>> {
        let (store, _) = self.open_store().ok()?;
        let loc = store.location(target, agent)?;
        let entry = self.profile_entry(loc.profile());
        let rooms = entry.rooms.lock().await;
        rooms.get(agent).cloned()
    }

    pub(super) async fn shutdown(&self) {
        let entries: Vec<Arc<ProfileRooms>> = self
            .profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        for entry in entries {
            let mut rooms = entry.rooms.lock().await;
            ProfileRooms::shutdown_all(&mut rooms).await;
        }
    }

    pub(super) async fn reap(&self, now: Instant) {
        let entries: Vec<Arc<ProfileRooms>> = self
            .profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        reap_entries(entries, now).await;
    }

    #[cfg(test)]
    pub(super) async fn age_viewer_for_test(
        &self,
        target: &Target,
        agent: &str,
        age: Duration,
    ) -> bool {
        let Ok((store, _)) = self.open_store() else {
            return false;
        };
        let Some(loc) = store.location(target, agent) else {
            return false;
        };
        let entry = self.profile_entry(loc.profile());
        let rooms = entry.rooms.lock().await;
        let Some(room) = rooms.get(agent) else {
            return false;
        };
        let live = room.live.lock().await;
        let Some(pane) = live.pane.as_ref() else {
            return false;
        };
        pane.set_last_active_for_test(Instant::now().checked_sub(age).unwrap_or_else(Instant::now));
        true
    }
}

async fn reap_entries(entries: Vec<Arc<ProfileRooms>>, now: Instant) {
    for entry in entries {
        let (expired_rooms, stale_panes) = {
            let Ok(mut rooms) = entry.rooms.try_lock() else {
                continue;
            };
            let expired_ids: Vec<String> = rooms
                .iter()
                .filter_map(|(id, room)| {
                    if now.saturating_duration_since(room.last_used()) < IDLE_TTL {
                        return None;
                    }
                    room.busy.try_lock().ok().map(|_| id.clone())
                })
                .collect();
            let mut expired_rooms = Vec::with_capacity(expired_ids.len());
            for id in expired_ids {
                if let Some(room) = rooms.remove(&id) {
                    expired_rooms.push(room);
                }
            }
            let mut stale_panes = Vec::new();
            for room in rooms.values() {
                if let Ok(mut live) = room.live.try_lock()
                    && live.pane.as_ref().is_some_and(|p| p.stale(now))
                    && let Some(pane) = live.pane.take()
                {
                    stale_panes.push((room.agent.clone(), pane));
                }
            }
            (expired_rooms, stale_panes)
        };
        for (agent, pane) in stale_panes {
            pane.close().await;
            activity::report(Source::Terminal, &agent, State::Offline);
        }
        for room in expired_rooms {
            room.stop().await;
        }
    }
}

/// The inbox keeps no reason of a failed turn: the log names where the turn of an API key or a local model was
/// lost. Neither the letter's text nor a key is told.
fn lost(place: &str, why: impl std::fmt::Display) -> StatusCode {
    eprintln!("lane: {place}: {why}");
    StatusCode::BAD_GATEWAY
}
